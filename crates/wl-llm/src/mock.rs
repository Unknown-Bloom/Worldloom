//! 离线可复现的 [`MockProvider`]。
//!
//! 按 [`CompletionRequest::task`] 路由到 fixture 并循环返回；未命中先回退内置 fixture，
//! 再未命中返回 `{"_mock":true,"task":"..."}`。计数器位于 `Arc<Mutex<..>>`，可 `clone`
//! 并线程安全地并发调用（Actor 并行依赖这一点）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::error::LlmError;
use crate::provider::LlmProvider;
use crate::types::{Capabilities, CompletionRequest, CompletionResponse, Usage};

/// Mock 配置。
#[derive(Debug, Clone, Default)]
pub struct MockConfig {
    /// 随机种子，决定循环起点（相同种子 + 相同调用序列必然复现）。
    pub seed: u64,
    /// 模拟延迟（毫秒）。
    pub latency_ms: u64,
    /// 按 task 分组的 fixture 文本（每项须为合法 JSON 字符串）。
    pub fixtures: HashMap<String, Vec<String>>,
}

/// 离线 Mock Provider。
#[derive(Clone)]
pub struct MockProvider {
    config: MockConfig,
    counters: Arc<Mutex<HashMap<String, usize>>>,
}

impl MockProvider {
    /// 构造 Mock Provider。
    pub fn new(config: MockConfig) -> Self {
        Self {
            config,
            counters: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 取下一个文本：先查注入 fixtures，再查内置，最后返回占位。
    fn next_text(&self, task: &str) -> String {
        let cursor = {
            let mut guard = self.counters.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard.entry(task.to_string()).or_insert(0);
            let current = *entry;
            *entry = current.wrapping_add(1);
            current
        };

        if let Some(list) = self.config.fixtures.get(task) {
            if !list.is_empty() {
                let idx =
                    ((cursor as u64).wrapping_add(self.config.seed) % list.len() as u64) as usize;
                return list[idx].clone();
            }
        }
        if let Some(builtin) = builtin_fixture(task) {
            return builtin.to_string();
        }
        format!(
            "{{\"_mock\":true,\"task\":{}}}",
            serde_json::to_string(task).unwrap_or_else(|_| "\"\"".to_string())
        )
    }
}

#[async_trait]
impl LlmProvider for MockProvider {
    fn name(&self) -> &str {
        "mock"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            json_schema: true,
            streaming: false,
            max_context: 1_000_000,
        }
    }

    async fn complete(&self, req: CompletionRequest) -> Result<CompletionResponse, LlmError> {
        if self.config.latency_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.config.latency_ms)).await;
        }
        let task = req.task.clone().unwrap_or_default();
        let text = self.next_text(&task);
        let prompt_chars: usize = req.system.chars().count()
            + req
                .messages
                .iter()
                .map(|m| m.content.chars().count())
                .sum::<usize>();
        let usage = Usage {
            prompt_tokens: ((prompt_chars / 4).max(1)) as u32,
            completion_tokens: ((text.chars().count() / 4).max(1)) as u32,
        };
        Ok(CompletionResponse {
            text,
            model: if req.model.is_empty() {
                "mock".to_string()
            } else {
                req.model
            },
            usage,
            finish_reason: Some("stop".to_string()),
            reasoning: None,
            cache_hit_tokens: 0,
            cache_miss_tokens: 0,
            latency_ms: self.config.latency_ms,
        })
    }
}

