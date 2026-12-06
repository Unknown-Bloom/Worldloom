//! 引擎事件。Tauri 转成前端事件，CLI 直接打印。

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Log {
        agent: String,
        action: String,
        tokens: u32,
        ms: u64,
    },
    Progress {
        stage: String,
        progress: f32,
        message: String,
        cost_cny: f64,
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
