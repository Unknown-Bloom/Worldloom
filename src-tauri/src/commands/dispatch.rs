//! 产品经理任务派发：把一张归一化后的任务单真正交到团队手里。
//!
//! 两个入口共用这一层：
//! - `pm_chat`：用户点选建议后，产品经理重新判断，再决定是否派发；
//! - 后台任务启动：真正把归一化后的任务交给对应引擎链路。
//!
//! 类型归一化在 `wl_agents::delegate`，这里只负责按最终类型启动对应的引擎链路。
//! 因此即使模型把「改设定」写成 `freeform`，Worldsmith 仍然会收到这张单子。

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use wl_agents::{delegate, ProducerSuggestion, TaskKind};
use wl_engine::{EngineDeps, EventSink, ThoughtRelay};
use wl_store::Db;

use crate::error::AppError;
use crate::jobs::JobManager;
use crate::providers;
use crate::settings::Settings;
use crate::sink::TauriSink;
use crate::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchOutcome {
    /// 归一化后的任务类型。
    pub kind: String,
    /// 主责 Agent。
    pub assignee: String,
    /// 后台任务 id；导航型任务为空。
    pub job_id: String,
    /// 给用户看的一句话。
    pub message: String,
    /// 需要跳转的页面；不需要时为空。
    pub navigate: String,
}

/// 把设置页的上限翻译成引擎参数。
pub fn engine_limits(settings: &Settings) -> wl_engine::EngineLimits {
    let limits = &settings.limits;
    wl_engine::EngineLimits {
        max_output_tokens: limits.agent_max_tokens,
        max_repairs: limits.max_repairs,
        max_tokens_ceiling: limits.truncation_max_tokens,
        max_entities_per_expand: limits.max_entities_per_expand as usize,
        context_recent: limits.context_recent_chapters as usize,
        context_settings: limits.context_settings_chars as usize,
        context_memory: limits.context_memory_chars as usize,
        context_search_hits: limits.context_search_hits as usize,
        context_entities: limits.context_entities as usize,
        context_hooks: limits.context_hooks as usize,
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "generate" => "写作组",
        "expand" => "设定组",
        "rewrite" => "重写任务",
        "audit" => "稽核任务",
        _ => "团队任务",
    }
}

/// 同一座世界里正在改写状态的任务。
///
/// 写作、扩充设定、整章重写都会读改写同一份 `WorldState`；并发跑会让
/// 「上一章 + 1」和事实写入互相打架。稽核是只读的，不在此列。
pub fn busy_jobs(jobs: &JobManager, world_id: &str) -> Vec<(String, String)> {
    jobs.list()
        .into_iter()
        .filter(|job| {
            job.world_id == world_id
                && job.running
                && matches!(job.kind.as_str(), "generate" | "expand" | "rewrite")
        })
        .map(|job| (kind_label(&job.kind).to_string(), job.id))
        .collect()
}

/// 派新任务前确认团队没在跑另一条会改状态的链路。
pub fn ensure_team_idle(jobs: &JobManager, world_id: &str) -> Result<(), AppError> {
    if let Some((label, id)) = busy_jobs(jobs, world_id).first() {
        return Err(
            AppError::new("team_busy", "团队正在忙").with_detail(format!(
                "{label} 还在跑（{id}）。等它结束再派新任务，避免同一章被两条链路同时改写。"
            )),
        );
    }
    Ok(())
}

/// 派发一张任务单。`message` 是用户原话，用于修正缺失的 instruction。
pub fn dispatch(
    app: &AppHandle,
    state: &AppState,
    world_id: &str,
    mut suggestion: ProducerSuggestion,
    message: &str,
    autonomy_mode: Option<String>,
    max_chapters: u32,
) -> Result<DispatchOutcome, AppError> {
    let kind = delegate::normalize_suggestion_with(&mut suggestion, message, max_chapters);
    let assignee = if suggestion.assignee.trim().is_empty() {
        kind.assignee().to_string()
    } else {
        suggestion.assignee.clone()
    };

    match kind {
        TaskKind::Write => {
            let chapters = suggestion
                .params
                .get("chapters")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1)
                .max(1) as u32;
            let guidance = suggestion
                .params
                .get("guidance")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let job_id = spawn_generation(
                app.clone(),
                state.db.clone(),
                state.jobs.clone(),
                world_id.to_string(),
                chapters,
                autonomy_mode,
                guidance,
            )?;
            Ok(DispatchOutcome {
                kind: kind.as_str().into(),
                assignee,
                job_id,
                message: delegate::dispatch_note(kind).into(),
                navigate: String::new(),
            })
        }
        TaskKind::ExpandWorld => {
            let instruction = suggestion
                .params
                .get("instruction")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let job_id = spawn_expansion(
                app.clone(),
                state.db.clone(),
                state.jobs.clone(),
                world_id.to_string(),
                instruction,
            )?;
            Ok(DispatchOutcome {
                kind: kind.as_str().into(),
                assignee,
                job_id,
                message: delegate::dispatch_note(kind).into(),
                navigate: String::new(),
            })
        }
        TaskKind::ReviewIssues => Ok(DispatchOutcome {
            kind: kind.as_str().into(),
            assignee,
            job_id: String::new(),
            message: delegate::dispatch_note(kind).into(),
            navigate: format!("/issues/{world_id}"),
        }),
        TaskKind::TuneStyle => Ok(DispatchOutcome {
            kind: kind.as_str().into(),
            assignee,
            job_id: String::new(),
            message: delegate::dispatch_note(kind).into(),
            navigate: "/settings".into(),
        }),
        TaskKind::Freeform => Ok(DispatchOutcome {
            kind: kind.as_str().into(),
            assignee,
            job_id: String::new(),
            message: delegate::dispatch_note(kind).into(),
            navigate: String::new(),
        }),
    }
}

