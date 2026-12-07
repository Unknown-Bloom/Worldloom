//! 设置：读取、保存、连接测试。

use std::time::Duration;

use serde_json::{json, Value};
use tauri::State;
use wl_llm::{CompletionRequest, LlmError, Message, ResponseFormat, Role};

use crate::error::AppError;
use crate::settings::Settings;
use crate::AppState;

/// 连接测试的硬上限。Provider 自己已有 12 秒超时，这里再兜一层：
/// 无论底层（DNS、TLS、连接池）出什么幺蛾子，界面都必须在 18 秒内拿到一句话。
const PROBE_DEADLINE_SECS: u64 = 18;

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
    // 探测用短超时、零重试：连不上就立刻说清楚，不要让按钮转两分钟。
    let provider = crate::providers::build_probe(&settings).map_err(AppError::bad_request)?;
    let endpoint = probe_endpoint(&settings);
    let model = settings.provider.model.trim().to_string();
    let started = std::time::Instant::now();
    let req = CompletionRequest {
        model: model.clone(),
        system: "你是一个连接测试端点，只回复两个字。".into(),
        messages: vec![Message::new(Role::User, "回复：可用")],
        temperature: 0.0,
        max_tokens: 8,
        response: ResponseFormat::Text,
        task: Some("ping".into()),
        seed: None,
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(PROBE_DEADLINE_SECS),
        provider.complete(req),
    )
    .await;
    match outcome {
        Ok(Ok(resp)) => Ok(json!({
            "ok": true,
            "provider": settings.provider.provider,
            "model": resp.model,
            "endpoint": endpoint,
            "latencyMs": started.elapsed().as_millis() as u64,
            "message": resp.text.trim().chars().take(40).collect::<String>(),
        })),
        Ok(Err(err)) => Err(explain_probe_error(&err, &endpoint, &model)),
        Err(_) => Err(
            AppError::new("provider_timeout", "连接测试超时").with_detail(format!(
                "{PROBE_DEADLINE_SECS} 秒内没有收到任何响应。\n\
             请求地址：{endpoint}\n\
             模型：{model}\n\
             可能是网络不通、地址不可达，或该服务需要代理（应用不读取系统代理）。"
            )),
        ),
    }
}

/// 界面上显示「到底请求了哪个地址」——排查时这一行比任何错误码都有用。
fn probe_endpoint(settings: &Settings) -> String {
    let base = settings.provider.base_url.trim();
    match settings.provider.provider.as_str() {
        "mock" => "本地 Mock（不联网）".to_string(),
        "ollama" if base.is_empty() => wl_llm::chat_endpoint("http://127.0.0.1:11434/v1"),
        _ => wl_llm::chat_endpoint(base),
    }
}

/// 把 `LlmError` 翻译成「用户能照着改」的一句话。
///
/// 原始错误照旧附在末尾：翻译负责指向，原文负责兜底。
fn explain_probe_error(err: &LlmError, endpoint: &str, model: &str) -> AppError {
    let (code, message, hint) = match err {
        LlmError::Auth => (
            "provider_auth",
            "API Key 被拒绝",
            "检查 Key 是否完整、有没有多余空格或换行，以及该模型是否对当前账号开放。",
        ),
        LlmError::Timeout => (
            "provider_timeout",
            "请求超时",
            "服务端没有在限时内返回。若接口在境外，先确认当前网络能直连（应用不读取系统代理）。",
        ),
        LlmError::RateLimited => (
            "provider_rate_limited",
            "被限流",
            "同一 Key 请求太密或额度用尽，稍后再试或换 Key。",
        ),
        LlmError::Http { status: 404, .. } => (
            "provider_not_found",
            "接口地址不对（404）",
            "Base URL 通常以 /v1 结尾，例如 https://api.deepseek.com/v1。",
        ),
        LlmError::Http { status: 401, .. } | LlmError::Http { status: 403, .. } => (
            "provider_auth",
            "API Key 被拒绝",
            "检查 Key 是否完整，以及该模型是否对当前账号开放。",
        ),
        LlmError::Http { status: 400, .. } => (
            "provider_bad_request",
            "请求被拒绝（400）",
            "多半是模型名不对，或该接口不接受当前参数。",
        ),
        LlmError::Http { .. } => (
            "provider_http",
            "服务端返回错误",
            "地址能连通，但服务端拒绝了这次请求；下面有原文。",
        ),
        LlmError::BadResponse(_) => (
            "provider_bad_response",
            "返回的不是 OpenAI 兼容格式",
            "可能打到了网页或网关错误页，确认地址指向 API 而不是站点首页。",
        ),
        LlmError::Io(_) => (
            "provider_network",
            "网络请求失败",
            io_hint(&err.to_string()),
        ),
        _ => (
            "provider_error",
            "连接失败",
            "换一个模型源试试，或稍后重试。",
        ),
    };

    let mut detail = format!("请求地址：{endpoint}\n模型：{model}\n提示：{hint}");
    let raw = match err {
        LlmError::Http { status, body } => format!("HTTP {status}：{}", body.trim()),
        other => other.to_string(),
    };
    let raw = raw.trim();
    if !raw.is_empty() {
        detail.push_str(&format!("\n原始信息：{}", truncate(raw, 400)));
    }
    AppError::new(code, message).with_detail(detail)
}

/// 传输层错误五花八门，但用户要的只有「是网断了、还是地址写错了」。
fn io_hint(raw: &str) -> &'static str {
    let text = raw.to_ascii_lowercase();
    if text.contains("dns") || text.contains("name or service") || text.contains("lookup") {
        "域名解析失败：检查 Base URL 拼写，以及当前网络是否有 DNS 污染。"
    } else if text.contains("certificate") || text.contains("tls") || text.contains("handshake") {
        "TLS 握手失败：网络中间设备可能拦截了 HTTPS，换网络再试。"
    } else if text.contains("refused") {
        "服务器拒绝连接：地址或端口不对，本地 Ollama 要确认服务已启动。"
    } else if text.contains("timed out") || text.contains("timeout") {
        "连接超时：网络不通或被阻断。"
    } else if text.contains("unreachable") {
        "网络不可达：先确认设备已联网。"
    } else {
        "检查 Base URL、网络连接，或换一个可直连的服务商。"
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}
