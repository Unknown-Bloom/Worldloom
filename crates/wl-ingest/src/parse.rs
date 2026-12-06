//! 文档解析：编码识别 + `txt` / `md` / `docx` / `epub` 正文抽取。
//!
//! 设计约束（来自 PLAN §5.2 ① Parse）：解码 + 归一化，失败显式报错，
//! 不做静默降级。编码识别不引入 `chardet`，只依赖 BOM、严格 UTF-8 校验与
//! `encoding_rs::GB18030`。

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use regex::Regex;
use zip::ZipArchive;

use crate::error::IngestError;

/// 支持的文档格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DocFormat {
    /// 纯文本。
    Txt,
    /// Markdown。
    Markdown,
    /// Word 文档（docx，本质是 zip + xml）。
    Docx,
    /// EPUB 电子书（zip + opf + xhtml）。
    Epub,
}

/// 解析结果。
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    /// 归一化后的正文字符串。
    pub text: String,
    /// 推断出的格式。
    pub format: DocFormat,
    /// 实际使用的编码标签，如 `"utf-8"` / `"gb18030"` / `"utf-16le"`。
    pub encoding: String,
    /// 非致命告警（乱码、缺失条目等），UI 可展示。
    pub warnings: Vec<String>,
    /// 元数据标题（docx / epub 可得时）。
    pub title: Option<String>,
}

/// 从内存字节解析文档。`filename` 仅用于推断格式与生成错误上下文。
pub fn parse_bytes(bytes: &[u8], filename: &str) -> Result<ParsedDocument, IngestError> {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "txt" | "text" => Ok(parse_plain(bytes, filename, DocFormat::Txt, false)),
        "md" | "markdown" => Ok(parse_plain(bytes, filename, DocFormat::Markdown, true)),
        "docx" => parse_docx(bytes, filename),
        "epub" => parse_epub(bytes, filename),
        _ => Err(IngestError::UnsupportedFormat(format!(
            "{filename}: 不支持扩展名「{ext}」（支持 txt/md/docx/epub）"
        ))),
    }
}

/// 从文件路径解析文档。
pub fn parse_file(path: &Path) -> Result<ParsedDocument, IngestError> {
    let bytes = std::fs::read(path).map_err(|source| IngestError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    parse_bytes(&bytes, name)
}

// ---------------------------------------------------------------------------
// 编码识别
// ---------------------------------------------------------------------------

/// 带编码标签的文本。
struct DecodedText {
    text: String,
    encoding: String,
    warnings: Vec<String>,
}

/// 按顺序识别编码：BOM → 严格 UTF-8 → GB18030。
///
/// 用 `GB18030` 而非 `GBK`/`GB2312`：GB18030 是 GBK、GB2312 的超集，
/// 能覆盖两者的全部字符，且是 GB 系列的国标最终形态，不需要再单独试 GBK。
fn detect_decode(bytes: &[u8]) -> DecodedText {
    let mut warnings = Vec::new();

    // 1. BOM 优先。
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8_lossy(&bytes[3..]).into_owned();
        return DecodedText {
            text,
            encoding: "utf-8".into(),
            warnings,
        };
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, had_errors) = encoding_rs::UTF_16LE.decode(bytes);
        if had_errors {
            warnings.push("UTF-16LE 解码出现异常码元，已用替代字符填充".into());
        }
        return DecodedText {
            text: cow.into_owned(),
            encoding: "utf-16le".into(),
            warnings,
        };
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, had_errors) = encoding_rs::UTF_16BE.decode(bytes);
        if had_errors {
            warnings.push("UTF-16BE 解码出现异常码元，已用替代字符填充".into());
        }
        return DecodedText {
            text: cow.into_owned(),
            encoding: "utf-16be".into(),
            warnings,
        };
    }

    // 2. 严格 UTF-8 校验通过即视为 UTF-8。
    if let Ok(s) = std::str::from_utf8(bytes) {
        return DecodedText {
            text: s.to_string(),
            encoding: "utf-8".into(),
            warnings,
        };
    }

    // 3. 退回 GB18030（GBK / GB2312 的超集）。
    let (cow, _, had_errors) = encoding_rs::GB18030.decode(bytes);
    if had_errors {
        warnings.push("检测到 GB18030 无法解码的字节，已用替代字符填充，正文可能有乱码".into());
    }
    DecodedText {
        text: cow.into_owned(),
        encoding: "gb18030".into(),
        warnings,
    }
}

