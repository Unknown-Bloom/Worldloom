//! 把 Agent 的 Draft 映射成 `wl-core` 的强类型 Delta。
//!
//! 这一层存在的理由：LLM 输出里的枚举是字符串，`wl-core` 只接受强类型。
//! 解析失败不 panic——落到安全默认值并记录，绝不让一章因为一个 kind 拼错就全废。

use serde_json::Value;
use wl_agents::{
    DeltaDraft, EntityDraft, FactOpsDraft, HookOpsDraft, RelationDraft, SettingChangeDraft,
};
use wl_core::{
    ChangeStatus, Delta, EntityKind, EntityPatch, EntityStatus, FactInput, FactOps, FactSelector,
    FactType, HookAdvance, HookDefer, HookOpen, HookOps, HookResolve, HookStatus, HookSupersede,
    Origin, RelationPatch, SettingChangeProposal,
};

pub fn to_delta(draft: DeltaDraft, world_id: &str, chapter: i32) -> Delta {
    Delta {
        chapter,
        entities: draft.entities.iter().map(map_entity).collect(),
        relations: draft.relations.iter().map(map_relation).collect(),
        facts: map_facts(&draft.facts, chapter),
        hooks: map_hooks(&draft.hooks),
        summary: draft.summary.map(|s| wl_core::ChapterSummary {
            world_id: world_id.to_string(),
            chapter,
            title: s.title,
            characters: s.characters,
            events: s.events,
            state_changes: s.state_changes,
            hook_activity: s.hook_activity,
            mood: s.mood,
            chapter_type: s.chapter_type,
        }),
        setting_changes: draft
            .setting_changes
            .iter()
            .map(map_setting_change)
            .collect(),
    }
}

fn map_entity(e: &EntityDraft) -> EntityPatch {
    EntityPatch {
        id: e.id.clone(),
        kind: parse_kind(&e.kind),
        name: e.name.clone(),
        aliases: e.aliases.clone(),
        one_liner: e.one_liner.clone(),
        sheet: if e.sheet.is_null() {
            Value::Object(Default::default())
        } else {
            e.sheet.clone()
        },
        status: e.status.as_deref().map(parse_status),
        first_appearance_chapter: e.first_appearance_chapter,
    }
}

fn map_relation(r: &RelationDraft) -> RelationPatch {
    RelationPatch {
        id: r.id.clone(),
        src_id: r.src_id.clone(),
        dst_id: r.dst_id.clone(),
        kind: if r.kind.is_empty() {
            "related".into()
        } else {
            r.kind.clone()
        },
        label: r.label.clone(),
        strength: r.strength.clamp(0.0, 1.0),
        note: r.note.clone(),
    }
}

fn map_facts(ops: &FactOpsDraft, chapter: i32) -> FactOps {
    FactOps {
        upsert: ops
            .upsert
            .iter()
            .filter(|f| !f.subject_id.is_empty() && !f.predicate.is_empty())
            .map(|f| FactInput {
                subject_id: f.subject_id.clone(),
                predicate: f.predicate.clone(),
                object_text: f.object_text.clone(),
                fact_type: parse_fact_type(&f.fact_type),
                confidence: if f.confidence <= 0.0 {
                    0.8
                } else {
                    f.confidence.clamp(0.0, 1.0)
                },
                origin: if f.origin.is_empty() {
                    Origin::Generated
                } else {
                    parse_origin(&f.origin)
                },
                source_chapter: f.source_chapter.or(Some(chapter)),
                locked: f.locked,
            })
            .collect(),
        expire: ops
            .expire
            .iter()
            .filter(|s| s.subject_id.is_some() || s.predicate.is_some())
            .map(|s| FactSelector {
                subject_id: s.subject_id.clone(),
                predicate: s.predicate.clone(),
            })
            .collect(),
    }
}

fn map_hooks(ops: &HookOpsDraft) -> HookOps {
    HookOps {
        open: ops
            .open
            .iter()
            .filter(|h| !h.id.is_empty())
            .map(|h| HookOpen {
                id: h.id.clone(),
                title: if h.title.is_empty() {
                    h.id.clone()
                } else {
                    h.title.clone()
                },
                kind: h.kind.clone(),
                expected_payoff: h.expected_payoff.clone(),
                notes: h.notes.clone(),
                depends_on: h.depends_on.clone(),
                pays_off_in_arc: h.pays_off_in_arc.clone(),
                start_chapter: h.start_chapter,
            })
            .collect(),
        advance: ops
            .advance
            .iter()
            .map(|h| HookAdvance {
                id: h.id.clone(),
                note: h.note.clone(),
            })
            .collect(),
        defer: ops
            .defer
            .iter()
            .map(|h| HookDefer {
                id: h.id.clone(),
                reason: h.reason.clone(),
            })
            .collect(),
        resolve: ops
            .resolve
            .iter()
            .map(|h| HookResolve {
                id: h.id.clone(),
                resolution: h.resolution.clone(),
            })
            .collect(),
        supersede: ops
            .supersede
            .iter()
            .map(|h| HookSupersede {
                id: h.id.clone(),
                reason: h.reason.clone(),
                replacement_id: h.replacement_id.clone(),
            })
            .collect(),
    }
}

