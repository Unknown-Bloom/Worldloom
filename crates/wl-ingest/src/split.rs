//! 章节切分。
//!
//! 产品第一眼体验就在这里：切得准，用户才会确认导入。因此规则明确、可预期，
//! 并用 `offset_start..offset_end` 保证任意章节都能从原文逐字取回。

use regex::{Regex, RegexBuilder};

/// 切章参数。
#[derive(Debug, Clone)]
pub struct SplitOptions {
    /// 用户自定义正则；捕获组 1 为标题（若存在），否则整段匹配为标题。
    pub pattern: Option<String>,
    /// 章节最少字数阈值，低于此值尝试与相邻章合并。默认 800。
    ///
    /// 阈值会按稿子自适应：全书章节字数中位数低于阈值时（短章集），
    /// 按中位数适配并告警，避免整本短章被压成一章；单章合并还有三倍上限。
    /// 真实长篇用默认值即可，短章集也可直接调低。
    pub min_chapter_chars: usize,
    /// 无标题时按此字数（近似）在段落边界切块。默认 3000。
    pub fallback_chunk: usize,
    /// 最大章节数，超出截断。默认 500。
    pub max_chapters: usize,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            pattern: None,
            min_chapter_chars: 800,
            fallback_chunk: 3000,
            max_chapters: 500,
        }
    }
}

/// 切分出的单章。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitChapter {
    /// 章节序号：序章为 0，其余从 1 连续递增。
    pub idx: i32,
    /// 章节标题（已去首尾空白、折叠重复空白）。
    pub title: String,
    /// 正文；恒等于 `&text[offset_start..offset_end]`。
    pub body: String,
    /// 字数（见 [`count_words_zh`]）。
    pub word_count: usize,
    /// 正文在原文中的起始字节偏移（含于切片，UTF-8 边界安全）。
    pub offset_start: usize,
    /// 正文在原文中的结束字节偏移（不含）。
    pub offset_end: usize,
}

/// 切章预览结果。
#[derive(Debug, Clone)]
pub struct SplitPreview {
    /// 切分结果。
    pub chapters: Vec<SplitChapter>,
    /// 原文总字符数（按 Unicode 标量计）。
    pub total_chars: usize,
    /// 实际命中的识别策略标签。
    pub detected_pattern: String,
    /// 告警（合并、丢弃、截断、fallback 等）。
    pub warnings: Vec<String>,
}

/// 内部：未编号的章节片段。
struct RawChapter {
    title: String,
    start: usize,
    end: usize,
    is_preface: bool,
}

/// 命中的标题行：`(整体匹配起, 整体匹配止, 标题文本)`。
type Heading = (usize, usize, String);

// 预设 1：中文章回体标题。相比 PLAN 原文，这里额外容忍「第 12 回」这类
// 数字两侧带空格的写法，并补充「卷三」「序章」「楔子」「引子」「序幕」这几种
// 常见的卷/序标题样式——它们同属"章节分隔符"，一并识别能显著减少误切。
const PRESET1: &str = r"^\s*(第\s*[零一二三四五六七八九十百千万0-9]+\s*[章回节卷幕篇部集折话日]|卷[零一二三四五六七八九十百千万0-9]+|序章|楔子|引子|序幕)\s*[^\n]{0,40}$";
const PRESET2: &str = r"^\s*Chapter\s+\d+[^\n]{0,40}$";
const PRESET3: &str = r"^\s*[【\[]?[0-9]{1,3}[】\]]?[、.．\s]\s*[^\n]{1,30}$";

/// 切分正文，返回预览（不落库、无副作用）。
pub fn split(text: &str, opts: &SplitOptions) -> SplitPreview {
    let total_chars = text.chars().count();
    let mut warnings = Vec::new();

    if text.trim().is_empty() {
        warnings.push("空文本，无可切分内容".to_string());
        return SplitPreview {
            chapters: Vec::new(),
            total_chars,
            detected_pattern: "none".to_string(),
            warnings,
        };
    }

    match detect_headings(text, opts, &mut warnings) {
        Some((heads, label)) => {
            build_from_headings(text, &heads, label, opts, total_chars, warnings)
        }
        None => {
            let raws = fallback_chunk(text, opts);
            warnings.push("未识别章节标题，已按长度切分".to_string());
            assemble(
                text,
                raws,
                opts,
                total_chars,
                "按长度切分".to_string(),
                warnings,
            )
        }
    }
}

