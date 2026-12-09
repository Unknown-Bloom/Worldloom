//! Judge：四道确定性门（PLAN §8.4），**无 LLM**，唯一有权给 Issue 定案。
//!
//! 顺序与判据（照 PLAN §8.4 修正版）：
//! 1. 命中 `locked_fact_ids`（canon 硬约束）→ `blocker`；
//! 2. `confidence >= 0.80` 且 Advocat 判 `dismiss` → `minor`（强共识但可解释，记待办）；
//! 3. 有逐字校验通过的 evidence、Advocate 判 `uphold` 且 `confidence >= 0.30` → `major`；
//! 4. `confidence < 0.30` / 判 `uncertain` / 无 rebuttal → `pending`（进人工队列）；
//! 5. 其余 → `minor`。
//!
//! **引文校验必须先做**：模型只给行号，宿主切原文、`trim` 后必须 `chapter_text.contains(quote)`。
//! 任一条 evidence 对不上，整条 issue 丢弃并计入 `dropped_citations`——不因一条坏引文
//! 抛错中断整章稽核。

use chrono::{SecondsFormat, Utc};

use wl_core::{AuditLayer, Evidence, Issue, IssueStatus, Severity};

use crate::types::{EvidenceRef, IssueDraft, Rebuttal};

/// Judge 的输入门：正文与锁定事实集合。
#[derive(Debug, Clone)]
pub struct GateInput {
    pub world_id: String,
    pub chapter_id: String,
    pub chapter_text: String,
    pub locked_fact_ids: Vec<String>,
}

/// 四道确定性门。返回定案后的 Issue（已被淘汰的坏引文 issue 不在结果中）。
pub fn judge(gate: &GateInput, drafts: Vec<IssueDraft>, rebuttals: &[Rebuttal]) -> Vec<Issue> {
    judge_inner(gate, drafts, rebuttals).0
}

/// `judge` 的内部版本，同时返回被丢弃的引文条数（供 audit 统计）。
pub(crate) fn judge_inner(
    gate: &GateInput,
    drafts: Vec<IssueDraft>,
    rebuttals: &[Rebuttal],
) -> (Vec<Issue>, usize) {
    let mut out = Vec::new();
    let mut dropped = 0usize;
    let mut seq = 0usize;

    for draft in drafts {
        // 1) 先逐条校验引文；任一失败即整条作废。
        let Some(evidence) =
            resolve_evidence(&gate.chapter_text, &gate.chapter_id, &draft.evidence)
        else {
            dropped += 1;
            continue;
        };
        let has_verbatim = !evidence.is_empty();

        let rebuttal = rebuttals.iter().find(|r| r.issue_code == draft.code);
        let verdict = rebuttal.map(|r| r.verdict.as_str()).unwrap_or("");

        let (severity, status) = decide(&draft, verdict, rebuttal.is_some(), has_verbatim, gate);

        let id = format!("iss_{}_{}", seq, safe_token(&draft.code));
        seq += 1;

        out.push(Issue {
            id,
            world_id: gate.world_id.clone(),
            chapter_id: Some(gate.chapter_id.clone()),
            code: draft.code.clone(),
            issue_type: draft.r#type.clone(),
            severity,
            confidence: draft.confidence,
            evidence,
            conflicting_fact_ids: draft.conflicting_fact_ids.clone(),
            explanation: draft.explanation.clone(),
            suggested_fix: draft.suggested_fix.clone(),
            user_note: String::new(),
            status,
            layer: AuditLayer::L3,
            created_at: now(),
        });
    }

    (out, dropped)
}

fn decide(
    draft: &IssueDraft,
    verdict: &str,
    has_rebuttal: bool,
    has_verbatim: bool,
    gate: &GateInput,
) -> (Severity, IssueStatus) {
    let hits_locked = draft
        .conflicting_fact_ids
        .iter()
        .any(|id| gate.locked_fact_ids.iter().any(|l| l == id));
    if hits_locked {
        return (Severity::Blocker, IssueStatus::Open);
    }
    if draft.confidence >= 0.80 && verdict == "dismiss" {
        return (Severity::Minor, IssueStatus::Open);
    }
    if has_verbatim && verdict == "uphold" && draft.confidence >= 0.30 {
        return (Severity::Major, IssueStatus::Open);
    }
    if draft.confidence < 0.30 || verdict == "uncertain" || !has_rebuttal {
        return (Severity::Pending, IssueStatus::HumanPending);
    }
    (Severity::Minor, IssueStatus::Open)
}

/// 按行号切片 + 逐字校验。全部 evidence 通过才返回 `Some`；任一条失败返回 `None`。
///
/// 反直觉点：`quote` 一律由宿主从原文切片生成，模型即使输出了 `quote` 字段也没有
/// 承载它的结构（[`EvidenceRef`] 不含 quote），因此不可能「编一句原文」蒙混过关。
fn resolve_evidence(
    chapter_text: &str,
    chapter_id: &str,
    refs: &[EvidenceRef],
) -> Option<Vec<Evidence>> {
    let lines: Vec<&str> = chapter_text.lines().collect();
    let mut out = Vec::with_capacity(refs.len());
    for r in refs {
        let quote = slice_quote(&lines, chapter_text, r.start_line, r.end_line)?;
        out.push(Evidence {
            source_id: if r.source_id.is_empty() {
                chapter_id.to_string()
            } else {
                r.source_id.clone()
            },
            start_line: r.start_line,
            end_line: r.end_line,
            quote,
        });
    }
    Some(out)
}

