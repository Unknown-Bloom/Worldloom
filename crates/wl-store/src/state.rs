//! 世界状态与快照的持久化。
//!
//! 状态落在 6 张表：`entities` / `relations` / `facts` / `hooks` / `chapter_summaries`
//! / `setting_changes`；`last_applied_chapter` 存在 `worlds` 列。
//!
//! ## 为什么 `save_state` 用“全量替换”而不是增量 upsert
//!
//! 上层（`wl-agents`）每章只在内存里算出一个完整 `WorldState` 再交给存储层落盘，
//! 存储层看不到 delta、也不该重演 `apply_delta` 的语义。若做增量 diff，等于在存储层
//! 再实现一遍事实失效 / 钩子状态机，极易与 `wl-core` 漂移。全量替换（单事务 DELETE +
//! 批量 INSERT）在手机规模（万级行）下成本可忽略，却与 `apply_delta` 的“整状态原子
//! 提交、失败整体回滚”完全同构，最不易错。事务失败自动回滚，旧状态不丢。

use crate::db::Db;
use crate::error::StoreError;
use crate::util;
use rusqlite::{params, OptionalExtension, Row, Transaction};
use wl_core::{ChapterSummary, Entity, Fact, Hook, Relation, SettingChange, Snapshot, WorldState};

// ---------- 行映射 ----------

fn row_to_entity(row: &Row<'_>) -> rusqlite::Result<Entity> {
    Ok(Entity {
        id: row.get(0)?,
        world_id: row.get(1)?,
        kind: util::parse_enum(row.get(2)?)?,
        name: row.get(3)?,
        aliases: util::parse_json(row.get(4)?)?,
        one_liner: row.get(5)?,
        sheet: util::parse_json(row.get(6)?)?,
        origin: util::parse_enum(row.get(7)?)?,
        status: util::parse_enum(row.get(8)?)?,
        first_appearance_chapter: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

fn row_to_relation(row: &Row<'_>) -> rusqlite::Result<Relation> {
    Ok(Relation {
        id: row.get(0)?,
        world_id: row.get(1)?,
        src_id: row.get(2)?,
        dst_id: row.get(3)?,
        kind: row.get(4)?,
        label: row.get(5)?,
        strength: row.get::<_, f64>(6)? as f32,
        since_chapter: row.get(7)?,
        until_chapter: row.get(8)?,
        note: row.get(9)?,
    })
}

fn row_to_fact(row: &Row<'_>) -> rusqlite::Result<Fact> {
    Ok(Fact {
        id: row.get(0)?,
        world_id: row.get(1)?,
        subject_id: row.get(2)?,
        predicate: row.get(3)?,
        object_text: row.get(4)?,
        fact_type: util::parse_enum(row.get(5)?)?,
        confidence: row.get::<_, f64>(6)? as f32,
        origin: util::parse_enum(row.get(7)?)?,
        source_chapter: row.get(8)?,
        valid_from_chapter: row.get(9)?,
        valid_until_chapter: row.get(10)?,
        locked: row.get::<_, i64>(11)? != 0,
        created_at: row.get(12)?,
    })
}

fn row_to_hook(row: &Row<'_>) -> rusqlite::Result<Hook> {
    Ok(Hook {
        id: row.get(0)?,
        world_id: row.get(1)?,
        title: row.get(2)?,
        kind: row.get(3)?,
        status: util::parse_enum(row.get(4)?)?,
        start_chapter: row.get(5)?,
        last_advanced_chapter: row.get(6)?,
        expected_payoff: row.get(7)?,
        notes: row.get(8)?,
        depends_on: util::parse_json(row.get(9)?)?,
        pays_off_in_arc: row.get(10)?,
    })
}

fn row_to_summary(row: &Row<'_>) -> rusqlite::Result<ChapterSummary> {
    Ok(ChapterSummary {
        world_id: row.get(0)?,
        chapter: row.get(1)?,
        title: row.get(2)?,
        characters: util::parse_json(row.get(3)?)?,
        events: util::parse_json(row.get(4)?)?,
        state_changes: util::parse_json(row.get(5)?)?,
        hook_activity: util::parse_json(row.get(6)?)?,
        mood: row.get(7)?,
        chapter_type: row.get(8)?,
    })
}

fn row_to_setting_change(row: &Row<'_>) -> rusqlite::Result<SettingChange> {
    Ok(SettingChange {
        id: row.get(0)?,
        world_id: row.get(1)?,
        entity_id: row.get(2)?,
        field: row.get(3)?,
        old_value: row.get(4)?,
        new_value: row.get(5)?,
        status: util::parse_enum(row.get(6)?)?,
        source_chapter: row.get(7)?,
        reason: row.get(8)?,
        created_at: row.get(9)?,
        resolved_at: row.get(10)?,
    })
}

// ---------- 单表查询 ----------

fn query_all<T, F>(
    conn: &rusqlite::Connection,
    sql: &str,
    world_id: &str,
    mapper: F,
) -> Result<Vec<T>, StoreError>
where
    F: Fn(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![world_id], |r| mapper(r))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

// ---------- 批量写入 ----------

fn insert_entity(tx: &Transaction<'_>, e: &Entity) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO entities
           (id,world_id,kind,name,aliases,one_liner,sheet,origin,status,first_appearance_chapter,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            e.id,
            e.world_id,
            util::enum_str(&e.kind)?,
            e.name,
            util::json_str(&e.aliases)?,
            e.one_liner,
            util::json_str(&e.sheet)?,
            util::enum_str(&e.origin)?,
            util::enum_str(&e.status)?,
            e.first_appearance_chapter,
            e.updated_at,
        ],
    )?;
    Ok(())
}

fn insert_relation(tx: &Transaction<'_>, r: &Relation) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO relations
           (id,world_id,src_id,dst_id,kind,label,strength,since_chapter,until_chapter,note)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            r.id,
            r.world_id,
            r.src_id,
            r.dst_id,
            r.kind,
            r.label,
            r.strength as f64,
            r.since_chapter,
            r.until_chapter,
            r.note,
        ],
    )?;
    Ok(())
}

