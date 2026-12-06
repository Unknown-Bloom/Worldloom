//! 问题清单：查询与状态流转。

use serde_json::{json, Value};
use tauri::State;
use wl_core::IssueStatus;

use crate::error::AppError;
use crate::views::IssueView;
use crate::AppState;

fn parse_status(s: &str) -> Option<IssueStatus> {
    match s {
        "open" => Some(IssueStatus::Open),
        "auto_fixed" => Some(IssueStatus::AutoFixed),
        "human_pending" => Some(IssueStatus::HumanPending),
        "dismissed" => Some(IssueStatus::Dismissed),
        "resolved" => Some(IssueStatus::Resolved),
        _ => None,
    }
}

#[tauri::command]
pub fn issues_list(
    state: State<'_, AppState>,
    world_id: String,
    status: Option<String>,
) -> Result<Vec<Value>, AppError> {
    let chapters = state.db.list_chapter_metas(&world_id)?;
    let idx_of = |id: &str| {
        chapters
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.idx)
            .unwrap_or(0)
    };
    let filter = status.as_deref().and_then(parse_status);
    let issues = state.db.list_issues(&world_id, filter)?;
    let mut out: Vec<Value> = issues
        .iter()
        .map(|i| {
            let idx = i.chapter_id.as_deref().map(idx_of).unwrap_or(0);
            json!(IssueView::from_issue(i, idx))
        })
        .collect();
    // 严重度优先，再按章节倒序
    out.sort_by_key(|v| {
        let sev = match v["severity"].as_str().unwrap_or("minor") {
            "blocker" => 0,
            "major" => 1,
            "pending" => 2,
            _ => 3,
        };
        (sev, -v["chapterIdx"].as_i64().unwrap_or(0))
    });
    Ok(out)
}

#[tauri::command]
pub fn issue_update(
    state: State<'_, AppState>,
    id: String,
    action: String,
) -> Result<Value, AppError> {
    let status = match action.as_str() {
        "dismiss" | "ignore" => IssueStatus::Dismissed,
        "resolve" | "fixed" => IssueStatus::Resolved,
        "pending" | "defer" => IssueStatus::HumanPending,
        "auto_fixed" => IssueStatus::AutoFixed,
        other => return Err(AppError::bad_request(format!("未知操作：{other}"))),
    };
    state.db.update_issue_status(&id, status)?;
    Ok(json!({ "id": id, "ok": true }))
}
