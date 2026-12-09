//! 世界（书架条目）仓储。
//!
//! `worlds` 表多存一列 `last_applied_chapter`（`World` 结构体本身没有这个字段）：
//! 它是状态层的“已应用末章”，`load_state` 从这里读，`save_state` 在这里写。
//! 选它而非 `max(chapter_summaries.chapter)` 推导，是因为状态可以在无摘要时推进
//! （摘要由 Archivist 抽取，可能缺失），列值才是权威。

use crate::db::Db;
use crate::error::StoreError;
use crate::util;
use rusqlite::{params, OptionalExtension, Row};
use wl_core::World;

fn row_to_world(row: &Row<'_>) -> rusqlite::Result<World> {
    Ok(World {
        id: row.get(0)?,
        title: row.get(1)?,
        premise: row.get(2)?,
        genre: row.get(3)?,
        tags: util::parse_json(row.get(9)?)?,
        tone: row.get(4)?,
        entry_mode: util::parse_enum(row.get(5)?)?,
        canon_rules: util::parse_json(row.get(6)?)?,
        config: util::parse_json(row.get(7)?)?,
        created_at: row.get(8)?,
    })
}

const SELECT_WORLD: &str =
    "SELECT id,title,premise,genre,tone,entry_mode,canon_rules,config,created_at,tags FROM worlds";

impl Db {
    /// 新建世界。`last_applied_chapter` 初始化为 0（空状态）。
    pub fn create_world(&self, w: &World) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO worlds
               (id,title,premise,genre,tone,entry_mode,canon_rules,config,created_at,updated_at,last_applied_chapter,tags)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,0,?10)",
            params![
                w.id,
                w.title,
                w.premise,
                w.genre,
                w.tone,
                util::enum_str(&w.entry_mode)?,
                util::json_str(&w.canon_rules)?,
                util::json_str(&w.config)?,
                w.created_at,
                util::json_str(&w.tags)?,
            ],
        )?;
        Ok(())
    }

    /// 列出全部世界（按创建时间、id 稳定排序）。
    pub fn list_worlds(&self) -> Result<Vec<World>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("{SELECT_WORLD} ORDER BY created_at, id");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_world)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 按 id 取世界。
    pub fn get_world(&self, id: &str) -> Result<Option<World>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("{SELECT_WORLD} WHERE id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_world).optional()?)
    }

    /// 覆写世界的展示元信息（书名 / 前提 / 类型 / 标签 / 基调）。
    ///
    /// 导入规划完成后由宿主调用：Agent 从稿子里总结出的书名与标签要落在这里，
    /// 而不是塞进 `config` —— 书架与详情页都直接读这些列。
    pub fn update_world_meta(&self, w: &World) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE worlds
             SET title = ?1, premise = ?2, genre = ?3, tone = ?4, tags = ?5,
                 entry_mode = ?6, updated_at = ?7
             WHERE id = ?8",
            params![
                w.title,
                w.premise,
                w.genre,
                w.tone,
                util::json_str(&w.tags)?,
                util::enum_str(&w.entry_mode)?,
                util::now_rfc3339(),
                w.id,
            ],
        )?;
        Ok(())
    }

    /// 覆写世界的 `config`（合并由调用方负责）。
    ///
    /// 目前只有一个用途：存上一次 Showrunner 给出的节拍。一拍可能因为闸门、
    /// 预算或错误停在半路，此时还没有章节可以反推节拍，控制台只能靠这份记录
    /// 说明「下一拍要写什么」。
    pub fn update_world_config(
        &self,
        world_id: &str,
        config: &serde_json::Value,
    ) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE worlds SET config = ?1, updated_at = ?2 WHERE id = ?3",
            params![util::json_str(config)?, util::now_rfc3339(), world_id],
        )?;
        Ok(())
    }

    /// 删除世界，**显式逐表清理**该 world 的所有行，最后删 `worlds` 本体。
    ///
    /// 不依赖外键 `ON DELETE CASCADE`：Android 上行为更可控（不受 `foreign_keys`
    /// pragma 状态影响），且删除范围一目了然、便于审计。`settings` 是全局键值表，不删。
    pub fn delete_world(&self, id: &str) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        const CHILD_TABLES: &[&str] = &[
            "entities",
            "relations",
            "facts",
            "hooks",
            "chapter_summaries",
            "chapters",
            "setting_changes",
            "snapshots",
            "issues",
            "pm_messages",
            "agent_runs",
            "style_profiles",
            "import_jobs",
            "manuscript_chapters",
        ];
        for table in CHILD_TABLES {
            tx.execute(
                &format!("DELETE FROM {table} WHERE world_id = ?1"),
                params![id],
            )?;
        }
        // FTS5 是虚表，不在 CHILD_TABLES 里用普通表的方式管理；漏掉它会让
        // 已删除世界的段落继续出现在检索结果里。
        tx.execute("DELETE FROM memory_fts WHERE world_id = ?1", params![id])?;
        tx.execute("DELETE FROM worlds WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }
}
