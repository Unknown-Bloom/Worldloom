//! 引擎事件 → Tauri 事件。

use serde_json::json;
use tauri::{AppHandle, Emitter};
use wl_engine::{EngineEvent, EventSink};

pub struct TauriSink {
    pub app: AppHandle,
    pub job_id: String,
}

impl EventSink for TauriSink {
    fn emit(&self, event: EngineEvent) {
        match event {
            EngineEvent::Log {
                agent,
                action,
                tokens,
                ms,
            } => {
                let _ = self.app.emit(
                    "log://line",
                    json!({
                        "jobId": self.job_id,
                        "ts": chrono::Local::now().format("%H:%M:%S").to_string(),
                        "agent": agent,
                        "action": action,
                        "tokens": tokens,
                        "ms": ms
                    }),
                );
            }
            EngineEvent::Thought {
                agent,
                stage,
                kind,
                title,
                detail,
            } => {
                let _ = self.app.emit(
                    "job://thought",
                    json!({
                        "jobId": self.job_id,
                        "ts": chrono::Local::now().format("%H:%M:%S").to_string(),
                        "agent": agent,
                        "stage": stage,
                        "kind": kind,
                        "title": title,
                        "detail": detail
                    }),
                );
            }
            EngineEvent::Progress {
                stage,
                progress,
                message,
                cost_cny,
            } => {
                let _ = self.app.emit(
                    "job://progress",
                    json!({
                        "jobId": self.job_id,
                        "stage": stage,
                        "progress": progress,
                        "message": message,
                        "costCny": cost_cny
                    }),
                );
            }
            EngineEvent::Heartbeat {
                stage,
                message,
                elapsed_secs,
            } => {
                let _ = self.app.emit(
                    "job://heartbeat",
                    json!({
                        "jobId": self.job_id,
                        "stage": stage,
                        "message": message,
                        "elapsedSecs": elapsed_secs
                    }),
                );
            }
            EngineEvent::ChapterCreated { chapter_id, idx } => {
                let _ = self.app.emit(
                    "chapter://created",
                    json!({ "jobId": self.job_id, "chapterId": chapter_id, "idx": idx }),
                );
            }
            EngineEvent::IssuesFound {
                chapter_id,
                blocker,
                major,
                minor,
                pending,
            } => {
                let _ = self.app.emit(
                    "job://issues",
                    json!({
                        "jobId": self.job_id,
                        "chapterId": chapter_id,
                        "blocker": blocker,
                        "major": major,
                        "minor": minor,
                        "pending": pending
                    }),
                );
            }
            EngineEvent::Paused { reason, chapter } => {
                let _ = self.app.emit(
                    "job://paused",
                    json!({ "jobId": self.job_id, "reason": reason, "chapter": chapter }),
                );
            }
            EngineEvent::Done { chapters, cost_cny } => {
                let _ = self.app.emit(
                    "job://done",
                    json!({ "jobId": self.job_id, "chapters": chapters, "costCny": cost_cny }),
                );
            }
        }
    }
}
