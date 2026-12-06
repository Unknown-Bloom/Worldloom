//! 设置：读取、保存、连接测试。

use serde_json::{json, Value};
use tauri::State;
use wl_llm::{CompletionRequest, Message, ResponseFormat, Role};

use crate::error::AppError;
use crate::settings::Settings;
use crate::AppState;

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Result<Settings, AppError> {
    Ok(Settings::load(&state.db)?)
}

#[tauri::command]
pub fn settings_set(state: State<'_, AppState>, settings: Settings) -> Result<Settings, AppError> {
    settings.save(&state.db)?;
    Ok(settings)
}

#[tauri::command]
pub async fn provider_test(state: State<'_, AppState>) -> Result<Value, AppError> {
    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let started = std::time::Instant::now();
    let req = CompletionRequest {
        model: settings.provider.model.clone(),
        system: "你是一个连接测试端点，只回复两个字。".into(),
        messages: vec![Message::new(Role::User, "回复：可用")],
        temperature: 0.0,
        max_tokens: 16,
        response: ResponseFormat::Text,
        task: Some("ping".into()),
        seed: None,
    };
    match provider.complete(req).await {
        Ok(resp) => Ok(json!({
            "ok": true,
            "provider": provider.name(),
            "model": resp.model,
            "latencyMs": started.elapsed().as_millis() as u64,
            "message": resp.text.chars().take(40).collect::<String>(),
        })),
        Err(err) => Err(AppError::new("provider", "连接失败").with_detail(err.to_string())),
    }
}
