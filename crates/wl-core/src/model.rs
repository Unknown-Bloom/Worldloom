//! 领域模型：世界、实体、关系、事实、伏笔、章节摘要、设定变更、章节。
//!
//! 所有类型均为纯数据，`Serialize + Deserialize`。枚举采用 `snake_case` 序列化，
//! 与 PLAN §12 的 SQL 字面量（`scratch` / `imported` / `active` / `canon` …）保持一致，
//! 便于 `wl-store` 直接落库、前端 JSON 直读。

use serde::{Deserialize, Serialize};

/// 全局通用主键类型。约定见 ARCHITECTURE §7：
/// `char_*` / `loc_*` / `faction_*` / `item_*` / `rel_*` / `hook_*` / `fact_*` / `chg_*`。
pub type Id = String;

/// 世界（一本书的容器）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub id: Id,
    pub title: String,
    pub premise: String,
    /// 主类型。保持单值，方便模型与旧数据理解；多标签放 [`Self::tags`]。
    pub genre: String,
    /// 题材标签（如「硬科幻」「BL」「群像」）。导入时由 Librarian 从稿子里总结。
    #[serde(default)]
    pub tags: Vec<String>,
    pub tone: String,
    pub entry_mode: EntryMode,
    pub canon_rules: Vec<String>,
    pub config: serde_json::Value,
    pub created_at: String,
}

/// 两条入口：从零孵化 / 接管续写。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryMode {
    Scratch,
    Import,
}

/// 实体类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Character,
    Location,
    Faction,
    Item,
    Concept,
    Event,
    Other,
}

/// 数据来源。`Imported` 为导入基线，`Derived` 为正文抽取，`Generated` 为 Agent 生成，
/// `User` 为用户手填。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Imported,
    Derived,
    Generated,
    User,
}

/// 实体生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityStatus {
    Active,
    Dead,
    Missing,
    Sealed,
}

/// 实体（角色 / 地点 / 势力 / 物品 / 概念 / 事件 / 其它）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: Id,
    pub world_id: String,
    pub kind: EntityKind,
    pub name: String,
    pub aliases: Vec<String>,
    pub one_liner: String,
    pub sheet: serde_json::Value,
    pub origin: Origin,
    pub status: EntityStatus,
    pub first_appearance_chapter: Option<i32>,
    pub updated_at: String,
}

/// 有向关系，带强度与有效期。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Relation {
    pub id: Id,
    pub world_id: String,
    pub src_id: String,
    pub dst_id: String,
    pub kind: String,
    pub label: String,
    pub strength: f32,
    pub since_chapter: Option<i32>,
    pub until_chapter: Option<i32>,
    pub note: String,
}

/// 事实类型：正典 / 派生 / 传闻。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactType {
    Canon,
    Derived,
    Rumor,
}

/// 时序化三元组。`valid_until_chapter == None` 即「当前有效」。
///
/// 注意：`valid_until_chapter` 是**章节号**而非时间戳——小说的时间是叙事顺序。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub id: Id,
    pub world_id: String,
    pub subject_id: String,
    pub predicate: String,
    pub object_text: String,
    pub fact_type: FactType,
    pub confidence: f32,
    pub origin: Origin,
    pub source_chapter: i32,
    pub valid_from_chapter: i32,
    pub valid_until_chapter: Option<i32>,
    pub locked: bool,
    pub created_at: String,
}

/// 伏笔状态机五态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookStatus {
    Open,
    Progressing,
    Deferred,
    Resolved,
    Superseded,
}

impl HookStatus {
    /// `Resolved` / `Superseded` 是终态，之后不可再迁移。
    pub fn is_terminal(self) -> bool {
        matches!(self, HookStatus::Resolved | HookStatus::Superseded)
    }
}

/// 伏笔。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hook {
    pub id: Id,
    pub world_id: String,
    pub title: String,
    pub kind: String,
    pub status: HookStatus,
    pub start_chapter: i32,
    /// 最后一次**真正推进**的章。`defer` 绝不更新此字段（推迟承诺不是进展的证据）。
    pub last_advanced_chapter: i32,
    pub expected_payoff: String,
    pub notes: String,
    pub depends_on: Vec<String>,
    pub pays_off_in_arc: Option<String>,
}

/// 章节结构化摘要（7 字段，不是一段话）。每章唯一，主键 `(world_id, chapter)`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterSummary {
    pub world_id: String,
    pub chapter: i32,
    pub title: String,
    pub characters: Vec<String>,
    pub events: Vec<String>,
    pub state_changes: Vec<String>,
    pub hook_activity: Vec<String>,
    pub mood: String,
    pub chapter_type: String,
}

/// 设定变更审批四态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeStatus {
    Pending,
    Applied,
    Rejected,
    Reverted,
}

/// 设定变更。Agent 提出默认 `Pending`，用户接受才 `Applied`——Agent 不能直接改 canon。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingChange {
    pub id: Id,
    pub world_id: String,
    pub entity_id: String,
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    pub status: ChangeStatus,
    pub source_chapter: i32,
    pub reason: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

/// 章节状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChapterStatus {
    Draft,
    Auditing,
    NeedsFix,
    Final,
    Archived,
}

/// 章节。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: Id,
    pub world_id: String,
    pub idx: i32,
    pub title: String,
    pub outline: serde_json::Value,
    pub body_md: String,
    pub word_count: i32,
    pub content_hash: String,
    pub status: ChapterStatus,
    pub origin: Origin,
    pub created_at: String,
}
