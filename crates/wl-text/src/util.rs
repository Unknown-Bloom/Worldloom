//! 文本层内部共享的小工具：CJK 判定、断句、段落偏移、引号对话统计、归一化。
//!
//! 这些函数不对外暴露（`pub(crate)`），只服务于 tokenize / style / lint。
//! 断句规则刻意保持简单：中文以 `。！？`（含全角半角）与省略号、换行为界，
//! 不追求语言学意义上的完美断句——统计指标只需要**稳定可解释**的切分。

/// 是否为 CJK 表意文字（含扩展 A、兼容区、扩展 B 及以后）。
///
/// 只看汉字，不含假名/谚文：本项目的检索与统计面向中文小说正文。
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF      // 扩展 A
        | 0x4E00..=0x9FFF    // 基本区
        | 0xF900..=0xFAFF    // 兼容表意
        | 0x20000..=0x2FA1F  // 扩展 B 及以后
    )
}

/// 句末标点：中文句号/问号/感叹号、半角问号/感叹号、省略号、换行。
///
/// 不把 `.` 计入：英文缩写与小数（`3.5`、`Mr.`）会被误切，而正文以中文为主。
pub(crate) fn is_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '…' | '\n')
}

/// 按句末标点切句，返回 `(起始字节偏移, 句子切片)`；空片段被丢弃。
///
/// 标点保留在句子内（不吞掉），偏移用于把统计结果映射回行号。
pub(crate) fn split_sentences(text: &str) -> Vec<(usize, &str)> {
    let mut out: Vec<(usize, &str)> = Vec::new();
    let mut start = 0usize;
    for (i, c) in text.char_indices() {
        if is_sentence_end(c) {
            let end = i + c.len_utf8();
            let seg = &text[start..end];
            if !seg.trim().is_empty() {
                out.push((start, seg));
            }
            start = end;
        }
    }
    if start < text.len() {
        let seg = &text[start..];
        if !seg.trim().is_empty() {
            out.push((start, seg));
        }
    }
    out
}

/// 段落：按行切，过滤空行；返回 `(行首字节偏移, 去首尾空白的段落)`。
///
/// 本项目的正文以“一行一段”组织，因此行即段落。
pub(crate) fn paragraphs(text: &str) -> Vec<(usize, &str)> {
    let mut out: Vec<(usize, &str)> = Vec::new();
    let mut offset = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push((offset, trimmed));
        }
        // `lines()` 剥离了结尾的 `\n`，回退时补回一个字节
        offset += line.len() + 1;
    }
    out
}

/// 字节偏移 -> 1 起始行号。
pub(crate) fn line_of(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    text[..byte].bytes().filter(|b| *b == b'\n').count() + 1
}

/// 非空白字符数（中文“字数”的常用口径）。
pub(crate) fn char_len_nonws(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace()).count()
}

/// 引号内对话统计：返回 `(引号内非空白字符数, 含对话的行数)`。
///
/// 同时识别中文双引号 `“”`、直角引号 `「」` 与半角双引号 `""`。
pub(crate) fn dialogue_stats(text: &str) -> (usize, usize) {
    let mut inside = 0usize;
    let mut lines = 0usize;
    for line in text.lines() {
        let mut in_dialogue = false;
        let mut line_has = false;
        for c in line.chars() {
            match c {
                '“' | '「' => {
                    in_dialogue = true;
                    line_has = true;
                }
                '”' | '」' => in_dialogue = false,
                '"' => {
                    in_dialogue = !in_dialogue;
                    if in_dialogue {
                        line_has = true;
                    }
                }
                _ => {
                    if in_dialogue && !c.is_whitespace() {
                        inside += 1;
                    }
                }
            }
        }
        if line_has {
            lines += 1;
        }
    }
    (inside, lines)
}

/// 跨章比对用的归一化：去掉空白与标点，ASCII 转小写，保留 CJK。
///
/// 逐字重复检测必须在归一化后比对，否则“，”与“,”的差异会漏掉复读。
pub(crate) fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_whitespace() {
            continue;
        }
        if is_cjk(c) {
            out.push(c);
        } else if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}
