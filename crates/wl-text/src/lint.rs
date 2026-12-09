//! L0 文本 Lint（对应 PLAN §8.1）：纯文本规则、0 token、**只报事实、不阻断**。
//!
//! 纪律（来自 ainovel-cli `internal/rules/checker.go`）：仅返 `Violation`，
//! 不改稿、不拦截任何调用方流程；severity 按规则类型固定映射。
//!
//! rule code 保持稳定，便于回归审查：
//! `banned_word` / `fatigue_word` / `ai_pattern` / `repeated_sentence` /
//! `word_count` / `punctuation_run` / `ending_homogeneity` / `paragraph_wall` /
//! `dialogue_imbalance`。

use std::collections::HashSet;

use regex::Regex;

use crate::util::{
    char_len_nonws, dialogue_stats, line_of, normalize, paragraphs, split_sentences,
};

/// 严重度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

/// 一条 Lint 事实。
#[derive(Debug, Clone)]
pub struct Violation {
    /// 稳定规则码。
    pub rule: String,
    pub severity: Severity,
    /// 人类可读说明。
    pub detail: String,
    /// 不超过 60 字的上下文摘录。
    pub excerpt: String,
    /// 1 起始行号。
    pub line: usize,
}

/// Lint 配置。
#[derive(Debug, Clone)]
pub struct LintConfig {
    /// 用户雷点 / 禁词。
    pub banned_words: Vec<String>,
    /// 疲劳词。
    pub fatigue_words: Vec<String>,
    /// AI 句式（正则或字面）。
    pub ai_patterns: Vec<String>,
    /// 目标字数。
    pub target_words: usize,
    /// 字数容差（比例）。
    pub word_tolerance: f64,
    /// 疲劳词触发阈值（出现次数 **大于** 该值报警）。
    pub fatigue_threshold: u32,
    /// 连续感叹号/问号的最大允许长度。
    pub max_exclamation_run: u32,
}

impl Default for LintConfig {
    fn default() -> Self {
        Self {
            banned_words: Vec::new(),
            fatigue_words: vec![
                "嘴角勾起".into(),
                "微微一笑".into(),
                "不由得".into(),
                "瞳孔一缩".into(),
                "心中一凛".into(),
            ],
            ai_patterns: vec![r"不是.{0,20}?而是".into(), r"在.{0,15}?的映衬下".into()],
            target_words: 2200,
            word_tolerance: 0.2,
            fatigue_threshold: 2,
            max_exclamation_run: 2,
        }
    }
}

/// 运行全部 L0 规则。空文本返回空（不 panic）。
pub fn lint_text(text: &str, cfg: &LintConfig, prior_chapters: &[&str]) -> Vec<Violation> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Violation> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();

    lint_banned(text, cfg, &mut out, &mut seen);
    lint_fatigue(text, cfg, &mut out, &mut seen);
    lint_ai_patterns(text, cfg, &mut out, &mut seen);
    lint_repeated(text, prior_chapters, &mut out, &mut seen);
    lint_word_count(text, cfg, &mut out, &mut seen);
    lint_punctuation_run(text, cfg, &mut out, &mut seen);
    lint_ending_homogeneity(text, &mut out, &mut seen);
    lint_paragraph_wall(text, &mut out, &mut seen);
    lint_dialogue_imbalance(text, &mut out, &mut seen);

    out
}

/// 同一 rule + 同一摘录只保留一次。
fn add(seen: &mut HashSet<(String, String)>, out: &mut Vec<Violation>, v: Violation) {
    if seen.insert((v.rule.clone(), v.excerpt.clone())) {
        out.push(v);
    }
}

fn lint_banned(
    text: &str,
    cfg: &LintConfig,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    for w in &cfg.banned_words {
        if w.is_empty() {
            continue;
        }
        let count = text.matches(w.as_str()).count();
        if count == 0 {
            continue;
        }
        let byte = text.find(w.as_str()).unwrap_or(0);
        add(
            seen,
            out,
            Violation {
                rule: "banned_word".into(),
                severity: Severity::Error,
                detail: format!("禁词「{}」出现 {} 次", w, count),
                excerpt: excerpt_at(text, byte),
                line: line_of(text, byte),
            },
        );
    }
}

fn lint_fatigue(
    text: &str,
    cfg: &LintConfig,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    for w in &cfg.fatigue_words {
        if w.is_empty() {
            continue;
        }
        let count = text.matches(w.as_str()).count() as u32;
        if count > cfg.fatigue_threshold {
            let byte = text.find(w.as_str()).unwrap_or(0);
            add(
                seen,
                out,
                Violation {
                    rule: "fatigue_word".into(),
                    severity: Severity::Warning,
                    detail: format!(
                        "疲劳词「{}」出现 {} 次（阈值 {}）",
                        w, count, cfg.fatigue_threshold
                    ),
                    excerpt: excerpt_at(text, byte),
                    line: line_of(text, byte),
                },
            );
        }
    }
}

