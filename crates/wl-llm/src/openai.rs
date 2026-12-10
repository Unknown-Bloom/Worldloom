//! OpenAI 兼容 Provider（DeepSeek / Kimi / GLM / 硅基流动 / Ollama 均可用）。
//!
//! 主线只依赖 `POST {base_url}/chat/completions` 这一最小公共子集；
//! 另有两条只读接口用于自检：`GET /models`（验通链路与模型名）、
//! `GET /user/balance`（DeepSeek 专属，验余额）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::LlmProvider;
use crate::transport::{ReqwestTransport, Transport, TransportError};
use crate::types::{
    Capabilities, CompletionRequest, CompletionResponse, ResponseFormat, Role, StreamDelta, Usage,
};

/// OpenAI 兼容 Provider 配置。
#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    /// 服务地址，可填到根、`/v1` 或完整 `/chat/completions`，末尾斜杠会被归一化。
    pub base_url: String,
    /// API Key；本地 Ollama 等可留空，此时不发送 `Authorization`。
    pub api_key: String,
    /// 单次请求超时（秒），含排队、连接与读完响应体。
    pub timeout_secs: u64,
    /// 连接超时（秒）。DNS 与 TCP 握手卡住时先于总超时触发。
    pub connect_timeout_secs: u64,
    /// 暂时性失败（429/5xx/超时）的最大重试次数；连接测试传 0 以尽快给结论。
    pub max_retries: u32,
    /// 请求未指定模型时使用的默认模型。
    pub default_model: String,
    /// 额外请求头（如自定义网关的鉴权头）。
    pub extra_headers: Vec<(String, String)>,
    /// 是否显式关闭思考模式（DeepSeek V4 默认开启，自检时必须关掉才能秒回）。
    pub disable_thinking: bool,
    /// 是否用 SSE 流式请求（默认开）。关掉则改回一次性读取整包响应体。
    pub stream: bool,
}

impl OpenAiConfig {
    /// 构造配置，超时默认 60 秒、连接 10 秒、重试 3 次。
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        default_model: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: api_key.into(),
            timeout_secs: 60,
            connect_timeout_secs: 10,
            max_retries: 3,
            default_model: default_model.into(),
            extra_headers: Vec::new(),
            disable_thinking: false,
            stream: true,
        }
    }

    /// 开关流式（SSE）。
    ///
    /// 关掉后 `complete_stream` 退化为 [`OpenAiProvider::complete`]，只用于排查
    /// 「某网关的 SSE 实现有问题」；10 章这种长响应必须开着，否则整包 body 容易在
    /// 网关/读超时处被截断，表现为 `error decoding response body`。
    pub fn with_streaming(mut self, on: bool) -> Self {
        self.stream = on;
        self
    }

    /// 关闭思考模式（`thinking: {"type":"disabled"}`）。
    ///
    /// DeepSeek V4 起默认开启思考，一次「回两个字」的探测也可能先想上几十秒；
    /// 自检与固定格式抽取都应该关掉。
    pub fn without_thinking(mut self) -> Self {
        self.disable_thinking = true;
        self
    }

    /// 覆盖单次请求超时。
    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs.max(1);
        self
    }

    /// 覆盖连接超时。
    pub fn with_connect_timeout(mut self, secs: u64) -> Self {
        self.connect_timeout_secs = secs.max(1);
        self
    }

    /// 覆盖重试次数；0 表示一次不重试。
    pub fn with_retries(mut self, times: u32) -> Self {
        self.max_retries = times;
        self
    }
}

/// 由 `base_url` 推导真实的 `chat/completions` 地址。
///
/// 用户可能填到根、填到 `/v1`，也可能直接粘贴完整地址；三种都要能用。
pub fn chat_endpoint(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

/// `GET {base}/models` 地址。保留用户填的 `/v1`——OpenAI 与多数网关都要求它。
pub fn models_endpoint(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = base.strip_suffix("/chat/completions").unwrap_or(base);
    format!("{base}/models")
}

/// `GET {root}/user/balance` 地址（DeepSeek 专属）。
///
/// DeepSeek 文档给的是 `https://api.deepseek.com/user/balance`，
/// 不带 `/v1`，所以这里要把版本段剥掉。
pub fn balance_endpoint(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let base = base.strip_suffix("/chat/completions").unwrap_or(base);
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}/user/balance")
}

/// `GET /models` 里的一个模型。
#[derive(Debug, Clone, Deserialize)]
pub struct ModelInfo {
    /// 供 `model` 参数使用的标识符。
    pub id: String,
    /// 展示名（部分厂商返回）。
    #[serde(default)]
    pub name: Option<String>,
}

/// 账户余额（DeepSeek `/user/balance`）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    /// 是否还能调用 API。
    pub available: bool,
    /// 币种，如 `CNY`。
    pub currency: String,
    /// 可用总额（字符串，原样透传，避免浮点误差）。
    pub total: String,
    /// 赠送余额。
    pub granted: String,
    /// 充值余额。
    pub topped_up: String,
}

#[derive(Deserialize)]
struct BalanceEnvelope {
    #[serde(default)]
    is_available: bool,
    #[serde(default)]
    balance_infos: Vec<BalanceInfo>,
}

