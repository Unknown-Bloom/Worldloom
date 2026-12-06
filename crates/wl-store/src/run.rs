//! Agent 运行记录与计费仓储。
//!
//! 每次 LLM 调用落一行 `agent_runs`；`cost_total` 聚合某世界花费。token/latency 用
//! SQLite INTEGER（i64）存，读出再收窄到 `u32`/`u64`——单次调用远达不到 i64 上限。

use crate::db::Db;
use crate::error::StoreError;
use crate::types::AgentRun;
use rusqlite::{params, Row};

fn row_to_run(row: &Row<'_>) -> rusqlite::Result<AgentRun> {
    Ok(AgentRun {
        id: row.get(0)?,
        world_id: row.get(1)?,
        chapter_id: row.get(2)?,
        role: row.get(3)?,
        model: row.get(4)?,
        provider: row.get(5)?,
        prompt_tokens: row.get::<_, i64>(6)? as u32,
        completion_tokens: row.get::<_, i64>(7)? as u32,
        cost_cny: row.get(8)?,
        latency_ms: row.get::<_, i64>(9)? as u64,
        correction_layer: row.get::<_, i64>(10)? as u32,
        status: row.get(11)?,
        error: row.get(12)?,
        created_at: row.get(13)?,
    })
}

const SELECT_COLS: &str = "id,world_id,chapter_id,role,model,provider,prompt_tokens,\
completion_tokens,cost_cny,latency_ms,correction_layer,status,error,created_at";

impl Db {
    /// 写入一条运行记录（同 id 覆盖）。
    pub fn log_run(&self, run: &AgentRun) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO agent_runs
               (id,world_id,chapter_id,role,model,provider,prompt_tokens,completion_tokens,
                cost_cny,latency_ms,correction_layer,status,error,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(id) DO UPDATE SET
               prompt_tokens = excluded.prompt_tokens,
               completion_tokens = excluded.completion_tokens,
               cost_cny = excluded.cost_cny,
               latency_ms = excluded.latency_ms,
               correction_layer = excluded.correction_layer,
               status = excluded.status,
               error = excluded.error",
            params![
                run.id,
                run.world_id,
                run.chapter_id,
                run.role,
                run.model,
                run.provider,
                i64::from(run.prompt_tokens),
                i64::from(run.completion_tokens),
                run.cost_cny,
                run.latency_ms as i64,
                i64::from(run.correction_layer),
                run.status,
                run.error,
                run.created_at,
            ],
        )?;
        Ok(())
    }

    /// 列出最近 `limit` 条运行记录（按创建时间、id 倒序）。
    pub fn list_runs(&self, world_id: &str, limit: usize) -> Result<Vec<AgentRun>, StoreError> {
        let conn = self.conn()?;
        let sql = format!(
            "SELECT {SELECT_COLS} FROM agent_runs WHERE world_id = ?1
               ORDER BY created_at DESC, id DESC LIMIT ?2"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![world_id, limit as i64], row_to_run)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 某世界累计花费（元）。无记录返回 0。
    pub fn cost_total(&self, world_id: &str) -> Result<f64, StoreError> {
        let conn = self.conn()?;
        let total: f64 = conn.query_row(
            "SELECT COALESCE(SUM(cost_cny), 0.0) FROM agent_runs WHERE world_id = ?1",
            params![world_id],
            |r| r.get(0),
        )?;
        Ok(total)
    }
}
