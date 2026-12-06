//! 文风指纹：全部可计算、0 成本、可跨章比对基线（对应 PLAN §10.4）。
//!
//! 关键理念：**“短结尾本身合法，全书同构才是问题”**。因此 `compare_style`
//! 用纵向基线对比（相对变化 > 15% 记 severe），而不是给任何指标设绝对阈值。

use std::collections::HashMap;

use regex::Regex;

use crate::util::{char_len_nonws, dialogue_stats, paragraphs, split_sentences};

/// 文风指纹。所有比率落在 `[0, 1]`（除长度类指标外）。
#[derive(Debug, Clone, Default)]
pub struct StyleMetrics {
    /// 非空白字符数。
    pub chars: usize,
    /// 句子数。
    pub sentences: usize,
    /// 段落数（一行一段）。
    pub paragraphs: usize,
    pub avg_sentence_len: f64,
    pub median_sentence_len: f64,
    pub p90_sentence_len: f64,
    /// 引号内非空白字符 / 总非空白字符。
    pub dialogue_ratio: f64,
    /// 含对话的行数。
    pub dialogue_lines: usize,
    /// 含问号的句子 / 总句子。
    pub question_ratio: f64,
    /// 含感叹号的句子 / 总句子。
    pub exclamation_ratio: f64,
    /// 含省略号的句子 / 总句子。
    pub ellipsis_ratio: f64,
    /// 长度 <= 12 字的句子 / 总句子。
    pub short_sentence_ratio: f64,
    /// 段落首字以时间词开头的段落 / 总段落。
    pub time_word_open_ratio: f64,
    /// 末 3 段平均长度 / 全文平均段长。
    pub ending_short_ratio: f64,
    /// AI 句式计数。
    pub ai_patterns: HashMap<String, u32>,
    /// 标题格式：`第N章` / `Chapter N` / `mixed` / `none`。
    pub title_format: String,
}

/// 单指标漂移。
#[derive(Debug, Clone)]
pub struct StyleDrift {
    pub metric: String,
    pub base: f64,
    pub current: f64,
    /// 相对基线的变化百分比（可正可负）。
    pub delta_pct: f64,
    /// 相对变化绝对值 > 15%。
    pub severe: bool,
}

/// 常见的时间词开头（套路检测用）。
const TIME_WORDS: &[&str] = &[
    "清晨",
    "黎明",
    "拂晓",
    "天亮",
    "破晓",
    "早晨",
    "正午",
    "午后",
    "黄昏",
    "傍晚",
    "深夜",
    "夜里",
    "半夜",
    "午夜",
    "凌晨",
    "次日",
    "翌日",
    "第二天",
    "第三天",
    "次日",
    "三年前",
    "五年前",
    "十年前",
    "多年后",
    "数日后",
    "彼时",
    "那时",
    "此刻",
    "当时",
    "如今",
    "后来",
    "不久",
    "片刻后",
    "半晌",
    "良久",
    "少顷",
    "俄顷",
];

