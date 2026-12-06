//! 世界统计聚合。
//!
//! 全部走 `COUNT` / `SUM` 聚合，避免把大表拉进 Rust 再计数。
//!
//! `facts` 只数**当前成立**的事实（`valid_until_chapter IS NULL`）：它紧挨着事实列表显示，
//! 若把已失效的历史算进去，数字会和下面列出的条目对不上，用户只会认为统计坏了。
//! 需要“世界累计积累了多少知识”时，另开字段，别复用这个口径。

use crate::db::Db;
use crate::error::StoreError;
use crate::types::WorldStats;
use rusqlite::params;

fn scalar_i64(conn: &rusqlite::Connection, sql: &str, world_id: &str) -> Result<i64, StoreError> {
    Ok(conn.query_row(sql, params![world_id], |r| r.get(0))?)
}

impl Db {
    /// 汇总某世界的规模指标与累计花费。
    pub fn stats(&self, world_id: &str) -> Result<WorldStats, StoreError> {
        let conn = self.conn()?;
        let entities = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM entities WHERE world_id = ?1",
            world_id,
        )?;
        let facts = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM facts WHERE world_id = ?1 AND valid_until_chapter IS NULL",
            world_id,
        )?;
        let hooks = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM hooks WHERE world_id = ?1",
            world_id,
        )?;
        let chapters = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM chapters WHERE world_id = ?1",
            world_id,
        )?;
        let issues = scalar_i64(
            &conn,
            "SELECT COUNT(*) FROM issues WHERE world_id = ?1",
            world_id,
        )?;
        let words = scalar_i64(
            &conn,
            "SELECT COALESCE(SUM(word_count), 0) FROM chapters WHERE world_id = ?1",
            world_id,
        )?;
        let cost_cny: f64 = conn.query_row(
            "SELECT COALESCE(SUM(cost_cny), 0.0) FROM agent_runs WHERE world_id = ?1",
            params![world_id],
            |r| r.get(0),
        )?;
        Ok(WorldStats {
            entities,
            facts,
            hooks,
            chapters,
            issues,
            words,
            cost_cny,
        })
    }
}
