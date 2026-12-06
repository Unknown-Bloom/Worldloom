//! Archivist 的 Delta 映射：把模型输出的字符串枚举解析成 `wl_core` 强类型。
//!
//! 关键约束（PLAN §7.2 / ARCHITECTURE §4）：
//! - **Archivist 不得修改 locked（canon）事实**：草稿里 `locked=true`、或命中了既有
//!   locked 的 `(subject, predicate)`，一律丢弃并 `warn!`。真正的越权拒绝仍由
//!   `apply_delta` 兜底（防御纵深）。
//! - `kind` 解析失败落 `Other`；`fact_type` 解析失败落 `Derived`；`origin` 落 `Generated`；
//!   `strength` / `confidence` 一律 `clamp(0,1)`。

use std::collections::HashSet;

use wl_core::{
    ChapterSummary, Delta, EntityKind, EntityPatch, EntityStatus, FactInput, FactOps, FactSelector,
    FactType, HookAdvance, HookDefer, HookOpen, HookOps, HookResolve, HookSupersede, Origin,
    RelationPatch, SettingChangeProposal, WorldState,
};

use crate::types::{
    DeltaDraft, EntityDraft, FactDraft, FactOpsDraft, HookOpsDraft, RelationDraft, SummaryDraft,
};
use crate::AgentError;

/// 解析实体 kind；未知落 [`EntityKind::Other`]。
pub fn parse_entity_kind(s: &str) -> EntityKind {
    match s.trim().to_ascii_lowercase().as_str() {
        "character" | "char" | "person" | "role" => EntityKind::Character,
        "location" | "loc" | "place" | "scene" => EntityKind::Location,
        "faction" | "fac" | "org" | "organization" => EntityKind::Faction,
        "item" | "object" | "artifact" => EntityKind::Item,
        "concept" | "con" | "idea" | "rule" => EntityKind::Concept,
        "event" => EntityKind::Event,
        _ => EntityKind::Other,
    }
}

/// 解析事实类型；未知落 [`FactType::Derived`]（正文抽取的默认值）。
pub fn parse_fact_type(s: &str) -> FactType {
    match s.trim().to_ascii_lowercase().as_str() {
        "canon" => FactType::Canon,
        "rumor" => FactType::Rumor,
        "derived" => FactType::Derived,
        _ => FactType::Derived,
    }
}

/// 解析数据来源；未知落 [`Origin::Generated`]。
pub fn parse_origin(s: &str) -> Origin {
    match s.trim().to_ascii_lowercase().as_str() {
        "imported" => Origin::Imported,
        "derived" => Origin::Derived,
        "user" => Origin::User,
        _ => Origin::Generated,
    }
}

/// 解析实体状态；未知返回 `None`（保持原状态）。
pub fn parse_status(s: &str) -> Option<EntityStatus> {
    match s.trim().to_ascii_lowercase().as_str() {
        "active" => Some(EntityStatus::Active),
        "dead" => Some(EntityStatus::Dead),
        "missing" => Some(EntityStatus::Missing),
        "sealed" => Some(EntityStatus::Sealed),
        _ => None,
    }
}

/// 把 Delta 草稿映射成 `wl_core::Delta`。`chapter` 以函数入参为准（不信模型自报章号）。
pub fn delta_from_draft(
    draft: &DeltaDraft,
    chapter: i32,
    state: &WorldState,
) -> Result<Delta, AgentError> {
    if chapter <= 0 {
        return Err(AgentError::BadDelta(format!("非法章号 {chapter}")));
    }

    // 既有 locked 的 (subject, predicate) 集合——Archivist 不得触碰。
    let mut locked_pairs: HashSet<(String, String)> = HashSet::new();
    for f in state.active_facts() {
        if f.locked {
            locked_pairs.insert((f.subject_id.clone(), f.predicate.clone()));
        }
    }

    let entities = draft.entities.iter().map(entity_patch).collect();

    let mut relations: Vec<RelationPatch> = Vec::new();
    for r in &draft.relations {
        relations.push(relation_patch(r));
    }

    let facts = fact_ops(&draft.facts, &locked_pairs);

    let hooks = hook_ops(&draft.hooks);

    let summary = draft
        .summary
        .as_ref()
        .map(|s| summary_of(s, chapter, &state.world_id));

    let setting_changes: Vec<SettingChangeProposal> = draft
        .setting_changes
        .iter()
        .map(|s| SettingChangeProposal {
            entity_id: s.entity_id.clone(),
            field: s.field.clone(),
            old_value: s.old_value.clone(),
            new_value: s.new_value.clone(),
            reason: s.reason.clone(),
        })
        .collect();

    Ok(Delta {
        chapter,
        entities,
        relations,
        facts,
        hooks,
        summary,
        setting_changes,
    })
}

