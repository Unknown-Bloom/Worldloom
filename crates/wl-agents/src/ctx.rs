//! [`AgentCtx`]：Agent 调用统一入口，负责契约调用、错误映射与 token 归因。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::de::DeserializeOwned;
use serde_json::Value;

use wl_llm::contract::{complete_json_streaming, JsonRequest};
use wl_llm::{
    Capabilities, CompletionRequest, LlmError, LlmProvider, Message, ResponseFormat, Role,
    StreamDelta, ThinkingEffort,
};

use crate::prompts;
use crate::AgentError;

/// 单个 Agent 的用户配置：思考强度 + 自定义系统提示词。
///
/// 字段用字符串而不是枚举，是为了让设置 JSON 保持向前兼容：老版本读到未知值
/// 只会退回默认行为，不会整份设置解析失败。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentProfile {
    /// `off` / `low` / `medium` / `high` / `max`；空串表示未配置。
    pub thinking: String,
    /// 空串表示使用内置提示词。
    pub system_prompt: String,
}

/// 以 task 为键的 Agent 配置表。
pub type AgentProfiles = HashMap<String, AgentProfile>;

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
    /// 模型返回的思考内容（若有）。
    pub reasoning: String,
    /// 命中前缀缓存的 prompt token。
    pub cache_hit_tokens: u32,
    /// 未命中缓存的 prompt token。
    pub cache_miss_tokens: u32,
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

/// 流式思考观察者：模型每吐出一段 reasoning，就回调一次。
///
/// 引擎 / Tauri 命令实现它把内容实时推给界面；不实现时行为与以前完全一致。
pub trait AgentObserver: Send + Sync {
    /// 一次 Agent 调用即将开始。没有 reasoning 的模型也能让界面看到「在请求」。
    fn on_start(&self, _task: &str) {}
    /// `task` 是 Agent 键，`delta` 是本轮新增的思考文本。
    fn on_reasoning(&self, task: &str, delta: &str);
    /// 把缓冲区里最后一段思考冲出去。流结束时必须调用，否则尾巴会丢。
    fn flush(&self) {}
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
    /// 结构化输出自愈（回灌重试）次数。
    pub max_repairs: u32,
    /// 输出被截断时，预算最多抬到多少 token。
    pub max_tokens_ceiling: u32,
    /// 每个 Agent 的思考强度与提示词覆盖。
    pub profiles: AgentProfiles,
    /// 流式思考观察者。
    pub observer: Option<Arc<dyn AgentObserver>>,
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
            max_repairs: wl_llm::contract::DEFAULT_MAX_REPAIRS,
            max_tokens_ceiling: 16_384,
            profiles: AgentProfiles::new(),
            observer: None,
            traces: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// 挂上流式思考观察者。
    pub fn with_observer(mut self, observer: Arc<dyn AgentObserver>) -> Self {
        self.observer = Some(observer);
        self
    }

    /// 挂上用户配置（设置页保存的每 Agent 思考强度与提示词）。
    pub fn with_profiles(mut self, profiles: AgentProfiles) -> Self {
        self.profiles = profiles;
        self
    }

    fn profile(&self, task: &str) -> Option<&AgentProfile> {
        self.profiles.get(task)
    }

    /// 用户自定义了就完整接管；否则用内置提示。结构化调用必须保留 JSON 约束。
    pub(crate) fn resolve_system(&self, task: &str, builtin: &str, json: bool) -> String {
        match self
            .profile(task)
            .map(|p| p.system_prompt.trim())
            .filter(|p| !p.is_empty())
        {
            Some(custom) if json => format!("{custom}\n\n{}", prompts::JSON_SUFFIX),
            Some(custom) => custom.to_string(),
            None => builtin.to_string(),
        }
    }

    fn thinking(&self, task: &str) -> Option<ThinkingEffort> {
        self.profile(task)
            .and_then(|p| ThinkingEffort::parse(&p.thinking))
    }

    /// 用户是否给这个 Agent 写了自定义系统提示。
    pub(crate) fn custom_prompt(&self, task: &str) -> Option<&str> {
        self.profile(task)
            .map(|p| p.system_prompt.trim())
            .filter(|p| !p.is_empty())
    }

    /// 尊重设置页给的单次输出预算，不静默加码。
    ///
    /// 思考内容也占用 completion token；如果模型把预算花在推理上导致正文截断，
    /// 应该由用户把「输出 token 上限」调高，而不是宿主偷偷超过服务商的限制。
    fn max_tokens_for(&self, _thinking: Option<ThinkingEffort>) -> u32 {
        self.max_tokens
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
        let base_system = self.resolve_system(task, system, true);
        let (typed, _) = self
            .json_raw(
                task,
                &base_system,
                vec![Message::new(Role::User, user)],
                schema,
            )
            .await?;
        Ok(typed)
    }

    /// 多轮消息版本：供工具循环把「动作 → 观察」追加进对话后再请求。
    ///
    /// `system` 必须已经是最终系统提示（调用方负责拼自定义提示与工具协议）。
    pub async fn json_messages<T: DeserializeOwned>(
        &self,
        task: &str,
        system: &str,
        messages: Vec<Message>,
        schema: Value,
    ) -> Result<T, AgentError> {
        let (typed, _) = self.json_raw(task, system, messages, schema).await?;
        Ok(typed)
    }