// ---------------------------------------------------------------------------
// txt / md
// ---------------------------------------------------------------------------

fn parse_plain(bytes: &[u8], _filename: &str, format: DocFormat, strip_fm: bool) -> ParsedDocument {
    let decoded = detect_decode(bytes);
    let text = if strip_fm {
        strip_front_matter(&decoded.text)
    } else {
        decoded.text
    };
    ParsedDocument {
        text,
        format,
        encoding: decoded.encoding,
        warnings: decoded.warnings,
        title: None,
    }
}

/// 去掉 Markdown 的 YAML front matter，保留正文。无配对的结束 `---` 时原样返回。
fn strip_front_matter(s: &str) -> String {
    let Some(rest) = s
        .strip_prefix("---\n")
        .or_else(|| s.strip_prefix("---\r\n"))
    else {
        return s.to_string();
    };

    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        if body.trim() == "---" {
            let after = offset + line.len();
            return rest[after..].trim_start_matches(['\n', '\r']).to_string();
        }
        offset += line.len();
    }
    // 没有结束标记，视为普通正文。
    s.to_string()
}

// ---------------------------------------------------------------------------
// docx
// ---------------------------------------------------------------------------

fn parse_docx(bytes: &[u8], filename: &str) -> Result<ParsedDocument, IngestError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| IngestError::Corrupt(format!("{filename} @ 打开 zip: {e}")))?;

    let xml = read_entry(&mut archive, "word/document.xml").ok_or_else(|| {
        IngestError::Corrupt(format!(
            "{filename} @ 读取条目: 缺少 word/document.xml，可能不是有效的 docx"
        ))
    })?;

    let text = extract_docx_text(&xml)
        .map_err(|e| IngestError::Corrupt(format!("{filename} @ 解析 document.xml: {e}")))?;

    let title =
        read_entry(&mut archive, "docProps/core.xml").and_then(|core| extract_core_title(&core));

    Ok(ParsedDocument {
        text,
        format: DocFormat::Docx,
        encoding: "utf-8".into(),
        warnings: Vec::new(),
        title,
    })
}

