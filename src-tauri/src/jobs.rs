//! 后台任务句柄。只负责取消与状态，不持有业务逻辑。
//!
//! 设计取舍：不用 tokio 的 JoinHandle 管理，因为长任务需要跨命令调用共享取消信号，
//! 且杀进程后任务本就不存在（断点续跑靠 jobs 表，不靠内存）。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: String,
    pub kind: String,
    pub world_id: String,
    pub running: bool,
    /// 导入任务的最终报告（前端 `job_status` 直接读它）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<serde_json::Value>,
}

#[derive(Clone, Default)]
pub struct JobManager {
    inner: Arc<Mutex<HashMap<String, JobEntry>>>,
}

struct JobEntry {
    kind: String,
    world_id: String,
    cancel: Arc<AtomicBool>,
    running: bool,
    report: Option<serde_json::Value>,
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建一个任务，返回 id 与取消标志。调用方需在结束时 `finish`。
    pub fn create(&self, kind: &str, world_id: &str) -> (String, Arc<AtomicBool>) {
        let id = format!("job_{}", uuid::Uuid::new_v4().simple());
        let cancel = Arc::new(AtomicBool::new(false));
        let mut map = self.inner.lock().expect("job manager poisoned");
        map.insert(
            id.clone(),
            JobEntry {
                kind: kind.to_string(),
                world_id: world_id.to_string(),
                cancel: cancel.clone(),
                running: true,
                report: None,
            },
        );
        (id, cancel)
    }

    pub fn cancel(&self, id: &str) -> bool {
        let map = self.inner.lock().expect("job manager poisoned");
        match map.get(id) {
            Some(entry) => {
                entry.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    pub fn finish(&self, id: &str) {
        let mut map = self.inner.lock().expect("job manager poisoned");
        if let Some(entry) = map.get_mut(id) {
            entry.running = false;
        }
    }

    /// 挂上任务的最终报告；前端在进度到 100% 后凭 job id 取回。
    pub fn set_report(&self, id: &str, report: serde_json::Value) {
        let mut map = self.inner.lock().expect("job manager poisoned");
        if let Some(entry) = map.get_mut(id) {
            entry.report = Some(report);
        }
    }

    pub fn list(&self) -> Vec<JobInfo> {
        let map = self.inner.lock().expect("job manager poisoned");
        map.iter()
            .map(|(id, e)| JobInfo {
                id: id.clone(),
                kind: e.kind.clone(),
                world_id: e.world_id.clone(),
                running: e.running,
                report: e.report.clone(),
            })
            .collect()
    }
}
