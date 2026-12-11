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
    /// `running` / `succeeded` / `failed` / `cancelled`。
    ///
    /// 前端事件漏帧时会轮询 `job_status`，只凭 `running=false` 分不清
    /// 「写完」和「崩掉」，因此终态必须显式带上。
    pub status: String,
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
    status: JobStatus,
    report: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl JobStatus {
    fn as_str(self) -> &'static str {
        match self {
            JobStatus::Running => "running",
            JobStatus::Succeeded => "succeeded",
            JobStatus::Failed => "failed",
            JobStatus::Cancelled => "cancelled",
        }
    }
}

impl JobEntry {
    /// 任务真正退出时收尾。取消只是「意图」，`running` 必须等这里才清，
    /// 否则新任务会和还在写库的旧任务并发。
    fn settle(&mut self, status: JobStatus) {
        if self.status == JobStatus::Running {
            self.status = status;
        }
        self.running = false;
    }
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
                status: JobStatus::Running,
                report: None,
            },
        );
        (id, cancel)
    }

    pub fn cancel(&self, id: &str) -> bool {
        let mut map = self.inner.lock().expect("job manager poisoned");
        match map.get_mut(id) {
            Some(entry) => {
                entry.cancel.store(true, Ordering::SeqCst);
                // 标「已取消」，但保留 running：引擎可能还在写库，
                // 等它真正退出（finish/fail）再放开并发闸门。
                if entry.status == JobStatus::Running {
                    entry.status = JobStatus::Cancelled;
                }
                true
            }
            None => false,
        }
    }

    /// 正常结束。已经进入其他终态时不覆盖（取消优先于完成）。
    pub fn finish(&self, id: &str) {
        let mut map = self.inner.lock().expect("job manager poisoned");
        if let Some(entry) = map.get_mut(id) {
            entry.settle(JobStatus::Succeeded);
        }
    }

    /// 异常结束（引擎报错或任务 panic）。
    pub fn fail(&self, id: &str) {
        let mut map = self.inner.lock().expect("job manager poisoned");
        if let Some(entry) = map.get_mut(id) {
            entry.settle(JobStatus::Failed);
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
                status: e.status.as_str().to_string(),
                report: e.report.clone(),
            })
            .collect()
    }
}

/// RAII 任务收尾：即使 spawn 里的逻辑 panic，也要把 running 标记清掉。
///
/// 否则控制台和产品经理会一直看到「团队还在写」，再也派不出新任务。
pub struct JobGuard {
    jobs: JobManager,
    id: String,
}

impl JobGuard {
    pub fn new(jobs: &JobManager, id: &str) -> Self {
        Self {
            jobs: jobs.clone(),
            id: id.to_string(),
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        // 正常走完 → succeeded；panic 展开到这里 → failed。
        // 两者都清 running，控制台和产品经理不会一直停在「还在写」。
        if std::thread::panicking() {
            self.jobs.fail(&self.id);
        } else {
            self.jobs.finish(&self.id);
        }
    }
}
