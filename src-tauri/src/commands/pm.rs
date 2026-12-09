//! 控制台产品经理（Producer）：对话历史与一轮问答。
//!
//! 这里不碰引擎 tick，也不写正文：PM 只负责把用户的话翻译成下一步选项。
//! 真正执行（续写 / 扩充设定）由前端拿到结构化 `suggestions` 后调用现有命令。

use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use wl_core::IssueStatus;
use wl_store::{AgentRun, PmMessage};

use crate::error::AppError;
use crate::settings::Settings;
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
    let mut ctx =
        wl_agents::AgentCtx::new(provider.as_ref(), &model).with_profiles(settings.profiles());
    ctx.temperature = 0.6;
    ctx.max_tokens = 2048;

    let out = wl_agents::producer(&ctx, &world, &state_data, &open_issues, &pairs, &message)
        .await
        .map_err(|e| AppError::new("producer", "产品经理没有接上话").with_detail(e.to_string()))?;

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
    let reply_text = if out.reply.trim().is_empty() {
        "我在听。你想先往哪走：继续写、补设定，还是先把问题清单过一遍？".to_string()
    } else {
        out.reply.trim().to_string()
    };
    let reply = PmMessage {
        id: format!("pm_{}", uuid::Uuid::new_v4().simple()),
        world_id: world_id.clone(),
        role: "assistant".into(),
        content: reply_text,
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
