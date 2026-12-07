//! 章节仓储。
//!
//! `chapters` 唯一约束 `(world_id, idx)`：同一世界同一章号只有一条，重复插入直接报错
//! （由 SQLite 约束兜底，不在存储层做额外检查）。正文与元信息同表，`list_chapter_metas`
//! 用 `''` 代正文列，避免把整章正文拉进内存（移动端列表页只展示标题/字数）。

use crate::db::Db;
use crate::error::StoreError;
use crate::util;
use rusqlite::{params, OptionalExtension, Row};
use wl_core::Chapter;

const SELECT_COLS: &str =
    "id,world_id,idx,title,outline,body_md,word_count,content_hash,status,origin,created_at";

fn row_to_chapter(row: &Row<'_>) -> rusqlite::Result<Chapter> {
    Ok(Chapter {
        id: row.get(0)?,
        world_id: row.get(1)?,
        idx: row.get(2)?,
        title: row.get(3)?,
        outline: util::parse_json(row.get(4)?)?,
        body_md: row.get(5)?,
        word_count: row.get(6)?,
        content_hash: row.get(7)?,
        status: util::parse_enum(row.get(8)?)?,
        origin: util::parse_enum(row.get(9)?)?,
        created_at: row.get(10)?,
    })
}

impl Db {
    /// 插入一章。`(world_id, idx)` 冲突时由 SQLite 返回唯一约束错误。
    /// 写入章节。同一 `(world_id, idx)` 重复写入即覆盖。
    ///
    /// 断点续跑时这一章可能已经落过库（比如章节写进去了、随后的状态保存失败），
    /// 再跑一次必须能原地重写，而不是撞 `UNIQUE(world_id, idx)` 卡死整个任务。
    pub fn insert_chapter(&self, ch: &Chapter) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO chapters
               (id,world_id,idx,title,outline,body_md,word_count,content_hash,status,origin,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(world_id, idx) DO UPDATE SET
               title = excluded.title,
               outline = excluded.outline,
               body_md = excluded.body_md,
               word_count = excluded.word_count,
               content_hash = excluded.content_hash,
               status = excluded.status,
               origin = excluded.origin",
            params![
                ch.id,
                ch.world_id,
                ch.idx,
                ch.title,
                util::json_str(&ch.outline)?,
                ch.body_md,
                ch.word_count,
                ch.content_hash,
                util::enum_str(&ch.status)?,
                util::enum_str(&ch.origin)?,
                ch.created_at,
            ],
        )?;
        Ok(())
    }

    /// 更新正文相关字段（手改 / 重写后调用）。
    pub fn update_chapter_body(
        &self,
        id: &str,
        title: &str,
        body: &str,
        word_count: i32,
        hash: &str,
    ) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE chapters SET title = ?1, body_md = ?2, word_count = ?3, content_hash = ?4
               WHERE id = ?5",
            params![title, body, word_count, hash, id],
        )?;
        Ok(())
    }

    /// 按 id 取整章（含正文）。
    pub fn get_chapter(&self, id: &str) -> Result<Option<Chapter>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("SELECT {SELECT_COLS} FROM chapters WHERE id = ?1");
        Ok(conn
            .query_row(&sql, params![id], row_to_chapter)
            .optional()?)
    }

    /// 按 `(world_id, idx)` 取整章。
    pub fn get_chapter_by_idx(
        &self,
        world_id: &str,
        idx: i32,
    ) -> Result<Option<Chapter>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("SELECT {SELECT_COLS} FROM chapters WHERE world_id = ?1 AND idx = ?2");
        Ok(conn
            .query_row(&sql, params![world_id, idx], row_to_chapter)
            .optional()?)
    }

    /// 列出某世界全部章节（含正文），按章号升序。
    pub fn list_chapters(&self, world_id: &str) -> Result<Vec<Chapter>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("SELECT {SELECT_COLS} FROM chapters WHERE world_id = ?1 ORDER BY idx");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![world_id], row_to_chapter)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 列出章节元信息：正文列以 `''` 占位（不回传正文，省内存）。
    pub fn list_chapter_metas(&self, world_id: &str) -> Result<Vec<Chapter>, StoreError> {
        let conn = self.conn()?;
        let sql = "SELECT id,world_id,idx,title,outline,'' AS body_md,word_count,content_hash,status,origin,created_at
                     FROM chapters WHERE world_id = ?1 ORDER BY idx";
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params![world_id], row_to_chapter)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 下一个可用的章号：`max(idx) + 1`，空世界为 1。
    pub fn next_chapter_idx(&self, world_id: &str) -> Result<i32, StoreError> {
        let conn = self.conn()?;
        let max: Option<i32> = conn.query_row(
            "SELECT MAX(idx) FROM chapters WHERE world_id = ?1",
            params![world_id],
            |r| r.get(0),
        )?;
        Ok(max.unwrap_or(0) + 1)
    }
}
