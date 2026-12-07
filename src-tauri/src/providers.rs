//! 根据设置构造 Provider。演示模式（mock）必须零配置可跑。
//!
//! 两套时限：
//! - [`build`] 供真正的生成任务用，超时给足（一章两千字，模型慢起来要一分多钟）；
//! - [`build_probe`] 供「连接测试」用，长痛不如短痛，宁可早点报错也不要让按钮转两分钟。

use std::sync::Arc;

use wl_llm::{LlmProvider, MockConfig, MockProvider, OpenAiConfig, OpenAiProvider};

use crate::settings::Settings;

/// 生成任务的单次请求上限：两千字中文大约 40–90 秒，留一倍余量。
const RUN_TIMEOUT_SECS: u64 = 180;
/// 生成任务的连接上限。
const RUN_CONNECT_SECS: u64 = 10;
/// 生成任务的重试次数。
const RUN_RETRIES: u32 = 2;

/// 连接测试的单次请求上限。
pub const PROBE_TIMEOUT_SECS: u64 = 12;
/// 连接测试的连接上限。
const PROBE_CONNECT_SECS: u64 = 6;

pub fn build(settings: &Settings) -> Result<Arc<dyn LlmProvider>, String> {
    build_with(settings, RUN_TIMEOUT_SECS, RUN_CONNECT_SECS, RUN_RETRIES)
}

/// 构造用于「连接测试」的 Provider：短超时、零重试。
pub fn build_probe(settings: &Settings) -> Result<Arc<dyn LlmProvider>, String> {
    build_with(settings, PROBE_TIMEOUT_SECS, PROBE_CONNECT_SECS, 0)
}

fn build_with(
    settings: &Settings,
    timeout_secs: u64,
    connect_secs: u64,
    retries: u32,
) -> Result<Arc<dyn LlmProvider>, String> {
    let base_url = settings.provider.base_url.trim().to_string();
    let api_key = settings.provider.api_key.trim().to_string();
    let model = settings.provider.model.trim().to_string();

    match settings.provider.provider.as_str() {
        "mock" => Ok(Arc::new(MockProvider::new(MockConfig {
            seed: 7,
            latency_ms: 40,
            fixtures: wl_agents::mock_fixtures(),
        }))),
        "ollama" => {
            let base = if base_url.is_empty() {
                "http://127.0.0.1:11434/v1".to_string()
            } else {
                base_url
            };
            Ok(Arc::new(OpenAiProvider::new(
                OpenAiConfig::new(base, "", model)
                    .with_timeout(timeout_secs)
                    .with_connect_timeout(connect_secs)
                    .with_retries(retries),
            )))
        }
        _ => {
            if api_key.is_empty() {
                return Err("尚未填写 API Key".into());
            }
            if base_url.is_empty() {
                return Err("尚未填写 Base URL".into());
            }
            Ok(Arc::new(OpenAiProvider::new(
                OpenAiConfig::new(base_url, api_key, model)
                    .with_timeout(timeout_secs)
                    .with_connect_timeout(connect_secs)
                    .with_retries(retries),
            )))
        }
    }
}