#[derive(Deserialize)]
struct BalanceInfo {
    #[serde(default)]
    currency: String,
    #[serde(default)]
    total_balance: String,
    #[serde(default)]
    granted_balance: String,
    #[serde(default)]
    topped_up_balance: String,
}

#[derive(Deserialize)]
struct ModelsEnvelope {
    #[serde(default)]
    data: Vec<ModelInfo>,
}

/// OpenAI 兼容 Provider。
pub struct OpenAiProvider {
    config: OpenAiConfig,
    transport: Arc<dyn Transport>,
    /// 退避基准（毫秒），默认 500；测试可调小以免拖慢用例。
    retry_base_ms: u64,
}

impl OpenAiProvider {
    /// 使用内置 `reqwest` 传输层构造。
    pub fn new(config: OpenAiConfig) -> Self {
        let transport = ReqwestTransport::with_connect_timeout(Duration::from_secs(
            config.connect_timeout_secs.max(1),
        ));
        Self {
            config,
            transport: Arc::new(transport),
            retry_base_ms: 500,
        }
    }

    /// 注入自定义传输层（仅供 crate 内测试）。
    #[cfg(test)]
    pub(crate) fn with_transport(config: OpenAiConfig, transport: Arc<dyn Transport>) -> Self {
        Self {
            config,
            transport,
            retry_base_ms: 500,
        }
    }

    /// 覆盖退避基准（仅供 crate 内测试，避免真实 sleep 拖慢用例）。
    #[cfg(test)]
    pub(crate) fn set_retry_base_ms(&mut self, ms: u64) {
        self.retry_base_ms = ms;
    }

    /// 归一化 endpoint：去首尾空白与尾部斜杠，缺 `/chat/completions` 则补上。
    pub fn endpoint(&self) -> String {
        chat_endpoint(&self.config.base_url)
    }

    /// 请求头。`Content-Type` 交给传输层统一补 —— 在这里再加一份就会变成两个同名头，
    /// 严格的网关（DeepSeek）会因此回 415。
    fn headers(&self) -> Vec<(String, String)> {
        let mut headers = Vec::new();
        // 从输入框粘贴来的 Key 常带尾随空格或换行；`HeaderValue` 会拒绝换行，
        // 于此静默丢弃 Authorization 会让请求变成"匿名调用"并收到莫名的 401。
        let key = self.config.api_key.trim();
        if !key.is_empty() {
            headers.push(("Authorization".to_string(), format!("Bearer {key}")));
        }
        headers.extend(self.config.extra_headers.iter().cloned());
        headers
    }