fn insert_fact(tx: &Transaction<'_>, f: &Fact) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO facts
           (id,world_id,subject_id,predicate,object_text,fact_type,confidence,origin,
            source_chapter,valid_from_chapter,valid_until_chapter,locked,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![
            f.id,
            f.world_id,
            f.subject_id,
            f.predicate,
            f.object_text,
            util::enum_str(&f.fact_type)?,
            f.confidence as f64,
            util::enum_str(&f.origin)?,
            f.source_chapter,
            f.valid_from_chapter,
            f.valid_until_chapter,
            i64::from(f.locked),
            f.created_at,
        ],
    )?;
    Ok(())
}

fn insert_hook(tx: &Transaction<'_>, h: &Hook) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO hooks
           (id,world_id,title,kind,status,start_chapter,last_advanced_chapter,
            expected_payoff,notes,depends_on,pays_off_in_arc)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            h.id,
            h.world_id,
            h.title,
            h.kind,
            util::enum_str(&h.status)?,
            h.start_chapter,
            h.last_advanced_chapter,
            h.expected_payoff,
            h.notes,
            util::json_str(&h.depends_on)?,
            h.pays_off_in_arc,
        ],
    )?;
    Ok(())
}

fn insert_summary(tx: &Transaction<'_>, s: &ChapterSummary) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO chapter_summaries
           (world_id,chapter,title,characters,events,state_changes,hook_activity,mood,chapter_type)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            s.world_id,
            s.chapter,
            s.title,
            util::json_str(&s.characters)?,
            util::json_str(&s.events)?,
            util::json_str(&s.state_changes)?,
            util::json_str(&s.hook_activity)?,
            s.mood,
            s.chapter_type,
        ],
    )?;
    Ok(())
}

fn insert_setting_change(tx: &Transaction<'_>, s: &SettingChange) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO setting_changes
           (id,world_id,entity_id,field,old_value,new_value,status,source_chapter,
            reason,created_at,resolved_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            s.id,
            s.world_id,
            s.entity_id,
            s.field,
            s.old_value,
            s.new_value,
            util::enum_str(&s.status)?,
            s.source_chapter,
            s.reason,
            s.created_at,
            s.resolved_at,
        ],
    )?;
    Ok(())
}

// ---------- 公共 API ----------

