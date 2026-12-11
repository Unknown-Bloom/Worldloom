//! 控制台产品经理（Producer）：对话历史、一轮问答与任务派发。
//!
//! 产品经理不只给选项：它会把任务归一化、标好接手 Agent，并在用户授权
//! （或直接下命令）时立刻派给团队。即使模型把类型写错，派发也会按
//! `wl_agents::delegate` 的确定性规则落到正确的链路上。

use std::sync::Arc;

use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use wl_agents::{delegate, ProducerSuggestion};
use wl_core::IssueStatus;
use wl_engine::{EventSink, ThoughtRelay};
use wl_store::{AgentRun, PmMessage};

use crate::commands::dispatch::{self, DispatchOutcome};
use crate::error::AppError;
use crate::settings::Settings;
use crate::sink::TauriSink;
use crate::AppState;

const HISTORY_LIMIT: usize = 60;
const PROMPT_HISTORY: usize = 12;

#[tauri::command]
pub fn pm_history(
    state: State<'_, AppState>,
    world_id: String,
) -> Result<Vec<PmMessage>, AppError> {
    Ok(state.db.list_pm_messages(&world_id, HISTORY_LIMIT)?)
}

#[tauri::command]
pub fn pm_clear(state: State<'_, AppState>, world_id: String) -> Result<(), AppError> {
    state.db.clear_pm_messages(&world_id)?;
    Ok(())
}

#[tauri::command]
pub async fn pm_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    message: String,
    autonomy_mode: Option<String>,
) -> Result<Vec<PmMessage>, AppError> {
    let message = message.trim().to_string();
    if message.is_empty() {
        return Err(AppError::bad_request("说点什么再发给我"));
    }
    let world = state
        .db
        .get_world(&world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let state_data = state.db.load_state(&world_id)?;
    let issues = state.db.list_issues(&world_id, None)?;
    let open_issues: Vec<_> = issues
        .into_iter()
        .filter(|i| matches!(i.status, IssueStatus::Open | IssueStatus::HumanPending))
        .collect();
    let history = state.db.list_pm_messages(&world_id, PROMPT_HISTORY)?;
    let pairs: Vec<(String, String)> = history
        .iter()
        .map(|m| (m.role.clone(), m.content.clone()))
        .collect();

    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let model = settings.provider.model.clone();
    let busy = dispatch::busy_jobs(&state.jobs, &world_id);
    let active_tasks: Vec<String> = busy
        .iter()
        .map(|(label, id)| format!("{label}（任务 {id}）"))
        .collect();
    let pm_sink: Arc<dyn EventSink> = Arc::new(TauriSink {
        app: app.clone(),
        job_id: "pm".into(),
    });
    let relay = Arc::new(ThoughtRelay::new(
        pm_sink,
        settings.generation.show_thinking,
    ));
    let mut ctx = wl_agents::AgentCtx::new(provider.as_ref(), &model)
        .with_profiles(settings.profiles())
        .with_observer(relay.clone());
    ctx.temperature = 0.6;
    ctx.max_tokens = 2048;

    let mut out = wl_agents::producer(
        &ctx,
        &world,
        &state_data,
        &open_issues,
        &pairs,
        &active_tasks,
        &message,
    )
    .await
    .map_err(|e| AppError::new("producer", "产品经理没有接上话").with_detail(e.to_string()))?;
    relay.flush_all();

    // 先把类型与接单人归一化：模型写错 kind 也不会让任务掉在地上。
    delegate::normalize_suggestions(&mut out.suggestions, &message);

    // 用户把决定权交出来，或直接下了命令：产品经理自己派活。
    let mut dispatch_note = String::new();
    if !busy.is_empty() {
        for suggestion in &mut out.suggestions {
            suggestion.auto = false;
        }
        let waiting = busy
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>()
            .join("、");
        dispatch_note = format!("\n\n{waiting} 还在跑，这一轮我先不重复派任务；等它结束再动手。");
    } else if settings.generation.producer_auto {
        if let Some(index) = delegate::pick_auto(&message, &out.suggestions) {
            let suggestion = out.suggestions[index].clone();
            match dispatch::dispatch(
                &app,
                state.inner(),
                &world_id,
                suggestion,
                &message,
                autonomy_mode.clone(),
            ) {
                Ok(outcome) => {
                    out.suggestions[index].status = "dispatched".into();
                    out.suggestions[index].job_id = outcome.job_id.clone();
                    dispatch_note = format!("\n\n{}", outcome.message);
                }
                Err(err) => {
                    out.suggestions[index].status = "failed".into();
                    dispatch_note = format!("\n\n想直接派出去，但没成功：{}", err.message);
                }
            }
        }
    }

    let suggestions = serde_json::to_value(&out.suggestions).unwrap_or_else(|_| json!([]));
    let now = chrono::Utc::now().to_rfc3339();
    let user_message = PmMessage {
        id: format!("pm_{}", uuid::Uuid::new_v4().simple()),
        world_id: world_id.clone(),
        role: "user".into(),
        content: message,
        suggestions: json!([]),
        created_at: now.clone(),
    };
    let base_reply = if out.reply.trim().is_empty() {
        "我在听。你想先往哪走：继续写、补设定，还是先把问题清单过一遍？".to_string()
    } else {
        out.reply.trim().to_string()
    };
    let reply = PmMessage {
        id: format!("pm_{}", uuid::Uuid::new_v4().simple()),
        world_id: world_id.clone(),
        role: "assistant".into(),
        content: format!("{base_reply}{dispatch_note}"),
        suggestions,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    state.db.insert_pm_message(&user_message)?;
    state.db.insert_pm_message(&reply)?;

    for t in ctx.take_traces() {
        let usage = wl_llm::Usage {
            prompt_tokens: t.prompt_tokens,
            completion_tokens: t.completion_tokens,
        };
        let cost = wl_llm::cost_cny(&t.model, usage);
        let _ = state.db.log_run(&AgentRun {
            id: format!("run_{}", uuid::Uuid::new_v4().simple()),
            world_id: world_id.clone(),
            chapter_id: None,
            role: t.task.clone(),
            model: t.model.clone(),
            provider: provider.name().to_string(),
            prompt_tokens: t.prompt_tokens,
            completion_tokens: t.completion_tokens,
            cost_cny: cost,
            latency_ms: t.latency_ms,
            correction_layer: t.repairs,
            status: if t.degraded { "degraded" } else { "ok" }.into(),
            error: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        });
        let _ = app.emit(
            "log://line",
            json!({
                "jobId": "pm",
                "ts": chrono::Local::now().format("%H:%M:%S").to_string(),
                "agent": "producer",
                "action": "陪你聊了一轮，给出下一步选项",
                "tokens": t.prompt_tokens + t.completion_tokens,
                "ms": t.latency_ms
            }),
        );
    }

    Ok(vec![user_message, reply])
}

/// 用户点选一条建议：把任务交给对应 Agent。
///
/// 这里不要求前端理解 `kind` 的全部同义词——归一化在宿主完成，前端只负责显示
/// 返回的 `assignee` 与 `jobId`。
#[tauri::command]
pub fn pm_dispatch(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    suggestion: ProducerSuggestion,
    autonomy_mode: Option<String>,
) -> Result<DispatchOutcome, AppError> {
    dispatch::dispatch(
        &app,
        state.inner(),
        &world_id,
        suggestion,
        "",
        autonomy_mode,
    )
}