/// 后台启动一轮续写，立刻返回 job id。
pub fn spawn_generation(
    app: AppHandle,
    db: Db,
    jobs: JobManager,
    world_id: String,
    chapters: u32,
    autonomy_mode: Option<String>,
    guidance: String,
) -> Result<String, AppError> {
    ensure_team_idle(&jobs, &world_id)?;
    let world = db
        .get_world(&world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let settings = Settings::load(&db)?;
    let provider = providers::build(&settings).map_err(AppError::bad_request)?;
    // 章数上限由设置决定；委派层已经按同一个上限归一化过，这里只兜底。
    let chapters = chapters.clamp(1, settings.limits.max_chapters_per_run.max(1));
    let limits = engine_limits(&settings);

    let (job_id, cancel) = jobs.create("generate", &world_id);
    let job = job_id.clone();
    let model = settings.provider.model.clone();
    let temperature = settings.generation.temperature;
    let target_words = settings.generation.chapter_words;
    let rewrite_limit = settings.generation.rewrite_limit;
    let show_thinking = settings.generation.show_thinking;
    let agents = settings.profiles();
    let mode = match autonomy_mode
        .as_deref()
        .unwrap_or(&settings.generation.autonomy)
    {
        "auto" => wl_engine::Autonomy::Auto,
        "confirm" => wl_engine::Autonomy::Confirm,
        _ => wl_engine::Autonomy::Semi,
    };
    let premise = world.premise.clone();

    tauri::async_runtime::spawn(async move {
        let _guard = crate::jobs::JobGuard::new(&jobs, &job);
        let sink: Arc<dyn EventSink> = Arc::new(TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
        let observer: Option<Arc<dyn wl_agents::AgentObserver>> = if show_thinking {
            Some(Arc::new(ThoughtRelay::new(sink.clone(), true)))
        } else {
            None
        };
        let deps = EngineDeps {
            db: &db,
            provider: provider.as_ref(),
            model: &model,
            temperature,
            agents,
            sink,
            observer,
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
            guidance: if guidance.trim().is_empty() {
                premise
            } else {
                guidance
            },
            producer_review: settings.generation.producer_review,
            limits,
        };
        match wl_engine::run(deps, opts).await {
            Ok(_) => jobs.finish(&job),
            Err(err) => {
                let _ = app.emit(
                    "job://error",
                    serde_json::json!({ "jobId": job, "message": err.to_string() }),
                );
                jobs.fail(&job);
            }
        }
    });

    Ok(job_id)
}

/// 后台启动一轮设定扩充，立刻返回 job id。
pub fn spawn_expansion(
    app: AppHandle,
    db: Db,
    jobs: JobManager,
    world_id: String,
    instruction: String,
) -> Result<String, AppError> {
    if instruction.trim().is_empty() {
        return Err(AppError::bad_request("告诉我要往哪个方向扩充"));
    }
    ensure_team_idle(&jobs, &world_id)?;
    db.get_world(&world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let settings = Settings::load(&db)?;
    let provider = providers::build(&settings).map_err(AppError::bad_request)?;
    let limits = engine_limits(&settings);

    let (job_id, cancel) = jobs.create("expand", &world_id);
    let job = job_id.clone();
    let model = settings.provider.model.clone();
    let show_thinking = settings.generation.show_thinking;
    let agents = settings.profiles();

    tauri::async_runtime::spawn(async move {
        let _guard = crate::jobs::JobGuard::new(&jobs, &job);
        let sink: Arc<dyn EventSink> = Arc::new(TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
        let observer: Option<Arc<dyn wl_agents::AgentObserver>> = if show_thinking {
            Some(Arc::new(ThoughtRelay::new(sink.clone(), true)))
        } else {
            None
        };
        let deps = EngineDeps {
            db: &db,
            provider: provider.as_ref(),
            model: &model,
            temperature: 0.55,
            agents,
            sink,
            observer,
            cancel,
        };
        let result = wl_engine::expand_world(
            deps,
            wl_engine::ExpandOptions {
                world_id,
                instruction,
                limits,
            },
        )
        .await;
        match result {
            Ok(_) => jobs.finish(&job),
            Err(err) => {
                let _ = app.emit(
                    "job://error",
                    serde_json::json!({ "jobId": job, "message": err.to_string() }),
                );
                jobs.fail(&job);
            }
        }
    });

    Ok(job_id)
}