impl Db {
    /// 载入世界完整状态。
    ///
    /// 无任何记录时返回 `WorldState::empty(world_id)`（`last_applied_chapter = 0`）。
    /// 各数组按稳定主键排序（摘要按章号），保证多次载入顺序一致、便于测试与 diff。
    pub fn load_state(&self, world_id: &str) -> Result<WorldState, StoreError> {
        let conn = self.conn()?;

        let last: i32 = conn
            .query_row(
                "SELECT last_applied_chapter FROM worlds WHERE id = ?1",
                params![world_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);

        let entities = query_all(
            &conn,
            "SELECT id,world_id,kind,name,aliases,one_liner,sheet,origin,status,first_appearance_chapter,updated_at
               FROM entities WHERE world_id = ?1 ORDER BY id",
            world_id,
            row_to_entity,
        )?;
        let relations = query_all(
            &conn,
            "SELECT id,world_id,src_id,dst_id,kind,label,strength,since_chapter,until_chapter,note
               FROM relations WHERE world_id = ?1 ORDER BY id",
            world_id,
            row_to_relation,
        )?;
        let facts = query_all(
            &conn,
            "SELECT id,world_id,subject_id,predicate,object_text,fact_type,confidence,origin,
                    source_chapter,valid_from_chapter,valid_until_chapter,locked,created_at
               FROM facts WHERE world_id = ?1 ORDER BY id",
            world_id,
            row_to_fact,
        )?;
        let hooks = query_all(
            &conn,
            "SELECT id,world_id,title,kind,status,start_chapter,last_advanced_chapter,
                    expected_payoff,notes,depends_on,pays_off_in_arc
               FROM hooks WHERE world_id = ?1 ORDER BY id",
            world_id,
            row_to_hook,
        )?;
        let summaries = query_all(
            &conn,
            "SELECT world_id,chapter,title,characters,events,state_changes,hook_activity,mood,chapter_type
               FROM chapter_summaries WHERE world_id = ?1 ORDER BY chapter",
            world_id,
            row_to_summary,
        )?;
        let setting_changes = query_all(
            &conn,
            "SELECT id,world_id,entity_id,field,old_value,new_value,status,source_chapter,
                    reason,created_at,resolved_at
               FROM setting_changes WHERE world_id = ?1 ORDER BY id",
            world_id,
            row_to_setting_change,
        )?;

        Ok(WorldState {
            world_id: world_id.to_string(),
            last_applied_chapter: last,
            entities,
            relations,
            facts,
            hooks,
            summaries,
            setting_changes,
        })
    }

    /// 全量替换某世界的状态（单事务）。
    ///
    /// 顺序：删 6 张状态表该 world 行 → 批量插入 → 更新 `worlds.last_applied_chapter`。
    /// 任一插入失败（唯一约束、类型错误等）整个事务回滚，旧状态原样保留。
    pub fn save_state(&self, state: &WorldState) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;
        let wid = state.world_id.as_str();

        tx.execute("DELETE FROM facts WHERE world_id = ?1", params![wid])?;
        tx.execute("DELETE FROM relations WHERE world_id = ?1", params![wid])?;
        tx.execute("DELETE FROM hooks WHERE world_id = ?1", params![wid])?;
        tx.execute(
            "DELETE FROM chapter_summaries WHERE world_id = ?1",
            params![wid],
        )?;
        tx.execute(
            "DELETE FROM setting_changes WHERE world_id = ?1",
            params![wid],
        )?;
        tx.execute("DELETE FROM entities WHERE world_id = ?1", params![wid])?;

        for e in &state.entities {
            insert_entity(&tx, e)?;
        }
        for r in &state.relations {
            insert_relation(&tx, r)?;
        }
        for f in &state.facts {
            insert_fact(&tx, f)?;
        }
        for h in &state.hooks {
            insert_hook(&tx, h)?;
        }
        for s in &state.summaries {
            insert_summary(&tx, s)?;
        }
        for s in &state.setting_changes {
            insert_setting_change(&tx, s)?;
        }

        tx.execute(
            "UPDATE worlds SET last_applied_chapter = ?1, updated_at = ?2 WHERE id = ?3",
            params![state.last_applied_chapter, util::now_rfc3339(), wid],
        )?;

        tx.commit()?;
        Ok(())
    }

    /// 保存（或覆盖）一个快照。同 `(world_id, chapter)` 重复保存即 upsert，后写覆盖先写。
    ///
    /// blob 为 `WorldState` 的 JSON 文本；`state_hash` 单列冗余，`restore_snapshot`
    /// 会重算并比对，可检出 blob 损坏/篡改。
    pub fn save_snapshot(&self, snap: &Snapshot) -> Result<(), StoreError> {
        let conn = self.conn()?;
        let id = format!("snap_{}_{}", snap.world_id, snap.chapter);
        let blob = util::json_str(&snap.state)?;
        conn.execute(
            "INSERT INTO snapshots (id,world_id,chapter,state_hash,blob,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(world_id, chapter) DO UPDATE SET
               state_hash = excluded.state_hash,
               blob = excluded.blob,
               created_at = excluded.created_at",
            params![
                id,
                snap.world_id,
                snap.chapter,
                snap.state_hash,
                blob,
                util::now_rfc3339(),
            ],
        )?;
        Ok(())
    }

    /// 按 `(world_id, chapter)` 取快照。
    pub fn load_snapshot(
        &self,
        world_id: &str,
        chapter: i32,
    ) -> Result<Option<Snapshot>, StoreError> {
        let conn = self.conn()?;
        let result = conn
            .query_row(
                "SELECT state_hash, blob FROM snapshots WHERE world_id = ?1 AND chapter = ?2",
                params![world_id, chapter],
                |row| {
                    let state_hash: String = row.get(0)?;
                    let blob: String = row.get(1)?;
                    let state: WorldState = util::parse_json(blob)?;
                    Ok(Snapshot {
                        world_id: world_id.to_string(),
                        chapter,
                        state_hash,
                        state,
                    })
                },
            )
            .optional()?;
        Ok(result)
    }

    /// 取该世界章号最大的快照（“最近检查点”）。
    pub fn latest_snapshot(&self, world_id: &str) -> Result<Option<Snapshot>, StoreError> {
        let conn = self.conn()?;
        let result = conn
            .query_row(
                "SELECT chapter, state_hash, blob FROM snapshots
                   WHERE world_id = ?1 ORDER BY chapter DESC LIMIT 1",
                params![world_id],
                |row| {
                    let chapter: i32 = row.get(0)?;
                    let state_hash: String = row.get(1)?;
                    let blob: String = row.get(2)?;
                    let state: WorldState = util::parse_json(blob)?;
                    Ok(Snapshot {
                        world_id: world_id.to_string(),
                        chapter,
                        state_hash,
                        state,
                    })
                },
            )
            .optional()?;
        Ok(result)
    }
}
