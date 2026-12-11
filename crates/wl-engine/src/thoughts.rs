//! 把 Agent 的 reasoning 流转成引擎事件。
//!
//! 模型的思考是流式的：每个 token 都可能触发一次回调。这里按 Agent 分桶、
//! 攒到 200 字或 400 毫秒再发，既能让界面实时看到，又不会把事件总线刷爆。
//!
//! 没有实现这个观察者时，引擎行为与以前完全一致（不产生 Thought 事件）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wl_agents::AgentObserver;

use crate::events::{EngineEvent, EventSink};

const FLUSH_CHARS: usize = 200;
const FLUSH_INTERVAL: Duration = Duration::from_millis(400);

struct Pending {
    text: String,
    since: Instant,
}

/// 把 reasoning 转成 [`EngineEvent::Thought`] 的观察者。
pub struct ThoughtRelay {
    sink: Arc<dyn EventSink>,
    show: bool,
    pending: Mutex<HashMap<String, Pending>>,
}

impl ThoughtRelay {
    pub fn new(sink: Arc<dyn EventSink>, show: bool) -> Self {
        Self {
            sink,
            show,
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn display_name(task: &str) -> String {
        wl_agents::prompts::meta(task)
            .map(|meta| meta.name.to_string())
            .unwrap_or_else(|| task.to_string())
    }

    fn emit(&self, task: &str, kind: &str, title: &str, detail: &str) {
        self.sink.emit(EngineEvent::Thought {
            agent: Self::display_name(task),
            stage: task.to_string(),
            kind: kind.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
        });
    }

    fn flush_task(&self, task: &str) {
        let pending = {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(task)
        };
        if let Some(pending) = pending {
            if !pending.text.trim().is_empty() {
                self.emit(task, "reasoning_delta", "思考中", &pending.text);
            }
        }
    }

    /// 把还没发出去的思考全部冲出去。
    pub fn flush_all(&self) {
        let tasks: Vec<String> = {
            let map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.keys().cloned().collect()
        };
        for task in tasks {
            self.flush_task(&task);
        }
    }
}

impl AgentObserver for ThoughtRelay {
    fn on_start(&self, task: &str) {
        if !self.show {
            return;
        }
        self.flush_task(task);
        self.emit(task, "thinking", "请求模型", "");
    }

    fn on_reasoning(&self, task: &str, delta: &str) {
        if !self.show || delta.is_empty() {
            return;
        }
        let should_flush = {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let entry = map.entry(task.to_string()).or_insert_with(|| Pending {
                text: String::new(),
                since: Instant::now(),
            });
            entry.text.push_str(delta);
            entry.text.chars().count() >= FLUSH_CHARS || entry.since.elapsed() >= FLUSH_INTERVAL
        };
        if should_flush {
            self.flush_task(task);
        }
    }

    fn flush(&self) {
        self.flush_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct Collect {
        events: StdMutex<Vec<EngineEvent>>,
    }

    impl EventSink for Collect {
        fn emit(&self, event: EngineEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    #[test]
    fn reasoning_is_relayed_with_agent_name() {
        let sink = Arc::new(Collect::default());
        let relay = ThoughtRelay::new(sink.clone(), true);
        relay.on_start("writer");
        relay.on_reasoning("writer", "先想清楚这一场的冲突");
        relay.flush_all();

        let events = sink.events.lock().unwrap();
        assert!(events.iter().any(|event| matches!(
            event,
            EngineEvent::Thought { agent, kind, .. }
                if agent == "Writer" && kind == "thinking"
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            EngineEvent::Thought { detail, kind, .. }
                if kind == "reasoning_delta" && detail.contains("冲突")
        )));
    }
}