/// 按策略优先级识别标题行。用户自定义正则优先（显式意图），
/// 其后依次尝试三个内置预设；每个预设需达到其最低命中数才采用。
fn detect_headings(
    text: &str,
    opts: &SplitOptions,
    warnings: &mut Vec<String>,
) -> Option<(Vec<Heading>, String)> {
    let mut candidates: Vec<(Regex, usize, usize, String)> = Vec::new();

    // 用户自定义正则优先：显式提供就应被尊重。
    if let Some(p) = &opts.pattern {
        match RegexBuilder::new(p).multi_line(true).build() {
            Ok(re) => {
                let group = if re.captures_len() > 1 { 1 } else { 0 };
                candidates.push((re, group, 2, "自定义正则".to_string()));
            }
            Err(e) => warnings.push(format!("自定义正则无效，已忽略：{e}")),
        }
    }

    if let Some(re) = build(PRESET1, false) {
        candidates.push((re, 0, 2, "第X章/回/节/卷/幕".to_string()));
    }
    if let Some(re) = build(PRESET2, true) {
        candidates.push((re, 0, 2, "Chapter N".to_string()));
    }
    if let Some(re) = build(PRESET3, false) {
        // 数字编号最易误判（列表、页码），要求至少命中 3 处才采用。
        candidates.push((re, 0, 3, "数字编号".to_string()));
    }

    for (re, group, min, label) in candidates {
        if let Some(heads) = match_headings(text, &re, group, min) {
            return Some((heads, label));
        }
    }
    None
}

fn build(pattern: &str, case_insensitive: bool) -> Option<Regex> {
    RegexBuilder::new(pattern)
        .multi_line(true)
        .case_insensitive(case_insensitive)
        .build()
        .ok()
}

/// 收集标题行：返回 `(整体匹配起, 整体匹配止, 标题文本)`。
fn match_headings(text: &str, re: &Regex, group: usize, min: usize) -> Option<Vec<Heading>> {
    let mut heads = Vec::new();
    for caps in re.captures_iter(text) {
        let whole = caps.get(0)?;
        let title_match = caps
            .get(group)
            .filter(|m| !m.as_str().trim().is_empty())
            .unwrap_or(whole);
        heads.push((
            whole.start(),
            whole.end(),
            normalize_title(title_match.as_str()),
        ));
    }
    if heads.len() >= min {
        Some(heads)
    } else {
        None
    }
}

fn build_from_headings(
    text: &str,
    heads: &[Heading],
    label: String,
    opts: &SplitOptions,
    total_chars: usize,
    mut warnings: Vec<String>,
) -> SplitPreview {
    let mut raws: Vec<RawChapter> = Vec::new();

    // 首个标题之前的内容：视为序章候选。
    // 阈值取 200 字：一两句开场白多半是水印/广告/引子残句，单独成章反而干扰阅读；
    // 超过 200 字则基本是一段真正的楔子，值得保留为 idx 0 的「序章」。
    let first_start = heads[0].0;
    if first_start > 0 {
        let preface = &text[..first_start];
        let preface_words = count_words_zh(preface);
        if preface_words > 200 {
            raws.push(RawChapter {
                title: "序章".to_string(),
                start: 0,
                end: first_start,
                is_preface: true,
            });
        } else if !preface.trim().is_empty() {
            warnings.push(format!("首章前内容过短（{preface_words} 字），已丢弃"));
        }
    }

    for (i, (_, end_of_title, title)) in heads.iter().enumerate() {
        let body_end = heads.get(i + 1).map(|h| h.0).unwrap_or(text.len());
        raws.push(RawChapter {
            title: title.clone(),
            start: *end_of_title,
            end: body_end,
            is_preface: false,
        });
    }

    assemble(text, raws, opts, total_chars, label, warnings)
}

