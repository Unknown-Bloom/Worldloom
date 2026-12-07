//! 内部 HTTP 传输抽象。
//!
//! 生产用 [`ReqwestTransport`]；测试注入计数/故障 Mock。抽这一层是为了在不发真请求的
//! 前提下覆盖「401 不重试」「429 重试后成功」「超时重试」等刁难场景。

use std::time::Duration;

use async_trait::async_trait;

/// 一次 HTTP 响应的最小投影。
#[derive(Debug, Clone)]
pub(crate) struct HttpResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// 响应体文本。
    pub body: String,
}

/// 传输层错误。
#[derive(Debug, Clone)]
pub(crate) enum TransportError {
    /// 超时。
    Timeout,
    /// 其他 IO / 连接错误（携带描述，便于日志）。
    Io(String),
}

/// 只做 POST 的最小传输接口。
#[async_trait]
pub(crate) trait Transport: Send + Sync {
    /// 向 `url` 发送 JSON 请求体，携带 `headers`，单次请求超时 `timeout`。
    async fn post(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError>;
}

/// 基于 `reqwest` 的生产实现。
pub(crate) struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    /// 指定连接超时。
    ///
    /// `reqwest` 的 `Client::timeout` 覆盖整次请求，但 DNS / TCP 阶段在部分移动网络下
    /// 会先卡住很久；单独给 `connect_timeout` 才能把「连不上」和「模型出字慢」区分开。
    pub(crate) fn with_connect_timeout(connect: Duration) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(connect)
            .user_agent(concat!("worldloom/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }
}

#[async_trait]
impl Transport for ReqwestTransport {
    async fn post(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        let mut req = self.client.post(url).timeout(timeout).json(body);
        for (k, v) in headers {
            // 非法的头名称/值直接跳过而非 panic，避免用户配置拖垮整个调用链。
            let name = reqwest::header::HeaderName::from_bytes(k.as_bytes());
            let value = reqwest::header::HeaderValue::from_str(v);
            if let (Ok(name), Ok(value)) = (name, value) {
                req = req.header(name, value);
            }
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status().as_u16();
                match resp.text().await {
                    Ok(body) => Ok(HttpResponse { status, body }),
                    Err(e) => Err(TransportError::Io(e.to_string())),
                }
            }
            Err(e) if e.is_timeout() => Err(TransportError::Timeout),
            Err(e) => Err(TransportError::Io(e.to_string())),
        }
    }
}
