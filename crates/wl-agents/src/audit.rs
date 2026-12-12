//! 四层稽核（PLAN §8.1）：L0 文本 Lint → L1 结构 Lint → L2 语义稽核 → L3 确定性门，
//! 外加 §8.3 的回归审查。
//!
//! 纪律：L0/L1 是「机械层」——只产出 Issue、**不阻断**、不改稿；L2 只找语义矛盾；
//! L3 是唯一有权定案的地方，且无 LLM 参与。

use chrono::{SecondsFormat, Utc};

use wl_core::{AuditLayer, Issue, IssueStatus, Severity, WorldState};
use wl_text::LintConfig;

use crate::ctx::AgentCtx;
use crate::judge::{draft_to_provisional_issue, judge_inner, GateInput};
use crate::text_util::{first_line_with, last_non_empty_line, line_at, line_number};
use crate::types::{AuditReport, AuditStats, IssueDraft, Rebuttal};
use crate::AgentError;

/// 一次稽核请求（借用世界状态与 Lint 配置，不拥有它们）。
pub struct AuditRequest<'a> {
    pub world_id: String,
    pub chapter_id: String,
    pub chapter_idx: i32,
    pub text: &'a str,
    pub state: &'a WorldState,
    pub prior_issues: &'a [Issue],
    pub lint: &'a LintConfig,
}

/// 伏笔超期阈值（章）。
const OVERDUE_THRESHOLD: i32 = 8;

/// 执行四层稽核 + 回归审查。
pub async fn audit(ctx: &AgentCtx<'_>, req: AuditRequest<'_>) -> Result<AuditReport, AgentError> {
    let mut stats = AuditStats::default();

    // ---------- L0：文本 Lint（0 token） ----------
    let l0 = l0_issues(&req);
    stats.l0 = l0.len();

    // ---------- L1：结构 Lint（0 token） ----------
    let l1 = l1_issues(&req);
    stats.l1 = l1.len();

    // ---------- L2：语义稽核（LLM） ----------
    let numbered = line_number(req.text);
    let auditor_out = crate::agents::auditor(ctx, &numbered, req.state, req.prior_issues).await?;
    stats.l2 = auditor_out.issues.len();

    // 一次辩驳所有问题，而不是逐条串行调模型。
    // 以前每条问题都要带着整章正文再请求一次；5 条问题就是 5 个串行往返，
    // 既慢又贵，而且每条看到的证据完全相同。
    // 只辩驳「有引文且置信度够」的问题：低于 0.3 的 draft 在 L3 本来就只会挂起，
    // 没有证据的 draft 也会被引文校验丢弃，不值得再花一次模型调用。
    let defendable: Vec<wl_core::Issue> = auditor_out
        .issues
        .iter()
        .filter(|draft| !draft.evidence.is_empty() && draft.confidence >= 0.30)
        .map(|draft| draft_to_provisional_issue(draft, &req.world_id, &req.chapter_id))
        .collect();
    let rebuttals: Vec<Rebuttal> = if defendable.is_empty() {
        Vec::new()
    } else {
        crate::agents::advocate(ctx, &numbered, &defendable)
            .await?
            .rebuttals
    };

    // ---------- L3：四道确定性门 ----------
    let locked_ids: Vec<String> = req
        .state
        .facts
        .iter()
        .filter(|f| f.locked)
        .map(|f| f.id.clone())
        .collect();
    let gate = GateInput {
        world_id: req.world_id.clone(),
        chapter_id: req.chapter_id.clone(),
        chapter_text: req.text.to_string(),
        locked_fact_ids: locked_ids,
    };
    let (judged, dropped) = judge_inner(&gate, auditor_out.issues.clone(), &rebuttals);
    stats.dropped_citations = dropped;

    // ---------- 回归审查：上轮问题本轮必须交代 ----------
    let regression = regression_issues(&req, &auditor_out.issues, &auditor_out.checked);

    let mut issues = Vec::new();
    issues.extend(l0);
    issues.extend(l1);
    issues.extend(judged);
    issues.extend(regression);

    for i in &issues {
        match i.severity {
            Severity::Blocker => stats.blocked += 1,
            Severity::Major => stats.major += 1,
            Severity::Minor => stats.minor += 1,
            Severity::Pending => stats.pending += 1,
        }
    }

    Ok(AuditReport { issues, stats })
}

