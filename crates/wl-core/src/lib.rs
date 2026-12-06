//! # wl-core
//!
//! 「织界 / Worldloom」的领域模型与状态层。
//!
//! 本 crate 是整个系统的地基：它只定义**纯数据**与**纯函数**，不做 IO、不 async、
//! 不依赖任何其它内部 crate。所有其它 crate（`wl-store` / `wl-agents` / `wl-llm` /
//! `wl-text` / `wl-ingest` / `worldloom-cli` / `src-tauri`）都从这里的公共类型出发。
//!
//! 核心契约见 `docs/ARCHITECTURE.md`。四条铁律的落地：
//!
//! 1. **事实时序化**：`Fact` 有 `valid_from/valid_until`，写入即失效旧值，历史可回溯。
//! 2. **原子 delta**：`apply_delta` 只接受 `chapter == last_applied + 1`，全量校验，
//!    失败整体回滚（在 clone 上构建）。
//! 3. **伏笔状态机**：`Hook` 五态，`defer` 不算进展（不更新 `last_advanced_chapter`）。
//! 4. **设定可回溯**：`SettingChange` 四态审批 + `settings_at_chapter`。
//!
//! 快照用 `state_hash = blake3(canonical_json)`，与数组插入顺序无关。

mod delta;
mod error;
mod issue;
mod model;
mod state;
mod util;

pub use delta::*;
pub use error::*;
pub use issue::*;
pub use model::*;
pub use state::*;
