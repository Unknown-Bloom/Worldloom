//! 文本辅助：把正文按行编号（`1|内容`），供 Auditor 报行号、供引文校验对齐。

/// 返回 1 基行号 + `|` 前缀的编号文本。
///
/// 注意：这里用 [`str::lines`]，与 [`crate::judge`] 的切片完全一致——编号和切片必须
/// 用同一个切行函数，否则模型报的行号与宿主切出的原文会错位（这是引文校验的前提）。
/// 空文本返回空串。
pub fn line_number(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&(i + 1).to_string());
        out.push('|');
        out.push_str(line);
    }
    out
}

/// 第一条包含 `needle` 的行号（1 基）；找不到返回 1。
pub(crate) fn first_line_with(text: &str, needle: &str) -> u32 {
    if needle.is_empty() {
        return 1;
    }
    for (i, line) in text.lines().enumerate() {
        if line.contains(needle) {
            return (i + 1) as u32;
        }
    }
    1
}

/// 取第 `line`（1 基）行的原文（已 trim）；越界返回空串。
pub(crate) fn line_at(text: &str, line: u32) -> String {
    if line == 0 {
        return String::new();
    }
    text.lines()
        .nth(line as usize - 1)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 最后一条非空行（1 基），用于「证据指向章末」。
pub(crate) fn last_non_empty_line(text: &str) -> u32 {
    let mut last = 1u32;
    for (i, line) in text.lines().enumerate() {
        if !line.trim().is_empty() {
            last = (i + 1) as u32;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_start_at_one_and_align() {
        let text = "甲\n乙\n丙";
        assert_eq!(line_number(text), "1|甲\n2|乙\n3|丙");
        assert_eq!(text.lines().count(), 3);
        assert_eq!(line_at(text, 2), "乙");
    }

    #[test]
    fn empty_text_is_empty() {
        assert_eq!(line_number(""), "");
        assert_eq!("".lines().count(), 0);
    }

    #[test]
    fn first_and_last_line_helpers() {
        let text = "开头\n中间有矛盾\n\n结尾";
        assert_eq!(first_line_with(text, "矛盾"), 2);
        assert_eq!(last_non_empty_line(text), 4);
    }
}