    fn build_body(&self, req: &CompletionRequest, model: &str) -> serde_json::Value {
        let mut messages: Vec<serde_json::Value> = Vec::with_capacity(req.messages.len() + 1);
        if !req.system.is_empty() {
            messages.push(serde_json::json!({
                "role": Role::System.as_str(),
                "content": req.system,
            }));
        }
        for m in &req.messages {
            messages.push(serde_json::json!({
                "role": m.role.as_str(),
                "content": m.content,
            }));
        }

        let mut body = serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": req.temperature,
        });
        let obj = body.as_object_mut().expect("json! 构造的必然是对象");
        if req.max_tokens > 0 {
            obj.insert("max_tokens".into(), serde_json::json!(req.max_tokens));
        }
        if let Some(seed) = req.seed {
            obj.insert("seed".into(), serde_json::json!(seed));
        }
        self.apply_thinking(obj, model, req.thinking);
        match &req.response {
            ResponseFormat::Text => {}
            ResponseFormat::JsonObject => {
                obj.insert(
                    "response_format".into(),
                    serde_json::json!({"type": "json_object"}),
                );
            }
            ResponseFormat::JsonSchema {
                name,
                schema,
                strict,
            } => {
                obj.insert(
                    "response_format".into(),
                    serde_json::json!({
                        "type": "json_schema",
                        "json_schema": {
                            "name": name,
                            "schema": schema,
                            "strict": strict,
                        }
                    }),
                );
            }
        }
        body
    }

    /// 写入思考相关参数。
    ///
    /// 参数是**按模型**发的，不是按供应商名字：
    /// - DeepSeek（V4 起默认开思考）认 `thinking.type` 与 `reasoning_effort`；
    /// - OpenAI o 系列 / gpt-5 只认 `reasoning_effort`，且没有真正的「关闭」；
    /// - 普通模型/网关不认识这些字段，发了可能直接 400，所以宁可不发。
    fn apply_thinking(
        &self,
        body: &mut serde_json::Map<String, serde_json::Value>,
        model: &str,
        effort: Option<crate::types::ThinkingEffort>,
    ) {
        let lower_model = model.to_ascii_lowercase();
        let deepseek = self.config.base_url.contains("deepseek")
            || self
                .config
                .default_model
                .to_ascii_lowercase()
                .contains("deepseek")
            || lower_model.contains("deepseek");

        match effort {
            Some(crate::types::ThinkingEffort::Off) => {
                if deepseek {
                    body.insert("thinking".into(), serde_json::json!({"type": "disabled"}));
                } else if lower_model.starts_with("gpt-5") {
                    // gpt-5 支持 minimal；o1/o3/o4 没有关闭档，乱传会 400，选择不发。
                    body.insert("reasoning_effort".into(), serde_json::json!("minimal"));
                }
            }
            Some(effort) => {
                if deepseek {
                    body.insert("thinking".into(), serde_json::json!({"type": "enabled"}));
                    body.insert(
                        "reasoning_effort".into(),
                        serde_json::json!(effort.as_reasoning_effort(true)),
                    );
                } else if is_reasoning_model(&lower_model) {
                    body.insert(
                        "reasoning_effort".into(),
                        serde_json::json!(effort.as_reasoning_effort(false)),
                    );
                }
            }
            None => {
                // 连接测试等场景由配置层强制关闭；其余不主动替用户作决定。
                if self.config.disable_thinking {
                    body.insert("thinking".into(), serde_json::json!({"type": "disabled"}));
                }
            }
        }
    }

    /// 指数退避 + 确定性抖动（同一 retry 序号抖动固定，便于复现）。
    fn backoff(&self, retry: u32) -> Duration {
        let base = self.retry_base_ms.saturating_mul(1u64 << retry.min(5));
        let jitter = (u64::from(retry) * 37 + 13) % 100;
        Duration::from_millis(base + jitter)
    }

    /// `GET /models`：一次请求同时验证 DNS、TCP、TLS、鉴权与模型名。
    ///
    /// 这是最划算的自检——不消耗 token，返回的模型列表还能直接告出「你填的模型不存在」。
    pub async fn list_models(&self, timeout: Duration) -> Result<Vec<ModelInfo>, LlmError> {
        let url = models_endpoint(&self.config.base_url);
        let resp = self
            .transport
            .get(&url, &self.headers(), timeout)
            .await
            .map_err(transport_error)?;
        if !(200..300).contains(&resp.status) {
            return Err(status_error(resp.status, &resp.body));
        }
        let env: ModelsEnvelope = serde_json::from_str(&resp.body).map_err(|e| {
            LlmError::BadResponse(format!(
                "模型列表不是预期格式：{e}；body={}",
                truncate_chars(&resp.body, 400)
            ))
        })?;
        Ok(env.data)
    }

    /// `GET /user/balance`（DeepSeek 专属）。不支持该接口的服务返回 `None`。
    pub async fn balance(&self, timeout: Duration) -> Result<Option<Balance>, LlmError> {
        let url = balance_endpoint(&self.config.base_url);
        let resp = self
            .transport
            .get(&url, &self.headers(), timeout)
            .await
            .map_err(transport_error)?;
        if resp.status == 404 || resp.status == 405 {
            return Ok(None);
        }
        if !(200..300).contains(&resp.status) {
            return Err(status_error(resp.status, &resp.body));
        }
        let env: BalanceEnvelope = serde_json::from_str(&resp.body)
            .map_err(|e| LlmError::BadResponse(format!("余额不是预期格式：{e}")))?;
        let first = env.balance_infos.into_iter().next();
        Ok(Some(match first {
            Some(info) => Balance {
                available: env.is_available,
                currency: info.currency,
                total: info.total_balance,
                granted: info.granted_balance,
                topped_up: info.topped_up_balance,
            },
            None => Balance {
                available: env.is_available,
                currency: "CNY".into(),
                total: "0".into(),
                granted: "0".into(),
                topped_up: "0".into(),
            },
        }))
    }
}

/// 把传输层错误折叠成 `LlmError`。
fn transport_error(err: TransportError) -> LlmError {
    match err {
        TransportError::Timeout => LlmError::Timeout,
        TransportError::Io(e) => LlmError::Io(e),
    }
}

