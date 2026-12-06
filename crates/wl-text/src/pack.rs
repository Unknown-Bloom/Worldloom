//! 上下文打包：整条记录装，装不下就整条跳过，绝不截半（对应 PLAN §10.3）。
//!
//! 核心纪律来自源码注释：
//! > “Keep whole records: clipping a setting/fact can remove a negation or
//! > condition.”
//!
//! 把“他不是不能来”截成“他能来”会直接反转语义。所以常规路径是**要么整条进，
//! 要么整条跳过**；唯一的例外是“只有一条记录、且它本身就超出预算”——这时按
//! 句号/问号/感叹号/换行切句，只取能放下的整句，并在末尾显式标注
//! `[节选；省略部分未提供]`，让下游知道这里不是完整信息。

use crate::util::split_sentences;

/// 待打包的一条记录。
#[derive(Debug, Clone)]
pub struct PackItem {
    pub id: String,
    pub title: String,
    pub text: String,
    /// 类别标签，如 `设定` / `记忆` / `事实`。
    pub kind: String,
}

/// 打包结果。
#[derive(Debug, Clone, Default)]
pub struct PackResult {
    pub text: String,
    pub included: Vec<String>,
    pub skipped: Vec<String>,
    pub excerpted: Vec<String>,
    /// 已使用的字符数（含标题开销）。
    pub chars_used: usize,
}

/// 节选标注。
const EXCERPT_MARK: &str = "[节选；省略部分未提供]";

/// 按传入顺序打包，预算以**字符数**计（含 `## kind｜title` 标题行开销）。
///
/// - 整条放得下就放，放不下就整条跳过（记入 `skipped`）；
/// - 若只有一条记录且超出预算，则按句节选并标注（记入 `excerpted`）；
/// - `budget_chars == 0` 时全部跳过。
pub fn pack(items: &[PackItem], budget_chars: usize) -> PackResult {
    let mut result = PackResult::default();

    for item in items {
        let heading = format!("## {}｜{}\n", item.kind, item.title);
        let block = format!("{}{}\n", heading, item.text);
        let block_len = block.chars().count();

        if result.chars_used + block_len <= budget_chars {
            result.text.push_str(&block);
            result.chars_used += block_len;
            result.included.push(item.id.clone());
            continue;
        }

        // 装不下：唯一一条时退回“按句节选”，否则整条跳过
        if items.len() == 1 {
            let remaining = budget_chars.saturating_sub(result.chars_used);
            if let Some((excerpt_block, used)) = excerpt_one(item, &heading, remaining) {
                result.text.push_str(&excerpt_block);
                result.chars_used += used;
                result.excerpted.push(item.id.clone());
                continue;
            }
        }
        result.skipped.push(item.id.clone());
    }

    result
}

/// 单条节选：只取能放下的整句，末尾加标注。返回 `(块文本, 字符数)`。
fn excerpt_one(item: &PackItem, heading: &str, budget: usize) -> Option<(String, usize)> {
    let suffix = format!("{}\n", EXCERPT_MARK);
    let overhead = heading.chars().count() + suffix.chars().count();
    if budget <= overhead {
        // 连标题和标注都放不下，无法安全节选
        return None;
    }
    let available = budget - overhead;

    let mut body = String::new();
    let mut used = 0usize;
    for (_, seg) in split_sentences(&item.text) {
        let seg_len = seg.chars().count();
        if used + seg_len > available {
            break;
        }
        body.push_str(seg);
        used += seg_len;
    }

    let block = format!("{}{}{}", heading, body, suffix);
    let total = block.chars().count();
    Some((block, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str, text: &str) -> PackItem {
        PackItem {
            id: id.into(),
            title: title.into(),
            text: text.into(),
            kind: "设定".into(),
        }
    }

    #[test]
    fn whole_item_skipped_when_over_budget() {
        let long = "这一段特别长，".repeat(50);
        let items = vec![item("a", "短", "林昭走进城门。"), item("b", "长", &long)];
        let r = pack(&items, 60);
        assert_eq!(r.included, vec!["a"]);
        assert_eq!(r.skipped, vec!["b"]);
        assert!(r.excerpted.is_empty());
        assert!(r.text.contains("林昭走进城门"));
        // 绝不切半：被跳过的长条目不应有任何字符混进来
        assert!(!r.text.contains("这一段特别长，这一段"));
    }

    #[test]
    fn single_oversized_item_is_excerpted() {
        let text = "第一句话在这里。第二句话在这里。第三句话在这里。第四句话在这里。";
        let items = vec![item("solo", "独苗", text)];
        // 预算只够标题 + 一两句
        let r = pack(&items, 40);
        assert_eq!(r.excerpted, vec!["solo"]);
        assert!(r.text.contains(EXCERPT_MARK));
        assert!(r.included.is_empty());
        assert!(r.chars_used <= 40);
    }

    #[test]
    fn zero_budget_skips_everything() {
        let items = vec![item("a", "甲", "内容")];
        let r = pack(&items, 0);
        assert!(r.text.is_empty());
        assert_eq!(r.skipped, vec!["a"]);
        assert_eq!(r.chars_used, 0);
    }

    #[test]
    fn order_is_preserved() {
        let items = vec![item("a", "甲", "第一段。"), item("b", "乙", "第二段。")];
        let r = pack(&items, 1000);
        assert_eq!(r.included, vec!["a", "b"]);
        let pos_a = r.text.find("## 设定｜甲").unwrap();
        let pos_b = r.text.find("## 设定｜乙").unwrap();
        assert!(pos_a < pos_b);
    }
}
