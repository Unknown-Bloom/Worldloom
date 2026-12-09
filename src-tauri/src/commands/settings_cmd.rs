//! 设置：读取、保存、连接测试。

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::State;
use wl_llm::{
    CompletionRequest, LlmError, LlmProvider, Message, OpenAiProvider, ResponseFormat, Role,
};

use crate::error::AppError;
use crate::settings::Settings;
use crate::AppState;

/// 每个探测步骤自己的硬上限。步骤内已有更短的请求超时，这里只兜「连挂都没挂上」的情况。
const MODELS_DEADLINE_SECS: u64 = 16;
const BALANCE_DEADLINE_SECS: u64 = 15;
const CHAT_DEADLINE_SECS: u64 = 20;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMetaView {
    pub key: String,
    pub name: String,
    pub role: String,
    pub llm: bool,
    pub default_thinking: String,
    pub default_prompt: String,
}

/// 设置页的 Agent 目录：显示名、默认思考强度与默认提示词。
///
/// 没有这一步，前端就得把提示词再抄一份，改一处忘一处。
#[tauri::command]
pub fn agent_catalog() -> Vec<AgentMetaView> {
    wl_agents::prompts::AGENTS
        .iter()
        .map(|meta| AgentMetaView {
            key: meta.key.to_string(),
            name: meta.name.to_string(),
            role: meta.role.to_string(),
            llm: meta.llm,
            default_thinking: meta.default_thinking.to_string(),
            default_prompt: wl_agents::prompts::base(meta.key).to_string(),
        })
        .collect()
}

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

/// 连接测试的第 `step` 步。
///
/// 拆成三步而不是一个大请求，是因为「没反应」本身没法排查：
/// - `models`：`GET /models`，一次验完 DNS、TCP、TLS、鉴权，还能顺带核对模型名；
/// - `balance`：`GET /user/balance`，余额为零时 `POST` 必然 402，先说清楚；
/// - `chat`：真正发一次最小对话，确认能出字。
///
/// 每步都是独立命令，界面能一步一亮，卡在哪步一目了然。
#[tauri::command]
pub async fn provider_probe(
    state: State<'_, AppState>,
    settings: Option<Settings>,
    step: String,
) -> Result<Value, AppError> {
    // 界面上刚改的 key 还没保存就点测试，应该测新值而不是库里的旧值。
    let settings = match settings {
        Some(s) => s,
        None => Settings::load(&state.db)?,
    };
    if crate::providers::is_mock(&settings) {
        return Ok(json!({ "mock": true, "ms": 0 }));
    }
    let provider = crate::providers::build_probe(&settings).map_err(AppError::bad_request)?;
    let base = settings.provider.base_url.trim().to_string();
    let model = settings.provider.model.trim().to_string();
    match step.as_str() {
        "models" => step_models(&provider, &base, &model).await,
        "balance" => step_balance(&provider, &base, &model).await,
        "chat" => step_chat(&provider, &base, &model).await,
        other => Err(AppError::bad_request(format!("未知的测试步骤：{other}"))),
    }
}

async fn step_models(
    provider: &OpenAiProvider,
    base: &str,
    model: &str,
) -> Result<Value, AppError> {
    let url = wl_llm::models_endpoint(base);
    let started = Instant::now();
    let call = provider.list_models(Duration::from_secs(crate::providers::PROBE_TIMEOUT_SECS));
    match tokio::time::timeout(Duration::from_secs(MODELS_DEADLINE_SECS), call).await {
        Ok(Ok(models)) => {
            let ids: Vec<String> = models.into_iter().map(|info| info.id).collect();
            let found = ids.iter().any(|id| id == model);
            Ok(json!({
                "url": url,
                "models": ids,
                "modelFound": found,
                "ms": started.elapsed().as_millis() as u64,
            }))
        }
        Ok(Err(err)) => Err(explain_probe_error(&err, &url, model, "models")),
        Err(_) => Err(deadline_error(&url, model, MODELS_DEADLINE_SECS)),
    }
}

async fn step_balance(
    provider: &OpenAiProvider,
    base: &str,
    model: &str,
) -> Result<Value, AppError> {
    let url = wl_llm::balance_endpoint(base);
    let started = Instant::now();
    let call = provider.balance(Duration::from_secs(crate::providers::PROBE_TIMEOUT_SECS));
    match tokio::time::timeout(Duration::from_secs(BALANCE_DEADLINE_SECS), call).await {
        Ok(Ok(Some(balance))) => Ok(json!({
            "url": url,
            "supported": true,
            "balance": balance,
            "ms": started.elapsed().as_millis() as u64,
        })),
        // 非 DeepSeek 的服务没有这个接口，不算失败。
        Ok(Ok(None)) => Ok(json!({
            "url": url,
            "supported": false,
            "ms": started.elapsed().as_millis() as u64,
        })),
        Ok(Err(err)) => Err(explain_probe_error(&err, &url, model, "balance")),
        Err(_) => Err(deadline_error(&url, model, BALANCE_DEADLINE_SECS)),
    }
}

