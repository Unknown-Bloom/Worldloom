//! 稽核问题仓储。
//!
//! `issues` 用 `(world_id, status)` 与 `(world_id, code)` 两个索引支撑两类高频查询：
//! 问题清单按状态过滤、回归审查按 `code` 捞出上一轮同类问题。`evidence` /
//! `conflicting_fact_ids` 是 JSON 数组列；`user_note` 是用户手写的意见，重审时保留。

use std::collections::HashMap;

use crate::db::Db;
use crate::error::StoreError;
use crate::util;
use rusqlite::{params, OptionalExtension, Row};
use wl_core::{Issue, IssueStatus};

const SELECT_COLS: &str = "id,world_id,chapter_id,code,issue_type,severity,confidence,evidence,\
conflicting_fact_ids,explanation,suggested_fix,user_note,status,layer,created_at";

fn row_to_issue(row: &Row<'_>) -> rusqlite::Result<Issue> {
    Ok(Issue {
        id: row.get(0)?,
        world_id: row.get(1)?,
        chapter_id: row.get(2)?,
        code: row.get(3)?,
        issue_type: row.get(4)?,
        severity: util::parse_enum(row.get(5)?)?,
        confidence: row.get::<_, f64>(6)? as f32,
        evidence: util::parse_json(row.get(7)?)?,
        conflicting_fact_ids: util::parse_json(row.get(8)?)?,
        explanation: row.get(9)?,
        suggested_fix: row.get(10)?,
        user_note: row.get(11)?,
        status: util::parse_enum(row.get(12)?)?,
        layer: util::parse_enum(row.get(13)?)?,
        created_at: row.get(14)?,
    })
}

impl Db {
    /// 批量写入问题（单事务）。空切片为 no-op。
    pub fn insert_issues(&self, issues: &[Issue]) -> Result<(), StoreError> {
        if issues.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        insert_rows(&tx, issues)?;
        tx.commit()?;
        Ok(())
    }

    /// 用本轮稽核结果替换该章旧问题。
    ///
    /// 为什么是替换而不是追加：重写/重审后，上一轮的 issue 已经不代表当前正文；
    /// 保留会造成“越改问题越多”的假象，也会让回归审查认错对象。
    ///
    /// 但**用户的意见必须留下**：同一个 `code` 的问题重新出现时，把旧意见接上去。
    pub fn replace_issues_for_chapter(
        &self,
        chapter_id: &str,
        issues: &[Issue],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        let mut notes: HashMap<String, String> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT code, user_note FROM issues
                   WHERE chapter_id = ?1 AND user_note <> ''",
            )?;
            let rows = stmt.query_map(params![chapter_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (code, note) = row?;
                notes.entry(code).or_insert(note);
            }
        }
        tx.execute(
            "DELETE FROM issues WHERE chapter_id = ?1",
            params![chapter_id],
        )?;
        insert_rows(&tx, issues)?;
        for (code, note) in &notes {
            tx.execute(
                "UPDATE issues SET user_note = ?1
                   WHERE chapter_id = ?2 AND code = ?3 AND user_note = ''",
                params![note, chapter_id, code],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 列出某世界问题。`status = Some(_)` 时按状态过滤；按创建时间倒序。
    pub fn list_issues(
        &self,
        world_id: &str,
        status: Option<IssueStatus>,
    ) -> Result<Vec<Issue>, StoreError> {
        let conn = self.conn()?;
        let mut out = Vec::new();
        match status {
            Some(st) => {
                let sql = format!(
                    "SELECT {SELECT_COLS} FROM issues WHERE world_id = ?1 AND status = ?2
                       ORDER BY created_at DESC, id"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params![world_id, util::enum_str(&st)?], row_to_issue)?;
                for r in rows {
                    out.push(r?);
                }
            }
            None => {
                let sql = format!(
                    "SELECT {SELECT_COLS} FROM issues WHERE world_id = ?1
                       ORDER BY created_at DESC, id"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params![world_id], row_to_issue)?;
                for r in rows {
                    out.push(r?);
                }
            }
        }
        Ok(out)
    }

    /// 按 id 取一条问题。
    pub fn get_issue(&self, id: &str) -> Result<Option<Issue>, StoreError> {
        let conn = self.conn()?;
        let sql = format!("SELECT {SELECT_COLS} FROM issues WHERE id = ?1");
        Ok(conn.query_row(&sql, params![id], row_to_issue).optional()?)
    }

    /// 查某章的问题。
    pub fn issues_for_chapter(&self, chapter_id: &str) -> Result<Vec<Issue>, StoreError> {
        let conn = self.conn()?;
        let sql = format!(
            "SELECT {SELECT_COLS} FROM issues WHERE chapter_id = ?1 ORDER BY created_at DESC, id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![chapter_id], row_to_issue)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 更新问题处理状态。
    pub fn update_issue_status(&self, id: &str, status: IssueStatus) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE issues SET status = ?1 WHERE id = ?2",
            params![util::enum_str(&status)?, id],
        )?;
        Ok(())
    }

    /// 写入用户对某条问题的意见。空串等价于删除意见。
    pub fn update_issue_note(&self, id: &str, note: &str) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE issues SET user_note = ?1 WHERE id = ?2",
            params![note.trim(), id],
        )?;
        Ok(())
    }
}

fn insert_rows(conn: &rusqlite::Connection, issues: &[Issue]) -> Result<(), StoreError> {
    for it in issues {
        conn.execute(
            "INSERT INTO issues
               (id,world_id,chapter_id,code,issue_type,severity,confidence,evidence,
                conflicting_fact_ids,explanation,suggested_fix,user_note,status,layer,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                it.id,
                it.world_id,
                it.chapter_id,
                it.code,
                it.issue_type,
                util::enum_str(&it.severity)?,
                it.confidence as f64,
                util::json_str(&it.evidence)?,
                util::json_str(&it.conflicting_fact_ids)?,
                it.explanation,
                it.suggested_fix,
                it.user_note,
                util::enum_str(&it.status)?,
                util::enum_str(&it.layer)?,
                it.created_at,
            ],
        )?;
    }
    Ok(())
}
