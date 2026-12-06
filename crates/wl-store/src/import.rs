//! 导入任务与手稿章节仓储。
//!
//! `import_jobs` 记录五阶段管线进度，`cursor` 为已处理章号，支持中断续跑。
//! `manuscript_chapters` 存“切章后、尚未抽取”的原始手稿；`save_manuscript_chapters`
//! 采用覆盖语义（同 world 全量替换），因为一次导入/增量导入总是提供该 world 的完整章集。

use crate::db::Db;
use crate::error::StoreError;
use crate::types::ImportJob;
use rusqlite::{params, OptionalExtension, Row};

fn row_to_job(row: &Row<'_>) -> rusqlite::Result<ImportJob> {
    Ok(ImportJob {
        id: row.get(0)?,
        world_id: row.get(1)?,
        manuscript_id: row.get(2)?,
        stage: row.get(3)?,
        progress: row.get(4)?,
        cursor: row.get(5)?,
        cost_cny: row.get(6)?,
        error: row.get(7)?,
        started_at: row.get(8)?,
        finished_at: row.get(9)?,
    })
}

impl Db {
    /// 保存（或覆盖）导入任务进度。
    pub fn save_import_job(&self, job: &ImportJob) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO import_jobs
               (id,world_id,manuscript_id,stage,progress,cursor,cost_cny,error,started_at,finished_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(id) DO UPDATE SET
               stage = excluded.stage,
               progress = excluded.progress,
               cursor = excluded.cursor,
               cost_cny = excluded.cost_cny,
               error = excluded.error,
               finished_at = excluded.finished_at",
            params![
                job.id,
                job.world_id,
                job.manuscript_id,
                job.stage,
                job.progress,
                job.cursor,
                job.cost_cny,
                job.error,
                job.started_at,
                job.finished_at,
            ],
        )?;
        Ok(())
    }

    /// 按 id 取导入任务。
    pub fn get_import_job(&self, id: &str) -> Result<Option<ImportJob>, StoreError> {
        let conn = self.conn()?;
        Ok(conn
            .query_row(
                "SELECT id,world_id,manuscript_id,stage,progress,cursor,cost_cny,error,started_at,finished_at
                   FROM import_jobs WHERE id = ?1",
                params![id],
                row_to_job,
            )
            .optional()?)
    }

    /// 覆盖保存某世界的手稿章节。入参 `(idx, title, body, word_count)`。
    pub fn save_manuscript_chapters(
        &self,
        world_id: &str,
        chapters: &[(i32, String, String, usize)],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM manuscript_chapters WHERE world_id = ?1",
            params![world_id],
        )?;
        for (idx, title, body, wc) in chapters {
            let id = format!("mch_{world_id}_{idx}");
            tx.execute(
                "INSERT INTO manuscript_chapters (id,world_id,idx,title,body,word_count)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![id, world_id, idx, title, body, *wc as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 读取某世界的手稿章节，按章号升序。
    pub fn load_manuscript_chapters(
        &self,
        world_id: &str,
    ) -> Result<Vec<(i32, String, String, usize)>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT idx,title,body,word_count FROM manuscript_chapters
               WHERE world_id = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map(params![world_id], |row| {
            let idx: i32 = row.get(0)?;
            let title: String = row.get(1)?;
            let body: String = row.get(2)?;
            let wc: i64 = row.get(3)?;
            Ok((idx, title, body, wc as usize))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
