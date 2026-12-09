//! 视图层：把 `wl-core` 的 snake_case 领域类型映射成前端契约的 camelCase。
//!
//! 为什么单独一层：领域类型要服务 LLM 契约（snake_case）与数据库列名，
//! 前端要服务 TypeScript 习惯（camelCase）。混用会让两边都别扭，
//! 且一旦某个字段改名，编译器能在这里拦住。

use serde::Serialize;
use serde_json::{json, Value};
use wl_core::{
    Chapter, ChapterStatus, Entity, EntityKind, EntityStatus, Fact, Hook, HookStatus, Issue,
    IssueStatus, Origin, Relation, Severity, World,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldView {
    pub id: String,
    pub title: String,
    pub premise: String,
    pub genre: String,
    pub tags: Vec<String>,
    pub tone: String,
    pub entry_mode: String,
    pub created_at: String,
    pub updated_at: String,
    pub chapter_count: i64,
    pub entity_count: i64,
    pub open_issue_count: i64,
}

impl WorldView {
    pub fn from_world(
        w: &World,
        chapter_count: i64,
        entity_count: i64,
        open_issue_count: i64,
    ) -> Self {
        Self {
            id: w.id.clone(),
            title: w.title.clone(),
            premise: w.premise.clone(),
            genre: w.genre.clone(),
            tags: w.tags.clone(),
            tone: w.tone.clone(),
            entry_mode: match w.entry_mode {
                wl_core::EntryMode::Scratch => "scratch".into(),
                wl_core::EntryMode::Import => "import".into(),
            },
            created_at: w.created_at.clone(),
            updated_at: w.created_at.clone(),
            chapter_count,
            entity_count,
            open_issue_count,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityView {
    pub id: String,
    pub world_id: String,
    pub kind: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub one_liner: String,
    pub sheet: Value,
    pub origin: String,
    pub status: String,
    pub first_appearance_chapter: i32,
    pub updated_at: String,
}

fn kind_str(k: EntityKind) -> &'static str {
    match k {
        EntityKind::Character => "character",
        EntityKind::Location => "location",
        EntityKind::Faction => "faction",
        EntityKind::Item => "item",
        EntityKind::Concept => "concept",
        // 前端只认 5 类；事件与其它归入概念，避免多一套图标
        EntityKind::Event | EntityKind::Other => "concept",
    }
}

fn entity_status_str(s: EntityStatus) -> &'static str {
    match s {
        EntityStatus::Active => "active",
        EntityStatus::Dead => "dead",
        EntityStatus::Missing => "missing",
        EntityStatus::Sealed => "sealed",
    }
}

fn origin_str(o: Origin) -> &'static str {
    match o {
        // 前端只有 imported / derived 两种徽章
        Origin::Imported => "imported",
        _ => "derived",
    }
}

impl From<&Entity> for EntityView {
    fn from(e: &Entity) -> Self {
        Self {
            id: e.id.clone(),
            world_id: e.world_id.clone(),
            kind: kind_str(e.kind).into(),
            name: e.name.clone(),
            aliases: e.aliases.clone(),
            one_liner: e.one_liner.clone(),
            sheet: e.sheet.clone(),
            origin: origin_str(e.origin).into(),
            status: entity_status_str(e.status).into(),
            first_appearance_chapter: e.first_appearance_chapter.unwrap_or(0),
            updated_at: e.updated_at.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactView {
    pub id: String,
    pub world_id: String,
    pub subject_id: String,
    pub subject_name: String,
    pub predicate: String,
    pub object_text: String,
    pub fact_type: String,
    pub confidence: f32,
    pub origin: String,
    pub source_chapter: i32,
    pub valid_from_chapter: i32,
    pub valid_until_chapter: Option<i32>,
    pub locked: bool,
}

impl FactView {
    pub fn from_fact(f: &Fact, subject_name: String) -> Self {
        Self {
            id: f.id.clone(),
            world_id: f.world_id.clone(),
            subject_id: f.subject_id.clone(),
            subject_name,
            predicate: f.predicate.clone(),
            object_text: f.object_text.clone(),
            fact_type: match f.fact_type {
                wl_core::FactType::Canon => "canon".into(),
                wl_core::FactType::Derived => "derived".into(),
                wl_core::FactType::Rumor => "rumor".into(),
            },
            confidence: f.confidence,
            origin: origin_str(f.origin).into(),
            source_chapter: f.source_chapter,
            valid_from_chapter: f.valid_from_chapter,
            valid_until_chapter: f.valid_until_chapter,
            locked: f.locked,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookView {
    pub id: String,
    pub world_id: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    pub start_chapter: i32,
    pub last_advanced_chapter: i32,
    pub expected_payoff: String,
    pub notes: String,
}

impl From<&Hook> for HookView {
    fn from(h: &Hook) -> Self {
        Self {
            id: h.id.clone(),
            world_id: h.world_id.clone(),
            kind: h.kind.clone(),
            title: h.title.clone(),
            status: match h.status {
                HookStatus::Open => "open",
                HookStatus::Progressing => "progressing",
                HookStatus::Deferred => "deferred",
                HookStatus::Resolved => "resolved",
                HookStatus::Superseded => "superseded",
            }
            .into(),
            start_chapter: h.start_chapter,
            last_advanced_chapter: h.last_advanced_chapter,
            expected_payoff: h.expected_payoff.clone(),
            notes: h.notes.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationView {
    pub id: String,
    pub world_id: String,
    pub src_id: String,
    pub dst_id: String,
    pub kind: String,
    pub label: String,
    pub strength: f32,
    pub since_chapter: i32,
    pub until_chapter: Option<i32>,
    pub note: String,
}

impl From<&Relation> for RelationView {
    fn from(r: &Relation) -> Self {
        Self {
            id: r.id.clone(),
            world_id: r.world_id.clone(),
            src_id: r.src_id.clone(),
            dst_id: r.dst_id.clone(),
            kind: r.kind.clone(),
            label: r.label.clone(),
            strength: r.strength,
            since_chapter: r.since_chapter.unwrap_or(0),
            until_chapter: r.until_chapter,
            note: r.note.clone(),
        }
    }
}

pub fn graph_json(entities: &[Entity], relations: &[Relation]) -> Value {
    let nodes: Vec<Value> = entities
        .iter()
        .map(|e| json!({ "id": e.id, "name": e.name, "kind": kind_str(e.kind) }))
        .collect();
    let edges: Vec<Value> = relations
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "src": r.src_id, "dst": r.dst_id,
                "label": r.label, "strength": r.strength
            })
        })
        .collect();
    json!({ "nodes": nodes, "edges": edges })
}

fn chapter_status_str(c: &Chapter) -> &'static str {
    // 导入的草稿仍要显示「草稿」：它来自编辑区，尚未并入正文。
    if c.origin == Origin::Imported && c.status != ChapterStatus::Draft {
        return "imported";
    }
    match c.status {
        ChapterStatus::Draft => "draft",
        ChapterStatus::Auditing => "generating",
        ChapterStatus::NeedsFix => "draft",
        ChapterStatus::Final | ChapterStatus::Archived => "final",
    }
}

pub fn chapter_meta_json(c: &Chapter) -> Value {
    json!({
        "id": c.id,
        "worldId": c.world_id,
        "idx": c.idx,
        "title": c.title,
        "wordCount": c.word_count,
        "status": chapter_status_str(c),
        "updatedAt": c.created_at,
    })
}

pub fn chapter_json(c: &Chapter) -> Value {
    let mut v = chapter_meta_json(c);
    v["bodyMd"] = json!(c.body_md);
    v
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueView {
    pub id: String,
    pub world_id: String,
    pub chapter_id: String,
    pub chapter_idx: i32,
    pub r#type: String,
    pub severity: String,
    pub confidence: f32,
    pub evidence: Vec<EvidenceView>,
    pub conflicting_fact_ids: Vec<String>,
    pub explanation: String,
    pub suggested_fix: String,
    pub user_note: String,
    pub code: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceView {
    pub chapter_idx: i32,
    pub line_start: u32,
    pub line_end: u32,
    pub quote: String,
}

impl IssueView {
    /// `chapter_lookup` 把 chapter_id 映射为章节序号；找不到时记 0。
    pub fn from_issue(i: &Issue, chapter_idx: i32) -> Self {
        Self {
            id: i.id.clone(),
            world_id: i.world_id.clone(),
            chapter_id: i.chapter_id.clone().unwrap_or_default(),
            chapter_idx,
            r#type: i.issue_type.clone(),
            severity: match i.severity {
                Severity::Blocker => "blocker",
                Severity::Major => "major",
                Severity::Minor => "minor",
                Severity::Pending => "pending",
            }
            .into(),
            confidence: i.confidence,
            evidence: i
                .evidence
                .iter()
                .map(|e| EvidenceView {
                    chapter_idx,
                    line_start: e.start_line,
                    line_end: e.end_line,
                    quote: e.quote.clone(),
                })
                .collect(),
            conflicting_fact_ids: i.conflicting_fact_ids.clone(),
            explanation: i.explanation.clone(),
            suggested_fix: i.suggested_fix.clone(),
            user_note: i.user_note.clone(),
            code: i.code.clone(),
            status: match i.status {
                IssueStatus::Open => "open",
                IssueStatus::AutoFixed => "auto_fixed",
                IssueStatus::HumanPending => "human_pending",
                IssueStatus::Dismissed => "dismissed",
                IssueStatus::Resolved => "resolved",
            }
            .into(),
            created_at: i.created_at.clone(),
        }
    }
}
