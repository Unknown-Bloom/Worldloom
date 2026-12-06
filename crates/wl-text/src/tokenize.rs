//! 中文检索的轻量分词：CJK 相邻双字（bigram） + ASCII 连续词。
//!
//! 不引入 jieba（省 5MB 词典），也不调用 embedding（离线、0 成本）。bigram 的召回
//! 略低于真分词，但对“设定/名词密集”的检索足够；真需要精度时再叠可选向量召回。
//!
//! 规则（对应 PLAN §10.1）：
//! - 全量小写化；
//! - CJK 按**相邻双字**切：`林昭走进` → `林昭 / 昭走 / 走进`；
//! - 孤立的单个 CJK 字（不成词，如极短文本只有 1 个字）保留该单字；
//! - ASCII 连续字母/数字作为一个词；
//! - 标点、空白、emoji、全角符号一律丢弃。
//!
//! 关于“单字也保留一份”：长 CJK 串里每个字已被 bigram 覆盖，若再补单字会
//! 平白翻倍文档长度、稀释 BM25。因此这里只在**整段只有 1 个字**时补单字，
//! 既保住 `短文本` 的召回，又不污染长文统计。

use std::collections::HashMap;

use crate::util::is_cjk;

/// 分词结果：去重后的词表 + 每个词的词频。
#[derive(Debug, Clone, Default)]
pub struct TokenStream {
    /// 去重后的词，保留首次出现顺序。
    pub terms: Vec<String>,
    /// 词频。
    pub counts: HashMap<String, u32>,
}

/// 仅返回去重后的词表（顺序为首次出现序）。
pub fn tokenize(text: &str) -> Vec<String> {
    token_stream(text).terms
}

/// 返回词表与词频。
pub fn token_stream(text: &str) -> TokenStream {
    let mut raw: Vec<String> = Vec::new();
    let mut word = String::new();
    // 上一个 CJK 字符（用于拼 bigram），以及当前 CJK 串的状态
    let mut prev: Option<char> = None;
    let mut run_len = 0usize;
    let mut run_first = '\0';

    for ch in text.chars() {
        if is_cjk(ch) {
            // 进入 CJK 段前先把积累的 ASCII 词收尾
            if !word.is_empty() {
                raw.push(std::mem::take(&mut word));
            }
            if prev.is_none() {
                run_len = 0;
            }
            run_len += 1;
            if run_len == 1 {
                run_first = ch;
            }
            if let Some(p) = prev {
                let mut bg = String::with_capacity(8);
                bg.push(p);
                bg.push(ch);
                raw.push(bg);
            }
            prev = Some(ch);
        } else {
            // 结束当前 CJK 段：若整段只有一个字，补一个单字 token
            if prev.is_some() {
                if run_len == 1 {
                    raw.push(run_first.to_string());
                }
                prev = None;
                run_len = 0;
            }
            if ch.is_ascii_alphanumeric() {
                word.push(ch.to_ascii_lowercase());
            } else if !word.is_empty() {
                // 标点 / 空白 / emoji / 全角符号：断开并丢弃
                raw.push(std::mem::take(&mut word));
            }
        }
    }
    if prev.is_some() && run_len == 1 {
        raw.push(run_first.to_string());
    }
    if !word.is_empty() {
        raw.push(std::mem::take(&mut word));
    }

    let mut counts: HashMap<String, u32> = HashMap::new();
    let mut terms: Vec<String> = Vec::new();
    for t in raw {
        if t.is_empty() {
            continue;
        }
        let e = counts.entry(t.clone()).or_insert(0);
        *e += 1;
        if *e == 1 {
            terms.push(t);
        }
    }
    TokenStream { terms, counts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_bigram_adjacent_pairs() {
        let t = tokenize("林昭走进");
        assert_eq!(t, vec!["林昭", "昭走", "走进"]);
    }

    #[test]
    fn mixed_cjk_and_ascii_words() {
        let t = tokenize("林昭打开了Skill Book 2");
        assert!(t.contains(&"林昭".to_string()));
        assert!(t.contains(&"skill".to_string()));
        assert!(t.contains(&"book".to_string()));
        assert!(t.contains(&"2".to_string()));
        // 中英交界不应产生跨语言 bigram
        assert!(!t.iter().any(|x| x.contains('s') && x.chars().any(is_cjk)));
    }

    #[test]
    fn single_cjk_char_is_kept() {
        let t = tokenize("剑");
        assert_eq!(t, vec!["剑"]);
    }

    #[test]
    fn punctuation_and_emoji_dropped() {
        let t = tokenize("好，真的？！😀");
        // 全角逗号/问叹号与 emoji 不进入词表
        assert!(t
            .iter()
            .all(|x| x.chars().all(|c| is_cjk(c) || c.is_ascii_alphanumeric())));
        assert!(t.contains(&"真的".to_string()));
    }

    #[test]
    fn counts_dedupe_and_frequency() {
        let s = token_stream("灵脉 灵脉 灵脉");
        assert_eq!(s.counts.get("灵脉"), Some(&3));
        // 去重：terms 中“灵脉”只出现一次
        assert_eq!(s.terms.iter().filter(|x| x.as_str() == "灵脉").count(), 1);
    }

    #[test]
    fn numbers_and_newlines() {
        let t = tokenize("第1章\n2049年");
        assert!(t.contains(&"1".to_string()));
        assert!(t.contains(&"2049".to_string()));
    }
}