/// 无标题时的兜底：在段落边界按目标字数切块，标题为「第N节」。
fn fallback_chunk(text: &str, opts: &SplitOptions) -> Vec<RawChapter> {
    let chunk = opts.fallback_chunk.max(1);

    // 先把文本按行切成段落区间，避免在句子中间截断。
    let mut paras: Vec<(usize, usize)> = Vec::new();
    let mut cursor = 0usize;
    for line in text.split_inclusive('\n') {
        let end = cursor + line.len();
        paras.push((cursor, end));
        cursor = end;
    }

    let mut chunks: Vec<(usize, usize)> = Vec::new();
    let mut cur: Option<(usize, usize, usize)> = None; // (start, end, len)

    for (ps, pe) in paras {
        let plen = count_words_zh(&text[ps..pe]);
        match cur {
            None => cur = Some((ps, pe, plen)),
            Some((s, e, len)) => {
                if len + plen > chunk {
                    chunks.push((s, e));
                    cur = Some((ps, pe, plen));
                } else {
                    cur = Some((s, pe, len + plen));
                }
            }
        }
    }
    if let Some((s, e, _)) = cur {
        chunks.push((s, e));
    }

    chunks
        .into_iter()
        .enumerate()
        .map(|(i, (s, e))| RawChapter {
            title: format!("第{}节", i + 1),
            start: s,
            end: e,
            is_preface: false,
        })
        .collect()
}

/// 合并过短章节、编排序号、截断超限，最后生成可展示的章节列表。
fn assemble(
    text: &str,
    raws: Vec<RawChapter>,
    opts: &SplitOptions,
    total_chars: usize,
    label: String,
    mut warnings: Vec<String>,
) -> SplitPreview {
    // 序章不参与短章合并，单独保留。
    let mut preface: Option<RawChapter> = None;
    let mut chapters: Vec<RawChapter> = Vec::new();
    for raw in raws {
        if raw.is_preface {
            preface = Some(raw);
        } else {
            chapters.push(raw);
        }
    }

    let merged = merge_short(text, chapters, opts, &mut warnings);

    let mut ordered: Vec<RawChapter> = Vec::new();
    if let Some(p) = preface {
        ordered.push(p);
    }
    ordered.extend(merged);

    // 超限截断。
    if ordered.len() > opts.max_chapters {
        let dropped = ordered.len() - opts.max_chapters;
        ordered.truncate(opts.max_chapters);
        warnings.push(format!(
            "章节数超过上限 {}，已截断 {} 章",
            opts.max_chapters, dropped
        ));
    }

    // 编号：序章 0，其余自 1 起连续。
    let mut next_idx: i32 = 1;
    let mut result: Vec<SplitChapter> = Vec::with_capacity(ordered.len());
    for raw in ordered {
        let idx = if raw.is_preface {
            0
        } else {
            let v = next_idx;
            next_idx += 1;
            v
        };
        let body = text[raw.start..raw.end].to_string();
        let word_count = count_words_zh(&body);
        result.push(SplitChapter {
            idx,
            title: raw.title,
            body,
            word_count,
            offset_start: raw.start,
            offset_end: raw.end,
        });
    }

    SplitPreview {
        chapters: result,
        total_chars,
        detected_pattern: label,
        warnings,
    }
}

/// 短章并入下一章（保留前一章标题）；末章过短则并入上一章。
///
/// 合并后正文区间是连续的原文切片，因此仍满足 `&text[start..end] == body`，
/// 只是会顺带包含被并入章节的标题行——这是"保留原文可逐字回溯"的代价，
/// 刻意不做二次裁剪，保证 offset 语义不被破坏。
fn merge_short(
    text: &str,
    raws: Vec<RawChapter>,
    opts: &SplitOptions,
    warnings: &mut Vec<String>,
) -> Vec<RawChapter> {
    let (min, cap) = effective_threshold(text, &raws, opts, warnings);
    let mut groups: Vec<RawChapter> = Vec::new();
    let mut iter = raws.into_iter().peekable();

    while let Some(mut cur) = iter.next() {
        loop {
            let len = count_words_zh(&text[cur.start..cur.end]);
            if len >= min {
                break;
            }
            // 合并前预判：并进来会超上限就收手，宁可留一个短章也不吞掉整本书。
            let next_len = iter.peek().map(|c| count_words_zh(&text[c.start..c.end]));
            match next_len {
                Some(n) if len + n <= cap => {
                    let next = iter.next().expect("peek 已确认存在");
                    warnings.push(format!("「{}」过短（{len} 字），已与下一章合并", cur.title));
                    cur.end = next.end;
                }
                Some(_) => {
                    warnings.push(format!(
                        "「{}」过短（{len} 字），但合并会超出 {cap} 字上限，保留为独立章节",
                        cur.title
                    ));
                    break;
                }
                None => {
                    warnings.push(format!("「{}」过短（{len} 字），且已是最后一章", cur.title));
                    break;
                }
            }
        }
        groups.push(cur);
    }

    // 末章单独处理：并入上一章，保留上一章标题；同样受上限约束。
    if groups.len() >= 2 {
        let (last_len, prev_len) = {
            let last = groups.last().expect("长度已判定 >= 2");
            let prev = &groups[groups.len() - 2];
            (
                count_words_zh(&text[last.start..last.end]),
                count_words_zh(&text[prev.start..prev.end]),
            )
        };
        if last_len < min && last_len + prev_len <= cap {
            let last = groups.pop().expect("长度已判定 >= 2");
            warnings.push(format!(
                "末章「{}」过短（{last_len} 字），已并入上一章",
                last.title
            ));
            groups.last_mut().expect("仍有上一章").end = last.end;
        }
    }

    groups
}

