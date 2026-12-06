//! 世界统计聚合。
//!
//! 全部走 `COUNT` / `SUM` 聚合，避免把大表拉进 Rust 再计数。`facts` 统计包含历史
//! （已失效）事实总数——它反映“世界积累的知识量”，与 `active_facts` 的语义不同。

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
            "SELECT COUNT(*) FROM facts WHERE world_id = ?1",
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
