//! BM25 排序 + 名称强匹配 + 一跳图扩展（对应 PLAN §10.2）。
//!
//! - 打分采用经典 BM25（k1 = 1.2，b = 0.75）：
//!   `idf = ln(1 + (N - df + 0.5) / (df + 0.5))`
//!   文档长度以 token 数计，`avg_len` 为全库平均。
//! - **名称强匹配**：查询里出现文档名或任一别名，直接 +1000，压过任何词频。
//!   设定检索里“问到某个角色”比“哪个词出现得多”更重要。
//! - **一跳图扩展**：只从直接命中的实体向外扩一层就停，绝不递归。
//!   （源码注释 “so a large guild cannot pull in the whole book”——大公会不能
//!   凭一条关系边把整本书都拉进上下文。）

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::tokenize::{token_stream, tokenize};
use crate::util::normalize;

/// BM25 参数。
const K1: f64 = 1.2;
const B: f64 = 0.75;
/// 名称命中的强先验，足以把任意词频压下去。
const NAME_BONUS: f64 = 1000.0;

/// 一条待检索的文档（设定条目 / 事实 / 记忆）。
#[derive(Debug, Clone)]
pub struct Doc {
    pub id: String,
    /// 主名称，例如角色名、地名。
    pub name: String,
    pub text: String,
    /// 先验分（图扩展给的权重）。
    pub priority: f64,
    /// 别名。查询里出现任一别名同样算名称命中。
    pub aliases: Vec<String>,
}

/// 命中结果。
#[derive(Debug, Clone)]
pub struct Hit {
    pub id: String,
    pub score: f64,
    /// 实际命中的查询词；若仅靠名称/别名命中，则放入被命中的名称。
    pub matched: Vec<String>,
}

struct IndexedDoc {
    id: String,
    name: String,
    name_norm: String,
    aliases_norm: Vec<String>,
    priority: f64,
    counts: HashMap<String, u32>,
    len: f64,
}

/// BM25 倒排索引。
pub struct Bm25Index {
    docs: Vec<IndexedDoc>,
    df: HashMap<String, u32>,
    avg_len: f64,
    n: usize,
}

impl Bm25Index {
    /// 构建索引。文档仅用于检索，不可变；`priority` 会作为初始分。
    pub fn build(docs: Vec<Doc>) -> Self {
        let n = docs.len();
        let mut indexed: Vec<IndexedDoc> = Vec::with_capacity(n);
        let mut df: HashMap<String, u32> = HashMap::new();
        let mut total_len = 0f64;

        for doc in docs {
            let ts = token_stream(&doc.text);
            let len: f64 = ts.counts.values().map(|v| *v as f64).sum();
            total_len += len;
            for term in ts.counts.keys() {
                *df.entry(term.clone()).or_insert(0) += 1;
            }
            let name_norm = normalize(&doc.name);
            let aliases_norm = doc.aliases.iter().map(|a| normalize(a)).collect();
            indexed.push(IndexedDoc {
                id: doc.id,
                name: doc.name,
                name_norm,
                aliases_norm,
                priority: doc.priority,
                counts: ts.counts,
                len,
            });
        }

        let avg_len = if n == 0 { 0.0 } else { total_len / n as f64 };
        Self {
            docs: indexed,
            df,
            avg_len,
            n,
        }
    }

    /// 文档数量。
    pub fn len(&self) -> usize {
        self.docs.len()
    }

    /// 索引是否为空。
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// 检索。空查询或 `limit == 0` 返回空；结果按分数降序，同分按 id 升序（确定性）。
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        if limit == 0 || query.trim().is_empty() || self.docs.is_empty() {
            return Vec::new();
        }
        let query_norm = normalize(query);
        let query_terms = tokenize(query);
        let avg = self.avg_len.max(f64::MIN_POSITIVE);

