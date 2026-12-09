//! 根据设置构造 Provider。演示模式（mock）必须零配置可跑。
//!
//! 两套时限：
//! - [`build`] 供真正的生成任务用，超时给足（一章两千字，模型慢起来要一分多钟）；
//! - [`build_probe`] 供「连接测试」用，长痛不如短痛，宁可早点报错也不要让按钮转两分钟。

use std::sync::Arc;

use wl_llm::{LlmProvider, MockConfig, MockProvider, OpenAiConfig, OpenAiProvider};

use crate::settings::Settings;

/// 生成任务的单次请求上限：两千字中文大约 40–90 秒，留一倍余量。
const RUN_TIMEOUT_SECS: u64 = 300;
/// 生成任务的连接上限。
const RUN_CONNECT_SECS: u64 = 10;
/// 生成任务的重试次数。
const RUN_RETRIES: u32 = 2;

/// 连接测试的单次请求上限。
pub const PROBE_TIMEOUT_SECS: u64 = 12;
/// 连接测试的连接上限。
const PROBE_CONNECT_SECS: u64 = 6;

/// `settings.provider.provider == "mock"` 时返回离线演示模型，其余一律 OpenAI 兼容。
pub fn is_mock(settings: &Settings) -> bool {
    settings.provider.provider == "mock"
}

pub fn build(settings: &Settings) -> Result<Arc<dyn LlmProvider>, String> {
    if is_mock(settings) {
        return Ok(Arc::new(MockProvider::new(MockConfig {
            seed: 7,
            latency_ms: 40,
            fixtures: wl_agents::mock_fixtures(),
        })));
    }
    Ok(Arc::new(build_openai(
        settings,
        RUN_TIMEOUT_SECS,
        RUN_CONNECT_SECS,
        RUN_RETRIES,
        // 生成任务不再全局关思考：每个 Agent 的强度由请求里的 `thinking` 决定。
        false,
    )?))
}

/// 构造用于「连接测试」的客户端：短超时、零重试、关掉思考模式。
pub fn build_probe(settings: &Settings) -> Result<OpenAiProvider, String> {
    build_openai(settings, PROBE_TIMEOUT_SECS, PROBE_CONNECT_SECS, 0, true)
}

fn build_openai(
    settings: &Settings,
    timeout_secs: u64,
    connect_secs: u64,
    retries: u32,
    disable_thinking: bool,
) -> Result<OpenAiProvider, String> {
    let base_url = settings.provider.base_url.trim().to_string();
    let api_key = settings.provider.api_key.trim().to_string();
    let model = settings.provider.model.trim().to_string();

    let (base, key) = if settings.provider.provider == "ollama" {
        let base = if base_url.is_empty() {
            "http://127.0.0.1:11434/v1".to_string()
        } else {
            base_url
        };
        (base, String::new())
    } else {
        if api_key.is_empty() {
            return Err("尚未填写 API Key".into());
        }
        if base_url.is_empty() {
            return Err("尚未填写 Base URL".into());
        }
        (base_url, api_key)
    };

    let mut config = OpenAiConfig::new(base, key, model)
        .with_timeout(timeout_secs)
        .with_connect_timeout(connect_secs)
        .with_retries(retries);
    // `thinking` 是 DeepSeek 的扩展字段，OpenAI 收到会直接 400，所以只对它关。
    // DeepSeek V4 默认开启思考：一章两千字的上限是 4096 token，思考会把预算吃光。
    let deepseek =
        settings.provider.provider == "deepseek" || config.base_url.contains("deepseek.com");
    if disable_thinking && deepseek {
        config = config.without_thinking();
    }
    Ok(OpenAiProvider::new(config))
}
