//! 核心值类型：消息、请求、响应、能力声明与响应格式。
//!
//! 这些类型对应 PLAN §11 的契约签名，是 `wl-agents` 依赖的冻结接口，
//! 变动需先改 `docs/ARCHITECTURE.md`。

use serde::{Deserialize, Serialize};

/// 会话角色。序列化为 OpenAI 兼容的小写形式（`system` / `user` / `assistant`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// 系统提示。
    System,
    /// 用户消息。
    User,
    /// 模型回复。
    Assistant,
}

impl Role {
    /// OpenAI 协议里该角色的字符串标识。
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// 一条对话消息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// 消息角色。
    pub role: Role,
    /// 消息正文。
    pub content: String,
}

impl Message {
    /// 构造一条消息。
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// Provider 能力声明。调用方据此前置决定用哪种响应格式，**不得**假定所有
/// Provider 都支持原生 JSON Schema。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// 是否支持 `response_format: json_schema`。
    pub json_schema: bool,
    /// 是否支持流式输出（v1 暂未启用）。
    pub streaming: bool,
    /// 模型上下文窗口（token 数）。
    pub max_context: usize,
}

/// 思考强度。不同 Provider 的支持粒度不同：
/// - DeepSeek：`off` 关闭思考，其余映射到 `reasoning_effort`（low/medium 官方会归一为 high）；
/// - OpenAI o 系列 / gpt-5：透传 `reasoning_effort`，不支持真正关闭；
/// - 其它 OpenAI 兼容网关：模型不认识该字段，直接忽略，不会因此报错。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingEffort {
    /// 显式关闭思考（DeepSeek 支持；其它模型忽略）。
    Off,
    Low,
    Medium,
    #[default]
    High,
    Max,
}

impl ThinkingEffort {
    /// 解析设置里的字符串；空串或未知值视为「未配置」。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" | "none" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" | "mid" => Some(Self::Medium),
            "high" => Some(Self::High),
            "max" | "xhigh" => Some(Self::Max),
            _ => None,
        }
    }

    /// 作为 `reasoning_effort` 发出时的值。`max` 只有 DeepSeek 认，其余模型退到 high。
    pub fn as_reasoning_effort(self, supports_max: bool) -> &'static str {
        match self {
            Self::Off | Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => {
                if supports_max {
                    "max"
                } else {
                    "high"
                }
            }
        }
    }
}

/// 期望的响应格式。
#[derive(Debug, Clone, PartialEq)]
pub enum ResponseFormat {
    /// 纯文本，不向 Provider 传 `response_format`。
    Text,
    /// 要求返回 JSON 对象（`{"type":"json_object"}`）。
    JsonObject,
    /// 要求按给定 JSON Schema 返回（`{"type":"json_schema", ...}`）。
    JsonSchema {
        /// schema 名称，部分 Provider 需要。
        name: String,
        /// JSON Schema 定义。
        schema: serde_json::Value,
        /// 是否要求严格模式。
        strict: bool,
    },
}

/// 一次补全请求。
#[derive(Debug, Clone)]
pub struct CompletionRequest {
    /// 模型标识。
    pub model: String,
    /// 系统提示。
    pub system: String,
    /// 对话消息（不含 system）。
    pub messages: Vec<Message>,
    /// 采样温度。
    pub temperature: f32,
    /// 最大生成 token。
    pub max_tokens: u32,
    /// 期望的响应格式。
    pub response: ResponseFormat,
    /// 归因标签，用于日志归因与 Mock 路由；agent 调用时必填。
    pub task: Option<String>,
    /// 随机种子，便于复现。
    pub seed: Option<u64>,
    /// 本次调用希望的思考强度；`None` 表示沿用 Provider 默认行为。
    pub thinking: Option<ThinkingEffort>,
}

/// token 用量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// 输入 token 数。
    pub prompt_tokens: u32,
    /// 输出 token 数。
    pub completion_tokens: u32,
}

impl Usage {
    /// 输入 + 输出 token 总数。
    pub fn total_tokens(&self) -> u32 {
        self.prompt_tokens.saturating_add(self.completion_tokens)
    }
}

/// 流式增量（SSE 的 delta）。空串表示该类型没有新内容。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamDelta {
    /// 推理内容增量（`reasoning_content`）。
    pub reasoning: String,
    /// 正文增量。
    pub content: String,
}

/// 一次补全响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionResponse {
    /// 模型输出的文本。
    pub text: String,
    /// 实际使用的模型名（以 Provider 返回为准，缺省回退请求值）。
    pub model: String,
    /// token 用量。
    pub usage: Usage,
    /// 结束原因。
    pub finish_reason: Option<String>,
    /// 推理模型返回的思考内容（DeepSeek `reasoning_content` / OpenRouter `reasoning`）。
    #[serde(default)]
    pub reasoning: Option<String>,
    /// 命中前缀缓存的 prompt token 数（DeepSeek `prompt_cache_hit_tokens`）。
    #[serde(default)]
    pub cache_hit_tokens: u32,
    /// 未命中缓存的 prompt token 数（DeepSeek `prompt_cache_miss_tokens`）。
    #[serde(default)]
    pub cache_miss_tokens: u32,
    /// 端到端耗时（毫秒）。
    pub latency_ms: u64,
}
