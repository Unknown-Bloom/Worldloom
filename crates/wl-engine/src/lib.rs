//! 织界引擎：把 Agent、状态层、存储层串成一拍。
//!
//! - [`engine`]：tick 调度、重写循环、落库；
//! - [`context`]：上下文装配（BM25 + 图扩展 + 整条打包）；
//! - [`import`]：导入编排（分批抽取 → 对齐 → 基线化）；
//! - [`events`]：引擎事件（Tauri / CLI 各自消费）。

pub mod budget;
pub mod context;
pub mod engine;
pub mod events;
pub mod expand;
pub mod import;
pub mod map;
pub mod rewrite;
pub mod thoughts;

pub use engine::{
    audit_latest, namespace_issues, run, AuditReportLite, Autonomy, EngineDeps, EngineError,
    EngineLimits, RunOptions, RunReport,
};
pub use events::{EngineEvent, EventSink, NoopSink};
pub use expand::{expand_world, merge_expansion, ExpandOptions, ExpandReport};
pub use import::{run_import, ImportChapter, ImportOptions, ImportReport};
pub use rewrite::{rewrite_chapter, RewriteOptions, RewriteReport};
pub use thoughts::ThoughtRelay;
