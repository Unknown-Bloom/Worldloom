//! `Db` 句柄：连接初始化、WAL/外键、迁移入口。
//!
//! 并发模型：`Arc<Mutex<Connection>>`。`rusqlite::Connection` 是 `Send` 但非 `Sync`，
//! 用互斥锁把它包成可在线程间共享的 `Db`（Tauri `State<Db>` 要求 `Send + Sync`）。
//! 业务是单进程、单库，串行化访问完全够用；跨线程并发靠 WAL 提升读吞吐。

use crate::error::StoreError;
use crate::migrations::MIGRATIONS;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// 世界书数据库句柄。`Clone` 只是 `Arc` 计数增加，可自由传给多个命令/任务。
#[derive(Clone)]
pub struct Db {
    inner: Arc<Mutex<Connection>>,
}

impl Db {
    /// 打开（或创建）磁盘数据库文件。
    ///
    /// - 自动创建父目录（首次启动 `app_data_dir` 可能不存在）。
    /// - `journal_mode = WAL`、`foreign_keys = ON`、5s busy timeout。
    ///
    /// 注意：本方法**不自动迁移**，调用方应在打开后显式 `migrate()`，以便区分
    /// “建库失败”与“迁移失败”，也符合 `PRAGMA user_version` 的显式语义。
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_URI,
        )?;
        Self::init(conn)
    }

    /// 打开进程内内存库，测试专用。
    pub fn open_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(Duration::from_millis(5_000))?;
        // WAL：读写并发更好、崩溃恢复更稳。内存库会忽略该设置并返回 "memory"，
        // 因此这里容忍返回值差异，只关心不 panic。
        let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0));
        Ok(Self {
            inner: Arc::new(Mutex::new(conn)),
        })
    }

    /// 执行未应用的迁移。可重复调用：`user_version >= MIGRATIONS.len()` 时直接返回。
    ///
    /// 每条迁移在**独立事务**内执行并同时推进 `user_version`，失败即回滚该条。
    pub fn migrate(&self) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate() {
            let target = i as i64 + 1;
            if target <= version {
                continue;
            }
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", target)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// 取连接锁。锁被污染（持锁线程 panic）时返回 `Poisoned`，不 panic。
    pub(crate) fn conn(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.inner.lock().map_err(|_| StoreError::Poisoned)
    }
}
