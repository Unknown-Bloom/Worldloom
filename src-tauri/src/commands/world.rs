//! 世界：列表、创建、详情。

use chrono::Utc;
use serde_json::{json, Value};
use tauri::State;
use wl_core::{EntryMode, IssueStatus, World};

use crate::error::AppError;
use crate::views::WorldView;
use crate::AppState;

#[tauri::command]
pub fn world_list(state: State<'_, AppState>) -> Result<Vec<WorldView>, AppError> {
    let worlds = state.db.list_worlds()?;
    let mut out = Vec::with_capacity(worlds.len());
    for w in &worlds {
        let stats = state.db.stats(&w.id)?;
        let open = state.db.list_issues(&w.id, Some(IssueStatus::Open))?.len() as i64;
        out.push(WorldView::from_world(
            w,
            stats.chapters,
            stats.entities,
            open,
        ));
    }
    Ok(out)
}

#[tauri::command]
pub fn world_create(
    state: State<'_, AppState>,
    title: String,
    premise: String,
    genre: String,
    tone: String,
    entry_mode: String,
    tags: Option<Vec<String>>,
) -> Result<Value, AppError> {
    if title.trim().is_empty() {
        return Err(AppError::bad_request("世界需要一个名字"));
    }
    let id = format!("world_{}", uuid::Uuid::new_v4().simple());
    let world = World {
        id: id.clone(),
        title: title.trim().to_string(),
        premise: premise.trim().to_string(),
        genre,
        tags: tags.unwrap_or_default(),
        tone,
        entry_mode: if entry_mode == "import" {
            EntryMode::Import
        } else {
            EntryMode::Scratch
        },
        canon_rules: Vec::new(),
        config: json!({}),
        created_at: Utc::now().to_rfc3339(),
    };
    state.db.create_world(&world)?;
    let stats = state.db.stats(&id)?;
    Ok(json!({
        "id": id,
        "title": world.title,
        "premise": world.premise,
        "genre": world.genre,
        "tags": world.tags,
        "tone": world.tone,
        "entryMode": if world.entry_mode == EntryMode::Import { "import" } else { "scratch" },
        "createdAt": world.created_at,
        "updatedAt": world.created_at,
        "chapterCount": stats.chapters,
        "entityCount": stats.entities,
        "openIssueCount": 0
    }))
}

/// 删除世界及其全部子表数据。前端用长按触发，所以这里只做存在性校验，
/// 二次确认由界面上的面板负责。
#[tauri::command]
pub fn world_delete(state: State<'_, AppState>, id: String) -> Result<bool, AppError> {
    if state.db.get_world(&id)?.is_none() {
        return Err(AppError::not_found("世界"));
    }
    // 任务还在往这张表里写，此时删世界会留下半套数据；先让用户停任务。
    if state
        .jobs
        .list()
        .iter()
        .any(|job| job.world_id == id && job.running)
    {
        return Err(AppError::bad_request(
            "这座世界还有任务在跑，等它停下来再删",
        ));
    }
    state.db.delete_world(&id)?;
    Ok(true)
}

#[tauri::command]
pub fn world_get(state: State<'_, AppState>, id: String) -> Result<Value, AppError> {
    let w = state
        .db
        .get_world(&id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let stats = state.db.stats(&id)?;
    let open = state.db.list_issues(&id, Some(IssueStatus::Open))?.len() as i64;
    let style_sample = state
        .db
        .load_style(&id)?
        .map(|p| p.sample_text)
        .unwrap_or_default();
    Ok(json!({
        "id": w.id,
        "title": w.title,
        "premise": w.premise,
        "genre": w.genre,
        "tags": w.tags,
        "tone": w.tone,
        "entryMode": if w.entry_mode == EntryMode::Import { "import" } else { "scratch" },
        "createdAt": w.created_at,
        "updatedAt": w.created_at,
        "chapterCount": stats.chapters,
        "entityCount": stats.entities,
        "openIssueCount": open,
        "stats": {
            "entities": stats.entities,
            "facts": stats.facts,
            "hooks": stats.hooks,
            "chapters": stats.chapters,
            "issues": stats.issues,
            "words": stats.words,
            "costCny": stats.cost_cny,
        },
        "canonRules": w.canon_rules.join("\n"),
        "styleSample": style_sample,
    }))
}
