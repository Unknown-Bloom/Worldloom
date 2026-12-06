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

/// 保存设置。
///
/// 入参是**补丁**而不是整份设置：界面上可能只改一个开关（比如控制台切自治档），
/// 传整份对象等于要求所有调用方都先读一遍，容易把并发修改覆盖掉。
#[tauri::command]
pub fn settings_set(state: State<'_, AppState>, patch: Value) -> Result<Settings, AppError> {
    let mut merged = serde_json::to_value(Settings::load(&state.db)?)
        .map_err(|e| AppError::new("settings", "设置读取失败").with_detail(e.to_string()))?;
    merge_json(&mut merged, patch);
    let settings: Settings = serde_json::from_value(merged)
        .map_err(|e| AppError::new("settings", "设置格式不对").with_detail(e.to_string()))?;
    settings.save(&state.db)?;
    Ok(settings)
}

/// 递归合并：对象逐键覆盖，其余类型直接替换。
fn merge_json(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(dst), Value::Object(src)) => {
            for (key, value) in src {
                merge_json(dst.entry(key).or_insert(Value::Null), value);
            }
        }
        (dst, src) => *dst = src,
    }
}

#[tauri::command]
pub async fn provider_test(
    state: State<'_, AppState>,
    settings: Option<Settings>,
) -> Result<Value, AppError> {
    // 界面上刚改的 key 还没保存就点测试，应该测新值而不是库里的旧值。
    let settings = match settings {
        Some(s) => s,
        None => Settings::load(&state.db)?,
    };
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