/// 计算实际生效的字数阈值与合并上限。
///
/// 阈值本意是"补掉零星短桩"，前提是**这本书的大部分章节长于阈值**。
/// 当全书普遍是短章（中位数低于阈值）时，作者的分章粒度本来就小，
/// 再按阈值贪心合并会把整本书压成一章——此时把阈值向下适配到中位数，
/// 并显式告警，让用户知道阈值被调整过、可以自己改 `min_chapter_chars`。
///
/// 返回 `(min, cap)`：`min` 为实际阈值，`cap` 为单章合并上限（三倍阈值）。
fn effective_threshold(
    text: &str,
    raws: &[RawChapter],
    opts: &SplitOptions,
    warnings: &mut Vec<String>,
) -> (usize, usize) {
    let configured = opts.min_chapter_chars;
    let mut min = configured;

    // 少于 3 章时中位数没有统计意义，直接按配置执行。
    if raws.len() >= 3 && configured > 0 {
        let mut lens: Vec<usize> = raws
            .iter()
            .map(|c| count_words_zh(&text[c.start..c.end]))
            .collect();
        lens.sort_unstable();
        let median = lens[lens.len() / 2];
        if median < configured && median > 0 {
            min = median;
            warnings.push(format!(
                "全书 {n} 章字数中位数 {median} 字，低于阈值 {configured} 字：\
                 按 {median} 字适配，避免短章被压成一章（可用 min_chapter_chars 覆盖）",
                n = raws.len()
            ));
        }
    }

    (min, min.saturating_mul(3))
}

fn normalize_title(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 判断是否为 CJK 汉字（含扩展 A/B/兼容区）。
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
    )
}

