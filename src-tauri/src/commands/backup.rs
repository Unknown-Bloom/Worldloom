//! 世界备份：把一座（或全部）世界导出成单个 JSON，导入时新建世界。
//!
//! 取舍：
//! - **导入不覆盖现有数据**：总是生成新 world id，章节 / 问题 / 对话 / 运行记录
//!   的全局主键也重新生成，所以同一份备份可以反复导入。
//! - 实体、事实、伏笔的 id 保持不变，状态内部的引用才不会断；它们在库里是
//!   `(world_id, id)` 复合主键，换世界不会撞。
//! - 中途失败会删掉刚建的世界，避免书架里留下半套数据。

use std::collections::HashMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;
use wl_core::{Chapter, Issue, World, WorldState};
use wl_store::{AgentRun, Db, PmMessage, StyleProfile};

use crate::error::AppError;
use crate::views::WorldView;
use crate::AppState;

const FORMAT: &str = "worldloom.backup";
const VERSION: u32 = 1;
const PM_LIMIT: usize = 10_000;
const RUN_LIMIT: usize = 5_000;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorldBackup {
    world: World,
    state: WorldState,
    #[serde(default)]
    chapters: Vec<Chapter>,
    #[serde(default)]
    issues: Vec<Issue>,
    #[serde(default)]
    pm_messages: Vec<PmMessage>,
    #[serde(default)]
    style: Option<StyleProfile>,
    /// 运行记录：导入后成本统计不会归零。
    #[serde(default)]
    runs: Vec<AgentRun>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupFile {
    format: String,
    version: u32,
    exported_at: String,
    worlds: Vec<WorldBackup>,
}

fn backup_world(db: &Db, world_id: &str) -> Result<WorldBackup, AppError> {
    let world = db
        .get_world(world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    Ok(WorldBackup {
        world,
        state: db.load_state(world_id)?,
        chapters: db.list_chapters(world_id)?,
        issues: db.list_issues(world_id, None)?,
        pm_messages: db.list_pm_messages(world_id, PM_LIMIT)?,
        style: db.load_style(world_id)?,
        runs: db.list_runs(world_id, RUN_LIMIT)?,
    })
}

fn backup_file(worlds: Vec<WorldBackup>) -> BackupFile {
    BackupFile {
        format: FORMAT.to_string(),
        version: VERSION,
        exported_at: Utc::now().to_rfc3339(),
        worlds,
    }
}

fn into_value(file: &BackupFile) -> Result<Value, AppError> {
    serde_json::to_value(file)
        .map_err(|e| AppError::new("backup", "备份生成失败").with_detail(e.to_string()))
}

/// 导出一座世界。
#[tauri::command]
pub fn world_export(state: State<'_, AppState>, world_id: String) -> Result<Value, AppError> {
    if state
        .jobs
        .list()
        .iter()
        .any(|job| job.world_id == world_id && job.running)
    {
        return Err(AppError::bad_request(
            "这座世界还有任务在跑，等它停下来再导出，备份里才不会出现半章",
        ));
    }
    let file = backup_file(vec![backup_world(&state.db, &world_id)?]);
    into_value(&file)
}

/// 导出全部世界（设置页的「导出备份」）。
#[tauri::command]
pub fn world_export_all(state: State<'_, AppState>) -> Result<Value, AppError> {
    if state.jobs.list().iter().any(|job| job.running) {
        return Err(AppError::bad_request(
            "还有任务在跑，等它们结束再导出，备份里才不会出现半章",
        ));
    }
    let mut worlds = Vec::new();
    for world in state.db.list_worlds()? {
        worlds.push(backup_world(&state.db, &world.id)?);
    }
    into_value(&backup_file(worlds))
}

/// 导入备份。支持一次导入多座世界，返回新建的世界。
#[tauri::command]
pub fn world_import(
    state: State<'_, AppState>,
    bundle: Value,
) -> Result<Vec<WorldView>, AppError> {
    let file: BackupFile = serde_json::from_value(bundle).map_err(|e| {
        AppError::bad_request("这不是织界的世界备份").with_detail(e.to_string())
    })?;
    if file.format != FORMAT {
        return Err(AppError::bad_request(format!(
            "备份格式是「{}」，不是织界的备份",
            file.format
        )));
    }
    if file.version == 0 || file.version > VERSION {
        return Err(AppError::bad_request(format!(
            "备份版本 {} 暂不支持；当前最高支持 {VERSION}",
            file.version
        )));
    }
    if file.worlds.is_empty() {
        return Err(AppError::bad_request("这份备份里没有世界"));
    }
    let mut out = Vec::with_capacity(file.worlds.len());
    for backup in file.worlds {
        out.push(import_one(&state.db, backup)?);
    }
    Ok(out)
}

fn import_one(db: &Db, backup: WorldBackup) -> Result<WorldView, AppError> {
    let new_id = format!("world_{}", uuid::Uuid::new_v4().simple());
    let result = import_into(db, &new_id, backup);
    if result.is_err() {
        // 半套世界比没有世界更糟：书架会显示一座打不开的书。
        let _ = db.delete_world(&new_id);
    }
    result
}

fn import_into(db: &Db, new_id: &str, backup: WorldBackup) -> Result<WorldView, AppError> {
    let mut world = backup.world;
    if world.title.trim().is_empty() {
        world.title = "导入的世界".into();
    }
    if db.list_worlds()?.iter().any(|w| w.title == world.title) {
        world.title = format!("{}（导入）", world.title);
    }
    world.id = new_id.to_string();
    db.create_world(&world)?;

    // 章节 id 按新世界重排，顺带建立旧 → 新映射给问题与运行记录用。
    let mut chapter_map: HashMap<String, String> = HashMap::new();
    for mut chapter in backup.chapters {
        let id = format!("ch_{new_id}_{:03}", chapter.idx);
        chapter_map.insert(chapter.id.clone(), id.clone());
        chapter.id = id;
        chapter.world_id = new_id.to_string();
        db.insert_chapter(&chapter)?;
    }

    let mut state = backup.state;
    state.world_id = new_id.to_string();
    for entity in &mut state.entities {
        entity.world_id = new_id.to_string();
    }
    for relation in &mut state.relations {
        relation.world_id = new_id.to_string();
    }
    for fact in &mut state.facts {
        fact.world_id = new_id.to_string();
    }
    for hook in &mut state.hooks {
        hook.world_id = new_id.to_string();
    }
    for summary in &mut state.summaries {
        summary.world_id = new_id.to_string();
    }
    for (i, change) in state.setting_changes.iter_mut().enumerate() {
        change.id = format!("{new_id}_sc_{i:04}");
        change.world_id = new_id.to_string();
    }
    db.save_state(&state)?;

    let mut issues = backup.issues;
    for (i, issue) in issues.iter_mut().enumerate() {
        issue.id = format!("{new_id}_issue_{i:04}");
        issue.world_id = new_id.to_string();
        issue.chapter_id = issue
            .chapter_id
            .as_ref()
            .and_then(|old| chapter_map.get(old).cloned());
    }
    db.insert_issues(&issues)?;

    for mut message in backup.pm_messages {
        message.id = format!("pm_{}", uuid::Uuid::new_v4().simple());
        message.world_id = new_id.to_string();
        db.insert_pm_message(&message)?;
    }

    if let Some(mut style) = backup.style {
        style.id = format!("style_{new_id}");
        style.world_id = new_id.to_string();
        style.created_at = Utc::now().to_rfc3339();
        db.save_style(&style)?;
    }

    for mut run in backup.runs {
        run.id = format!("run_{}", uuid::Uuid::new_v4().simple());
        run.world_id = new_id.to_string();
        run.chapter_id = run
            .chapter_id
            .as_ref()
            .and_then(|old| chapter_map.get(old).cloned());
        db.log_run(&run)?;
    }

    let stats = db.stats(new_id)?;
    let open = db
        .list_issues(new_id, Some(wl_core::IssueStatus::Open))?
        .len() as i64;
    Ok(WorldView::from_world(
        &world,
        stats.chapters,
        stats.entities,
        open,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wl_core::{AuditLayer, ChapterStatus, EntryMode, IssueStatus, Origin, Severity};

    fn sample_world() -> World {
        World {
            id: "world_src".into(),
            title: "备份世界".into(),
            premise: "用来验证导出导入".into(),
            genre: "幻想".into(),
            tags: vec!["幻想".into()],
            tone: "克制".into(),
            entry_mode: EntryMode::Scratch,
            canon_rules: Vec::new(),
            config: serde_json::json!({}),
            created_at: Utc::now().to_rfc3339(),
        }
    }

    #[test]
    fn import_remaps_ids_and_can_run_twice() {
        let db = Db::open_memory().unwrap();
        db.migrate().unwrap();
        db.create_world(&sample_world()).unwrap();

        let chapter = Chapter {
            id: "ch_world_src_001".into(),
            world_id: "world_src".into(),
            idx: 1,
            title: "第一章".into(),
            outline: serde_json::json!({}),
            body_md: "正文".into(),
            word_count: 2,
            content_hash: "h".into(),
            status: ChapterStatus::Final,
            origin: Origin::Generated,
            created_at: Utc::now().to_rfc3339(),
        };
        db.insert_chapter(&chapter).unwrap();

        let issue = Issue {
            id: "ch_world_src_001_iss_1".into(),
            world_id: "world_src".into(),
            chapter_id: Some(chapter.id.clone()),
            code: "L2_example".into(),
            issue_type: "fact".into(),
            severity: Severity::Minor,
            confidence: 0.5,
            evidence: Vec::new(),
            conflicting_fact_ids: Vec::new(),
            explanation: "示例问题".into(),
            suggested_fix: "照此修改".into(),
            user_note: String::new(),
            status: IssueStatus::Open,
            layer: AuditLayer::L2,
            created_at: Utc::now().to_rfc3339(),
        };
        db.insert_issues(&[issue]).unwrap();

        // 同一份备份连续导入两次：章节、问题、主键都不能撞。
        let first = import_one(&db, backup_world(&db, "world_src").unwrap()).unwrap();
        let second = import_one(&db, backup_world(&db, "world_src").unwrap()).unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(db.list_worlds().unwrap().len(), 3);

        let chapters = db.list_chapters(&first.id).unwrap();
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].id, format!("ch_{}_001", first.id));

        let issues = db.list_issues(&first.id, None).unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(
            issues[0].chapter_id.as_deref(),
            Some(chapters[0].id.as_str()),
            "问题应指向新世界的章节"
        );
        assert_eq!(issues[0].world_id, first.id);
    }
}
