//! Delta：章节推进时提交给状态层的原子变更集合。
//!
//! Agent（尤其是 Archivist）构造 `Delta`，`apply_delta` 负责把它合并进 `WorldState`。
//! Delta 本身不含实体/事实的最终 id（除 patch 的 id 外），id 解析在上层完成——见
//! ARCHITECTURE §7「名称→id 必须在上层解析」。

use crate::model::{EntityKind, EntityStatus, FactType, Origin};
use serde::{Deserialize, Serialize};

/// 一章的全部变更。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub chapter: i32,
    pub entities: Vec<EntityPatch>,
    pub relations: Vec<RelationPatch>,
    pub facts: FactOps,
    pub hooks: HookOps,
    pub summary: Option<crate::model::ChapterSummary>,
    pub setting_changes: Vec<SettingChangeProposal>,
}

/// 实体 upsert。id 不存在则创建（`Origin::Derived`），存在则合并。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityPatch {
    pub id: String,
    pub kind: EntityKind,
    pub name: String,
    pub aliases: Vec<String>,
    pub one_liner: String,
    pub sheet: serde_json::Value,
    pub status: Option<EntityStatus>,
    pub first_appearance_chapter: Option<i32>,
}

/// 关系 upsert。`src_id` / `dst_id` 创建后不可改。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelationPatch {
    pub id: String,
    pub src_id: String,
    pub dst_id: String,
    pub kind: String,
    pub label: String,
    pub strength: f32,
    pub note: String,
}

/// 事实写入输入。`source_chapter == None` 时取当前 delta 章号。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactInput {
    pub subject_id: String,
    pub predicate: String,
    pub object_text: String,
    pub fact_type: FactType,
    pub confidence: f32,
    pub origin: Origin,
    pub source_chapter: Option<i32>,
    pub locked: bool,
}

/// 事实选择器：`None` 表示该维度通配。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactSelector {
    pub subject_id: Option<String>,
    pub predicate: Option<String>,
}

/// 事实操作：先 `expire` 后 `upsert`（与 PLAN §4.1 一致）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactOps {
    pub upsert: Vec<FactInput>,
    pub expire: Vec<FactSelector>,
}

/// 开启伏笔。`start_chapter == None` 时取当前章号。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookOpen {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub expected_payoff: String,
    pub notes: String,
    pub depends_on: Vec<String>,
    pub pays_off_in_arc: Option<String>,
    pub start_chapter: Option<i32>,
}

/// 推进伏笔：状态转 `Progressing`，`last_advanced_chapter = chapter`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookAdvance {
    pub id: String,
    pub note: String,
}

/// 推迟伏笔：状态转 `Deferred`，**不更新** `last_advanced_chapter`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookDefer {
    pub id: String,
    pub reason: String,
}

/// 回收伏笔：状态转 `Resolved`（终态）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookResolve {
    pub id: String,
    pub resolution: String,
}

/// 取代伏笔：状态转 `Superseded`（终态），`reason` 必须非空。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookSupersede {
    pub id: String,
    pub reason: String,
    pub replacement_id: Option<String>,
}

/// 伏笔操作集合。应用顺序：open → advance → defer → resolve → supersede。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HookOps {
    pub open: Vec<HookOpen>,
    pub advance: Vec<HookAdvance>,
    pub defer: Vec<HookDefer>,
    pub resolve: Vec<HookResolve>,
    pub supersede: Vec<HookSupersede>,
}

/// 设定变更提案。应用后落为 `SettingChange { status: Pending }`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingChangeProposal {
    pub entity_id: String,
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    pub reason: String,
}