fn l0_issues(req: &AuditRequest<'_>) -> Vec<Issue> {
    wl_text::lint_text(req.text, req.lint, &[])
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let severity = match v.severity {
                wl_text::Severity::Error => Severity::Major,
                wl_text::Severity::Warning => Severity::Minor,
                wl_text::Severity::Info => Severity::Minor,
            };
            let line = v.line as u32;
            let quote = {
                let q = line_at(req.text, line);
                if q.is_empty() {
                    v.excerpt.clone()
                } else {
                    q
                }
            };
            Issue {
                id: format!("l0_{i}_{}", sanitize(&v.rule)),
                world_id: req.world_id.clone(),
                chapter_id: Some(req.chapter_id.clone()),
                code: format!("l0.{}", v.rule),
                issue_type: v.rule.clone(),
                severity,
                confidence: 1.0,
                evidence: vec![wl_core::Evidence {
                    source_id: req.chapter_id.clone(),
                    start_line: line,
                    end_line: line,
                    quote,
                }],
                conflicting_fact_ids: Vec::new(),
                explanation: v.detail.clone(),
                suggested_fix: String::new(),
                user_note: String::new(),
                status: IssueStatus::Open,
                layer: AuditLayer::L0,
                created_at: now(),
            }
        })
        .collect()
}

fn l1_issues(req: &AuditRequest<'_>) -> Vec<Issue> {
    let text = req.text;
    let mut out = Vec::new();
    let mut seq = 0usize;

    // L1-a：非活跃角色出现在正文（已死 / 失踪 / 封印）。
    for e in &req.state.entities {
        if e.status != wl_core::EntityStatus::Active && !e.name.is_empty() && text.contains(&e.name)
        {
            let line = first_line_with(text, &e.name);
            out.push(l1_issue(
                &mut seq,
                req,
                "l1.dead_character",
                "existence",
                Severity::Major,
                line,
                format!("角色「{}」状态为 {:?}，却在本章出现", e.name, e.status),
            ));
        }
    }

    // L1-b：伏笔超期未推进。
    for h in req.state.overdue_hooks(req.chapter_idx, OVERDUE_THRESHOLD) {
        let line = last_non_empty_line(text);
        out.push(l1_issue(
            &mut seq,
            req,
            "l1.hook_overdue",
            "hook",
            Severity::Minor,
            line,
            format!(
                "伏笔《{}》自第{}章后已 {} 章未推进（阈值 {}）",
                h.title,
                h.last_advanced_chapter,
                req.chapter_idx - h.last_advanced_chapter,
                OVERDUE_THRESHOLD
            ),
        ));
    }

    // L1-c：别名出现但正名从未出现（疑似称谓漂移）。
    for e in &req.state.entities {
        if e.name.is_empty() || text.contains(&e.name) {
            continue;
        }
        if let Some(alias) = e
            .aliases
            .iter()
            .find(|a| !a.is_empty() && text.contains(a.as_str()))
        {
            let line = first_line_with(text, alias);
            out.push(l1_issue(
                &mut seq,
                req,
                "l1.alias_unused",
                "naming",
                Severity::Minor,
                line,
                format!(
                    "实体「{}」的别名「{}」出现，但正名从未出现，疑似称谓漂移",
                    e.name, alias
                ),
            ));
        }
    }

    // L1-d：canon 关键词与本段正文直接矛盾（同段落同时出现正反词）。
    out.extend(canon_keyword_issues(req, &mut seq));

    out
}

/// canon 反义词表：只覆盖高频、低歧义的外貌词，宁缺毋滥。
const ANTONYM_PAIRS: &[(&str, &str)] = &[
    ("银白", "黑发"),
    ("黑发", "银白"),
    ("白发", "黑发"),
    ("黑发", "白发"),
    ("银发", "黑发"),
    ("黑发", "银发"),
    ("银白", "乌黑"),
    ("乌黑", "银白"),
];

