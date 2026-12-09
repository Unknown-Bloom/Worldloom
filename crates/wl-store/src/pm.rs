//! 产品经理（Producer）对话仓储。
//!
//! 只存消息本身，不存模型思考过程；`suggestions` 是结构化下一步选项的 JSON，
//! 前端直接渲染成按钮。清空世界时一并删除。

use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::StoreError;
use crate::util;
use rusqlite::{params, Row};

/// 一条产品经理对话消息。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PmMessage {
    pub id: String,
    pub world_id: String,
    /// `user` / `assistant`。
    pub role: String,
    pub content: String,
    /// `ProducerSuggestion[]` 的 JSON；用户消息为空数组。
    pub suggestions: serde_json::Value,
    pub created_at: String,
}

fn row_to_message(row: &Row<'_>) -> rusqlite::Result<PmMessage> {
    Ok(PmMessage {
        id: row.get(0)?,
        world_id: row.get(1)?,
        role: row.get(2)?,
        content: row.get(3)?,
        suggestions: util::parse_json(row.get(4)?)?,
        created_at: row.get(5)?,
    })
}

impl Db {
    /// 追加一条消息。
    pub fn insert_pm_message(&self, m: &PmMessage) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO pm_messages (id,world_id,role,content,suggestions,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                m.id,
                m.world_id,
                m.role,
                m.content,
                util::json_str(&m.suggestions)?,
                m.created_at,
            ],
        )?;
        Ok(())
    }

    /// 读最近 `limit` 条消息，按时间正序返回（方便直接渲染对话）。
    pub fn list_pm_messages(
        &self,
        world_id: &str,
        limit: usize,
    ) -> Result<Vec<PmMessage>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id,world_id,role,content,suggestions,created_at
               FROM pm_messages WHERE world_id = ?1
               ORDER BY created_at DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![world_id, limit as i64], row_to_message)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        out.reverse();
        Ok(out)
    }

    /// 清空某世界的对话。
    pub fn clear_pm_messages(&self, world_id: &str) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM pm_messages WHERE world_id = ?1",
            params![world_id],
        )?;
        Ok(())
    }
}
