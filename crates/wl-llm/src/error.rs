//! 模型层统一错误类型。

use crate::contract::SchemaError;

/// `wl-llm` 的错误集合。
///
/// 反直觉但正确的选择：
/// - 401/403 属于**鉴权配置错误**，重试只会浪费配额，因此单独成 `Auth` 且不重试。
/// - 429/5xx 是**暂时性**失败，`is_retryable()` 返回真，由 Provider 内部指数退避。
/// - 契约违约不在这里吞掉，而是 `Schema` / `RepairExhausted`，交由上层决定挂起或人工处理。
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// HTTP 非 2xx 响应，携带状态码与响应体，便于排障。
    #[error("http error {status}: {body}")]
    Http {
        /// HTTP 状态码。
        status: u16,
        /// 响应体（可能已截断）。
        body: String,
    },
    /// 请求超时。
    #[error("request timed out")]
    Timeout,
    /// 触发限流（429 重试耗尽后）。
    #[error("rate limited")]
    RateLimited,
    /// 鉴权失败（401/403），不可重试。
    #[error("authentication failed (401/403)")]
    Auth,
    /// 响应结构非法（缺少字段、非法 JSON、类型转换失败等）。
    #[error("bad response: {0}")]
    BadResponse(String),
    /// JSON Schema 校验失败。
    #[error("schema violation: {} error(s)", errors.len())]
    Schema {
        /// 具体违约项。
        errors: Vec<SchemaError>,
    },
    /// 自愈重试耗尽仍失败，`last` 为最后一次原文（截断至 2000 字符）。
    #[error("repair exhausted; last output: {last}")]
    RepairExhausted {
        /// 最后一次模型输出（截断）。
        last: String,
    },
    /// 底层 IO / 传输错误。带上原始信息，否则界面只能显示一句 `io error`。
    #[error("网络请求失败：{0}")]
    Io(String),
    /// 任务被取消。
    #[error("cancelled")]
    Cancelled,
}

impl LlmError {
    /// 该错误是否值得重试。
    ///
    /// 仅超时、限流和 HTTP 5xx 可重试；鉴权失败、契约违约、坏响应一律不重试，
    /// 避免掩盖 Provider 兼容性问题（PLAN §11.1「绝不静默降级」）。
    pub fn is_retryable(&self) -> bool {
        match self {
            LlmError::Timeout | LlmError::RateLimited => true,
            LlmError::Http { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }
}
