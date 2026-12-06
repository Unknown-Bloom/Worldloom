//! 应用设置仓储（全局键值）。
//!
//! `settings` 是**全局**表（无 `world_id`），不随删除世界清除。`encrypted` 列保留
//! 加密标记：v1 明文存 SQLite，打包阶段接入 Android Keystore 后再置 1。

use crate::db::Db;
use crate::error::StoreError;
use rusqlite::{params, OptionalExtension};

impl Db {
    /// 读取设置值。
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.conn()?;
        Ok(conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
    }

    /// 写入/覆盖设置值。`encrypted` 默认 0（明文）。
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO settings (key, value, encrypted) VALUES (?1, ?2, 0)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
