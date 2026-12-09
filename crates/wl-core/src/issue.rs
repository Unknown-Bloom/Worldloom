//! 稽核问题（Issue）：UI / store / agents 共用。
//!
//! 这些类型放在 `wl-core` 而不是 `wl-agents`，是因为前端问题清单、`wl-store` 持久化、
//! agents 产出三处都要引用同一份定义（OWNERSHIP「公共类型只从 wl-core 出」）。

use serde::{Deserialize, Serialize};

/// 严重度。`Pending` 用于尚未分级的暂存态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Blocker,
    Major,
    Minor,
    Pending,
}

/// 问题处理状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueStatus {
    Open,
    AutoFixed,
    HumanPending,
    Dismissed,
    Resolved,
}

/// 稽核层级：L0 文本 Lint / L1 结构 Lint / L2 语义稽核 / L3 确定性门 / 全量体检。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditLayer {
    L0,
    L1,
    L2,
    L3,
    Checkup,
}

/// 逐字引文证据。`start_line` / `end_line` 为 1 基行号，`quote` 必须与正文逐字一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub source_id: String,
    pub start_line: u32,
    pub end_line: u32,
    pub quote: String,
}

/// 一条稽核问题。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub id: String,
    pub world_id: String,
    pub chapter_id: Option<String>,
    /// 稳定标识，用于跨轮回归审查（同一类问题每轮 code 相同）。
    pub code: String,
    pub issue_type: String,
    pub severity: Severity,
    pub confidence: f32,
    pub evidence: Vec<Evidence>,
    pub conflicting_fact_ids: Vec<String>,
    pub explanation: String,
    pub suggested_fix: String,
    /// 用户对这条问题的意见 / 判断。空串表示没写过。
    #[serde(default)]
    pub user_note: String,
    pub status: IssueStatus,
    pub layer: AuditLayer,
    pub created_at: String,
}
