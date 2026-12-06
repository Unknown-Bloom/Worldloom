//! 增量导入辅助：章节指纹与增量规划。
//!
//! 用户又手写几章后再次导入时，需要判断哪些是重复、哪些是新增，
//! 并把新增章节接到既有编号之后（PLAN §5.3）。

use std::collections::HashSet;

use crate::split::{is_cjk, SplitChapter};

/// 计算正文指纹：先归一化（去空白与标点、保留 CJK 与字母数字、拉丁小写），
/// 再做 FNV-1a 64 位散列，输出 16 位十六进制。
///
/// 用 FNV-1a 而非 `DefaultHasher`：后者算法不稳定、不保证跨版本一致；
/// 指纹要落库做去重，必须长期稳定。
pub fn fingerprint(text: &str) -> String {
    let mut normalized = String::new();
    for c in text.chars() {
        if is_cjk(c) {
            normalized.push(c);
        } else if c.is_ascii_alphanumeric() {
            normalized.push(c.to_ascii_lowercase());
        } else if c.is_alphanumeric() {
            for l in c.to_lowercase() {
                normalized.push(l);
            }
        }
    }

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in normalized.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// 已导入章节的最小信息（通常来自数据库）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingChapter {
    /// 既有编号。
    pub idx: i32,
    /// 标题。
    pub title: String,
    /// 正文指纹。
    pub fingerprint: String,
}

/// 增量导入规划结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IncrementalPlan {
    /// 需要新增写入的章节编号（接在既有最大编号之后）。
    pub new_chapters: Vec<i32>,
    /// 被判为重复而跳过的传入章节编号。
    pub duplicate_chapters: Vec<i32>,
    /// 传入章节编号 → 落库新编号 的映射（仅新增章节）。
    pub renumbered: Vec<(i32, i32)>,
}

/// 规划增量：指纹相同即重复；新旧首尾重叠一章时也判重；其余按顺序追加。
///
/// 编号从 `max(existing.idx) + 1` 开始连续分配。`incoming` 的第 1 章若与既有
/// 最后一章指纹相同（典型的重叠续写），会落入 `duplicate_chapters`（告警级别），
/// 不会被再次写入。
pub fn plan_incremental(
    existing: &[ExistingChapter],
    incoming: &[SplitChapter],
) -> IncrementalPlan {
    let existing_fps: HashSet<&str> = existing.iter().map(|e| e.fingerprint.as_str()).collect();

    // 既有最后一章（按 idx 最大者）的指纹，单独记下用于识别"重叠一章"。
    let last_existing_fp = existing
        .iter()
        .max_by_key(|e| e.idx)
        .map(|e| e.fingerprint.as_str());

    let base = existing.iter().map(|e| e.idx).max().unwrap_or(0);
    let mut next_idx = base + 1;

    let mut plan = IncrementalPlan::default();
    let mut first_incoming = true;

    for chapter in incoming {
        let fp = fingerprint(&chapter.body);
        let overlap_first = first_incoming && last_existing_fp.is_some_and(|f| f == fp.as_str());
        first_incoming = false;

        if existing_fps.contains(fp.as_str()) || overlap_first {
            plan.duplicate_chapters.push(chapter.idx);
            continue;
        }

        plan.renumbered.push((chapter.idx, next_idx));
        plan.new_chapters.push(next_idx);
        next_idx += 1;
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(idx: i32, body: &str) -> SplitChapter {
        SplitChapter {
            idx,
            title: format!("第{idx}章"),
            body: body.to_string(),
            word_count: crate::count_words_zh(body),
            offset_start: 0,
            offset_end: body.len(),
        }
    }

    fn existing(idx: i32, body: &str) -> ExistingChapter {
        ExistingChapter {
            idx,
            title: format!("第{idx}章"),
            fingerprint: fingerprint(body),
        }
    }

    #[test]
    fn fingerprint_ignores_whitespace_and_punctuation() {
        assert_eq!(fingerprint("第1章 风 起，！ "), fingerprint("第1章风起"));
        assert_eq!(fingerprint("Hello, World!"), fingerprint("helloworld"));
        assert_ne!(fingerprint("第一章"), fingerprint("第二章"));
        assert_eq!(fingerprint("任意正文").len(), 16);
    }

    #[test]
    fn plan_appends_tail_chapters() {
        let old = vec![existing(1, "甲章正文"), existing(2, "乙章正文")];
        let incoming = vec![chapter(1, "丙章正文"), chapter(2, "丁章正文")];
        let plan = plan_incremental(&old, &incoming);
        assert_eq!(plan.new_chapters, vec![3, 4]);
        assert!(plan.duplicate_chapters.is_empty());
        assert_eq!(plan.renumbered, vec![(1, 3), (2, 4)]);
    }

    #[test]
    fn plan_detects_one_chapter_overlap() {
        let old = vec![existing(1, "甲章正文"), existing(2, "乙章正文")];
        // 首章与既有末章重复（重叠一章），第二章是新的。
        let incoming = vec![chapter(1, "乙章正文"), chapter(2, "戊章正文")];
        let plan = plan_incremental(&old, &incoming);
        assert_eq!(plan.duplicate_chapters, vec![1]);
        assert_eq!(plan.new_chapters, vec![3]);
        assert_eq!(plan.renumbered, vec![(2, 3)]);
    }

    #[test]
    fn plan_all_new_when_no_existing() {
        let incoming = vec![
            chapter(1, "第一章正文"),
            chapter(2, "第二章正文"),
            chapter(3, "第三章正文"),
        ];
        let plan = plan_incremental(&[], &incoming);
        assert_eq!(plan.new_chapters, vec![1, 2, 3]);
        assert_eq!(plan.renumbered, vec![(1, 1), (2, 2), (3, 3)]);
        assert!(plan.duplicate_chapters.is_empty());
    }

    #[test]
    fn plan_skips_mid_list_duplicate() {
        let old = vec![existing(1, "甲章正文")];
        let incoming = vec![chapter(1, "甲章正文"), chapter(2, "己章正文")];
        let plan = plan_incremental(&old, &incoming);
        assert_eq!(plan.duplicate_chapters, vec![1]);
        assert_eq!(plan.new_chapters, vec![2]);
    }
}