fn lint_ai_patterns(
    text: &str,
    cfg: &LintConfig,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    for pat in &cfg.ai_patterns {
        if pat.is_empty() {
            continue;
        }
        let (count, first) = match Regex::new(pat) {
            Ok(re) => {
                let count = re.find_iter(text).count();
                (count, re.find(text).map(|m| m.start()))
            }
            Err(_) => (text.matches(pat.as_str()).count(), text.find(pat.as_str())),
        };
        if count == 0 {
            continue;
        }
        let byte = first.unwrap_or(0);
        add(
            seen,
            out,
            Violation {
                rule: "ai_pattern".into(),
                severity: Severity::Warning,
                detail: format!("AI 句式「{}」出现 {} 次", pat, count),
                excerpt: excerpt_at(text, byte),
                line: line_of(text, byte),
            },
        );
    }
}

fn lint_repeated(
    text: &str,
    prior_chapters: &[&str],
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    if prior_chapters.is_empty() {
        return;
    }
    let mut prior_norm: HashSet<String> = HashSet::new();
    for ch in prior_chapters {
        for (_, s) in split_sentences(ch) {
            if char_len_nonws(s) >= 12 {
                prior_norm.insert(normalize(s));
            }
        }
    }
    if prior_norm.is_empty() {
        return;
    }
    let mut emitted: HashSet<String> = HashSet::new();
    for (byte, s) in split_sentences(text) {
        if char_len_nonws(s) < 12 {
            continue;
        }
        let n = normalize(s);
        if n.chars().count() < 12 {
            continue;
        }
        if prior_norm.contains(&n) && emitted.insert(n.clone()) {
            add(
                seen,
                out,
                Violation {
                    rule: "repeated_sentence".into(),
                    severity: Severity::Warning,
                    detail: format!("与既有章节逐字重复的长句（{} 字）", char_len_nonws(s)),
                    excerpt: excerpt_at(text, byte),
                    line: line_of(text, byte),
                },
            );
        }
    }
}

fn lint_word_count(
    text: &str,
    cfg: &LintConfig,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    if cfg.target_words == 0 {
        return;
    }
    let wc = char_len_nonws(text);
    let dev = (wc as f64 - cfg.target_words as f64).abs() / cfg.target_words as f64;
    if dev > cfg.word_tolerance {
        add(
            seen,
            out,
            Violation {
                rule: "word_count".into(),
                severity: Severity::Warning,
                detail: format!(
                    "当前字数 {}，目标 {}，偏离 {:.0}%（容差 {:.0}%）",
                    wc,
                    cfg.target_words,
                    dev * 100.0,
                    cfg.word_tolerance * 100.0
                ),
                excerpt: excerpt_at(text, 0),
                line: 1,
            },
        );
    }
}

fn lint_punctuation_run(
    text: &str,
    cfg: &LintConfig,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    let punct = ['！', '!', '？', '?'];
    let mut iter = text.char_indices().peekable();
    while let Some((start, c)) = iter.next() {
        if !punct.contains(&c) {
            continue;
        }
        let mut len: u32 = 1;
        while let Some(&(_, nc)) = iter.peek() {
            if punct.contains(&nc) {
                iter.next();
                len += 1;
            } else {
                break;
            }
        }
        if len > cfg.max_exclamation_run {
            add(
                seen,
                out,
                Violation {
                    rule: "punctuation_run".into(),
                    severity: Severity::Info,
                    detail: format!("连续感叹号/问号 {} 个", len),
                    excerpt: excerpt_at(text, start),
                    line: line_of(text, start),
                },
            );
        }
    }
}

fn lint_ending_homogeneity(
    text: &str,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    let paras = paragraphs(text);
    if paras.len() < 3 {
        return;
    }
    let lens: Vec<usize> = paras.iter().map(|(_, p)| char_len_nonws(p)).collect();
    let overall = lens.iter().sum::<usize>() as f64 / lens.len() as f64;
    if overall <= 0.0 {
        return;
    }
    let take = 3.min(lens.len());
    let tail = &lens[lens.len() - take..];
    let tail_avg = tail.iter().sum::<usize>() as f64 / tail.len() as f64;
    if tail_avg < overall * 0.4 {
        let start_byte = paras[paras.len() - take].0;
        add(
            seen,
            out,
            Violation {
                rule: "ending_homogeneity".into(),
                severity: Severity::Warning,
                detail: format!(
                    "末 {} 段平均 {:.1} 字，低于全文均值 {:.1} 字的 40%",
                    take, tail_avg, overall
                ),
                excerpt: excerpt_at(text, start_byte),
                line: line_of(text, start_byte),
            },
        );
    }
}

fn lint_paragraph_wall(text: &str, out: &mut Vec<Violation>, seen: &mut HashSet<(String, String)>) {
    for (byte, p) in paragraphs(text) {
        let len = char_len_nonws(p);
        if len > 300 {
            add(
                seen,
                out,
                Violation {
                    rule: "paragraph_wall".into(),
                    severity: Severity::Info,
                    detail: format!("单段 {} 字，超过 300 字", len),
                    excerpt: excerpt_at(text, byte),
                    line: line_of(text, byte),
                },
            );
        }
    }
}

