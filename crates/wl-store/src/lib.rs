//! # wl-store
//!
//! 「织界 / Worldloom」存储层：SQLite（rusqlite `bundled`）迁移、仓储、FTS5、
//! 快照持久化。
//!
//! 职责边界（ARCHITECTURE §2）：只做“存/取”与序列化，**不做状态语义决策**。
//! `apply_delta` / `validate_state` / `make_snapshot` 等仍归 `wl-core`；本 crate 负责把
//! `WorldState` / `Snapshot` / `Chapter` / `Issue` 等落库并原样读回。
//!
//! 三个设计取舍（反直觉但正确，故写明理由）：
//!
//! 1. **`save_state` 全量替换**：单事务内删掉该世界的 6 张状态表再批量插入。
//!    手机规模（万级行）下，全量替换比增量 diff 更不易错，且与 `apply_delta` 的
//!    “整状态原子提交”语义天然一致——上层永远只提交一个完整 `WorldState`。
//! 2. **快照用 JSON TEXT 而非 BLOB**：可直接用 `sqlite3` 打开排查，`state_hash`
//!    单独列做冗余校验（`restore_snapshot` 会重算比对）。
//! 3. **删除世界显式逐表删**：不依赖外键级联，Android 上行为更可控、可审计。
//!
//! 序列化约定：`wl-core` 类型保持默认 `snake_case`，DB 列显式映射；本 crate 自有的
//! `AgentRun` / `StyleProfile` / `ImportJob` / `WorldStats` 用 `camelCase`（直出前端）。

mod chapter;
mod db;
mod error;
mod fts;
mod import;
mod issue;
mod migrations;
mod pm;
mod run;
mod settings;
mod state;
mod stats;
mod style;
mod types;
mod util;
mod world;

pub use db::Db;
pub use error::StoreError;
pub use pm::PmMessage;
pub use types::{AgentRun, ImportJob, StyleProfile, WorldStats};
