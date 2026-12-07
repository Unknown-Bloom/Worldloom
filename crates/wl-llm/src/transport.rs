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

/// 只做 POST/GET 的最小传输接口。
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

    /// 不带请求体的 GET。
    ///
    /// `/models`、`/user/balance` 这类只读接口用它：既不计费，也能把
    /// 「域名解析 → TCP → TLS → 鉴权」四件事一次性验完。
    async fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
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
        Self {
            client: build_client(connect),
        }
    }
}

/// 建 `reqwest` 客户端，TLS 根证书用自己的，不用系统/平台校验器。
///
/// `reqwest` 0.13 默认走 `rustls-platform-verifier`：iOS / macOS / Windows 交给系统，
/// Android 则要应用先调 `rustls_platform_verifier::android::init_*`，否则第一次
/// HTTPS 请求直接 panic（"Expect rustls-platform-verifier to be initialized"）。
/// Tauri 不调这个初始化，于是桌面一切正常、安卓一点「连接测试」就没了下文。
///
/// 换成随包携带的 Mozilla 根证书：行为在所有平台一致，也不依赖 JNI。
fn build_client(connect: Duration) -> reqwest::Client {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = std::sync::Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("rustls 默认协议版本必定可用")
        .with_root_certificates(roots)
        .with_no_client_auth();

    reqwest::Client::builder()
        .connect_timeout(connect)
        .user_agent(concat!("worldloom/", env!("CARGO_PKG_VERSION")))
        .use_preconfigured_tls(tls)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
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
        // 不用 `.json()`：它会补一个 Content-Type，而调用方的 headers 里通常也带一个，
        // 且 `RequestBuilder::header` 是 append 不是替换 —— 请求里于是出现两个同名头。
        // 宽松的服务端只看第一个（桌面一直正常），严格的网关会并成
        // `application/json, application/json`，Mime 解析失败直接 415
        // （DeepSeek 就是这样：接口通、余额正常、对话补全固定 415）。
        let bytes = serde_json::to_vec(body).map_err(|e| TransportError::Io(e.to_string()))?;
        let mut req = self.client.post(url).timeout(timeout).body(bytes);
        if !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            req = req.header(reqwest::header::CONTENT_TYPE, "application/json");
        }
        finish(req, headers).await
    }

    async fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        let req = self.client.get(url).timeout(timeout);
        finish(req, headers).await
    }
}

/// 挂上请求头并发送，把 `reqwest` 的错误归一成超时 / 其它。
async fn finish(
    mut req: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> Result<HttpResponse, TransportError> {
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

#[cfg(test)]
mod wire {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// 收一次请求，把请求行与请求头原样交回，再回一个最小的 200。
    async fn capture(listener: tokio::net::TcpListener) -> String {
        let (mut sock, _) = listener.accept().await.expect("应当有连接进来");
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.expect("读请求头");
        let head = String::from_utf8_lossy(&buf[..n]).to_string();
        sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .await
            .ok();
        head
    }

    /// 一个请求只能带一个 `Content-Type`。
    ///
    /// DeepSeek 的网关（axum）在收到两个同名头时会把它们并成
    /// `application/json, application/json`，`Mime` 解析失败，于是
    /// 「接口连通、余额正常」但对话补全固定 415。桌面宽松、手机会炸，正是这种头级差异的典型表现。
    #[tokio::test]
    async fn post_sends_exactly_one_content_type() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(capture(listener));

        let transport = ReqwestTransport::with_connect_timeout(Duration::from_secs(3));
        let headers = vec![
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Authorization".to_string(), "Bearer sk-test".to_string()),
        ];
        let resp = transport
            .post(
                &format!("http://{addr}/chat/completions"),
                &headers,
                &serde_json::json!({ "a": 1 }),
                Duration::from_secs(5),
            )
            .await
            .unwrap();
        assert_eq!(resp.status, 200);

        let head = server.await.unwrap().to_lowercase();
        let count = head.matches("content-type:").count();
        assert_eq!(count, 1, "请求里出现了 {count} 个 Content-Type：\n{head}");
    }
}
