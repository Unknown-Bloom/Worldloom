//! # wl-agents · 织界 Agent 层
//!
//! 11 类 Agent 的纯函数与 LLM 编排：Architect / Casting / Showrunner / Actor /
//! Arbiter / Writer / Critic / Auditor / Advocate / Judge / Archivist，外加四层稽核
//! 与导入管线（抽取 / 对齐 / 基线）。
//!
//! **边界铁律**（见 `docs/OWNERSHIP.md`）：
//! - 本 crate 只依赖 `wl-core` / `wl-llm` / `wl-text`，**不碰数据库、不依赖 `wl-store`**；
//! - 只做纯函数与编排，**不写 tick 循环**、不落库、不直接改 canon；
//! - 引擎循环由集成方实现（见 `docs/ENGINE_SPEC.md` 的一拍顺序）。
//!
//! 名称 → id 的解析全部在 [`ids`]；模型输出一律先过 [`wl_llm::contract`] 再映射成
//! `wl_core` 的强类型（[`archivist::delta_from_draft`]、[`build_baseline`]）。

#![forbid(unsafe_code)]

pub mod agents;
pub mod archivist;
pub mod audit;
pub mod baseline;
pub mod ctx;
pub mod delegate;
pub mod fixtures;
pub mod ids;
pub mod import;
pub mod judge;
pub mod prompts;
pub mod schema;
pub mod tools;
pub mod types;

mod text_util;

pub use agents::{
    actor, advocate, arbiter, architect, archivist, archivist_delta, auditor, casting, critic,
    producer, producer_review, resolve_architect_ids, showrunner, worldsmith, writer,
};
pub use archivist::{
    delta_from_draft, parse_entity_kind, parse_fact_type, parse_origin, parse_status,
};
pub use audit::{audit, AuditRequest};
pub use baseline::{build_baseline, build_baseline_scoped, resolve_seed_entities, world_scope};
pub use ctx::{AgentCtx, AgentObserver, AgentProfile, AgentProfiles, AgentTrace};
pub use delegate::{
    dispatch_note, looks_like_command, normalize_suggestion, normalize_suggestions, pick_auto,
    reply_needs_confirmation, TaskKind,
};
pub use fixtures::mock_fixtures;
pub use import::{
    batch_chapters, extract_batch, extract_batch_in_session, plan_import, reconcile, split_chapters,
    ExtractTranscript, DEFAULT_TRANSCRIPT_CHARS,
};
pub use judge::{judge, GateInput};
pub use text_util::line_number;
pub use tools::{
    run_tool_loop, with_heartbeat, AgentToolbox, TextWindow, ToolEvent, ToolLoopOutput,
    ToolObserver, ToolOutcome,
};
pub use types::*;

/// Agent 层统一错误。
///
/// 分层原则（OWNERSHIP 接口纪律 2）：底层用各 crate 自己的 `thiserror` 枚举，
/// 这里用一个枚举汇聚，供引擎 / 上层决定重试或挂起。
#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    /// 底层模型 / 网络 / 鉴权错误（透传 `wl-llm`）。
    #[error("llm error: {0}")]
    Llm(#[from] wl_llm::LlmError),

    /// JSON Schema 违约（自愈后仍不满足）。
    #[error("schema violation: {0}")]
    Schema(String),

    /// 模型输出非法或无法映射为强类型。
    #[error("invalid model output: {0}")]
    InvalidOutput(String),

    /// 引用了不存在的实体 / 伏笔。
    #[error("missing entity reference: {0}")]
    MissingEntity(String),

    /// Delta 不合法（基线/映射阶段发现问题）。
    #[error("bad delta: {0}")]
    BadDelta(String),
}

/// 供 `src-tauri` 等上层统一使用的错误别名（历史上叫 `EngineError`）。
pub type EngineError = AgentError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_number_starts_at_one() {
        assert_eq!(line_number("a\nb\nc"), "1|a\n2|b\n3|c");
    }

    #[test]
    fn error_display_is_readable() {
        let e = AgentError::MissingEntity("char_x".into());
        assert!(e.to_string().contains("char_x"));
        // 别名与本体同型
        let _: EngineError = e;
    }
}