/// 中文友好的字数统计：每个 CJK 字符计 1，每段连续拉丁字母计 1，每段连续数字计 1。
///
/// 这是切分阈值与预览展示的统一口径；对标点、空白计 0。
pub fn count_words_zh(text: &str) -> usize {
    let mut count = 0usize;
    let mut in_latin = false;
    let mut in_digit = false;

    for c in text.chars() {
        if is_cjk(c) {
            count += 1;
            in_latin = false;
            in_digit = false;
        } else if c.is_ascii_alphabetic() {
            if !in_latin {
                count += 1;
                in_latin = true;
            }
            in_digit = false;
        } else if c.is_ascii_digit() {
            if !in_digit {
                count += 1;
                in_digit = true;
            }
            in_latin = false;
        } else {
            in_latin = false;
            in_digit = false;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一段真实的中文叙述，用作各章的正文素材。
    fn para() -> &'static str {
        "林昭走进档案室，烛火摇曳，尘埃在光里缓缓浮动。他翻开那本被涂改的名册，\
         指尖停在第三个名字上，墨迹还是新的，像是昨夜才有人补上去。"
    }

    fn long_body() -> String {
        para().repeat(20)
    }

    fn opts_no_merge() -> SplitOptions {
        SplitOptions {
            min_chapter_chars: 0,
            ..SplitOptions::default()
        }
    }

    /// 全书都是短章时，不能被贪心合并压成一章——上限两倍阈值，超出就保留。
    #[test]
    fn short_book_is_not_crushed_into_one_chapter() {
        // 四章，每章约 120 字，全部低于默认阈值 800。
        let stub: String = "他推开档案馆的门，里面的灯没有点。".repeat(6);
        let text =
            format!("第一章 甲\n{stub}\n第二章 乙\n{stub}\n第三章 丙\n{stub}\n第四章 丁\n{stub}\n");
        let preview = split(&text, &SplitOptions::default());
        assert!(
            preview.chapters.len() >= 2,
            "短章集被压成一章：{}",
            preview.chapters.len()
        );
        // 适配生效时必须有明确告警，用户能看懂为什么没继续合并。
        assert!(
            preview.warnings.iter().any(|w| w.contains("适配")),
            "缺少阈值适配告警：{:?}",
            preview.warnings
        );
        // 无论怎么合并，正文必须是原文的连续切片，offset 语义不能坏。
        for c in &preview.chapters {
            assert_eq!(&text[c.offset_start..c.offset_end], c.body);
        }
    }

    #[test]
    fn split_chinese_heading_variants() {
        let text = format!(
            "第1章 风起\n{0}\n第一章 传承\n{0}\n第一百二十三章 终局\n{0}\n\
             第 12 回 夜雨\n{0}\n第3节 试炼\n{0}\n卷三 归墟\n{0}\n楔子 血月\n{0}\n",
            para()
        );
        let preview = split(&text, &opts_no_merge());
        assert_eq!(preview.chapters.len(), 7, "warnings={:?}", preview.warnings);
        assert!(preview.detected_pattern.contains("第X章"));
        let titles: Vec<&str> = preview.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "第1章 风起",
                "第一章 传承",
                "第一百二十三章 终局",
                "第 12 回 夜雨",
                "第3节 试炼",
                "卷三 归墟",
                "楔子 血月",
            ]
        );
        // 序号从 1 开始连续。
        for (i, ch) in preview.chapters.iter().enumerate() {
            assert_eq!(ch.idx, (i + 1) as i32);
        }
    }

    /// 用户书里的实验性排版：「第一章程」与「第一日」混排。
    /// 内置规则至少要能认出它们，Agent 不可用时也不会整本并成一章。
    #[test]
    fn experimental_charter_and_day_headings_are_recognised() {
        let text = format!(
            "第一章程 —— 告诉我，你的理想\n{}\n第一日\n{}\n第二日\n{}\n第三日\n{}\n",
            para(),
            para(),
            para(),
            para()
        );
        let preview = split(&text, &opts_no_merge());
        assert_eq!(preview.chapters.len(), 4, "warnings={:?}", preview.warnings);
        assert!(preview.detected_pattern.contains("第X章"));
        assert_eq!(
            preview.chapters[0].title,
            "第一章程 —— 告诉我，你的理想"
        );
        assert_eq!(preview.chapters[1].title, "第一日");
    }

    #[test]
    fn split_english_chapter_preset() {        let text = format!(
            "Chapter 1 The Storm\n{}\nChapter 7 The Ruin\n{}\nChapter 12 The End\n{}\n",
            para(),
            para(),
            para()
        );
        let preview = split(&text, &opts_no_merge());
        assert_eq!(preview.chapters.len(), 3);
        assert_eq!(preview.detected_pattern, "Chapter N");
        assert_eq!(preview.chapters[1].title, "Chapter 7 The Ruin");
    }

    #[test]
    fn split_numeric_preset_requires_three() {
        let text = format!(
            "1、开端\n{}\n2. 发展\n{}\n3．高潮\n{}\n",
            para(),
            para(),
            para()
        );
        let preview = split(&text, &opts_no_merge());
        assert_eq!(preview.chapters.len(), 3);
        assert_eq!(preview.detected_pattern, "数字编号");
    }

    #[test]
    fn split_numeric_preset_too_few_falls_back() {
        // 只命中 2 条数字行，未达到 3 条阈值，不应误判为章节。
        let text = format!("1、开端\n{}\n2. 发展\n{}\n", para(), para());
        let preview = split(&text, &opts_no_merge());
        assert!(preview
            .warnings
            .iter()
            .any(|w| w.contains("未识别章节标题")));
    }

    #[test]
    fn split_custom_regex() {
        let text = format!(
            "### 第一节 血月\n{}\n### 第二节 残卷\n{}\n### 第三节 归途\n{}\n",
            para(),
            para(),
            para()
        );
        let opts = SplitOptions {
            pattern: Some(r"^### (.+)$".to_string()),
            min_chapter_chars: 0,
            ..SplitOptions::default()
        };
        let preview = split(&text, &opts);
        assert_eq!(preview.chapters.len(), 3);
        assert_eq!(preview.detected_pattern, "自定义正则");
        // 捕获组 1 作为标题。
        assert_eq!(preview.chapters[0].title, "第一节 血月");
        assert_eq!(preview.chapters[2].title, "第三节 归途");
    }

    #[test]
    fn split_fallback_chunks_on_paragraph_boundary() {
        let text = (0..12)
            .map(|i| format!("第{i}段落：{}", para()))
            .collect::<Vec<_>>()
            .join("\n");
        let opts = SplitOptions {
            min_chapter_chars: 0,
            fallback_chunk: 80,
            ..SplitOptions::default()
        };
        let preview = split(&text, &opts);
        assert!(preview.chapters.len() > 1, "应切成多块");
        assert!(preview
            .warnings
            .iter()
            .any(|w| w.contains("未识别章节标题")));
        assert_eq!(preview.chapters[0].title, "第1节");
        // 除最后一块外，切点应落在段落边界（前一块以换行结尾）。
        let n = preview.chapters.len();
        for ch in &preview.chapters[..n - 1] {
            assert!(
                ch.body.ends_with('\n'),
                "块 {:?} 未落在段落边界: {:?}",
                ch.idx,
                ch.body
            );
        }
    }

    #[test]
    fn split_merges_short_chapter_into_next() {
        let text = format!("第1章 短\n只有一句。\n第2章 长\n{}", long_body());
        let opts = SplitOptions::default(); // min 800
        let preview = split(&text, &opts);
        assert_eq!(preview.chapters.len(), 1, "warnings={:?}", preview.warnings);
        // 合并后保留前一章标题。
        assert_eq!(preview.chapters[0].title, "第1章 短");
        assert!(preview.warnings.iter().any(|w| w.contains("过短")));
    }

    #[test]
    fn split_keeps_preface_when_long_enough() {
        let preface = para().repeat(6); // 明显超过 200 字
        let text = format!(
            "{}\n第1章 风起\n{}\n第2章 雨落\n{}",
            preface,
            long_body(),
            long_body()
        );
        let preview = split(&text, &SplitOptions::default());
        assert_eq!(preview.chapters[0].idx, 0);
        assert_eq!(preview.chapters[0].title, "序章");
        assert_eq!(preview.chapters[1].idx, 1);
        assert_eq!(preview.chapters[1].title, "第1章 风起");
    }

    #[test]
    fn split_drops_short_preface() {
        let text = format!(
            "短短一句开场白。\n第1章 风起\n{}\n第2章 雨落\n{}",
            long_body(),
            long_body()
        );
        let preview = split(&text, &SplitOptions::default());
        assert!(!preview.chapters.iter().any(|c| c.idx == 0), "不应有序章");
        assert_eq!(preview.chapters[0].title, "第1章 风起");
        assert!(preview.warnings.iter().any(|w| w.contains("已丢弃")));
    }

    #[test]
    fn offsets_slice_back_to_body() {
        let text = format!(
            "开篇一小段。\n第1章 风起\n{}\n第2章 雨落\n{}\n第3章 归途\n{}",
            long_body(),
            long_body(),
            long_body()
        );
        let preview = split(&text, &SplitOptions::default());
        assert!(!preview.chapters.is_empty());
        for ch in &preview.chapters {
            assert_eq!(
                &text[ch.offset_start..ch.offset_end],
                ch.body,
                "第 {} 章 offset 与 body 不一致",
                ch.idx
            );
            assert_eq!(ch.word_count, count_words_zh(&ch.body));
        }
    }

    #[test]
    fn split_truncates_to_max_chapters() {
        let mut text = String::new();
        for i in 1..=10 {
            text.push_str(&format!("第{i}章 标题{i}\n{}\n", para()));
        }
        let opts = SplitOptions {
            min_chapter_chars: 0,
            max_chapters: 5,
            ..SplitOptions::default()
        };
        let preview = split(&text, &opts);
        assert_eq!(preview.chapters.len(), 5);
        assert!(preview.warnings.iter().any(|w| w.contains("截断")));
    }

    #[test]
    fn split_empty_text_does_not_panic() {
        let preview = split("   \n\n\t ", &SplitOptions::default());
        assert!(preview.chapters.is_empty());
        assert!(preview.warnings.iter().any(|w| w.contains("空文本")));
    }

    #[test]
    fn count_words_mixed_zh_en() {
        assert_eq!(count_words_zh("你好，World 2024！"), 4); // 你好=2, World=1, 2024=1
        assert_eq!(count_words_zh("abc def 123"), 3);
        assert_eq!(count_words_zh("，。！？——"), 0);
        assert_eq!(count_words_zh(""), 0);
    }
}
