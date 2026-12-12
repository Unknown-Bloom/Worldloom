//! 控制台产品经理（Producer）：对话历史、一轮问答与任务派发。
//!
//! 产品经理不只给选项：它会把任务归一化、标好接手 Agent，并在用户授权
//! （或直接下命令）时立刻派给团队。即使模型把类型写错，派发也会按
//! `wl_agents::delegate` 的确定性规则落到正确的链路上。

use std::sync::Arc;

use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use wl_agents::{delegate, ProducerSuggestion, TaskKind};
use wl_core::IssueStatus;
use wl_engine::{EventSink, ThoughtRelay};
use wl_store::{AgentRun, PmMessage};

use crate::commands::dispatch;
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
    selected: Option<ProducerSuggestion>,
    autonomy_mode: Option<String>,
) -> Result<Vec<PmMessage>, AppError> {
    let message = message.trim().to_string();
    if message.is_empty() {
        return Err(AppError::bad_request("说点什么再发给我"));
    }
    // 用户点的是历史建议：清掉上次的派发痕迹，交回产品经理重新判断。
    let selected = selected.map(|mut action| {
        action.auto = false;
        action.status.clear();
        action.job_id.clear();
        action
    });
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
    ctx.max_tokens = settings.limits.producer_max_tokens.max(256);
    ctx.max_repairs = settings.limits.max_repairs;
    ctx.max_tokens_ceiling = settings.limits.truncation_max_tokens;

    let mut out = wl_agents::producer(
        &ctx,
        &world,
        &state_data,
        &open_issues,
        &pairs,
        &active_tasks,
        selected.as_ref(),
        &message,
        settings.limits.max_suggestions as usize,
    )
    .await
    .map_err(|e| AppError::new("producer", "产品经理没有接上话").with_detail(e.to_string()))?;
    relay.flush_all();

    // 模型这一轮可能跑了几十秒，派发前再确认一次团队状态。
    let busy = dispatch::busy_jobs(&state.jobs, &world_id);

    // 先把类型与接单人归一化：模型写错 kind 也不会让任务掉在地上。
    delegate::normalize_suggestions_with(
        &mut out.suggestions,
        &message,
        settings.limits.max_chapters_per_run,
    );

    // 派不派、派哪条，由产品经理的 decision 决定；
    // 用户点选建议只是把选择权交回给它，不再由前端直接开工。
    let decision = out.decision.trim().to_ascii_lowercase();
    let allow_dispatch = settings.generation.producer_auto || selected.is_some();
    let mut target: Option<(Option<usize>, ProducerSuggestion)> = None;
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
    } else if allow_dispatch {
        match decision.as_str() {
            "ask" | "decline" => {
                // 产品经理明确要先问或先不做，尊重它的判断。
            }
            "execute" => {
                let auto = out
                    .suggestions
                    .iter()
                    .position(|s| s.auto && TaskKind::from_suggestion(s).executable());
                if let Some(index) = auto {
                    target = Some((Some(index), out.suggestions[index].clone()));
                } else if let Some(chosen) = selected.clone() {
                    target = Some((None, chosen));
                } else if let Some(index) = out
                    .suggestions
                    .iter()
                    .position(|s| TaskKind::from_suggestion(s).executable())
                {
                    target = Some((Some(index), out.suggestions[index].clone()));
                }
            }
            _ => {
                // 模型没给 decision：用户点选时，只要回复不是在问，就按选中项执行；
                // 普通对话沿用原来的确定性派发规则。
                if let Some(chosen) = selected.clone() {
                    if !delegate::reply_needs_confirmation(&out.reply) {
                        let auto = out.suggestions.iter().position(|s| {
                            s.auto && TaskKind::from_suggestion(s).executable()
                        });
                        target = auto
                            .map(|index| (Some(index), out.suggestions[index].clone()))
                            .or(Some((None, chosen)));
                    }
                } else if let Some(index) = delegate::pick_auto(&message, &out.suggestions) {
                    target = Some((Some(index), out.suggestions[index].clone()));
                }
            }
        }
    }

    if let Some((index, suggestion)) = target {
        match dispatch::dispatch(
            &app,
            state.inner(),
            &world_id,
            suggestion.clone(),
            &message,
            autonomy_mode.clone(),
            settings.limits.max_chapters_per_run,
        ) {
            Ok(outcome) => {
                if let Some(index) = index {
                    out.suggestions[index].status = "dispatched".into();
                    out.suggestions[index].job_id = outcome.job_id.clone();
                } else {
                    // 用户点的是历史建议：把这次派出的任务带回本轮回复，
                    // 界面才能把「已派出」标在对应按钮上。
                    let mut dispatched = suggestion;
                    dispatched.status = "dispatched".into();
                    dispatched.job_id = outcome.job_id.clone();
                    if let Some(index) = out.suggestions.iter().position(|item| {
                        item.label == dispatched.label && item.kind == dispatched.kind
                    }) {
                        out.suggestions[index].status = "dispatched".into();
                        out.suggestions[index].job_id = outcome.job_id.clone();
                    } else {
                        out.suggestions.insert(0, dispatched);
                    }
                }
                dispatch_note = format!("\n\n{}", outcome.message);
            }
            Err(err) => {
                if let Some(index) = index {
                    out.suggestions[index].status = "failed".into();
                }
                dispatch_note = format!("\n\n想直接派出去，但没成功：{}", err.message);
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
