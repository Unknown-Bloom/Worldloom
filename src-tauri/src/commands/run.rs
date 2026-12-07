//! 生成与稽核任务。

use std::sync::Arc;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

use crate::error::AppError;
use crate::jobs::JobInfo;
use crate::settings::Settings;
use crate::sink::TauriSink;
use crate::AppState;

fn autonomy(s: &str) -> wl_engine::Autonomy {
    match s {
        "auto" => wl_engine::Autonomy::Auto,
        "confirm" => wl_engine::Autonomy::Confirm,
        _ => wl_engine::Autonomy::Semi,
    }
}

#[tauri::command]
pub async fn generate_start(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    chapters: u32,
    autonomy_mode: Option<String>,
    guidance: Option<String>,
) -> Result<Value, AppError> {
    let world = state
        .db
        .get_world(&world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;

    let (job_id, cancel) = state.jobs.create("generate", &world_id);
    let db = state.db.clone();
    let jobs = state.jobs.clone();
    let model = settings.provider.model.clone();
    let temperature = settings.generation.temperature;
    let target_words = settings.generation.chapter_words;
    let rewrite_limit = settings.generation.rewrite_limit;
    let mode = autonomy(
        autonomy_mode
            .as_deref()
            .unwrap_or(&settings.generation.autonomy),
    );
    let job = job_id.clone();
    let premise = world.premise.clone();

    tauri::async_runtime::spawn(async move {
        let sink = Arc::new(TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
        let deps = wl_engine::EngineDeps {
            db: &db,
            provider: provider.as_ref(),
            model: &model,
            temperature,
            sink,
            cancel,
        };
        let opts = wl_engine::RunOptions {
            world_id,
            chapters,
            autonomy: mode,
            seed: 42,
            target_words,
            rewrite_limit,
            budget_cny: 0.0,
            guidance: guidance.unwrap_or(premise),
        };
        match wl_engine::run(deps, opts).await {
            Ok(report) => {
                tracing::info!("generate done: {:?}", report);
            }
            Err(err) => {
                let _ = app.emit(
                    "job://error",
                    json!({ "jobId": job, "message": err.to_string() }),
                );
            }
        }
        jobs.finish(&job);
    });

    Ok(json!({ "jobId": job_id }))
}

#[tauri::command]
pub async fn audit_run(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    chapter_id: Option<String>,
) -> Result<Value, AppError> {
    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let state_data = state.db.load_state(&world_id)?;

    let chapter = match chapter_id {
        Some(id) => state.db.get_chapter(&id)?,
        None => {
            let metas = state.db.list_chapter_metas(&world_id)?;
            let last = metas.iter().max_by_key(|c| c.idx);
            match last {
                Some(m) => state.db.get_chapter(&m.id)?,
                None => None,
            }
        }
    }
    .ok_or_else(|| AppError::not_found("章节"))?;

    let (job_id, _cancel) = state.jobs.create("audit", &world_id);
    let db = state.db.clone();
    let jobs = state.jobs.clone();
    let model = settings.provider.model.clone();
    let job = job_id.clone();
    let target_words = settings.generation.chapter_words as usize;

    tauri::async_runtime::spawn(async move {
        let sink = TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        };
        use wl_engine::EventSink;
        sink.emit(wl_engine::EngineEvent::Progress {
            stage: "audit".into(),
            progress: 0.1,
            message: "开始稽核".into(),
            cost_cny: 0.0,
        });
        let ctx = wl_agents::AgentCtx::new(provider.as_ref(), &model);
        let prior = db.issues_for_chapter(&chapter.id).unwrap_or_default();
        let lint = wl_text::LintConfig {
            target_words,
            ..Default::default()
        };
        let req = wl_agents::AuditRequest {
            world_id: world_id.clone(),
            chapter_id: chapter.id.clone(),
            chapter_idx: chapter.idx,
            text: &chapter.body_md,
            state: &state_data,
            prior_issues: &prior,
            lint: &lint,
        };
        match wl_agents::audit(&ctx, req).await {
            Ok(mut report) => {
                wl_engine::namespace_issues(&chapter.id, &mut report.issues);
                if let Err(err) = db.replace_issues_for_chapter(&chapter.id, &report.issues) {
                    tracing::error!("save issues: {err}");
                }
                let blocker = report
                    .issues
                    .iter()
                    .filter(|i| matches!(i.severity, wl_core::Severity::Blocker))
                    .count();
                let major = report
                    .issues
                    .iter()
                    .filter(|i| matches!(i.severity, wl_core::Severity::Major))
                    .count();
                let minor = report
                    .issues
                    .iter()
                    .filter(|i| matches!(i.severity, wl_core::Severity::Minor))
                    .count();
                let pending = report
                    .issues
                    .iter()
                    .filter(|i| matches!(i.severity, wl_core::Severity::Pending))
                    .count();
                sink.emit(wl_engine::EngineEvent::IssuesFound {
                    chapter_id: chapter.id.clone(),
                    blocker,
                    major,
                    minor,
                    pending,
                });
                sink.emit(wl_engine::EngineEvent::Done {
                    chapters: 0,
                    cost_cny: 0.0,
                });
            }
            Err(err) => {
                let _ = app.emit(
                    "job://error",
                    json!({ "jobId": job, "message": err.to_string() }),
                );
            }
        }
        jobs.finish(&job);
    });

    Ok(json!({ "jobId": job_id }))
}

#[tauri::command]
pub fn job_cancel(state: State<'_, AppState>, job_id: String) -> bool {
    state.jobs.cancel(&job_id)
}

#[tauri::command]
pub fn jobs_list(state: State<'_, AppState>) -> Vec<JobInfo> {
    state.jobs.list()
}

#[tauri::command]
pub fn job_status(state: State<'_, AppState>, job_id: String) -> Option<JobInfo> {
    state.jobs.list().into_iter().find(|j| j.id == job_id)
}

/// 控制台首屏：节拍卡、Agent 编制、最近运行日志。
#[tauri::command]
pub fn console_state(state: State<'_, AppState>, world_id: String) -> Result<Value, AppError> {
    let metas = state.db.list_chapter_metas(&world_id)?;
    let last = metas.iter().max_by_key(|c| c.idx);
    let next_idx = last.map(|c| c.idx + 1).unwrap_or(1);

    // 节拍优先读引擎落库的那份：一拍可能在闸门/预算处停下，此时没有章节可反推，
    // 只靠 outline 会一直显示「Showrunner 尚未运行」。
    let mut beat = json!({
        "idx": next_idx,
        "goal": "等待第一次选拍。",
        "tension": "中",
        "focus": [],
        "note": "Showrunner 尚未运行。"
    });
    let world = state.db.get_world(&world_id)?;
    if let Some(raw) = world.as_ref().and_then(|w| w.config.get("last_beat")) {
        let names: std::collections::HashMap<String, String> = state
            .db
            .load_state(&world_id)
            .map(|s| {
                s.entities
                    .into_iter()
                    .map(|e| (e.id, e.name))
                    .collect::<std::collections::HashMap<_, _>>()
            })
            .unwrap_or_default();
        let focus: Vec<String> = raw
            .get("cast")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|id| names.get(id).cloned().unwrap_or_else(|| id.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let note = ["conflict", "turn"]
            .iter()
            .filter_map(|k| raw.get(*k).and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join(" → ");
        beat = json!({
            "idx": next_idx,
            "goal": raw.get("chapter_goal").cloned().unwrap_or(json!("")),
            "tension": if raw.get("stakes").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()) {
                "高"
            } else {
                "中"
            },
            "focus": focus,
            "note": note,
        });
    } else if let Some(m) = last {
        if let Some(ch) = state.db.get_chapter(&m.id)? {
            let o = &ch.outline;
            if o.get("chapter_goal").is_some() {
                beat = json!({
                    "idx": ch.idx + 1,
                    "goal": o.get("chapter_goal").cloned().unwrap_or(json!("")),
                    "tension": "高",
                    "focus": o.get("cast").cloned().unwrap_or(json!([])),
                    "note": o.get("turn").cloned().unwrap_or(json!("")),
                });
            }
        }
    }

    let runs = state.db.list_runs(&world_id, 60)?;
    let mut logs: Vec<Value> = runs
        .iter()
        .map(|r| {
            json!({
                "ts": r.created_at,
                "agent": r.role,
                "action": format!("{} · {} tok", r.model, r.prompt_tokens + r.completion_tokens),
                "tokens": r.prompt_tokens + r.completion_tokens,
                "ms": r.latency_ms
            })
        })
        .collect();
    // 存储按时间倒序，日志流按正序读
    logs.reverse();

    let defs = [
        ("architect", "Architect", "世界骨架"),
        ("casting", "Casting", "角色铸造"),
        ("showrunner", "Showrunner", "节拍"),
        ("actor", "Actor", "角色意图"),
        ("arbiter", "Arbiter", "裁决"),
        ("writer", "Writer", "叙事"),
        ("critic", "Critic", "文笔"),
        ("auditor", "Auditor", "事实"),
        ("advocate", "Advocate", "辩护"),
        ("judge", "Judge", "定案"),
        ("archivist", "Archivist", "归档"),
    ];
    let agents: Vec<Value> = defs
        .iter()
        .map(|(key, name, role)| {
            let last = runs.iter().find(|r| r.role == *key);
            json!({
                "key": key,
                "name": name,
                "role": role,
                "status": if last.is_some() { "done" } else { "idle" },
                "lastOutput": last
                    .map(|r| format!("{} · {} tok · {} ms", r.model, r.prompt_tokens + r.completion_tokens, r.latency_ms))
                    .unwrap_or_default()
            })
        })
        .collect();

    Ok(json!({ "logs": logs, "beat": beat, "agents": agents }))
}
