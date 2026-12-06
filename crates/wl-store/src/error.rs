//! 存储层统一错误。
//!
//! 按 OWNERSHIP「错误分层」：`wl-store` 有自己的 `thiserror` 枚举，向下游（`src-tauri`）
//! 用 `#[from]` 汇聚。领域语义错误（`wl_core::StateError`）原样透传，不在存储层改写——
//! 存储层只负责“存/取”，不做状态语义决策。

use wl_core::StateError;

/// wl-store 的错误类型。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite 驱动层错误（约束冲突、锁超时等）。
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// JSON 列序列化/反序列化失败。
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),

    /// 状态层错误（例如快照恢复时的 hash / 章号校验失败）。
    #[error("state: {0}")]
    State(#[from] StateError),

    /// 文件系统错误（建库目录失败等）。
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    /// `Db` 内部互斥锁被污染（持锁线程 panic）。
    #[error("database mutex poisoned")]
    Poisoned,
}
