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

/// 一次 SSE 请求的结果。
///
/// 两种形态互斥：真正流式时 `body` 为 `None`（增量已经过回调交出去了）；
/// Provider 忽略 `stream: true` 回了整包 JSON 时 `body` 为 `Some`，交由调用方
/// 走普通解析路径，这样「服务端不认流式」不会变成空响应。
#[derive(Debug, Clone)]
pub(crate) struct SseResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// 未流式时（非 2xx 或普通 JSON）的响应体。
    pub body: Option<String>,
    /// 是否真的按 SSE 逐帧读完了。
    pub streamed: bool,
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

    /// 以 SSE 方式发送同一个请求，每收到一个 `data:` 载荷就回调一次。
    ///
    /// 默认退化成 [`Self::post`]：响应体原样放进 [`SseResponse::body`]，
    /// 于是只实现了 `post` 的 Mock 无需改动即可被测。
    async fn post_sse(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
        timeout: Duration,
        on_data: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<SseResponse, TransportError> {
        let _ = on_data;
        let resp = self.post(url, headers, body, timeout).await?;
        Ok(SseResponse {
            status: resp.status,
            body: Some(resp.body),
            streamed: false,
        })
    }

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
        let req = self.build_post(url, headers, body, timeout)?;
        finish(req, headers).await
    }

    async fn post_sse(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
        timeout: Duration,
        on_data: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<SseResponse, TransportError> {
        // 10 章长响应动辄十几分钟，普通请求那套 300s 总超时会从中间截断流；
        // SSE 的总超时放宽到 1800s，真正的「卡住」交给下面的空闲超时判定。
        let total = timeout.max(SSE_TOTAL_TIMEOUT);
        let req = self.build_post(url, headers, body, total)?;
        let mut resp = match attach_headers(req, headers).send().await {
            Ok(resp) => resp,
            Err(e) if e.is_timeout() => return Err(TransportError::Timeout),
            Err(e) => return Err(TransportError::Io(e.to_string())),
        };
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let text = read_body(resp).await?;
            return Ok(SseResponse {
                status,
                body: Some(text),
                streamed: false,
            });
        }

        // 有的网关无视 `stream: true`，直接回整包 JSON。这里按 Content-Type 分流，
        // 让调用方仍能走普通解析，而不是把一个完整 JSON 当 SSE 帧丢掉。
        let is_json = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("application/json"));
        if is_json {
            let text = read_body(resp).await?;
            return Ok(SseResponse {
                status,
                body: Some(text),
                streamed: false,
            });
        }

        let mut decoder = SseDecoder::default();
        loop {
            // 空闲超时：模型「想」很久不出字是正常的，但整条连接 120s 一个字节都没有，
            // 就是被中间设备掐了，重试仍有意义。
            match tokio::time::timeout(SSE_IDLE_TIMEOUT, resp.chunk()).await {
                Ok(Ok(Some(bytes))) => decoder.feed(&bytes, on_data),
                Ok(Ok(None)) => {
                    decoder.finish(on_data);
                    break;
                }
                Ok(Err(e)) if e.is_timeout() => return Err(TransportError::Timeout),
                Ok(Err(e)) => return Err(TransportError::Io(e.to_string())),
                Err(_) => return Err(TransportError::Timeout),
            }
        }
        Ok(SseResponse {
            status,
            body: None,
            streamed: true,
        })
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

impl ReqwestTransport {
    /// 组装 JSON POST。
    ///
    /// 不用 `.json()`：它会补一个 Content-Type，而调用方的 headers 里通常也带一个，
    /// 且 `RequestBuilder::header` 是 append 不是替换 —— 请求里于是出现两个同名头。
    /// 宽松的服务端只看第一个（桌面一直正常），严格的网关会并成
    /// `application/json, application/json`，Mime 解析失败直接 415
    /// （DeepSeek 就是这样：接口通、余额正常、对话补全固定 415）。
    fn build_post(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
        timeout: Duration,
    ) -> Result<reqwest::RequestBuilder, TransportError> {
        let bytes = serde_json::to_vec(body).map_err(|e| TransportError::Io(e.to_string()))?;
        let mut req = self.client.post(url).timeout(timeout).body(bytes);
        if !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            req = req.header(reqwest::header::CONTENT_TYPE, "application/json");
        }
        Ok(req)
    }
}

/// SSE 单个事件之间允许的最长静默时间。
const SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// SSE 请求的总超时下限；长文本生成远超普通请求的 300s。
const SSE_TOTAL_TIMEOUT: Duration = Duration::from_secs(1800);