async fn step_chat(provider: &OpenAiProvider, base: &str, model: &str) -> Result<Value, AppError> {
    let url = wl_llm::chat_endpoint(base);
    let started = Instant::now();
    let req = CompletionRequest {
        model: model.to_string(),
        system: "你是一个连接测试端点，只回复两个字。".into(),
        messages: vec![Message::new(Role::User, "回复：可用")],
        temperature: 0.0,
        max_tokens: 16,
        response: ResponseFormat::Text,
        task: Some("ping".into()),
        seed: None,
        // 连接测试必须秒回：即使模型默认开思考也由 Provider 配置强制关闭。
        thinking: None,
    };
    match tokio::time::timeout(
        Duration::from_secs(CHAT_DEADLINE_SECS),
        provider.complete(req),
    )
    .await
    {
        Ok(Ok(resp)) => Ok(json!({
            "url": url,
            "model": resp.model,
            "message": resp.text.trim().chars().take(40).collect::<String>(),
            "ms": started.elapsed().as_millis() as u64,
        })),
        Ok(Err(err)) => Err(explain_probe_error(&err, &url, model, "chat")),
        Err(_) => Err(deadline_error(&url, model, CHAT_DEADLINE_SECS)),
    }
}

fn deadline_error(url: &str, model: &str, secs: u64) -> AppError {
    AppError::new("provider_timeout", "这一步超时了").with_detail(format!(
        "{secs} 秒内没有收到任何响应。\n\
         请求地址：{url}\n\
         模型：{model}\n\
         提示：能连上却迟迟不回，多半是网络被限制或服务端把请求挂起了；\
         若接口在境外，先确认当前网络能直连（应用不读取系统代理）。"
    ))
}

/// 把 `LlmError` 翻译成「用户能照着改」的一句话。
///
/// 原始错误照旧附在末尾：翻译负责指向，原文负责兜底。
fn explain_probe_error(err: &LlmError, url: &str, model: &str, step: &str) -> AppError {
    let (code, message, hint) = match err {
        LlmError::Auth => (
            "provider_auth",
            "API Key 被拒绝",
            "检查 Key 是否完整、有没有多余空格或换行；DeepSeek 的 Key 以 sk- 开头，\
             在 platform.deepseek.com/api_keys 创建。",
        ),
        LlmError::Timeout => (
            "provider_timeout",
            "请求超时",
            "能连上但没在限时内返回。若接口在境外，先确认网络能直连（应用不读取系统代理）。",
        ),
        LlmError::RateLimited => (
            "provider_rate_limited",
            "被限流（429）",
            "同一 Key 请求太密或并发到顶，稍后再试。",
        ),
        LlmError::Http { status: 402, .. } => (
            "provider_balance",
            "账户余额不足（402）",
            "去 platform.deepseek.com 充值后再试；余额也能在「余额」那一步看到。",
        ),
        LlmError::Http { status: 404, .. } if step == "models" => (
            "provider_not_found",
            "找不到接口（404）",
            "DeepSeek 的 Base URL 是 https://api.deepseek.com（也可写成 .../v1）。\
             若填了完整的 /chat/completions 地址，请改回根地址。",
        ),
        LlmError::Http { status: 404, .. } => (
            "provider_not_found",
            "找不到接口（404）",
            "Base URL 通常以 /v1 结尾，DeepSeek 则可以是 https://api.deepseek.com。",
        ),
        LlmError::Http { status: 401, .. } | LlmError::Http { status: 403, .. } => (
            "provider_auth",
            "API Key 被拒绝",
            "检查 Key 是否完整，以及该 Key 是否有权访问这个模型。",
        ),
        LlmError::Http { status: 400, .. } | LlmError::Http { status: 422, .. } => (
            "provider_bad_request",
            "参数被拒绝",
            "多半是模型名不对。DeepSeek 现在只认 deepseek-flash 与 deepseek-v4-pro，\
             旧的 deepseek-chat 已下线。",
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

    let mut detail = format!("请求地址：{url}\n模型：{model}\n提示：{hint}");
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
        "域名解析失败：检查 Base URL 拼写，以及当前网络的 DNS。"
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