/// 非 2xx 状态码统一折叠：鉴权单独成类，其余带上原文。
fn status_error(status: u16, body: &str) -> LlmError {
    match status {
        401 | 403 => LlmError::Auth,
        _ => LlmError::Http {
            status,
            body: truncate_chars(body, 2000),
        },
    }
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai-compatible"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            json_schema: true,
            streaming: true,
            max_context: 128_000,
        }
    }

    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
        let model = if req.model.is_empty() {
            self.config.default_model.clone()
        } else {
            req.model.clone()
        };
        let url = self.endpoint();
        let headers = self.headers();
        let body = self.build_body(&req, &model);
        let timeout = Duration::from_secs(self.config.timeout_secs.max(1));
        let max_retries = self.config.max_retries;

        let mut transient_retries = 0u32; // 429 / 5xx 共用
        let mut timeout_retries = 0u32; // 超时最多 1 次

        loop {
            let started = Instant::now();
            match self.transport.post(&url, &headers, &body, timeout).await {
                Ok(resp) if (200..300).contains(&resp.status) => {
                    let latency = started.elapsed().as_millis() as u64;
                    return parse_completion(&resp.body, &model, latency);
                }
                Ok(resp) => {
                    let status = resp.status;
                    match status {
                        // 401/403 是配置错误，重试无意义且浪费配额 —— 直接失败。
                        401 | 403 => return Err(LlmError::Auth),
                        429 => {
                            if transient_retries < max_retries {
                                let delay = self.backoff(transient_retries);
                                transient_retries += 1;
                                tracing::warn!(
                                    attempt = transient_retries,
                                    delay_ms = delay.as_millis() as u64,
                                    "llm rate limited, backing off"
                                );
                                tokio::time::sleep(delay).await;
                                continue;
                            }
                            return Err(LlmError::RateLimited);
                        }
                        500..=599 => {
                            if transient_retries < max_retries {
                                let delay = self.backoff(transient_retries);
                                transient_retries += 1;
                                tracing::warn!(
                                    status,
                                    attempt = transient_retries,
                                    delay_ms = delay.as_millis() as u64,
                                    "llm server error, backing off"
                                );
                                tokio::time::sleep(delay).await;
                                continue;
                            }
                            return Err(LlmError::Http {
                                status,
                                body: truncate_chars(&resp.body, 2000),
                            });
                        }
                        _ => {
                            return Err(LlmError::Http {
                                status,
                                body: truncate_chars(&resp.body, 2000),
                            })
                        }
                    }
                }
                Err(TransportError::Timeout) => {
                    if max_retries > 0 && timeout_retries < 1 {
                        timeout_retries += 1;
                        let delay = self.backoff(0);
                        tracing::warn!(
                            delay_ms = delay.as_millis() as u64,
                            "llm request timed out, retrying once"
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(LlmError::Timeout);
                }
                Err(TransportError::Io(e)) => {
                    tracing::warn!(error = %e, "llm transport io error");
                    return Err(LlmError::Io(e.to_string()));
                }
            }
        }
    }

    /// 走 SSE 的流式补全。
    ///
    /// 之所以默认走流式：非流式要等整包 body 才能解析，10 章这种长度很容易在网关或
    /// 读超时处被截断，而 `resp.text()` 的失败又被折成 `LlmError::Io`（不可重试），
    /// 用户看到的就是一次就死的 `error decoding response body`。逐帧读既能让界面
    /// 实时看到思考，也把「慢」和「断了」区分开。
    async fn complete_stream(
        &self,
        req: CompletionRequest,
        on_delta: &(dyn Fn(StreamDelta) + Send + Sync),
    ) -> Result<CompletionResponse, LlmError> {
        if !self.config.stream {
            return self.complete(req).await;
        }

        let model = if req.model.is_empty() {
            self.config.default_model.clone()
        } else {
            req.model.clone()
        };
        let url = self.endpoint();
        let headers = self.headers();
        let fallback_req = req.clone();
        let mut body = self.build_body(&req, &model);
        if let Some(obj) = body.as_object_mut() {
            obj.insert("stream".into(), serde_json::json!(true));
            // 不显式要 usage 的话，流式响应里根本不会带 token 用量，计费就瞎了。
            obj.insert(
                "stream_options".into(),
                serde_json::json!({"include_usage": true}),
            );
        }
        let timeout = Duration::from_secs(self.config.timeout_secs.max(1));
        let max_retries = self.config.max_retries;

        let mut transient_retries = 0u32; // 429 / 5xx 共用
        let mut timeout_retries = 0u32; // 超时最多 1 次
        let mut io_retries = 0u32; // 流中途断开最多 1 次

        loop {
            let started = Instant::now();
            // 每轮从空累积：重试时若接着上一轮的半截内容往后拼，JSON 会断成两半。
            let mut acc = StreamAccum::default();
            let mut on_data = |data: &str| {
                if let Some(delta) = acc.consume(data) {
                    on_delta(delta);
                }
            };
            let result = self
                .transport
                .post_sse(&url, &headers, &body, timeout, &mut on_data)
                .await;

            match result {
                Ok(resp) if (200..300).contains(&resp.status) => {
                    let latency = started.elapsed().as_millis() as u64;
                    if resp.streamed {
                        // 全是思考、没有正文也照样返回：合法性由契约层判定。
                        return Ok(acc.into_response(&model, latency));
                    }
                    // Provider 忽略了 stream，回了整包 JSON。
                    let text = resp.body.unwrap_or_default();
                    return parse_completion(&text, &model, latency);
                }
                Ok(resp) => {
                    let status = resp.status;
                    let body = resp.body.unwrap_or_default();
                    match status {
                        401 | 403 => return Err(LlmError::Auth),
                        429 => {
                            if transient_retries < max_retries {
                                let delay = self.backoff(transient_retries);
                                transient_retries += 1;
                                tracing::warn!(
                                    attempt = transient_retries,
                                    delay_ms = delay.as_millis() as u64,
                                    "llm rate limited (stream), backing off"
                                );
                                tokio::time::sleep(delay).await;
                                continue;
                            }
                            return Err(LlmError::RateLimited);
                        }
                        500..=599 => {
                            if transient_retries < max_retries {
                                let delay = self.backoff(transient_retries);
                                transient_retries += 1;
                                tracing::warn!(
                                    status,
                                    attempt = transient_retries,
                                    delay_ms = delay.as_millis() as u64,
                                    "llm server error (stream), backing off"
                                );
                                tokio::time::sleep(delay).await;
                                continue;
                            }
                            return Err(LlmError::Http {
                                status,
                                body: truncate_chars(&body, 2000),
                            });
                        }
                        _ => {
                            // 有些兼容网关不认识 stream/stream_options，直接回 400。
                            // 退回一次非流式请求，宁可慢也别让导入整批失败。
                            if status == 400 {
                                tracing::warn!(
                                    body = %truncate_chars(&body, 400),
                                    "llm stream rejected with 400, falling back to non-streaming"
                                );
                                return self.complete(fallback_req).await;
                            }
                            return Err(LlmError::Http {
                                status,
                                body: truncate_chars(&body, 2000),
                            })
                        }
                    }
                }
                Err(TransportError::Timeout) => {
                    if max_retries > 0 && timeout_retries < 1 {
                        timeout_retries += 1;
                        let delay = self.backoff(0);
                        tracing::warn!(
                            delay_ms = delay.as_millis() as u64,
                            "llm stream timed out, retrying once"
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(LlmError::Timeout);
                }
                Err(TransportError::Io(e)) => {
                    // 流读到一半被掐时，已经回调出去的增量收不回来，但累积必须清零，
                    // 否则重试成功后正文会变成「半截 + 完整」的两份。
                    if max_retries > 0 && io_retries < 1 {
                        io_retries += 1;
                        let delay = self.backoff(0);
                        tracing::warn!(
                            error = %e,
                            delay_ms = delay.as_millis() as u64,
                            "llm stream interrupted, retrying once"
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    tracing::warn!(error = %e, "llm stream io error");
                    return Err(LlmError::Io(format!(
                        "流式响应中断（已自动重试 {io_retries} 次）：{e}"
                    )));
                }
            }
        }
    }
}

/// 流式响应的累积器。
#[derive(Default)]
struct StreamAccum {
    content: String,
    reasoning: String,
    usage: Usage,
    cache_hit_tokens: u32,
    cache_miss_tokens: u32,
    finish_reason: Option<String>,
    model: Option<String>,
}

impl StreamAccum {
    /// 消费一个 `data:` 载荷，返回需要回调的增量（无正文也无思考则返回 `None`）。
    ///
    /// 非法 JSON 直接跳过：网关偶尔会插一条心跳/错误说明，不值得因此中断整条流。
    fn consume(&mut self, data: &str) -> Option<StreamDelta> {
        let value: serde_json::Value = serde_json::from_str(data).ok()?;
        if let Some(model) = value.get("model").and_then(|v| v.as_str()) {
            self.model = Some(model.to_string());
        }
        if let Some(usage) = value.get("usage").filter(|v| v.is_object()) {
            if let Some(tokens) = usage.get("prompt_tokens").and_then(|v| v.as_u64()) {
                self.usage.prompt_tokens = tokens.min(u64::from(u32::MAX)) as u32;
            }
            if let Some(tokens) = usage.get("completion_tokens").and_then(|v| v.as_u64()) {
                self.usage.completion_tokens = tokens.min(u64::from(u32::MAX)) as u32;
            }
            if let Some(tokens) = usage
                .get("prompt_cache_hit_tokens")
                .or_else(|| usage.pointer("/prompt_tokens_details/cached_tokens"))
                .and_then(|v| v.as_u64())
            {
                self.cache_hit_tokens = tokens.min(u64::from(u32::MAX)) as u32;
            }
            if let Some(tokens) = usage
                .get("prompt_cache_miss_tokens")
                .and_then(|v| v.as_u64())
            {
                self.cache_miss_tokens = tokens.min(u64::from(u32::MAX)) as u32;
            }
        }
        if let Some(reason) = value
            .pointer("/choices/0/finish_reason")
            .and_then(|v| v.as_str())
        {
            self.finish_reason = Some(reason.to_string());
        }

        let delta = value.pointer("/choices/0/delta")?;
        let content = delta.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let reasoning = delta
            .get("reasoning_content")
            .and_then(|v| v.as_str())
            .or_else(|| delta.get("reasoning").and_then(|v| v.as_str()))
            .unwrap_or("");
        if content.is_empty() && reasoning.is_empty() {
            return None;
        }
        self.content.push_str(content);
        self.reasoning.push_str(reasoning);
        Some(StreamDelta {
            reasoning: reasoning.to_string(),
            content: content.to_string(),
        })
    }

    fn into_response(self, fallback_model: &str, latency_ms: u64) -> CompletionResponse {
        CompletionResponse {
            text: self.content,
            model: self.model.unwrap_or_else(|| fallback_model.to_string()),
            usage: self.usage,
            finish_reason: self.finish_reason,
            reasoning: (!self.reasoning.is_empty()).then_some(self.reasoning),
            cache_hit_tokens: self.cache_hit_tokens,
            cache_miss_tokens: self.cache_miss_tokens,
            latency_ms,
        }
    }
}

/// 解析 OpenAI 兼容响应体为 [`CompletionResponse`]。
fn parse_completion(
    body: &str,
    fallback_model: &str,
    latency_ms: u64,
) -> Result<CompletionResponse, LlmError> {
    let value: serde_json::Value = serde_json::from_str(body).map_err(|e| {
        LlmError::BadResponse(format!(
            "invalid JSON body: {e}; body={}",
            truncate_chars(body, 2000)
        ))
    })?;

    let text = value
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .or_else(|| value.pointer("/choices/0/text").and_then(|c| c.as_str()))
        .map(str::to_string)
        .ok_or_else(|| {
            LlmError::BadResponse(format!(
                "missing choices[0].message.content; body={}",
                truncate_chars(body, 2000)
            ))
        })?;

    let usage = Usage {
        prompt_tokens: token_field(&value, "/usage/prompt_tokens"),
        completion_tokens: token_field(&value, "/usage/completion_tokens"),
    };
    let finish_reason = value
        .pointer("/choices/0/finish_reason")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let reasoning = extract_reasoning(&value);
    let cache_hit_tokens = value
        .pointer("/usage/prompt_cache_hit_tokens")
        .or_else(|| value.pointer("/usage/prompt_tokens_details/cached_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let cache_miss_tokens = value
        .pointer("/usage/prompt_cache_miss_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let model = value
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_model)
        .to_string();

    Ok(CompletionResponse {
        text,
        model,
        usage,
        finish_reason,
        reasoning,
        cache_hit_tokens,
        cache_miss_tokens,
        latency_ms,
    })
}

/// 各家网关把思考内容放在不同位置，按优先级取第一个非空结果：
/// `message.reasoning_content` / `message.reasoning` / `choices[0].reasoning_content`
/// / `choices[0].reasoning` / 顶层 `reasoning_content`；
/// 最后再拼 `message.reasoning_details` 数组里每项的 `text` 或 `summary`。
fn extract_reasoning(value: &serde_json::Value) -> Option<String> {
    const PATHS: &[&str] = &[
        "/choices/0/message/reasoning_content",
        "/choices/0/message/reasoning",
        "/choices/0/reasoning_content",
        "/choices/0/reasoning",
        "/reasoning_content",
    ];
    for path in PATHS {
        if let Some(text) = value.pointer(path).and_then(|v| v.as_str()) {
            if !text.trim().is_empty() {
                return Some(text.to_string());
            }
        }
    }

    let details = value
        .pointer("/choices/0/message/reasoning_details")
        .and_then(|v| v.as_array())?;
    let mut joined = String::new();
    for item in details {
        let part = item
            .get("text")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("summary").and_then(|v| v.as_str()));
        let Some(part) = part.map(str::trim).filter(|p| !p.is_empty()) else {
            continue;
        };
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(part);
    }
    (!joined.is_empty()).then_some(joined)
}

/// OpenAI 推理模型（o1/o3/o4、gpt-5 系列）才接受 `reasoning_effort`。
fn is_reasoning_model(lower_model: &str) -> bool {
    ["o1", "o3", "o4", "gpt-5"]
        .iter()
        .any(|prefix| lower_model.starts_with(prefix))
}

fn token_field(value: &serde_json::Value, pointer: &str) -> u32 {
    value
        .pointer(pointer)
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u64::from(u32::MAX)) as u32
}

/// 按字符截断，避免在多字节 UTF-8 边界 panic。
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;
    use std::sync::Mutex;

    /// 按预设脚本返回响应，并记录调用次数。
    struct ScriptedTransport {
        script: Mutex<Vec<Result<u16, TransportError>>>,
        calls: Mutex<usize>,
    }

    impl ScriptedTransport {
        fn new(script: Vec<Result<u16, TransportError>>) -> Arc<Self> {
            Arc::new(Self {
                script: Mutex::new(script),
                calls: Mutex::new(0),
            })
        }
        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }

    #[async_trait]
    impl Transport for ScriptedTransport {
        async fn post(
            &self,
            _url: &str,
            _headers: &[(String, String)],
            _body: &serde_json::Value,
            _timeout: Duration,
        ) -> Result<crate::transport::HttpResponse, TransportError> {
            *self.calls.lock().unwrap() += 1;
            let step = {
                let mut s = self.script.lock().unwrap();
                if s.is_empty() {
                    Ok(200)
                } else {
                    s.remove(0)
                }
            };
            match step {
                Ok(status) => {
                    let body = if status == 200 {
                        r#"{"model":"m","choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#.to_string()
                    } else {
                        format!("error body {status}")
                    };
                    Ok(crate::transport::HttpResponse { status, body })
                }
                Err(e) => Err(e),
            }
        }

        async fn get(
            &self,
            _url: &str,
            _headers: &[(String, String)],
            _timeout: Duration,
        ) -> Result<crate::transport::HttpResponse, TransportError> {
            *self.calls.lock().unwrap() += 1;
            Ok(crate::transport::HttpResponse {
                status: 200,
                body:
                    r#"{"object":"list","data":[{"id":"deepseek-flash"},{"id":"deepseek-v4-pro"}]}"#
                        .to_string(),
            })
        }
    }

    fn provider_with(
        script: Vec<Result<u16, TransportError>>,
    ) -> (OpenAiProvider, Arc<ScriptedTransport>) {
        let transport = ScriptedTransport::new(script);
        let dyn_transport: Arc<dyn Transport> = transport.clone();
        let mut p = OpenAiProvider::with_transport(
            OpenAiConfig::new("http://localhost:1234/v1/", "k", "default"),
            dyn_transport,
        );
        p.set_retry_base_ms(1);
        (p, transport)
    }

    fn req() -> CompletionRequest {
        CompletionRequest {
            model: String::new(),
            system: "sys".into(),
            messages: vec![Message::new(Role::User, "hi")],
            temperature: 0.7,
            max_tokens: 64,
            response: ResponseFormat::Text,
            task: Some("actor".into()),
            seed: Some(1),
            thinking: None,
        }
    }

    #[tokio::test]
    async fn auth_error_is_not_retried() {
        let (p, transport) = provider_with(vec![Ok(401)]);
        let err = p.complete(req()).await.unwrap_err();
        assert!(matches!(err, LlmError::Auth));
        assert_eq!(transport.calls(), 1, "401 不得重试");
        assert!(!err.is_retryable());
    }

    #[tokio::test]
    async fn rate_limit_then_success() {
        let (p, transport) = provider_with(vec![Ok(429), Ok(200)]);
        let resp = p.complete(req()).await.unwrap();
        assert_eq!(resp.text, "ok");
        assert_eq!(transport.calls(), 2, "429 后应重试一次");
    }

    #[tokio::test]
    async fn server_error_retries_then_gives_up() {
        let (p, transport) = provider_with(vec![Ok(500), Ok(500), Ok(500), Ok(500)]);
        let err = p.complete(req()).await.unwrap_err();
        assert!(matches!(err, LlmError::Http { status: 500, .. }));
        // 1 次首发 + 3 次退避重试
        assert_eq!(transport.calls(), 4);
    }

    #[tokio::test]
    async fn timeout_retries_once() {
        let (p, transport) = provider_with(vec![Err(TransportError::Timeout), Ok(200)]);
        let resp = p.complete(req()).await.unwrap();
        assert_eq!(resp.text, "ok");
        assert_eq!(transport.calls(), 2);
    }

    #[tokio::test]
    async fn endpoint_normalization_handles_v1_and_root() {
        let p = OpenAiProvider::new(OpenAiConfig::new("https://api.x.com/v1/", "", "m"));
        assert_eq!(p.endpoint(), "https://api.x.com/v1/chat/completions");
        let p = OpenAiProvider::new(OpenAiConfig::new("https://api.x.com", "", "m"));
        assert_eq!(p.endpoint(), "https://api.x.com/chat/completions");
        // 从输入框粘贴常带首尾空白，不能被拼进 URL。
        assert_eq!(
            chat_endpoint("  https://api.deepseek.com/v1/  "),
            "https://api.deepseek.com/v1/chat/completions"
        );
    }

    #[tokio::test]
    async fn zero_retries_means_single_attempt() {
        let transport = ScriptedTransport::new(vec![Ok(500), Ok(200)]);
        let dyn_transport: Arc<dyn Transport> = transport.clone();
        let mut p = OpenAiProvider::with_transport(
            OpenAiConfig::new("http://localhost:1234/v1", "k", "m").with_retries(0),
            dyn_transport,
        );
        p.set_retry_base_ms(1);
        let err = p.complete(req()).await.unwrap_err();
        assert!(matches!(err, LlmError::Http { status: 500, .. }));
        assert_eq!(
            transport.calls(),
            1,
            "连接测试不允许重试，否则按钮要转两倍时间"
        );
    }

    #[test]
    fn api_key_is_trimmed_before_header() {
        let p = OpenAiProvider::new(OpenAiConfig::new("https://api.x.com/v1", "  sk-1\n", "m"));
        let auth = p
            .headers()
            .into_iter()
            .find(|(k, _)| k == "Authorization")
            .map(|(_, v)| v);
        assert_eq!(auth.as_deref(), Some("Bearer sk-1"));
    }

    #[test]
    fn probe_urls_follow_deepseek_layout() {
        assert_eq!(
            models_endpoint("https://api.deepseek.com"),
            "https://api.deepseek.com/models"
        );
        assert_eq!(
            models_endpoint("https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/models"
        );
        // 余额接口不带版本段。
        assert_eq!(
            balance_endpoint("https://api.deepseek.com/v1"),
            "https://api.deepseek.com/user/balance"
        );
        assert_eq!(
            balance_endpoint("https://api.deepseek.com"),
            "https://api.deepseek.com/user/balance"
        );
    }

    #[test]
    fn thinking_can_be_disabled() {
        let p = OpenAiProvider::new(
            OpenAiConfig::new("https://api.x.com", "k", "m").without_thinking(),
        );
        let body = p.build_body(&req(), "m");
        assert_eq!(body["thinking"]["type"], "disabled");
    }

    #[test]
    fn request_thinking_overrides_provider_default() {
        let p = OpenAiProvider::new(
            OpenAiConfig::new("https://api.deepseek.com", "k", "deepseek-v4-pro")
                .without_thinking(),
        );
        let mut request = req();
        request.thinking = Some(crate::types::ThinkingEffort::Max);
        let body = p.build_body(&request, "deepseek-v4-pro");
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["reasoning_effort"], "max");

        request.thinking = Some(crate::types::ThinkingEffort::Off);
        let body = p.build_body(&request, "deepseek-v4-pro");
        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body.get("reasoning_effort").is_none());
    }

    #[test]
    fn reasoning_effort_only_sent_to_reasoning_models() {
        let p = OpenAiProvider::new(OpenAiConfig::new("https://api.x.com/v1", "k", "gpt-4.1"));
        let mut request = req();
        request.thinking = Some(crate::types::ThinkingEffort::High);
        let body = p.build_body(&request, "gpt-4.1");
        assert!(
            body.get("reasoning_effort").is_none(),
            "普通模型不该收到思考参数"
        );

        let body = p.build_body(&request, "gpt-5-mini");
        assert_eq!(body["reasoning_effort"], "high");
    }

    #[tokio::test]
    async fn list_models_reads_ids() {
        let (p, _t) = provider_with(vec![]);
        let models = p.list_models(Duration::from_secs(1)).await.unwrap();
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["deepseek-flash", "deepseek-v4-pro"]);
    }

    #[tokio::test]
    async fn parses_usage_and_finish_reason() {
        let (p, _t) = provider_with(vec![Ok(200)]);
        let resp = p.complete(req()).await.unwrap();
        assert_eq!(resp.usage.prompt_tokens, 3);
        assert_eq!(resp.usage.completion_tokens, 2);
        assert_eq!(resp.finish_reason.as_deref(), Some("stop"));
    }

    /// 本地 TCP 假服务端：两段 `data:`（思考 + 正文）+ usage + `[DONE]`。
    ///
    /// 故意把每帧从中间切成两次 write，验证「帧边界/多字节字符跨 read」也能拼回来。
    async fn serve_sse() -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("应当有连接进来");
            let mut buf = vec![0u8; 8192];
            let _ = sock.read(&mut buf).await;
            sock.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
            let frames = [
                "data: {\"model\":\"m\",\"choices\":[{\"delta\":{\"reasoning_content\":\"先想\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"好\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":7,\"prompt_cache_hit_tokens\":2,\"prompt_cache_miss_tokens\":3}}\n\n",
                "data: [DONE]\n\n",
            ];
            for frame in frames {
                let bytes = frame.as_bytes();
                let split = bytes.len() / 2;
                for part in [&bytes[..split], &bytes[split..]] {
                    sock.write_all(part).await.unwrap();
                    sock.flush().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        });
        (format!("http://{addr}/v1"), handle)
    }

    #[tokio::test]
    async fn complete_stream_emits_deltas_and_collects_usage() {
        let (base_url, server) = serve_sse().await;
        let mut p = OpenAiProvider::new(OpenAiConfig::new(base_url, "k", "m"));
        p.set_retry_base_ms(1);

        let seen: Mutex<Vec<StreamDelta>> = Mutex::new(Vec::new());
        let on_delta = |d: StreamDelta| seen.lock().unwrap().push(d);

        let resp = p.complete_stream(req(), &on_delta).await.unwrap();

        assert_eq!(resp.text, "你好");
        assert_eq!(resp.reasoning.as_deref(), Some("先想"));
        assert_eq!(resp.finish_reason.as_deref(), Some("stop"));
        assert_eq!(resp.usage.prompt_tokens, 5);
        assert_eq!(resp.usage.completion_tokens, 7);
        assert_eq!(resp.cache_hit_tokens, 2);
        assert_eq!(resp.cache_miss_tokens, 3);
        assert_eq!(resp.model, "m");

        server.await.unwrap();

        let seen = seen.lock().unwrap();
        assert!(
            seen.iter().any(|d| d.reasoning == "先想"),
            "思考增量应实时回调，实际：{seen:?}"
        );
        let text: String = seen.iter().map(|d| d.content.as_str()).collect();
        assert_eq!(text, "你好", "正文增量应按序拼成完整回复");
    }

    /// Provider 无视 `stream: true` 回了整包 JSON 时，要走普通解析而不是当空流。
    #[tokio::test]
    async fn stream_falls_back_to_plain_json_body() {
        let (p, transport) = provider_with(vec![Ok(200)]);
        let resp = p.complete_stream(req(), &|_| {}).await.unwrap();
        assert_eq!(resp.text, "ok");
        assert_eq!(transport.calls(), 1);
    }

    /// 关掉流式后直接走 `complete`，不应触碰 SSE 通道。
    #[tokio::test]
    async fn streaming_can_be_disabled() {
        let transport = ScriptedTransport::new(vec![Ok(200)]);
        let dyn_transport: Arc<dyn Transport> = transport.clone();
        let p = OpenAiProvider::with_transport(
            OpenAiConfig::new("http://localhost:1234/v1", "k", "m").with_streaming(false),
            dyn_transport,
        );
        let resp = p.complete_stream(req(), &|_| {}).await.unwrap();
        assert_eq!(resp.text, "ok");
        assert_eq!(transport.calls(), 1);
    }
}
