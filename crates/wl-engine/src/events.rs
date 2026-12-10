//! 引擎事件。Tauri 转成前端事件，CLI 直接打印。

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Log {
        agent: String,
        action: String,
        tokens: u32,
        ms: u64,
    },
    /// Agent 的思考过程（推理模型返回的 reasoning）或工具动作。
    Thought {
        agent: String,
        /// `plan` / `extract` / `reconcile` / `tool`
        stage: String,
        /// `thought` / `action` / `heartbeat` / `done`
        kind: String,
        /// 短标题。
        title: String,
        /// 详细信息。
        detail: String,
    },
    Progress {
        stage: String,
        progress: f32,
        message: String,
        cost_cny: f64,
    },
    /// 模型仍在生成的心跳。单独成事件，避免界面把「最后活动」倒计时当作进度重置。
    Heartbeat {
        stage: String,
        message: String,
        elapsed_secs: u64,
    },
    ChapterCreated {
        chapter_id: String,
        idx: i32,
    },
    IssuesFound {
        chapter_id: String,
        blocker: usize,
        major: usize,
        minor: usize,
        pending: usize,
    },
    Paused {
        reason: String,
        chapter: i32,
    },
    Done {
        chapters: u32,
        cost_cny: f64,
    },
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: EngineEvent);
}

pub struct NoopSink;

impl EventSink for NoopSink {
    fn emit(&self, _event: EngineEvent) {}
}