/// 挂上请求头。
fn attach_headers(
    mut req: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> reqwest::RequestBuilder {
    for (k, v) in headers {
        // 非法的头名称/值直接跳过而非 panic，避免用户配置拖垮整个调用链。
        let name = reqwest::header::HeaderName::from_bytes(k.as_bytes());
        let value = reqwest::header::HeaderValue::from_str(v);
        if let (Ok(name), Ok(value)) = (name, value) {
            req = req.header(name, value);
        }
    }
    req
}

/// 读完响应体。
///
/// `resp.text()` 也会因为「body 读到一半连接被掐」而超时；以前这里一律折成 `Io`，
/// 于是上层认为不可重试，用户看到的是一句 `error decoding response body` 且永不重试。
async fn read_body(resp: reqwest::Response) -> Result<String, TransportError> {
    match resp.text().await {
        Ok(text) => Ok(text),
        Err(e) if e.is_timeout() => Err(TransportError::Timeout),
        Err(e) => Err(TransportError::Io(e.to_string())),
    }
}

/// 挂上请求头并发送，把 `reqwest` 的错误归一成超时 / 其它。
async fn finish(
    req: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> Result<HttpResponse, TransportError> {
    match attach_headers(req, headers).send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let body = read_body(resp).await?;
            Ok(HttpResponse { status, body })
        }
        Err(e) if e.is_timeout() => Err(TransportError::Timeout),
        Err(e) => Err(TransportError::Io(e.to_string())),
    }
}

/// 增量解析 SSE 字节流。
///
/// 帧边界（空行）可能落在任意两次 `read` 之间，UTF-8 多字节字符同理，所以按字节
/// 缓冲、只对完整帧做解码与切行。
#[derive(Default)]
struct SseDecoder {
    buf: Vec<u8>,
}

impl SseDecoder {
    fn feed(&mut self, chunk: &[u8], on_data: &mut (dyn FnMut(&str) + Send)) {
        self.buf.extend_from_slice(chunk);
        while let Some((end, sep)) = frame_end(&self.buf) {
            let frame: Vec<u8> = self.buf.drain(..end).collect();
            self.buf.drain(..sep);
            dispatch_frame(&frame, on_data);
        }
    }

    /// 流结束：把没有尾随空行的最后一帧也交出去。
    fn finish(&mut self, on_data: &mut (dyn FnMut(&str) + Send)) {
        if self.buf.is_empty() {
            return;
        }
        let frame = std::mem::take(&mut self.buf);
        dispatch_frame(&frame, on_data);
    }
}

/// 找下一个空行：返回（帧内容长度, 分隔符长度）。兼容 `\n` / `\r\n` / `\r`。
fn frame_end(buf: &[u8]) -> Option<(usize, usize)> {
    for (i, byte) in buf.iter().enumerate() {
        match byte {
            b'\n' => {
                if buf.get(i + 1) == Some(&b'\n') {
                    return Some((i, 2));
                }
                if buf.get(i + 1) == Some(&b'\r') && buf.get(i + 2) == Some(&b'\n') {
                    return Some((i, 3));
                }
            }
            b'\r' => {
                if buf.get(i + 1) == Some(&b'\r') {
                    return Some((i, 2));
                }
                if buf.get(i + 1) == Some(&b'\n') {
                    if buf.get(i + 2) == Some(&b'\n') {
                        return Some((i, 3));
                    }
                    if buf.get(i + 2) == Some(&b'\r') && buf.get(i + 3) == Some(&b'\n') {
                        return Some((i, 4));
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// 把一个事件帧里的 `data:` 行拼起来（多行以 `\n` 连接），注释行与其它字段忽略。
fn dispatch_frame(frame: &[u8], on_data: &mut (dyn FnMut(&str) + Send)) {
    let mut joined = String::new();
    for raw in frame.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(raw);
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let Some(rest) = line.strip_prefix("data:") else {
            continue;
        };
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(rest);
    }
    if !joined.is_empty() {
        on_data(&joined);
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

    /// body 读到一半超时必须折成 `Timeout`（可重试），而不是 `Io`。
    ///
    /// 这正是 10 章导入时「一次就死」的现场：网关把大 body 从中间掐了，
    /// `resp.text()` 报 timeout，旧代码折成 `Io`，上层于是直接放弃。
    #[tokio::test]
    async fn body_read_timeout_maps_to_timeout() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("应当有连接进来");
            let mut buf = vec![0u8; 8192];
            let _ = sock.read(&mut buf).await;
            // 声明 100 字节，只给 2 字节，然后挂住不关连接。
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{}")
                .await
                .ok();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let transport = ReqwestTransport::with_connect_timeout(Duration::from_secs(1));
        let err = transport
            .post(
                &format!("http://{addr}/chat/completions"),
                &[],
                &serde_json::json!({ "a": 1 }),
                Duration::from_millis(300),
            )
            .await
            .expect_err("body 没读完不该成功");
        assert!(
            matches!(err, TransportError::Timeout),
            "body 读超时应折成 Timeout，实际是 {err:?}"
        );
    }
}