fn map_setting_change(c: &SettingChangeDraft) -> SettingChangeProposal {
    SettingChangeProposal {
        entity_id: c.entity_id.clone(),
        field: c.field.clone(),
        old_value: c.old_value.clone(),
        new_value: c.new_value.clone(),
        reason: c.reason.clone(),
    }
}

pub fn parse_kind(kind: &str) -> EntityKind {
    match kind {
        "character" | "角色" => EntityKind::Character,
        "location" | "地点" => EntityKind::Location,
        "faction" | "势力" | "组织" => EntityKind::Faction,
        "item" | "物品" | "道具" => EntityKind::Item,
        "event" | "事件" => EntityKind::Event,
        "concept" | "概念" | "设定" => EntityKind::Concept,
        _ => EntityKind::Other,
    }
}

pub fn parse_status(status: &str) -> EntityStatus {
    match status {
        "dead" | "死亡" => EntityStatus::Dead,
        "missing" | "失踪" => EntityStatus::Missing,
        "sealed" | "封印" => EntityStatus::Sealed,
        _ => EntityStatus::Active,
    }
}

pub fn parse_fact_type(t: &str) -> FactType {
    match t {
        "canon" | "正典" => FactType::Canon,
        "rumor" | "传闻" => FactType::Rumor,
        _ => FactType::Derived,
    }
}

fn parse_origin(o: &str) -> Origin {
    match o {
        "imported" => Origin::Imported,
        "derived" => Origin::Derived,
        "user" => Origin::User,
        _ => Origin::Generated,
    }
}

/// 引擎需要知道当前有效事实的锁定集合，用于四门的第一道。
pub fn locked_fact_ids(state: &wl_core::WorldState) -> Vec<String> {
    state
        .facts
        .iter()
        .filter(|f| f.locked && f.valid_until_chapter.is_none())
        .map(|f| f.id.clone())
        .collect()
}

/// 把 hook 的状态转成可读标签（调试与报告用）。
pub fn hook_status_label(s: HookStatus) -> &'static str {
    match s {
        HookStatus::Open => "未启",
        HookStatus::Progressing => "推进中",
        HookStatus::Deferred => "已推迟",
        HookStatus::Resolved => "已回收",
        HookStatus::Superseded => "已放弃",
    }
}

/// 设定变更的初始状态永远是待审（Agent 不能直接改 canon）。
pub fn new_change_status() -> ChangeStatus {
    ChangeStatus::Pending
}

/// 过滤 Archivist 的幻觉引用。
///
/// 为什么不直接在 `apply_delta` 里放宽：状态层必须严格，否则“引用完整性”这条
/// 不变量形同虚设。整章的容错放到引擎层——丢一条坏引用，保住一章正文，
/// 并把丢弃原因写进日志。真实模型输出里这类错误很常见（编一个不存在的伏笔 id）。
pub fn sanitize(mut delta: Delta, state: &wl_core::WorldState) -> (Delta, Vec<String>) {
    use std::collections::HashSet;

    let mut dropped = Vec::new();
    let mut entities: HashSet<String> = state.entities.iter().map(|e| e.id.clone()).collect();
    for e in &delta.entities {
        entities.insert(e.id.clone());
    }
    let mut hooks: HashSet<String> = state.hooks.iter().map(|h| h.id.clone()).collect();
    for h in &delta.hooks.open {
        hooks.insert(h.id.clone());
    }

    delta.relations.retain(|r| {
        if entities.contains(&r.src_id) && entities.contains(&r.dst_id) && r.src_id != r.dst_id {
            true
        } else {
            dropped.push(format!("关系 {} 指向不存在或相同的实体", r.id));
            false
        }
    });

    delta.facts.upsert.retain(|f| {
        if entities.contains(&f.subject_id) {
            true
        } else {
            dropped.push(format!("事实主语 {} 不存在", f.subject_id));
            false
        }
    });

    let before = delta.hooks.advance.len()
        + delta.hooks.defer.len()
        + delta.hooks.resolve.len()
        + delta.hooks.supersede.len();
    delta.hooks.advance.retain(|h| hooks.contains(&h.id));
    delta.hooks.defer.retain(|h| hooks.contains(&h.id));
    delta.hooks.resolve.retain(|h| hooks.contains(&h.id));
    delta.hooks.supersede.retain(|h| hooks.contains(&h.id));
    let after = delta.hooks.advance.len()
        + delta.hooks.defer.len()
        + delta.hooks.resolve.len()
        + delta.hooks.supersede.len();
    if before != after {
        dropped.push(format!("{} 条伏笔操作引用了未知伏笔", before - after));
    }

    if let Some(s) = &mut delta.summary {
        let before = s.characters.len();
        s.characters.retain(|c| entities.contains(c));
        if s.characters.len() != before {
            dropped.push(format!(
                "摘要中移除了 {} 个不存在的角色",
                before - s.characters.len()
            ));
        }
    }

    (delta, dropped)
}