fn entity_patch(e: &EntityDraft) -> EntityPatch {
    EntityPatch {
        id: e.id.clone(),
        kind: parse_entity_kind(&e.kind),
        name: e.name.clone(),
        aliases: e.aliases.clone(),
        one_liner: e.one_liner.clone(),
        sheet: e.sheet.clone(),
        status: e.status.as_deref().and_then(parse_status),
        first_appearance_chapter: e.first_appearance_chapter,
    }
}

fn relation_patch(r: &RelationDraft) -> RelationPatch {
    RelationPatch {
        id: r.id.clone(),
        src_id: r.src_id.clone(),
        dst_id: r.dst_id.clone(),
        kind: r.kind.clone(),
        label: r.label.clone(),
        strength: r.strength.clamp(0.0, 1.0),
        note: r.note.clone(),
    }
}

fn fact_ops(draft: &FactOpsDraft, locked_pairs: &HashSet<(String, String)>) -> FactOps {
    let mut upsert = Vec::new();
    for f in &draft.upsert {
        if f.locked {
            tracing::warn!(
                subject = %f.subject_id,
                predicate = %f.predicate,
                "Archivist 尝试写入 locked 事实，已丢弃"
            );
            continue;
        }
        if locked_pairs.contains(&(f.subject_id.clone(), f.predicate.clone())) {
            tracing::warn!(
                subject = %f.subject_id,
                predicate = %f.predicate,
                "Archivist 尝试覆盖 canon 事实，已丢弃"
            );
            continue;
        }
        if f.subject_id.trim().is_empty() || f.predicate.trim().is_empty() {
            tracing::warn!("Archivist 产出的事实缺少 subject/predicate，已丢弃");
            continue;
        }
        upsert.push(fact_input(f));
    }
    let expire = draft
        .expire
        .iter()
        .map(|s| FactSelector {
            subject_id: s.subject_id.clone().filter(|x| !x.is_empty()),
            predicate: s.predicate.clone().filter(|x| !x.is_empty()),
        })
        .collect();
    FactOps { upsert, expire }
}

fn fact_input(f: &FactDraft) -> FactInput {
    FactInput {
        subject_id: f.subject_id.clone(),
        predicate: f.predicate.clone(),
        object_text: f.object_text.clone(),
        fact_type: parse_fact_type(&f.fact_type),
        confidence: f.confidence.clamp(0.0, 1.0),
        origin: parse_origin(&f.origin),
        source_chapter: f.source_chapter,
        // 正文写入一律非 locked（locked 专属导入的 canon）。
        locked: false,
    }
}

fn hook_ops(draft: &HookOpsDraft) -> HookOps {
    HookOps {
        open: draft
            .open
            .iter()
            .map(|o| HookOpen {
                id: o.id.clone(),
                title: o.title.clone(),
                kind: o.kind.clone(),
                expected_payoff: o.expected_payoff.clone(),
                notes: o.notes.clone(),
                depends_on: o.depends_on.clone(),
                pays_off_in_arc: o.pays_off_in_arc.clone(),
                start_chapter: o.start_chapter,
            })
            .collect(),
        advance: draft
            .advance
            .iter()
            .map(|a| HookAdvance {
                id: a.id.clone(),
                note: a.note.clone(),
            })
            .collect(),
        defer: draft
            .defer
            .iter()
            .map(|d| HookDefer {
                id: d.id.clone(),
                reason: d.reason.clone(),
            })
            .collect(),
        resolve: draft
            .resolve
            .iter()
            .map(|r| HookResolve {
                id: r.id.clone(),
                resolution: r.resolution.clone(),
            })
            .collect(),
        supersede: draft
            .supersede
            .iter()
            .map(|s| HookSupersede {
                id: s.id.clone(),
                reason: s.reason.clone(),
                replacement_id: s.replacement_id.clone(),
            })
            .collect(),
    }
}

fn summary_of(s: &SummaryDraft, chapter: i32, world_id: &str) -> ChapterSummary {
    ChapterSummary {
        world_id: world_id.to_string(),
        chapter,
        title: s.title.clone(),
        characters: s.characters.clone(),
        events: s.events.clone(),
        state_changes: s.state_changes.clone(),
        hook_activity: s.hook_activity.clone(),
        mood: s.mood.clone(),
        chapter_type: s.chapter_type.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_fallbacks() {
        assert_eq!(parse_entity_kind("faction"), EntityKind::Faction);
        assert_eq!(parse_entity_kind("???"), EntityKind::Other);
        assert_eq!(parse_fact_type("rumor"), FactType::Rumor);
        assert_eq!(parse_fact_type("???"), FactType::Derived);
        assert_eq!(parse_origin("imported"), Origin::Imported);
        assert_eq!(parse_origin("???"), Origin::Generated);
        assert_eq!(parse_status("dead"), Some(EntityStatus::Dead));
        assert_eq!(parse_status("???"), None);
    }
}