    /// 与 [`Self::json_messages`] 相同，但额外返回模型最后一次原始输出。
    ///
    /// 追加式会话需要把 assistant 原文写回 transcript，下一次请求才能形成
    /// 字节级稳定的前缀，命中服务商的 prefix cache。
    pub async fn json_raw<T: DeserializeOwned>(
        &self,
        task: &str,
        system: &str,
        messages: Vec<Message>,
        schema: Value,
    ) -> Result<(T, String), AgentError> {
        self.json_inner(task, system.to_string(), messages, schema)
            .await
    }

    async fn json_inner<T: DeserializeOwned>(
        &self,
        task: &str,
        base_system: String,
        messages: Vec<Message>,
        schema: Value,
    ) -> Result<(T, String), AgentError> {
        if let Some(observer) = &self.observer {
            observer.on_start(task);
        }
        let caps = self.capabilities();
        let (system, response) = if caps.json_schema {
            (
                base_system,
                ResponseFormat::JsonSchema {
                    name: task.to_string(),
                    schema: schema.clone(),
                    strict: true,
                },
            )
        } else {
            (
                format!("{base_system}\n\n只输出 JSON，不要围栏。"),
                ResponseFormat::JsonObject,
            )
        };

        let thinking = self.thinking(task);
        let completion = CompletionRequest {
            model: self.model.to_string(),
            system,
            messages,
            temperature: self.temperature,
            max_tokens: self.max_tokens_for(thinking),
            response,
            task: Some(task.to_string()),
            seed: None,
            thinking,
        };
        let mut req = JsonRequest::new(completion, schema);
        req.max_repairs = self.max_repairs;
        req.max_tokens_ceiling = self.max_tokens_ceiling;

        let started = Instant::now();
        let observer = self.observer.clone();
        let task_name = task.to_string();
        let on_delta = move |delta: StreamDelta| {
            if delta.reasoning.is_empty() {
                return;
            }
            if let Some(observer) = &observer {
                observer.on_reasoning(&task_name, &delta.reasoning);
            }
        };
        let result = complete_json_streaming(self.provider, req, &on_delta).await;
        let latency_ms = started.elapsed().as_millis() as u64;

        match result {
            Ok(resp) => {
                // 契约已校验过 `resp.value`，这里只是把它装进强类型；失败属于
                // 「schema 通过但类型不匹配」，映射为 InvalidOutput。
                let typed: T = serde_json::from_value(resp.value)
                    .map_err(|e| AgentError::InvalidOutput(format!("{task}: 反序列化失败: {e}")))?;
                let raw = resp.raw;
                let mut trace = AgentTrace::new(task, self.model);
                trace.prompt_tokens = resp.usage.prompt_tokens;
                trace.completion_tokens = resp.usage.completion_tokens;
                trace.repairs = resp.repairs;
                trace.degraded = resp.degraded;
                trace.latency_ms = latency_ms;
                trace.reasoning = resp.reasoning;
                trace.cache_hit_tokens = resp.cache_hit_tokens;
                trace.cache_miss_tokens = resp.cache_miss_tokens;
                self.push_trace(trace);
                Ok((typed, raw))
            }
            Err(e) => Err(map_llm_error(task, e)),
        }
    }

    /// 纯文本调用（Writer 之外的自由文本场景，如续写范本）。
    pub async fn text(&self, task: &str, system: &str, user: &str) -> Result<String, AgentError> {
        if let Some(observer) = &self.observer {
            observer.on_start(task);
        }
        let thinking = self.thinking(task);
        let completion = CompletionRequest {
            model: self.model.to_string(),
            system: self.resolve_system(task, system, false),
            messages: vec![Message::new(Role::User, user)],
            temperature: self.temperature,
            max_tokens: self.max_tokens_for(thinking),
            response: ResponseFormat::Text,
            task: Some(task.to_string()),
            seed: None,
            thinking,
        };
        let started = Instant::now();
        let observer = self.observer.clone();
        let task_name = task.to_string();
        let on_delta = move |delta: StreamDelta| {
            if delta.reasoning.is_empty() {
                return;
            }
            if let Some(observer) = &observer {
                observer.on_reasoning(&task_name, &delta.reasoning);
            }
        };
        let resp = self.provider.complete_stream(completion, &on_delta).await;
        let latency_ms = started.elapsed().as_millis() as u64;
        match resp {
            Ok(resp) => {
                let mut trace = AgentTrace::new(task, &resp.model);
                trace.prompt_tokens = resp.usage.prompt_tokens;
                trace.completion_tokens = resp.usage.completion_tokens;
                trace.latency_ms = latency_ms;
                trace.reasoning = resp.reasoning.unwrap_or_default();
                trace.cache_hit_tokens = resp.cache_hit_tokens;
                trace.cache_miss_tokens = resp.cache_miss_tokens;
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
