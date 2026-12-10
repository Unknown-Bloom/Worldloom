//! # wl-llm — 织界模型层
//!
//! 提供四块能力：
//! 1. **Provider 抽象**：[`LlmProvider`]，内置 [`OpenAiProvider`]（OpenAI 兼容）与
//!    [`MockProvider`]（离线可复现）。
//! 2. **契约层**：[`contract`] 的 JSON Schema 子集校验、平衡块提取、尾部拒绝与自愈循环
//!    [`contract::complete_json`]。
//! 3. **计费**：[`pricing`] 的默认定价与成本估算。
//! 4. **统一错误**：[`LlmError`] 及可重试判定。
//!
//! 设计纪律见 `docs/OWNERSHIP.md`：不做静默降级，所有模型输出必须先过契约层。

#![forbid(unsafe_code)]

pub mod contract;
pub mod error;
pub mod mock;
pub mod openai;
pub mod pricing;
pub mod provider;
mod transport;
pub mod types;

pub use contract::{
    complete_json, complete_json_streaming, complete_typed, ensure_no_trailing, extract_json_block,
    validate, JsonRequest, JsonResponse, SchemaError, DEFAULT_MAX_REPAIRS,
};
pub use error::LlmError;
pub use mock::{MockConfig, MockProvider};
pub use openai::{
    balance_endpoint, chat_endpoint, models_endpoint, Balance, ModelInfo, OpenAiConfig,
    OpenAiProvider,
};
pub use pricing::{cost_cny, price_for, Price};
pub use provider::LlmProvider;
pub use types::{
    Capabilities, CompletionRequest, CompletionResponse, Message, ResponseFormat, Role,
    StreamDelta, ThinkingEffort, Usage,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_json_roundtrip() {
        let msg = Message::new(Role::Assistant, "你好，世界");
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("\"role\":\"assistant\""));
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(msg, back);
    }

    #[test]
    fn completion_response_json_roundtrip() {
        let resp = CompletionResponse {
            text: "ok".into(),
            model: "m".into(),
            usage: Usage {
                prompt_tokens: 1,
                completion_tokens: 2,
            },
            finish_reason: Some("stop".into()),
            reasoning: Some("think".into()),
            cache_hit_tokens: 0,
            cache_miss_tokens: 0,
            latency_ms: 12,
        };
        let json = serde_json::to_string(&resp).unwrap();
        let back: CompletionResponse = serde_json::from_str(&json).unwrap();
        assert_eq!(back.usage.total_tokens(), 3);
        assert_eq!(back.text, "ok");
    }
}