/// 计算文风指纹。
pub fn style_fingerprint(text: &str) -> StyleMetrics {
    let chars = char_len_nonws(text);

    let sentence_slices: Vec<&str> = split_sentences(text)
        .into_iter()
        .map(|(_, s)| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let sentence_lens: Vec<usize> = sentence_slices.iter().map(|s| char_len_nonws(s)).collect();
    let sentences = sentence_lens.len();

    let paras = paragraphs(text);
    let para_lens: Vec<usize> = paras.iter().map(|(_, p)| char_len_nonws(p)).collect();
    let paragraphs = para_lens.len();

    let (avg_sentence_len, median_sentence_len, p90_sentence_len) = sentence_stats(&sentence_lens);

    let (dialogue_chars, dialogue_lines) = dialogue_stats(text);
    let dialogue_ratio = ratio(dialogue_chars as f64, chars as f64);

    let question_ratio = ratio(
        count_containing(&sentence_slices, &['？', '?']) as f64,
        sentences as f64,
    );
    let exclamation_ratio = ratio(
        count_containing(&sentence_slices, &['！', '!']) as f64,
        sentences as f64,
    );
    let ellipsis_ratio = ratio(
        count_containing(&sentence_slices, &['…']) as f64,
        sentences as f64,
    );
    let short_sentence_ratio = ratio(
        sentence_lens.iter().filter(|l| **l <= 12).count() as f64,
        sentences as f64,
    );

    let time_word_open_ratio = ratio(
        paras
            .iter()
            .filter(|(_, p)| TIME_WORDS.iter().any(|w| p.starts_with(w)))
            .count() as f64,
        paragraphs as f64,
    );

    let ending_short_ratio = ending_short_ratio(&para_lens);

    StyleMetrics {
        chars,
        sentences,
        paragraphs,
        avg_sentence_len,
        median_sentence_len,
        p90_sentence_len,
        dialogue_ratio,
        dialogue_lines,
        question_ratio,
        exclamation_ratio,
        ellipsis_ratio,
        short_sentence_ratio,
        time_word_open_ratio,
        ending_short_ratio,
        ai_patterns: count_ai_patterns(text),
        title_format: title_format(text),
    }
}

/// 比较两份指纹，返回有意义的指标漂移。
///
/// 只比句长中位数、对话比、短句比、问号比、感叹号比——这些最能反映“文风跑偏”。
/// **用基线而非绝对阈值**：同一个短结尾在全书统一时完全正常，只有相对基线突变
/// 才值得报警。
pub fn compare_style(base: &StyleMetrics, cur: &StyleMetrics) -> Vec<StyleDrift> {
    let pairs: [(&str, f64, f64); 5] = [
        (
            "median_sentence_len",
            base.median_sentence_len,
            cur.median_sentence_len,
        ),
        ("dialogue_ratio", base.dialogue_ratio, cur.dialogue_ratio),
        (
            "short_sentence_ratio",
            base.short_sentence_ratio,
            cur.short_sentence_ratio,
        ),
        ("question_ratio", base.question_ratio, cur.question_ratio),
        (
            "exclamation_ratio",
            base.exclamation_ratio,
            cur.exclamation_ratio,
        ),
    ];

    pairs
        .iter()
        .map(|(name, b, c)| {
            let delta_pct = relative_delta(*b, *c);
            StyleDrift {
                metric: (*name).to_string(),
                base: *b,
                current: *c,
                delta_pct,
                severe: delta_pct.abs() > 15.0,
            }
        })
        .collect()
}

// ---------- 内部计算 ----------

fn ratio(num: f64, den: f64) -> f64 {
    if den <= 0.0 {
        0.0
    } else {
        num / den
    }
}

fn count_containing(sentences: &[&str], marks: &[char]) -> usize {
    sentences
        .iter()
        .filter(|s| s.chars().any(|c| marks.contains(&c)))
        .count()
}

fn sentence_stats(lens: &[usize]) -> (f64, f64, f64) {
    if lens.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut sorted = lens.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let sum: usize = sorted.iter().sum();
    let avg = sum as f64 / n as f64;

    let median = if n % 2 == 1 {
        sorted[n / 2] as f64
    } else {
        (sorted[n / 2 - 1] as f64 + sorted[n / 2] as f64) / 2.0
    };

    // 最近秩法求 P90
    let rank = ((90.0 / 100.0) * n as f64).ceil() as usize;
    let idx = rank.saturating_sub(1).min(n - 1);
    let p90 = sorted[idx] as f64;

    (avg, median, p90)
}

fn ending_short_ratio(para_lens: &[usize]) -> f64 {
    if para_lens.is_empty() {
        return 0.0;
    }
    let overall = para_lens.iter().sum::<usize>() as f64 / para_lens.len() as f64;
    if overall <= 0.0 {
        return 0.0;
    }
    let take = para_lens.len().min(3);
    let tail = &para_lens[para_lens.len() - take..];
    let tail_avg = tail.iter().sum::<usize>() as f64 / tail.len() as f64;
    tail_avg / overall
}

fn relative_delta(base: f64, current: f64) -> f64 {
    if base.abs() < 1e-9 {
        if current.abs() < 1e-9 {
            0.0
        } else {
            f64::INFINITY
        }
    } else {
        (current - base) / base.abs() * 100.0
    }
}

fn count_ai_patterns(text: &str) -> HashMap<String, u32> {
    // (展示名, 正则模式)；纯字面也走正则，等价于 `contains` 计数。
    let patterns: [(&str, &str); 6] = [
        ("不是…而是…", r"不是.{0,20}?而是"),
        ("在…的映衬下", r"在.{0,15}?的映衬下"),
        ("仿佛", "仿佛"),
        ("宛如", "宛如"),
        ("不由得", "不由得"),
        ("微微", "微微"),
    ];
    let mut out: HashMap<String, u32> = HashMap::new();
    for (name, pat) in patterns {
        if let Ok(re) = Regex::new(pat) {
            let c = re.find_iter(text).count() as u32;
            if c > 0 {
                out.insert(name.to_string(), c);
            }
        }
    }
    out
}

fn title_format(text: &str) -> String {
    let re_cn = Regex::new(r"^第[0-9一二三四五六七八九十百千零〇两]+[章回节]").unwrap();
    let re_en = Regex::new(r"(?i)^chapter\s+\d+").unwrap();
    let mut has_cn = false;
    let mut has_en = false;
    for line in text.lines() {
        let l = line.trim();
        if re_cn.is_match(l) {
            has_cn = true;
        }
        if re_en.is_match(l) {
            has_en = true;
        }
    }
    match (has_cn, has_en) {
        (true, true) => "mixed",
        (true, false) => "第N章",
        (false, true) => "Chapter N",
        (false, false) => "none",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogue_ratio_counts_quoted_chars() {
        let text = "“你来了。”他点头。";
        let m = style_fingerprint(text);
        // 引号内“你来了”3 字（不含标点？句号在内文本内…这里“你来了。”含句号）
        assert!(m.dialogue_ratio > 0.0);
        assert_eq!(m.dialogue_lines, 1);
    }

    #[test]
    fn median_sentence_len_is_stable() {
        let text = "第一句五个字。第二句也是五个字。第三句稍微长一点点啊。";
        let m = style_fingerprint(text);
        assert_eq!(m.sentences, 3);
        // 三句长度排序后取中位
        assert!(m.median_sentence_len > 0.0);
        assert!(m.p90_sentence_len >= m.median_sentence_len);
    }

    #[test]
    fn title_format_detection() {
        assert_eq!(style_fingerprint("第一章 风起\n正文").title_format, "第N章");
        assert_eq!(
            style_fingerprint("Chapter 2\nbody").title_format,
            "Chapter N"
        );
        assert_eq!(
            style_fingerprint("第一章 风起\nChapter 2").title_format,
            "mixed"
        );
        assert_eq!(style_fingerprint("无标题正文。").title_format, "none");
    }

    #[test]
    fn drift_over_15_percent_is_severe() {
        let base = StyleMetrics {
            median_sentence_len: 10.0,
            dialogue_ratio: 0.4,
            ..Default::default()
        };
        let cur = StyleMetrics {
            median_sentence_len: 13.0, // +30%
            ..base.clone()
        };
        let drift = compare_style(&base, &cur);
        let median = drift
            .iter()
            .find(|d| d.metric == "median_sentence_len")
            .unwrap();
        assert!(median.severe);
        assert!((median.delta_pct - 30.0).abs() < 1e-6);
        // dialogue 未变，不应 severe
        let dlg = drift.iter().find(|d| d.metric == "dialogue_ratio").unwrap();
        assert!(!dlg.severe);
    }

    #[test]
    fn ai_patterns_are_counted() {
        let text = "他不禁微微一笑，仿佛看穿了一切。";
        let m = style_fingerprint(text);
        assert_eq!(m.ai_patterns.get("仿佛"), Some(&1));
        assert_eq!(m.ai_patterns.get("微微"), Some(&1));
    }

    #[test]
    fn ending_short_ratio_low_for_short_tail() {
        let text =
            "这是一段非常非常非常长的开头段落，用来把整篇的平均段长拉高一些。\n短。\n短。\n短。";
        let m = style_fingerprint(text);
        assert!(m.ending_short_ratio < 0.4);
    }
}
