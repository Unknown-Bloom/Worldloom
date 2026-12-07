//! 计费：按模型单价估算人民币成本。
//!
//! 价格为**默认值，用户可在设置覆盖，2026-12 查询**。未知模型返回 `None`
//! （`cost_cny` 记 0，但调用方应把该次调用标记为 unknown，不要假装免费）。

use crate::types::Usage;

/// 模型单价（人民币 / 百万 token）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Price {
    /// 输入单价（元 / Mtok）。
    pub input_per_mtok: f64,
    /// 输出单价（元 / Mtok）。
    pub output_per_mtok: f64,
}

impl Price {
    const fn new(input_per_mtok: f64, output_per_mtok: f64) -> Self {
        Self {
            input_per_mtok,
            output_per_mtok,
        }
    }
}

/// 已知模型的默认定价。本地模型（`ollama/*`）为 0。
///
/// 注意：以下均为**默认定价，用户可在设置覆盖，2026-12 查询**，可能随厂商调价而变动。
pub fn price_for(model: &str) -> Option<Price> {
    // 本地推理零成本（仍显式返回 Some，避免被误判为 unknown）。
    if model.starts_with("ollama/") || model.starts_with("ollama:") {
        return Some(Price::new(0.0, 0.0));
    }
    let price = match model {
        // DeepSeek V4（2026-12 价格，人民币 / Mtok，高峰时段）。
        "deepseek-flash" | "deepseek-v4-flash" => Price::new(2.0, 8.0),
        "deepseek-v4-pro" => Price::new(9.0, 27.0),
        // 旧名保留，避免历史记录里的成本变成 unknown。
        "deepseek-chat" => Price::new(2.0, 8.0),
        "deepseek-reasoner" => Price::new(4.0, 16.0),
        "qwen-plus" => Price::new(0.8, 2.0),
        "qwen-max" => Price::new(2.4, 9.6),
        "moonshot-v1-8k" => Price::new(12.0, 12.0),
        "moonshot-v1-32k" => Price::new(24.0, 24.0),
        "glm-4-plus" => Price::new(50.0, 50.0),
        "gpt-4o-mini" => Price::new(1.0, 4.0),
        "gpt-4o" => Price::new(18.0, 72.0),
        _ => return None,
    };
    Some(price)
}

/// 估算一次调用的成本（人民币元）。未知模型返回 0.0，请配合 [`price_for`] 判断是否 unknown。
pub fn cost_cny(model: &str, usage: Usage) -> f64 {
    match price_for(model) {
        Some(price) => {
            let input = f64::from(usage.prompt_tokens) / 1_000_000.0 * price.input_per_mtok;
            let output = f64::from(usage.completion_tokens) / 1_000_000.0 * price.output_per_mtok;
            input + output
        }
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_model_has_positive_cost() {
        let usage = Usage {
            prompt_tokens: 1_000_000,
            completion_tokens: 1_000_000,
        };
        assert!(price_for("deepseek-chat").is_some());
        let cost = cost_cny("deepseek-chat", usage);
        assert!((cost - 10.0).abs() < 1e-9, "deepseek-chat 应为 2+8 元");
    }

    #[test]
    fn unknown_model_is_none_and_zero_cost() {
        assert!(price_for("some-unknown-model").is_none());
        let usage = Usage {
            prompt_tokens: 1000,
            completion_tokens: 1000,
        };
        assert_eq!(cost_cny("some-unknown-model", usage), 0.0);
    }

    #[test]
    fn ollama_is_free_but_known() {
        assert_eq!(price_for("ollama/llama3"), Some(Price::new(0.0, 0.0)));
        let usage = Usage {
            prompt_tokens: 1_000_000,
            completion_tokens: 1_000_000,
        };
        assert_eq!(cost_cny("ollama/llama3", usage), 0.0);
    }
}
