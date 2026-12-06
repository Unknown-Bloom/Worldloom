//! OpenAI 兼容 Provider（DeepSeek / Kimi / GLM / 硅基流动 / Ollama 均可用）。
//!
//! 只依赖 `POST {base_url}/chat/completions` 这一最小公共子集。

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::error::LlmError;
use crate::provider::LlmProvider;
use crate::transport::{ReqwestTransport, Transport, TransportError};
use crate::types::{
    Capabilities, CompletionRequest, CompletionResponse, ResponseFormat, Role, Usage,
};

/// OpenAI 兼容 Provider 配置。
#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    /// 服务地址，可填到根、`/v1` 或完整 `/chat/completions`，末尾斜杠会被归一化。
    pub base_url: String,
    /// API Key；本地 Ollama 等可留空，此时不发送 `Authorization`。
    pub api_key: String,
    /// 单次请求超时（秒）。
    pub timeout_secs: u64,
    /// 请求未指定模型时使用的默认模型。
    pub default_model: String,
    /// 额外请求头（如自定义网关的鉴权头）。
    pub extra_headers: Vec<(String, String)>,
}

impl OpenAiConfig {
    /// 构造配置，超时默认 60 秒。
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        default_model: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: api_key.into(),
            timeout_secs: 60,
            default_model: default_model.into(),
            extra_headers: Vec::new(),
        }
    }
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
        Self {
            config,
            transport: Arc::new(ReqwestTransport::new()),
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

    /// 归一化 endpoint：去尾部斜杠，缺 `/chat/completions` 则补上。
    fn endpoint(&self) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{base}/chat/completions")
        }
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        if !self.config.api_key.is_empty() {
            headers.push((
                "Authorization".to_string(),
                format!("Bearer {}", self.config.api_key),
            ));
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

    /// 指数退避 + 确定性抖动（同一 retry 序号抖动固定，便于复现）。
    fn backoff(&self, retry: u32) -> Duration {
        let base = self.retry_base_ms.saturating_mul(1u64 << retry.min(5));
        let jitter = (u64::from(retry) * 37 + 13) % 100;
        Duration::from_millis(base + jitter)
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
            streaming: false,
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

        let mut transient_retries = 0u32; // 429 / 5xx 共用，最多 3 次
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
                            if transient_retries < 3 {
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
                            if transient_retries < 3 {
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
                    if timeout_retries < 1 {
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
        latency_ms,
    })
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
    }

    #[tokio::test]
    async fn parses_usage_and_finish_reason() {
        let (p, _t) = provider_with(vec![Ok(200)]);
        let resp = p.complete(req()).await.unwrap();
        assert_eq!(resp.usage.prompt_tokens, 3);
        assert_eq!(resp.usage.completion_tokens, 2);
        assert_eq!(resp.finish_reason.as_deref(), Some("stop"));
    }
}
