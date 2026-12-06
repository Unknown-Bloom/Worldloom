//! 状态层错误与不变量违反。

use crate::model::HookStatus;
use serde::{Deserialize, Serialize};

/// 一条不变量违反。`code` 形如 `INV-09`，稳定可检索。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvariantViolation {
    pub code: String,
    pub detail: String,
}

impl InvariantViolation {
    pub(crate) fn new(code: &str, detail: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            detail: detail.into(),
        }
    }
}

/// 状态层统一错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// 跳章：请求的章号大于 `last_applied + 1`。必须先补齐前一章。
    #[error("state projection gap: last applied chapter {last}, requested {requested}")]
    ProjectionGap { last: i32, requested: i32 },

    /// 章号已应用或倒退：`delta.chapter <= last_applied`。
    /// 重写第 N 章的做法是回到第 N-1 章快照重放，而不是原地重放（无 allow_reapply）。
    #[error("chapter {0} already applied; rewind to the previous snapshot and replay")]
    ChapterAlreadyApplied(i32),

    /// 世界 id 不匹配（快照恢复时）。
    #[error("world id mismatch")]
    WorldMismatch,

    /// 应用后全量校验失败。`base` 保持不变。
    #[error("invalid state: {0:?}")]
    Invalid(Vec<InvariantViolation>),

    /// 试图覆盖被锁定（canon）的事实。
    #[error("locked fact conflict on ({subject}, {predicate})")]
    LockedFact { subject: String, predicate: String },

    /// 非法的伏笔状态迁移（终态不可再动）。
    #[error("illegal hook transition for {id}: {from:?} -> {to:?}")]
    IllegalHookTransition {
        id: String,
        from: HookStatus,
        to: HookStatus,
    },

    /// 引用的实体 / 伏笔不存在。
    #[error("missing entity or reference: {0}")]
    MissingEntity(String),

    /// 伏笔 `depends_on` 成环。
    #[error("hook dependency cycle: {0}")]
    HookCycle(String),

    /// 快照一致性损坏（hash 或章节号不匹配）。
    #[error("snapshot hash or chapter mismatch")]
    SnapshotHashMismatch,

    /// 序列化错误。
    #[error("serde error: {0}")]
    Serde(String),
}

impl From<serde_json::Error> for StateError {
    fn from(e: serde_json::Error) -> Self {
        StateError::Serde(e.to_string())
    }
}
