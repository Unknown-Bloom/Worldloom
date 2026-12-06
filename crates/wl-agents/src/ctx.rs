//! [`AgentCtx`]：Agent 调用统一入口，负责契约调用、错误映射与 token 归因。

use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::de::DeserializeOwned;
use serde_json::Value;

use wl_llm::contract::{complete_json, JsonRequest};
use wl_llm::{
    Capabilities, CompletionRequest, LlmError, LlmProvider, Message, ResponseFormat, Role,
};

use crate::AgentError;

/// 一次 Agent 调用的令牌与成本归因记录。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentTrace {
    /// 任务名（`architect` / `writer` …）。
    pub task: String,
    /// 实际模型名。
    pub model: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// schema 自愈次数。
    pub repairs: u32,
    /// 是否走了平衡块兜底。
    pub degraded: bool,
    /// 端到端耗时（毫秒）。
    pub latency_ms: u64,
}

impl AgentTrace {
    fn new(task: &str, model: &str) -> Self {
        Self {
            task: task.to_string(),
            model: model.to_string(),
            ..Default::default()
        }
    }
}

/// Agent 运行上下文：把 Provider、模型与采样参数打包，并累积 trace。
///
/// `AgentCtx` 可被 `&self` 并发调用（内部 trace 用 `Arc<Mutex<..>>`），便于 Actor 并行。
pub struct AgentCtx<'a> {
    /// 模型后端。
    pub provider: &'a dyn LlmProvider,
    /// 模型标识（传给 Provider）。
    pub model: &'a str,
    /// 采样温度。
    pub temperature: f32,
    /// 单次最大生成 token。
    pub max_tokens: u32,
    traces: Arc<Mutex<Vec<AgentTrace>>>,
}

impl<'a> AgentCtx<'a> {
    /// 构造上下文。默认温度 0.7、最大 4096 token，可按需改写公共字段。
    pub fn new(provider: &'a dyn LlmProvider, model: &'a str) -> Self {
        Self {
            provider,
            model,
            temperature: 0.7,
            max_tokens: 4096,
            traces: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// 取已累积的 trace 快照。
    pub fn traces(&self) -> Vec<AgentTrace> {
        self.traces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// 取出并清空已累积的 trace（引擎在每次落库后消费）。
    pub fn take_traces(&self) -> Vec<AgentTrace> {
        let mut guard = self.traces.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    fn push_trace(&self, trace: AgentTrace) {
        self.traces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(trace);
    }

    fn capabilities(&self) -> Capabilities {
        self.provider.capabilities()
    }

    /// 结构化调用：走 `wl-llm` 契约层（schema 校验 + 自愈），返回强类型。
    ///
    /// **能力分支是显式的**：Provider 支持 `json_schema` 就发原生 schema，否则发
    /// `JsonObject` 并在 system 末尾追加「只输出 JSON」。（不做静默降级，见
    /// `docs/OWNERSHIP.md` 第 4 条。）
    pub async fn json<T: DeserializeOwned>(
        &self,
        task: &str,
        system: &str,
        user: &str,
        schema: Value,
    ) -> Result<T, AgentError> {
        let caps = self.capabilities();
        let (system, response) = if caps.json_schema {
            (
                system.to_string(),
                ResponseFormat::JsonSchema {
                    name: task.to_string(),
                    schema: schema.clone(),
                    strict: true,
                },
            )
        } else {
            (
                format!("{system}\n\n只输出 JSON，不要围栏。"),
                ResponseFormat::JsonObject,
            )
        };

        let completion = CompletionRequest {
            model: self.model.to_string(),
            system,
            messages: vec![Message::new(Role::User, user)],
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            response,
            task: Some(task.to_string()),
            seed: None,
        };
        let req = JsonRequest::new(completion, schema);

        let started = Instant::now();
        let result = complete_json(self.provider, req).await;
        let latency_ms = started.elapsed().as_millis() as u64;

        match result {
            Ok(resp) => {
                // 契约已校验过 `resp.value`，这里只是把它装进强类型；失败属于
                // 「schema 通过但类型不匹配」，映射为 InvalidOutput。
                let typed: T = serde_json::from_value(resp.value)
                    .map_err(|e| AgentError::InvalidOutput(format!("{task}: 反序列化失败: {e}")))?;
                let mut trace = AgentTrace::new(task, self.model);
                trace.prompt_tokens = resp.usage.prompt_tokens;
                trace.completion_tokens = resp.usage.completion_tokens;
                trace.repairs = resp.repairs;
                trace.degraded = resp.degraded;
                trace.latency_ms = latency_ms;
                self.push_trace(trace);
                Ok(typed)
            }
            Err(e) => Err(map_llm_error(task, e)),
        }
    }

    /// 纯文本调用（Writer 之外的自由文本场景，如续写范本）。
    pub async fn text(&self, task: &str, system: &str, user: &str) -> Result<String, AgentError> {
        let completion = CompletionRequest {
            model: self.model.to_string(),
            system: system.to_string(),
            messages: vec![Message::new(Role::User, user)],
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            response: ResponseFormat::Text,
            task: Some(task.to_string()),
            seed: None,
        };
        let started = Instant::now();
        let resp = self.provider.complete(completion).await;
        let latency_ms = started.elapsed().as_millis() as u64;
        match resp {
            Ok(resp) => {
                let mut trace = AgentTrace::new(task, &resp.model);
                trace.prompt_tokens = resp.usage.prompt_tokens;
                trace.completion_tokens = resp.usage.completion_tokens;
                trace.latency_ms = latency_ms;
                self.push_trace(trace);
                Ok(resp.text)
            }
            Err(e) => Err(map_llm_error(task, e)),
        }
    }
}

/// 把 `wl_llm::LlmError` 映射成 Agent 层错误。
///
/// - schema 违约 → [`AgentError::Schema`]
/// - 自愈耗尽 → [`AgentError::InvalidOutput`]
/// - 其余（鉴权 / 网络 / 限流）→ [`AgentError::Llm`]
fn map_llm_error(task: &str, e: LlmError) -> AgentError {
    match e {
        LlmError::Schema { errors } => {
            AgentError::Schema(format!("{task}: {} 处违约: {errors:?}", errors.len()))
        }
        LlmError::RepairExhausted { last } => {
            AgentError::InvalidOutput(format!("{task}: 自愈耗尽，最后输出: {last}"))
        }
        other => AgentError::Llm(other),
    }
}