/// 从 zip 中读取一个条目到内存；不存在或读取失败返回 `None`。
fn read_entry<R: Read + std::io::Seek>(archive: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut file = archive.by_name(name).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn is_start(e: &BytesStart, target: &str) -> bool {
    e.local_name().as_ref() == target
}

fn is_end(e: &quick_xml::events::BytesEnd, target: &str) -> bool {
    e.local_name().as_ref() == target
}

/// 按 `w:p` 分段抽取正文：`w:tab` → 空格，`w:br` / `w:cr` → 换行，段落间 `\n\n`。
///
/// 只采集 `w:t` 内的文本，避免把 `w:instrText`（域代码）等一并带入。
fn extract_docx_text(xml: &[u8]) -> Result<String, String> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    let mut in_text_run: i32 = 0;

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| e.to_string())?;
        match event {
            Event::Start(e) => {
                if is_start(&e, "p") {
                    if current.is_none() {
                        current = Some(String::new());
                    }
                } else if is_start(&e, "t") {
                    in_text_run += 1;
                } else if is_start(&e, "tab") {
                    if let Some(c) = current.as_mut() {
                        c.push(' ');
                    }
                } else if is_start(&e, "br") || is_start(&e, "cr") {
                    if let Some(c) = current.as_mut() {
                        c.push('\n');
                    }
                }
            }
            Event::Empty(e) => {
                if is_start(&e, "tab") {
                    if let Some(c) = current.as_mut() {
                        c.push(' ');
                    }
                } else if is_start(&e, "br") || is_start(&e, "cr") {
                    if let Some(c) = current.as_mut() {
                        c.push('\n');
                    }
                }
                // <w:p/> 空段落：无文本，直接忽略。
            }
            Event::End(e) => {
                if is_end(&e, "p") {
                    if let Some(c) = current.take() {
                        let trimmed = c.trim();
                        if !trimmed.is_empty() {
                            paragraphs.push(trimmed.to_string());
                        }
                    }
                } else if is_end(&e, "t") {
                    in_text_run -= 1;
                }
            }
            Event::Text(t) => {
                if in_text_run > 0 {
                    if let Some(c) = current.as_mut() {
                        let raw = t.into_inner();
                        c.push_str(&decode_entities(&raw));
                    }
                }
            }
            Event::CData(c) => {
                if in_text_run > 0 {
                    if let Some(cur) = current.as_mut() {
                        cur.push_str(&c.into_inner());
                    }
                }
            }
            Event::GeneralRef(r) => {
                if in_text_run > 0 {
                    if let Some(cur) = current.as_mut() {
                        let name = r.into_inner();
                        if let Some(decoded) = decode_one_entity(&name) {
                            cur.push_str(&decoded);
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    Ok(paragraphs.join("\n\n"))
}

/// 从 `docProps/core.xml` 取 `dc:title`。
fn extract_core_title(xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut in_title = false;
    let mut title = String::new();

    loop {
        let event = reader.read_event_into(&mut buf).ok()?;
        match event {
            Event::Start(e) if is_start(&e, "title") => in_title = true,
            Event::End(e) if is_end(&e, "title") => {
                in_title = false;
                let t = title.trim().to_string();
                if !t.is_empty() {
                    return Some(t);
                }
            }
            Event::Text(t) if in_title => {
                title.push_str(&decode_entities(&t.into_inner()));
            }
            Event::GeneralRef(r) if in_title => {
                if let Some(decoded) = decode_one_entity(&r.into_inner()) {
                    title.push_str(&decoded);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

// ---------------------------------------------------------------------------
// epub
// ---------------------------------------------------------------------------

struct ManifestItem {
    href: String,
    media_type: String,
    properties: String,
}

struct OpfData {
    title: Option<String>,
    manifest: HashMap<String, ManifestItem>,
    spine: Vec<String>,
}

fn parse_epub(bytes: &[u8], filename: &str) -> Result<ParsedDocument, IngestError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| IngestError::Corrupt(format!("{filename} @ 打开 zip: {e}")))?;

    let container = read_entry(&mut archive, "META-INF/container.xml").ok_or_else(|| {
        IngestError::Corrupt(format!(
            "{filename} @ 读取条目: 缺少 META-INF/container.xml，可能不是有效的 epub"
        ))
    })?;
    let opf_path = find_rootfile(&container).ok_or_else(|| {
        IngestError::Corrupt(format!("{filename} @ 解析 container.xml: 未找到 rootfile"))
    })?;

    let opf_bytes = read_entry(&mut archive, &opf_path).ok_or_else(|| {
        IngestError::Corrupt(format!(
            "{filename} @ 读取条目: 找不到 opf 文件「{opf_path}」"
        ))
    })?;
    let opf = parse_opf(&opf_bytes)
        .map_err(|e| IngestError::Corrupt(format!("{filename} @ 解析 opf: {e}")))?;

    let base_dir = match opf_path.rfind('/') {
        Some(idx) => &opf_path[..=idx],
        None => "",
    };

    let mut warnings = Vec::new();
    let mut texts: Vec<String> = Vec::new();

    for idref in &opf.spine {
        let Some(item) = opf.manifest.get(idref) else {
            warnings.push(format!("epub spine 引用了不存在的条目「{idref}」"));
            continue;
        };
        // 忽略导航文档（nav）与 ncX 目录；它们不是正文。
        if item.properties.split_whitespace().any(|p| p == "nav")
            || item.media_type.contains("ncx")
            || item.href.ends_with(".ncx")
        {
            continue;
        }
        let path = resolve_href(base_dir, &item.href);
        match read_entry(&mut archive, &path) {
            Some(raw) => {
                let html = String::from_utf8_lossy(&raw);
                let body = strip_markup(&html);
                if !body.trim().is_empty() {
                    texts.push(body);
                }
            }
            None => warnings.push(format!("epub 正文条目缺失：{path}")),
        }
    }

    let text = texts.join("\n\n");
    Ok(ParsedDocument {
        text,
        format: DocFormat::Epub,
        encoding: "utf-8".into(),
        warnings,
        title: opf.title,
    })
}

fn find_rootfile(xml: &[u8]) -> Option<String> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if is_start(&e, "rootfile") {
                    if let Some(v) = attr_value(&e, "full-path") {
                        return Some(v);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

fn attr_value(e: &BytesStart, key: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == key {
            if let Ok(v) = attr.normalized_value(quick_xml::XmlVersion::Explicit1_0) {
                return Some(v.into_owned());
            }
        }
    }
    None
}

fn parse_opf(xml: &[u8]) -> Result<OpfData, String> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();

    let mut title: Option<String> = None;
    let mut title_buf = String::new();
    let mut in_title = false;
    let mut manifest: HashMap<String, ManifestItem> = HashMap::new();
    let mut spine: Vec<String> = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| e.to_string())?;
        match event {
            Event::Start(e) | Event::Empty(e) => {
                if is_start(&e, "item") {
                    let id = attr_value(&e, "id");
                    let href = attr_value(&e, "href");
                    if let (Some(id), Some(href)) = (id, href) {
                        manifest.insert(
                            id,
                            ManifestItem {
                                href,
                                media_type: attr_value(&e, "media-type").unwrap_or_default(),
                                properties: attr_value(&e, "properties").unwrap_or_default(),
                            },
                        );
                    }
                } else if is_start(&e, "itemref") {
                    if let Some(idref) = attr_value(&e, "idref") {
                        spine.push(idref);
                    }
                } else if is_start(&e, "title") {
                    in_title = true;
                }
            }
            Event::End(e) => {
                if is_end(&e, "title") {
                    in_title = false;
                    if title.is_none() {
                        let t = title_buf.trim().to_string();
                        if !t.is_empty() {
                            title = Some(t);
                        }
                    }
                }
            }
            Event::Text(t) => {
                if in_title {
                    title_buf.push_str(&decode_entities(&t.into_inner()));
                }
            }
            Event::GeneralRef(r) => {
                if in_title {
                    if let Some(decoded) = decode_one_entity(&r.into_inner()) {
                        title_buf.push_str(&decoded);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    Ok(OpfData {
        title,
        manifest,
        spine,
    })
}

/// 把 `href` 相对 opf 目录解析成 zip 内路径，并归一化 `.` / `..`。
fn resolve_href(dir: &str, href: &str) -> String {
    if href.contains("://") {
        return href.to_string();
    }
    let combined = if let Some(stripped) = href.strip_prefix('/') {
        stripped.to_string()
    } else {
        format!("{dir}{href}")
    };

    let mut parts: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// 去标签取文本：块级标签与 `<br>` 转成换行，实体解码，空白归一化。
fn strip_markup(html: &str) -> String {
    let script = Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap();
    let style = Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap();
    let br = Regex::new(r"(?i)<br\s*/?>").unwrap();
    let block = Regex::new(r"(?i)</(p|div|h[1-6]|li|tr|blockquote|section|article)>").unwrap();
    let tag = Regex::new(r"(?s)<[^>]*>").unwrap();

    let s = script.replace_all(html, " ");
    let s = style.replace_all(&s, " ");
    let s = br.replace_all(&s, "\n");
    let s = block.replace_all(&s, "\n\n");
    let s = tag.replace_all(&s, "");
    let decoded = decode_entities(&s);
    normalize_whitespace(&decoded)
}

/// 行内空白折叠：每行去首尾、内部连续空白折成一个空格，空行保留为段落分隔。
fn normalize_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut started = false;
    let mut pending_blank = false;

    for line in s.split('\n') {
        let cleaned = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() {
            if started {
                pending_blank = true;
            }
            continue;
        }
        if started {
            out.push('\n');
            if pending_blank {
                out.push('\n');
            }
        }
        out.push_str(&cleaned);
        started = true;
        pending_blank = false;
    }
    out
}

// ---------------------------------------------------------------------------
// XML / HTML 实体解码
// ---------------------------------------------------------------------------

/// 解码常见 XML/HTML 实体（五个 XML 基本实体 + `&nbsp;` + 数字实体）。
///
/// 未知命名实体原样保留（不吞内容，避免信息丢失）。手写扫描而非正则，
/// 既避免每次调用重复编译正则，也保证任意输入都不会 panic。
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel) = s[i + 1..].find(';') {
                let semi = i + 1 + rel;
                if semi - i <= 12 {
                    let ent = &s[i + 1..semi];
                    if let Some(decoded) = decode_one_entity(ent) {
                        out.push_str(&decoded);
                        i = semi + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_one_entity(ent: &str) -> Option<String> {
    if let Some(num) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        let code = u32::from_str_radix(num, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(num) = ent.strip_prefix('#') {
        let code = num.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    let ch = match ent {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00A0}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "ldquo" => '“',
        "rdquo" => '”',
        "lsquo" => '‘',
        "rsquo" => '’',
        "middot" => '·',
        "emsp" => '\u{2003}',
        "ensp" => '\u{2002}',
        _ => return None,
    };
    Some(ch.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn build_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            for (name, content) in entries {
                let options =
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
                writer.start_file(*name, options).unwrap();
                writer.write_all(content.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn parse_utf8_txt() {
        let doc = parse_bytes("第一章 风起\n夜色渐深。".as_bytes(), "a.txt").unwrap();
        assert_eq!(doc.format, DocFormat::Txt);
        assert_eq!(doc.encoding, "utf-8");
        assert!(doc.text.contains("风起"));
    }

    #[test]
    fn parse_gb18030_txt() {
        let original = "夜深了，林昭推开档案室的门，烛火在风里摇晃。";
        let (encoded, _, had_errors) = encoding_rs::GB18030.encode(original);
        assert!(!had_errors);
        let doc = parse_bytes(encoded.as_ref(), "gbk.txt").unwrap();
        assert_eq!(doc.encoding, "gb18030");
        assert_eq!(doc.text, original);
    }

    #[test]
    fn parse_utf16le_bom_txt() {
        let original = "铜钱记：一枚铜钱，半世浮沉。";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in original.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let doc = parse_bytes(&bytes, "utf16.txt").unwrap();
        assert_eq!(doc.encoding, "utf-16le");
        assert_eq!(doc.text, original);
    }

    #[test]
    fn parse_markdown_strips_front_matter() {
        let md = "---\ntitle: 设定档\ncharacter: 林昭\n---\n\n# 角色\n林昭是档案室的抄写员。";
        let doc = parse_bytes(md.as_bytes(), "setting.md").unwrap();
        assert_eq!(doc.format, DocFormat::Markdown);
        assert!(!doc.text.contains("title: 设定档"), "front matter 未去除");
        assert!(doc.text.contains("林昭是档案室的抄写员"));
    }

    const DOCX_DOC: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
 <w:body>
   <w:p><w:r><w:t>第一段：夜色沉沉，风从窗缝里钻进来 &amp; 灯芯爆了一下。</w:t></w:r></w:p>
   <w:p><w:r><w:t>第二段</w:t></w:r><w:r><w:tab/><w:t>有制表符</w:t></w:r><w:r><w:br/><w:t>换行之后</w:t></w:r></w:p>
 </w:body>
</w:document>"#;

    const DOCX_CORE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>铜钱记</dc:title>
</cp:coreProperties>"#;

    #[test]
    fn parse_docx_two_paragraphs() {
        let bytes = build_zip(&[
            ("word/document.xml", DOCX_DOC),
            ("docProps/core.xml", DOCX_CORE),
        ]);
        let doc = parse_bytes(&bytes, "novel.docx").unwrap();
        assert_eq!(doc.format, DocFormat::Docx);
        assert_eq!(doc.title.as_deref(), Some("铜钱记"));

        let paragraphs: Vec<&str> = doc.text.split("\n\n").collect();
        assert_eq!(paragraphs.len(), 2, "text={:?}", doc.text);
        // XML 实体已解码。
        assert!(paragraphs[0].contains('&'), "实体未解码: {}", paragraphs[0]);
        // tab → 空格，br → 换行。
        assert!(
            paragraphs[1].contains(' '),
            "tab 未转空格: {}",
            paragraphs[1]
        );
        assert!(
            paragraphs[1].contains('\n'),
            "br 未转换行: {}",
            paragraphs[1]
        );
        assert!(paragraphs[1].contains("换行之后"));
    }

    const EPUB_CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

    const EPUB_OPF: &str = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>长夜行</dc:title></metadata>
  <manifest>
    <item id="c1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  </manifest>
  <spine>
    <itemref idref="c1"/>
    <itemref idref="c2"/>
    <itemref idref="nav"/>
  </spine>
</package>"#;

    #[test]
    fn parse_epub_spine_order_and_title() {
        let ch1 = "<html><body><h1>第一章</h1><p>风起于青萍之末。</p><p>浪成于微澜之间。</p></body></html>";
        let ch2 = "<html><body><h1>第二章</h1><p>雨落于长夜。</p></body></html>";
        let nav = "<html><body><p>目录页导航</p></body></html>";
        let bytes = build_zip(&[
            ("META-INF/container.xml", EPUB_CONTAINER),
            ("OEBPS/content.opf", EPUB_OPF),
            ("OEBPS/text/ch1.xhtml", ch1),
            ("OEBPS/text/ch2.xhtml", ch2),
            ("OEBPS/nav.xhtml", nav),
        ]);
        let doc = parse_bytes(&bytes, "book.epub").unwrap();
        assert_eq!(doc.format, DocFormat::Epub);
        assert_eq!(doc.title.as_deref(), Some("长夜行"));

        let p1 = doc.text.find("风起于青萍之末").expect("缺少第一章正文");
        let p2 = doc.text.find("雨落于长夜").expect("缺少第二章正文");
        assert!(p1 < p2, "spine 顺序错误: {:?}", doc.text);
        // 导航文档应被忽略。
        assert!(!doc.text.contains("目录页导航"), "nav 未被忽略");
        // 段落边界保留。
        assert!(doc.text.contains("风起于青萍之末。\n\n浪成于微澜之间。"));
    }

    #[test]
    fn parse_corrupt_zip_reports_error() {
        let err = parse_bytes(b"this is definitely not a zip archive", "bad.docx").unwrap_err();
        assert!(
            matches!(err, IngestError::Corrupt(_)),
            "应报 Corrupt，实际 {:?}",
            err
        );
    }

    #[test]
    fn parse_unsupported_format() {
        let err = parse_bytes(b"xxx", "notes.pdf").unwrap_err();
        assert!(matches!(err, IngestError::UnsupportedFormat(_)));
    }
}