fn canon_keyword_issues(req: &AuditRequest<'_>, seq: &mut usize) -> Vec<Issue> {
    let mut out = Vec::new();
    let paragraphs = paragraphs_with_lines(req.text);
    for f in req.state.facts.iter() {
        if f.fact_type != wl_core::FactType::Canon || f.object_text.trim().is_empty() {
            continue;
        }
        for (canon_word, opposite) in ANTONYM_PAIRS {
            if !f.object_text.contains(canon_word) {
                continue;
            }
            for (start_line, para) in &paragraphs {
                if para.contains(canon_word) && para.contains(opposite) {
                    let line = first_line_with_from(req.text, opposite, *start_line);
                    out.push(l1_issue(
                        seq,
                        req,
                        "l1.canon_keyword",
                        "canon_conflict",
                        Severity::Major,
                        line,
                        format!(
                            "canon 事实「{}={}」与正文同类描写「{}」在同一段落矛盾",
                            f.predicate, f.object_text, opposite
                        ),
                    ));
                    break; // 同一事实同一对反义词只报一次
                }
            }
        }
    }
    out
}

/// 以空行分段，返回 `(起始行号, 段落文本)`。
fn paragraphs_with_lines(text: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    let mut cur = String::new();
    let mut start = 0u32;
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                out.push((start, std::mem::take(&mut cur)));
            }
            continue;
        }
        if cur.is_empty() {
            start = (i + 1) as u32;
        } else {
            cur.push('\n');
        }
        cur.push_str(line);
    }
    if !cur.is_empty() {
        out.push((start, cur));
    }
    out
}

fn first_line_with_from(text: &str, needle: &str, from: u32) -> u32 {
    for (i, line) in text.lines().enumerate() {
        let line_no = (i + 1) as u32;
        if line_no >= from && line.contains(needle) {
            return line_no;
        }
    }
    from
}

#[allow(clippy::too_many_arguments)]
fn l1_issue(
    seq: &mut usize,
    req: &AuditRequest<'_>,
    code: &str,
    issue_type: &str,
    severity: Severity,
    line: u32,
    explanation: String,
) -> Issue {
    let quote = {
        let q = line_at(req.text, line);
        if q.is_empty() {
            req.text.lines().next().unwrap_or("").trim().to_string()
        } else {
            q
        }
    };
    let id = format!("{code}_{}", *seq);
    *seq += 1;
    Issue {
        id,
        world_id: req.world_id.clone(),
        chapter_id: Some(req.chapter_id.clone()),
        code: code.to_string(),
        issue_type: issue_type.to_string(),
        severity,
        confidence: 1.0,
        evidence: vec![wl_core::Evidence {
            source_id: req.chapter_id.clone(),
            start_line: line,
            end_line: line,
            quote,
        }],
        conflicting_fact_ids: Vec::new(),
        explanation,
        suggested_fix: String::new(),
        user_note: String::new(),
        status: IssueStatus::Open,
        layer: AuditLayer::L1,
        created_at: now(),
    }
}

/// 回归审查：上一轮的每条 issue.code 必须在本次 `checked` 或 `issues` 中出现。
fn regression_issues(
    req: &AuditRequest<'_>,
    drafts: &[IssueDraft],
    checked: &[String],
) -> Vec<Issue> {
    let mut out = Vec::new();
    for (i, prior) in req.prior_issues.iter().enumerate() {
        let covered =
            checked.iter().any(|c| c == &prior.code) || drafts.iter().any(|d| d.code == prior.code);
        if covered {
            continue;
        }
        out.push(Issue {
            id: format!("reg_{i}"),
            world_id: req.world_id.clone(),
            chapter_id: Some(req.chapter_id.clone()),
            code: "l2.regression_missing".into(),
            issue_type: "regression".into(),
            severity: Severity::Pending,
            confidence: 1.0,
            evidence: Vec::new(),
            conflicting_fact_ids: Vec::new(),
            explanation: format!(
                "上一轮问题 code「{}」本轮未被复查（checked 与 issues 均未出现），需逐条交代",
                prior.code
            ),
            suggested_fix: "在 Auditor 的 checked 里加入该维度，或明确标注 unavailable".into(),
            user_note: prior.user_note.clone(),
            status: IssueStatus::HumanPending,
            layer: AuditLayer::L2,
            created_at: now(),
        });
    }
    out
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
