//! 文风指纹仓储。
//!
//! 一个世界可有多份指纹（不同来源/时间），`load_style` 取最新一份。`metrics` 为任意
//! JSON 结构，原样存取，存储层不解释。

use crate::db::Db;
use crate::error::StoreError;
use crate::types::StyleProfile;
use crate::util;
use rusqlite::{params, OptionalExtension, Row};

fn row_to_style(row: &Row<'_>) -> rusqlite::Result<StyleProfile> {
    Ok(StyleProfile {
        id: row.get(0)?,
        world_id: row.get(1)?,
        source: row.get(2)?,
        metrics: util::parse_json(row.get(3)?)?,
        sample_text: row.get(4)?,
        created_at: row.get(5)?,
    })
}

impl Db {
    /// 保存（或覆盖）一份文风指纹。
    pub fn save_style(&self, p: &StyleProfile) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO style_profiles (id,world_id,source,metrics_json,sample_text,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET
               source = excluded.source,
               metrics_json = excluded.metrics_json,
               sample_text = excluded.sample_text,
               created_at = excluded.created_at",
            params![
                p.id,
                p.world_id,
                p.source,
                util::json_str(&p.metrics)?,
                p.sample_text,
                p.created_at,
            ],
        )?;
        Ok(())
    }

    /// 取某世界最新一份文风指纹。
    pub fn load_style(&self, world_id: &str) -> Result<Option<StyleProfile>, StoreError> {
        let conn = self.conn()?;
        Ok(conn
            .query_row(
                "SELECT id,world_id,source,metrics_json,sample_text,created_at
                   FROM style_profiles WHERE world_id = ?1
                   ORDER BY created_at DESC, id DESC LIMIT 1",
                params![world_id],
                row_to_style,
            )
            .optional()?)
    }
}