/// 从 1 基行号区间切片并 `trim`，要求非空且是原文子串。
fn slice_quote(lines: &[&str], text: &str, start: u32, end: u32) -> Option<String> {
    if start == 0 || end < start {
        return None;
    }
    let s = start as usize - 1;
    let e = end as usize; // lines() 是左闭右开
    if s >= lines.len() || e > lines.len() {
        return None;
    }
    let joined = lines[s..e].join("\n");
    let quote = joined.trim();
    if quote.is_empty() || !text.contains(quote) {
        return None;
    }
    Some(quote.to_string())
}

fn safe_token(code: &str) -> String {
    let s: String = code
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if s.is_empty() {
        "issue".to_string()
    } else {
        s
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 由一条 draft 构造「临时 Issue」，仅用于喂给 Advocate（还未定案、无 layer 语义）。
pub(crate) fn draft_to_provisional_issue(
    draft: &IssueDraft,
    world_id: &str,
    chapter_id: &str,
) -> Issue {
    Issue {
        id: format!("prov_{}", safe_token(&draft.code)),
        world_id: world_id.to_string(),
        chapter_id: Some(chapter_id.to_string()),
        code: draft.code.clone(),
        issue_type: draft.r#type.clone(),
        severity: Severity::Pending,
        confidence: draft.confidence,
        evidence: Vec::new(),
        conflicting_fact_ids: draft.conflicting_fact_ids.clone(),
        explanation: draft.explanation.clone(),
        suggested_fix: draft.suggested_fix.clone(),
        user_note: String::new(),
        status: IssueStatus::HumanPending,
        layer: AuditLayer::L2,
        created_at: now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(text: &str, locked: Vec<&str>) -> GateInput {
        GateInput {
            world_id: "w".into(),
            chapter_id: "ch1".into(),
            chapter_text: text.into(),
            locked_fact_ids: locked.into_iter().map(String::from).collect(),
        }
    }

    fn draft(code: &str, conf: f32, ev: Vec<(u32, u32)>) -> IssueDraft {
        IssueDraft {
            code: code.into(),
            r#type: "fact_conflict".into(),
            confidence: conf,
            claim: "claim".into(),
            evidence: ev
                .into_iter()
                .map(|(s, e)| EvidenceRef {
                    source_id: "ch1".into(),
                    start_line: s,
                    end_line: e,
                })
                .collect(),
            conflicting_fact_ids: vec![],
            explanation: "why".into(),
            suggested_fix: "fix".into(),
        }
    }

    fn rebut(code: &str, verdict: &str) -> Rebuttal {
        Rebuttal {
            issue_code: code.into(),
            verdict: verdict.into(),
            reason: "r".into(),
            evidence: vec![],
        }
    }

    const TEXT: &str = "第一行。\n第二行有矛盾。\n第三行。";

    #[test]
    fn gate1_locked_is_blocker() {
        let text = TEXT;
        let mut d = draft("c", 0.9, vec![(2, 2)]);
        d.conflicting_fact_ids = vec!["fact_locked".into()];
        let out = judge(
            &gate(text, vec!["fact_locked"]),
            vec![d],
            &[rebut("c", "uphold")],
        );
        assert_eq!(out[0].severity, Severity::Blocker);
    }

    #[test]
    fn gate2_high_conf_dismiss_is_minor() {
        let out = judge(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.85, vec![(2, 2)])],
            &[rebut("c", "dismiss")],
        );
        assert_eq!(out[0].severity, Severity::Minor);
    }

    #[test]
    fn gate3_verbatim_evidence_is_major() {
        let out = judge(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.6, vec![(2, 2)])],
            &[rebut("c", "uphold")],
        );
        assert_eq!(out[0].severity, Severity::Major);
        assert_eq!(out[0].evidence[0].quote, "第二行有矛盾。");
    }

    #[test]
    fn gate4_uncertain_is_pending() {
        let out = judge(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.6, vec![(2, 2)])],
            &[rebut("c", "uncertain")],
        );
        assert_eq!(out[0].severity, Severity::Pending);
        assert_eq!(out[0].status, IssueStatus::HumanPending);
    }

    #[test]
    fn gate4_no_rebuttal_no_evidence_is_pending() {
        let out = judge(&gate(TEXT, vec![]), vec![draft("c", 0.9, vec![])], &[]);
        assert_eq!(out[0].severity, Severity::Pending);
    }

    #[test]
    fn gate4_low_confidence_beats_evidence() {
        // 证据充分但置信度太低：保守兜底为 pending，不轻易打回。
        let out = judge(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.2, vec![(2, 2)])],
            &[rebut("c", "uphold")],
        );
        assert_eq!(out[0].severity, Severity::Pending);
    }

    #[test]
    fn default_minor() {
        let out = judge(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.5, vec![])],
            &[rebut("c", "uphold")],
        );
        assert_eq!(out[0].severity, Severity::Minor);
    }

    #[test]
    fn fabricated_citation_is_dropped() {
        let (out, dropped) = judge_inner(
            &gate(TEXT, vec![]),
            vec![draft("c", 0.9, vec![(99, 100)])],
            &[rebut("c", "uphold")],
        );
        assert!(out.is_empty());
        assert_eq!(dropped, 1);
    }

    #[test]
    fn empty_line_and_reverse_range_are_dropped() {
        let text = "a\n\nb"; // 第 2 行是空行
        let (out, dropped) = judge_inner(
            &gate(text, vec![]),
            vec![draft("c", 0.9, vec![(2, 2)]), draft("d", 0.9, vec![(2, 1)])],
            &[],
        );
        assert!(out.is_empty());
        assert_eq!(dropped, 2);
    }

    #[test]
    fn citation_not_substring_is_dropped() {
        // 行号存在但切出的短语不在原文（模拟文本被篡改）
        let lines = ["甲", "乙"];
        assert!(slice_quote(&lines, "完全不同", 1, 1).is_none());
    }
}