/// 内置 fixture（覆盖通用形状；精确的 agent fixtures 由 `wl-agents` 注入覆盖）。
/// 全部为合法 JSON 字符串。
fn builtin_fixture(task: &str) -> Option<&'static str> {
    let s = match task {
        "architect" => {
            r#"{"entities":[{"name":"林砚","kind":"character"},{"name":"雾港","kind":"location"}],"facts":[{"subject":"雾港","predicate":"气候","object":"常年被浓雾笼罩"}]}"#
        }
        "casting" => {
            r#"{"character":{"name":"苏晚","role":"protagonist","traits":["冷静","敏锐"],"goal":"查清父亲失踪的真相"}}"#
        }
        "showrunner" => {
            r#"{"beat":{"goal":"主角抵达雾港并接近灯塔","tension":0.7,"hooks":["灯塔在无人值守的夜里仍然亮着"]}}"#
        }
        "actor" => {
            r#"{"intent":{"actor":"苏晚","action":"追问码头老人","motive":"获取灯塔看守人的线索","dialogue":"那盏灯，昨夜也亮着吗？"}}"#
        }
        "arbiter" => {
            r#"{"outcome":{"result":"success","events":["老人透露灯塔看守人已失踪三日"],"delta":{"trust":1}}}"#
        }
        "writer" => {
            r#"{"text":"雾从海面漫上来时，苏晚正站在废弃码头的尽头。锈蚀的系船柱上挂着半截断绳，风一吹，绳头便敲在铁皮上，发出空空的响声。远处灯塔的窗口黑着，像一只闭上的眼。她把手贴上去，指腹传来潮湿的凉意，仿佛整座港口都在她的掌下缓慢呼吸。老人说，看守人已经三天没有下塔了；可昨夜，那盏灯分明亮过。她把这句话在心里翻来覆去地掂量，越掂越沉，终于开口问出那句在舌尖停留了一路的话。"}"#
        }
        "critic" => {
            r#"{"scores":{"prose":0.82,"pacing":0.7,"character":0.76,"coherence":0.8},"notes":["结尾稍显仓促"]}"#
        }
        "auditor" => {
            r#"{"issues":[{"severity":"minor","fact":"苏晚不会游泳","evidence":"第三章曾写她水性极佳"}]}"#
        }
        "advocate" => {
            r#"{"rebuttals":[{"issue_id":"0","stance":"defend","reason":"原文交代的是她只会狗刨，不等同于会游泳"}]}"#
        }
        "judge" => {
            r#"{"verdicts":[{"issue_id":"0","verdict":"reject","rationale":"属表述差异，非事实冲突"}]}"#
        }
        "archivist" => {
            r#"{"delta":{"facts_added":[{"subject":"灯塔","predicate":"状态","object":"熄灭"}],"hooks_updated":[],"summary":"苏晚抵达雾港并发现灯塔异常熄灭。"}}"#
        }
        "import_extract" => {
            r#"{"entities":[{"name":"旧书店","kind":"location"}],"facts":[{"subject":"旧书店","predicate":"位置","object":"码头尽头"}]}"#
        }
        "chapter_split" => {
            r#"{"thought":"先读开头确认结构。","action":"finish","args":{"chapters":[{"title":"","start_line":1,"end_line":999999,"level":1}],"notes":"mock：整本书作为一个导入单元"}}"#
        }
        "reconcile" => {
            r#"{"conflicts":[{"a":"苏晚会游泳","b":"苏晚不会游泳","resolution":"以第三章描写为准"}]}"#
        }
        _ => return None,
    };
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, ResponseFormat, Role};

    fn request(task: &str) -> CompletionRequest {
        CompletionRequest {
            model: "mock-model".into(),
            system: "sys".into(),
            messages: vec![Message::new(Role::User, "hi")],
            temperature: 0.0,
            max_tokens: 128,
            response: ResponseFormat::JsonObject,
            task: Some(task.into()),
            seed: Some(0),
            thinking: None,
        }
    }

    #[tokio::test]
    async fn custom_fixture_routes_and_cycles() {
        let mut fixtures = HashMap::new();
        fixtures.insert(
            "architect".to_string(),
            vec!["A".to_string(), "B".to_string(), "C".to_string()],
        );
        let p = MockProvider::new(MockConfig {
            seed: 0,
            latency_ms: 0,
            fixtures,
        });
        let mut got = Vec::new();
        for _ in 0..4 {
            got.push(p.complete(request("architect")).await.unwrap().text);
        }
        assert_eq!(got, vec!["A", "B", "C", "A"]);
    }

    #[tokio::test]
    async fn builtin_fixture_is_valid_json() {
        let p = MockProvider::new(MockConfig::default());
        for task in [
            "architect",
            "casting",
            "showrunner",
            "actor",
            "arbiter",
            "writer",
            "critic",
            "auditor",
            "advocate",
            "judge",
            "archivist",
            "import_extract",
            "chapter_split",
            "reconcile",
        ] {
            let text = p.complete(request(task)).await.unwrap().text;
            serde_json::from_str::<serde_json::Value>(&text)
                .unwrap_or_else(|e| panic!("fixture {task} 不是合法 JSON: {e}"));
        }
    }

    #[tokio::test]
    async fn unknown_task_falls_back_to_marker() {
        let p = MockProvider::new(MockConfig::default());
        let text = p.complete(request("nope")).await.unwrap().text;
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["_mock"], serde_json::json!(true));
        assert_eq!(value["task"], serde_json::json!("nope"));
    }

    #[tokio::test]
    async fn concurrent_calls_are_safe_and_cycle() {
        let mut fixtures = HashMap::new();
        fixtures.insert("actor".to_string(), vec!["0".to_string(), "1".to_string()]);
        let p = MockProvider::new(MockConfig {
            seed: 0,
            latency_ms: 0,
            fixtures,
        });
        let mut handles = Vec::new();
        for _ in 0..16 {
            let provider = p.clone();
            handles.push(tokio::spawn(async move {
                provider.complete(request("actor")).await.unwrap().text
            }));
        }
        let mut counts = [0usize; 2];
        for h in handles {
            match h.await.unwrap().as_str() {
                "0" => counts[0] += 1,
                "1" => counts[1] += 1,
                other => panic!("unexpected {other}"),
            }
        }
        assert_eq!(counts[0] + counts[1], 16);
        assert_eq!(counts[0], 8, "偶数次调用应均匀落在两个 fixture 上");
        assert_eq!(counts[1], 8);
    }
}