        let mut hits: Vec<Hit> = Vec::new();
        for doc in &self.docs {
            let mut score = doc.priority;
            let mut matched: Vec<String> = Vec::new();

            if name_matches(&query_norm, &doc.name_norm, &doc.aliases_norm) {
                score += NAME_BONUS;
            }

            for term in &query_terms {
                let tf = *doc.counts.get(term).unwrap_or(&0) as f64;
                if tf == 0.0 {
                    continue;
                }
                let df = *self.df.get(term).unwrap_or(&0) as f64;
                let idf = (1.0 + (self.n as f64 - df + 0.5) / (df + 0.5)).ln();
                let denom = tf + K1 * (1.0 - B + B * doc.len / avg);
                score += idf * tf * (K1 + 1.0) / denom;
                matched.push(term.clone());
            }

            // 仅名称命中、无词命中时，用名称占位，便于上层展示“为什么命中”
            if score >= NAME_BONUS && matched.is_empty() {
                matched.push(doc.name.clone());
            }

            if score > 0.0 {
                hits.push(Hit {
                    id: doc.id.clone(),
                    score,
                    matched,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.truncate(limit);
        hits
    }
}

/// 查询归一化串是否包含文档主名或任一别名。
fn name_matches(query_norm: &str, name_norm: &str, aliases_norm: &[String]) -> bool {
    if query_norm.is_empty() {
        return false;
    }
    if !name_norm.is_empty() && query_norm.contains(name_norm) {
        return true;
    }
    aliases_norm
        .iter()
        .any(|a| !a.is_empty() && query_norm.contains(a.as_str()))
}

/// 一跳图扩展。
///
/// 直接命中的 id 保留原分；对每条边，若一端是直接命中，另一端补 `bonus`
/// （默认 100）。**只扩一跳、不递归**：扩展出来的节点不会再把它的邻居拉进来，
/// 否则一个大公会能沿成员关系把整本书拖进上下文。返回按分数降序、同分 id 升序，
/// 且已去重。
pub fn expand_one_hop(hits: &[Hit], edges: &[(String, String)], bonus: f64) -> Vec<(String, f64)> {
    let direct: HashSet<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    let mut scores: HashMap<String, f64> = HashMap::new();
    for h in hits {
        scores.insert(h.id.clone(), h.score);
    }

    for (a, b) in edges {
        let a_hit = direct.contains(a.as_str());
        let b_hit = direct.contains(b.as_str());
        if a_hit && !b_hit {
            scores.entry(b.clone()).or_insert(bonus);
        }
        if b_hit && !a_hit {
            scores.entry(a.clone()).or_insert(bonus);
        }
    }

    let mut out: Vec<(String, f64)> = scores.into_iter().collect();
    out.sort_by(|x, y| {
        y.1.partial_cmp(&x.1)
            .unwrap_or(Ordering::Equal)
            .then_with(|| x.0.cmp(&y.0))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str, name: &str, text: &str, aliases: &[&str]) -> Doc {
        Doc {
            id: id.to_string(),
            name: name.to_string(),
            text: text.to_string(),
            priority: 0.0,
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn name_match_beats_high_term_frequency() {
        let docs = vec![
            doc("a", "林昭", "他站在那里，一言不发。", &[]),
            doc("b", "路人", "林昭林昭林昭林昭林昭林昭", &[]),
        ];
        let idx = Bm25Index::build(docs);
        let hits = idx.search("林昭", 5);
        assert_eq!(hits[0].id, "a", "名称命中应压过单纯词频");
        assert!(hits[0].score >= NAME_BONUS);
    }

    #[test]
    fn alias_also_triggers_name_match() {
        let docs = vec![doc("a", "林昭", "她推门而入。", &["阿昭", "小昭"])];
        let idx = Bm25Index::build(docs);
        let hits = idx.search("阿昭最近如何", 5);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].score >= NAME_BONUS);
    }

    #[test]
    fn idf_prefers_rare_term_documents() {
        let docs = vec![
            doc("a", "甲", "灵脉受损，气息紊乱。", &[]),
            doc("b", "乙", "灵脉正常，气息平稳。", &[]),
        ];
        let idx = Bm25Index::build(docs);
        // “受损”只出现在 a，idf 高，b 不应命中
        let hits = idx.search("受损", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "a");
        assert!(hits[0].score > 0.0);
    }

    #[test]
    fn empty_query_returns_empty() {
        let idx = Bm25Index::build(vec![doc("a", "甲", "内容", &[])]);
        assert!(idx.search("   ", 5).is_empty());
    }

    #[test]
    fn limit_zero_returns_empty() {
        let idx = Bm25Index::build(vec![doc("a", "甲", "灵脉灵脉", &[])]);
        assert!(idx.search("灵脉", 0).is_empty());
    }

    #[test]
    fn tie_broken_by_id_ascending() {
        let docs = vec![
            doc("z", "甲", "同样的文本内容", &[]),
            doc("a", "乙", "同样的文本内容", &[]),
        ];
        let idx = Bm25Index::build(docs);
        let hits = idx.search("文本", 5);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "a");
        assert_eq!(hits[1].id, "z");
        assert!((hits[0].score - hits[1].score).abs() < 1e-9);
    }

    #[test]
    fn one_hop_expansion_only() {
        let hits = vec![Hit {
            id: "a".into(),
            score: 5.0,
            matched: vec![],
        }];
        let edges = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "c".to_string()),
        ];
        let out = expand_one_hop(&hits, &edges, 100.0);
        let ids: Vec<&str> = out.iter().map(|(id, _)| id.as_str()).collect();
        assert!(ids.contains(&"a"));
        assert!(ids.contains(&"b"));
        // 不递归：c 不应被拉进来
        assert!(!ids.contains(&"c"));
        // 顺序：直接命中 a(5) 仍高于扩展 b(100)？否——b 得 bonus=100 > 5
        assert_eq!(out[0].0, "b");
    }

    #[test]
    fn expansion_dedupes_shared_target() {
        let hits = vec![
            Hit {
                id: "a".into(),
                score: 5.0,
                matched: vec![],
            },
            Hit {
                id: "b".into(),
                score: 4.0,
                matched: vec![],
            },
        ];
        let edges = vec![
            ("a".to_string(), "c".to_string()),
            ("b".to_string(), "c".to_string()),
        ];
        let out = expand_one_hop(&hits, &edges, 100.0);
        let c_count = out.iter().filter(|(id, _)| id == "c").count();
        assert_eq!(c_count, 1, "共享目标应去重");
        assert_eq!(out.len(), 3);
    }
}
