//! Provider 抽象：所有模型后端统一实现 [`LlmProvider`]。

use async_trait::async_trait;

use crate::error::LlmError;
use crate::types::{Capabilities, CompletionRequest, CompletionResponse};

/// 模型后端统一接口。
///
/// 实现者需保证「无状态」：每次 `complete` 都是 `(请求) -> (响应)` 的纯函数，
/// 会话完全由 [`CompletionRequest::messages`] 携带，从而支持会话恢复与并行。
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Provider 名称（用于日志与归因）。
    fn name(&self) -> &str;

    /// 能力声明，调用方应在发请求前读取。
    fn capabilities(&self) -> Capabilities;

    /// 执行一次补全。
    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError>;
}
