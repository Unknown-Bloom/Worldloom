//! 存储层自有结构体。
//!
//! 这些类型不进 `wl-core`：`wl-core` 是“世界状态”的语义地基，不应为日志/计费/导入进度
//! 这类运行期簿记扩张类型面。它们由 `wl-store` 定义并持久化，`src-tauri` 直接以 JSON
//! 返回前端，因此统一 `camelCase`（Tauri 命令默认驼峰），与 `wl-core` 的 `snake_case`
//! 领域类型区分开——DB 列名在各自仓储里显式映射，不依赖 serde 字段名。

use serde::{Deserialize, Serialize};

/// 一次 Agent 调用的运行记录与计费。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    pub id: String,
    pub world_id: String,
    pub chapter_id: Option<String>,
    pub role: String,
    pub model: String,
    pub provider: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub cost_cny: f64,
    pub latency_ms: u64,
    /// 契约自愈层级（第几次重试才通过），用于统计哪类 schema 最易错。
    pub correction_layer: u32,
    pub status: String,
    pub error: Option<String>,
    pub created_at: String,
}

/// 文风指纹。`metrics` 为任意结构化统计（句长分布、对话占比等），原样存 JSON。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StyleProfile {
    pub id: String,
    pub world_id: String,
    pub source: String,
    pub metrics: serde_json::Value,
    pub sample_text: String,
    pub created_at: String,
}

/// 导入任务进度。`cursor` 为已处理的章号，支持中断续跑。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportJob {
    pub id: String,
    pub world_id: String,
    pub manuscript_id: Option<String>,
    pub stage: String,
    pub progress: f64,
    pub cursor: i32,
    pub cost_cny: f64,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// 世界统计快照（前端“总览”页用）。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorldStats {
    pub entities: i64,
    pub facts: i64,
    pub hooks: i64,
    pub chapters: i64,
    pub issues: i64,
    pub words: i64,
    pub cost_cny: f64,
}
