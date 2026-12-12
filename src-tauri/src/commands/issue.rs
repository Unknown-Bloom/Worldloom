//! 问题清单：查询、状态流转、用户意见与单章重写。

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use wl_core::IssueStatus;

use crate::error::AppError;
use crate::settings::Settings;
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

fn issue_json(state: &AppState, id: &str) -> Result<Value, AppError> {
    let issue = state
        .db
        .get_issue(id)?
        .ok_or_else(|| AppError::not_found("问题"))?;
    let chapters = state.db.list_chapter_metas(&issue.world_id)?;
    let idx = issue
        .chapter_id
        .as_deref()
        .and_then(|cid| chapters.iter().find(|c| c.id == cid).map(|c| c.idx))
        .unwrap_or(0);
    Ok(json!(IssueView::from_issue(&issue, idx)))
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
        "rewrite" => {
            return Err(AppError::new(
                "use_issue_rewrite",
                "「让 AI 重写」会走整章重写通道，请调用 issue_rewrite",
            ))
        }
        other => return Err(AppError::bad_request(format!("未知操作：{other}"))),
    };
    state.db.update_issue_status(&id, status)?;
    // 以前这里只返回 {id, ok}，前端拿它替换整条 Issue 后状态就丢了。
    issue_json(&state, &id)
}

/// 保存用户对一条问题的意见。空串表示删除意见。
#[tauri::command]
pub fn issue_comment(
    state: State<'_, AppState>,
    id: String,
    note: String,
) -> Result<Value, AppError> {
    state.db.update_issue_note(&id, &note)?;
    issue_json(&state, &id)
}

/// 按某条问题的意见重写它所在的章节。
///
/// 这是一次真正的 Writer + Auditor 往返：重写结果若仍带 blocker，原文保留，
/// 不会为了「点了按钮」而把更差的正文写进去。
#[tauri::command]
pub async fn issue_rewrite(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    guidance: Option<String>,
) -> Result<wl_engine::RewriteReport, AppError> {
    let issue = state
        .db
        .get_issue(&id)?
        .ok_or_else(|| AppError::not_found("问题"))?;
    let chapter_id = issue
        .chapter_id
        .clone()
        .ok_or_else(|| AppError::bad_request("这条问题没有绑定章节"))?;
    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    crate::commands::dispatch::ensure_team_idle(&state.jobs, &issue.world_id)?;
    let (job_id, cancel) = state.jobs.create("rewrite", &issue.world_id);
    let job = job_id.clone();
    let db = state.db.clone();
    let jobs = state.jobs.clone();
    let model = settings.provider.model.clone();
    let show_thinking = settings.generation.show_thinking;
    let agents = settings.profiles();
    let sink: std::sync::Arc<dyn wl_engine::EventSink> =
        std::sync::Arc::new(crate::sink::TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
    let observer: Option<std::sync::Arc<dyn wl_agents::AgentObserver>> = if show_thinking {
        Some(std::sync::Arc::new(wl_engine::ThoughtRelay::new(
            sink.clone(),
            true,
        )))
    } else {
        None
    };
    let deps = wl_engine::EngineDeps {
        db: &db,
        provider: provider.as_ref(),
        model: &model,
        temperature: settings.generation.temperature,
        agents,
        observer,
        sink,
        cancel,
    };
    let _guard = crate::jobs::JobGuard::new(&jobs, &job);
    let result = wl_engine::rewrite_chapter(
        deps,
        wl_engine::RewriteOptions {
            world_id: issue.world_id.clone(),
            chapter_id,
            issue_id: id,
            guidance: guidance.unwrap_or_default(),
            target_words: settings.generation.chapter_words,
            limits: crate::commands::dispatch::engine_limits(&settings),
        },
    )
    .await;
    match result {
        Ok(report) => {
            jobs.finish(&job);
            Ok(report)
        }
        Err(err) => {
            jobs.fail(&job);
            let _ = app.emit(
                "job://error",
                json!({ "jobId": job, "message": err.to_string() }),
            );
            Err(AppError::new("rewrite", "重写没有完成").with_detail(err.to_string()))
        }
    }
}
