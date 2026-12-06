//! 根据设置构造 Provider。演示模式（mock）必须零配置可跑。

use std::sync::Arc;

use wl_llm::{LlmProvider, MockConfig, MockProvider, OpenAiConfig, OpenAiProvider};

use crate::settings::Settings;

pub fn build(settings: &Settings) -> Result<Arc<dyn LlmProvider>, String> {
    match settings.provider.provider.as_str() {
        "mock" => Ok(Arc::new(MockProvider::new(MockConfig {
            seed: 7,
            latency_ms: 40,
            fixtures: wl_agents::mock_fixtures(),
        }))),
        "ollama" => {
            let base = if settings.provider.base_url.trim().is_empty() {
                "http://127.0.0.1:11434/v1".to_string()
            } else {
                settings.provider.base_url.clone()
            };
            Ok(Arc::new(OpenAiProvider::new(OpenAiConfig::new(
                base,
                "",
                settings.provider.model.clone(),
            ))))
        }
        _ => {
            if settings.provider.api_key.trim().is_empty() {
                return Err("尚未填写 API Key".into());
            }
            Ok(Arc::new(OpenAiProvider::new(OpenAiConfig::new(
                settings.provider.base_url.clone(),
                settings.provider.api_key.clone(),
                settings.provider.model.clone(),
            ))))
        }
    }
}