fn lint_dialogue_imbalance(
    text: &str,
    out: &mut Vec<Violation>,
    seen: &mut HashSet<(String, String)>,
) {
    let total = char_len_nonws(text);
    if total == 0 {
        return;
    }
    let (inside, _lines) = dialogue_stats(text);
    let ratio = inside as f64 / total as f64;
    if !(0.05..=0.70).contains(&ratio) {
        add(
            seen,
            out,
            Violation {
                rule: "dialogue_imbalance".into(),
                severity: Severity::Info,
                detail: format!("对话占比 {:.1}%（正常区间 5%–70%）", ratio * 100.0),
                excerpt: excerpt_at(text, 0),
                line: 1,
            },
        );
    }
}

/// 取从 `byte` 附近开始的最多 60 字摘录，换行归一为空格。
fn excerpt_at(text: &str, byte: usize) -> String {
    let byte = byte.min(text.len());
    let char_idx = text[..byte].chars().count();
    let start = char_idx.saturating_sub(10);
    let s: String = text.chars().skip(start).take(60).collect();
    s.trim().replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> LintConfig {
        LintConfig::default()
    }

    fn find<'a>(vs: &'a [Violation], rule: &str) -> Vec<&'a Violation> {
        vs.iter().filter(|v| v.rule == rule).collect()
    }

    #[test]
    fn banned_word_is_error() {
        let mut c = cfg();
        c.banned_words = vec!["狗屎".into()];
        let vs = lint_text("这狗屎一样的东西。", &c, &[]);
        let b = find(&vs, "banned_word");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].severity, Severity::Error);
    }

    #[test]
    fn fatigue_word_over_threshold_warns() {
        let text = "他嘴角勾起，又嘴角勾起，还是嘴角勾起。";
        let vs = lint_text(text, &cfg(), &[]);
        let f = find(&vs, "fatigue_word");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity, Severity::Warning);
    }

    #[test]
    fn ai_pattern_matches() {
        let mut c = cfg();
        c.ai_patterns = vec![r"不是.{0,20}?而是".into()];
        let vs = lint_text("不是不爱，而是不能。", &c, &[]);
        assert_eq!(find(&vs, "ai_pattern").len(), 1);
    }

    #[test]
    fn repeated_sentence_across_chapters() {
        let prior = "林昭缓缓抬起手，望向远方的青山。";
        let cur = "他沉默良久。林昭缓缓抬起手，望向远方的青山。然后转身离开。";
        let vs = lint_text(cur, &cfg(), &[prior]);
        assert_eq!(find(&vs, "repeated_sentence").len(), 1);
    }

    #[test]
    fn word_count_deviation_warns() {
        let mut c = cfg();
        c.target_words = 10;
        c.word_tolerance = 0.2;
        let text = "一二三四五六七八九十甲乙丙丁戊己庚辛"; // 20 字，偏离 100%
        let vs = lint_text(text, &c, &[]);
        assert_eq!(find(&vs, "word_count").len(), 1);
    }

    #[test]
    fn punctuation_run_flags_long_burst() {
        let vs = lint_text("真的吗？！？！？！", &cfg(), &[]);
        assert_eq!(find(&vs, "punctuation_run").len(), 1);
    }

    #[test]
    fn ending_homogeneity_flags_short_tail() {
        let long =
            "这一段开头非常非常长，用来把整篇的平均段长明显拉高，从而让短结尾暴露出来。".repeat(3);
        let text = format!("{}\n短。\n短。\n短。", long);
        let vs = lint_text(&text, &cfg(), &[]);
        assert_eq!(find(&vs, "ending_homogeneity").len(), 1);
    }

    #[test]
    fn paragraph_wall_flags_long_paragraph() {
        let wall = "字".repeat(320);
        let vs = lint_text(&wall, &cfg(), &[]);
        assert_eq!(find(&vs, "paragraph_wall").len(), 1);
    }

    #[test]
    fn dialogue_imbalance_flags_low_ratio() {
        let text = "这是一段完全没有对话的长文本，全部都是叙述性的描写内容，没有任何人物开口说话。"
            .repeat(2);
        let vs = lint_text(&text, &cfg(), &[]);
        assert_eq!(find(&vs, "dialogue_imbalance").len(), 1);
    }

    #[test]
    fn duplicate_banned_word_deduped() {
        let mut c = cfg();
        c.banned_words = vec!["狗屎".into()];
        let vs = lint_text("狗屎，又是狗屎，到处是狗屎。", &c, &[]);
        // 每个禁词只产出一条（同 rule 同摘录去重）
        assert_eq!(find(&vs, "banned_word").len(), 1);
    }

    #[test]
    fn line_number_is_correct() {
        let mut c = cfg();
        c.banned_words = vec!["禁忌".into()];
        let text = "第一行正常。\n第二行正常。\n这一行有禁忌二字。";
        let vs = lint_text(text, &c, &[]);
        let b = find(&vs, "banned_word");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].line, 3);
    }

    #[test]
    fn empty_text_returns_empty() {
        assert!(lint_text("", &cfg(), &[]).is_empty());
        assert!(lint_text("   \n  ", &cfg(), &[]).is_empty());
    }
}
