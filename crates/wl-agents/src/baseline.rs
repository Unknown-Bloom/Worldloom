//! 导入基线：把 [`ImportOutput`] 装配成合法 `WorldState`（ARCHITECTURE §6.4）。
//!
//! 语义：
//! - 实体 `origin=Imported`、`status=Active`；同名实体合并（取先出现的 id，别名并集）。
//! - 事实 `valid_from=chapter`，同 `(subject,predicate)` 的旧值 `valid_until=下一章-1`，
//!   最后一条保持 `valid_until=None`（满足 INV-09 至多一条 active）。
//! - 来自设定文档的事实（`fact_type=canon`）`locked=true`；正文抽取的 `locked=false`。
//! - 伏笔 `status=Open`，`start=last_advanced=start_chapter`。
//! - `last_applied_chapter = max(章节号)`，最后过 [`wl_core::finalize`]。

use std::collections::HashMap;

use chrono::{SecondsFormat, Utc};

use wl_core::{
    Entity, EntityStatus, Fact, FactType, Hook, HookStatus, Origin, Relation, World, WorldState,
};

use crate::archivist::{parse_entity_kind, parse_fact_type};
use crate::ids::{assign_entity_ids, slug};
use crate::types::{EntitySeed, ImportFact, ImportHook, ImportOutput, RelationSeed};
use crate::AgentError;

/// 把实体种子解析、去重、合并成 `Entity` 列表。
///
/// 返回 `(entities, key→id 映射, warnings)`。同名实体（trim 后相等）会合并：保留先出现的
/// id，别名取并集，其余空字段不回填。key 与名称/别名都可用于后续引用解析。
pub fn resolve_seed_entities(
    world_id: &str,
    seeds: &[EntitySeed],
    origin: Origin,
) -> (Vec<Entity>, HashMap<String, String>, Vec<String>) {
    let resolved = assign_entity_ids(seeds);
    let mut entities: Vec<Entity> = Vec::new();
    let mut key_to_id: HashMap<String, String> = HashMap::new();
    let mut name_to_id: HashMap<String, String> = HashMap::new();
    let mut warnings = resolved.warnings.clone();

    for seed in seeds {
        let base_id = resolved
            .id_for(&seed.key)
            .map(str::to_string)
            .unwrap_or_else(|| seed.id());
        let name_key = seed.name.trim();
        let existing = entities.iter().position(|e| e.id == base_id).or_else(|| {
            entities
                .iter()
                .position(|e| !name_key.is_empty() && e.name.trim() == name_key)
        });

        if let Some(idx) = existing {
            let e = &mut entities[idx];
            for a in &seed.aliases {
                if !a.is_empty() && !e.aliases.contains(a) {
                    e.aliases.push(a.clone());
                }
            }
            if e.name.trim().is_empty() && !seed.name.is_empty() {
                e.name = seed.name.clone();
            }
            if e.one_liner.is_empty() && !seed.one_liner.is_empty() {
                e.one_liner = seed.one_liner.clone();
            }
            key_to_id.insert(seed.key.clone(), e.id.clone());
            name_to_id.insert(seed.name.clone(), e.id.clone());
            for a in &seed.aliases {
                name_to_id.insert(a.clone(), e.id.clone());
            }
            if !seed.name.trim().is_empty() && seed.name.trim() != e.name.trim() {
                warnings.push(format!("实体「{}」与同名实体合并到 {}", seed.name, e.id));
            }
        } else {
            let mut aliases = Vec::new();
            for a in &seed.aliases {
                if !a.is_empty() && !aliases.contains(a) {
                    aliases.push(a.clone());
                }
            }
            key_to_id.insert(seed.key.clone(), base_id.clone());
            name_to_id.insert(seed.name.clone(), base_id.clone());
            for a in &aliases {
                name_to_id.insert(a.clone(), base_id.clone());
            }
            entities.push(Entity {
                id: base_id,
                world_id: world_id.to_string(),
                kind: parse_entity_kind(&seed.kind),
                name: seed.name.clone(),
                aliases,
                one_liner: seed.one_liner.clone(),
                sheet: if seed.sheet.is_null() {
                    serde_json::json!({})
                } else {
                    seed.sheet.clone()
                },
                origin,
                status: EntityStatus::Active,
                first_appearance_chapter: None,
                updated_at: now(),
            });
        }
    }

    // 让名称表也覆盖 key 本身（key 可直接当引用）。
    for (key, id) in &key_to_id {
        name_to_id.entry(key.clone()).or_insert_with(|| id.clone());
    }
    (entities, name_to_id, warnings)
}

/// 构造导入基线状态。
pub fn build_baseline(world: &World, extract: &ImportOutput) -> Result<WorldState, AgentError> {
    build_baseline_scoped(world, extract, None, Origin::Imported)
}

/// 同 [`build_baseline`]，但可把实体 id 收进命名空间、并指定来源。
///
/// `entities.id` 是全局主键，而 `char_linzhao` 这类 id 由角色名决定 —— 两个世界
/// 都造出「林昭」就会撞库（`UNIQUE constraint failed: entities.id`）。Architect
/// 路径传 `Some(scope)` 隔开世界，导入路径保持原样（历史数据的 id 不变）。
pub fn build_baseline_scoped(
    world: &World,
    extract: &ImportOutput,
    scope: Option<&str>,
    origin: Origin,
) -> Result<WorldState, AgentError> {
    let (mut entities, mut lookup, warnings) =
        resolve_seed_entities(&world.id, &extract.entities, origin);
    for w in &warnings {
        tracing::warn!("{w}");
    }

    if let Some(scope) = scope {
        let suffix = format!("_{scope}");
        for e in &mut entities {
            e.id.push_str(&suffix);
        }
        // 引用全走这张表：先把表里的 id 一起改掉，后面的事实/关系才会指向新 id。
        for id in lookup.values_mut() {
            id.push_str(&suffix);
        }
    }

    let last_chapter = extract
        .facts
        .iter()
        .map(|f| f.chapter)
        .chain(extract.hooks.iter().map(|h| h.start_chapter))
        .max()
        .unwrap_or(0)
        .max(0);

    let facts = build_facts(&world.id, &extract.facts, &mut lookup)?;
    let relations = build_relations(&world.id, &extract.relations, &lookup);
    let hooks = build_hooks(&world.id, &extract.hooks, last_chapter);

    // `fact_0000` / `hook_*` 在世界之间也会重名，一并收进命名空间。
    let (mut facts, mut hooks) = (facts, hooks);
    if let Some(scope) = scope {
        let suffix = format!("_{scope}");
        for f in &mut facts {
            f.id.push_str(&suffix);
        }
        for h in &mut hooks {
            h.id.push_str(&suffix);
        }
    }

    let state = WorldState {
        world_id: world.id.clone(),
        last_applied_chapter: last_chapter,
        entities,
        relations,
        facts,
        hooks,
        summaries: Vec::new(),
        setting_changes: Vec::new(),
    };

    wl_core::finalize(state).map_err(|e| AgentError::BadDelta(format!("基线不合法: {e}")))
}

/// 世界 id 的短命名空间，用于隔离由名字派生的实体 id。
pub fn world_scope(world_id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in world_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:06x}", hash & 0x00ff_ffff)
}

fn lookup_id(lookup: &HashMap<String, String>, token: &str) -> Option<String> {
    lookup.get(token).cloned().or_else(|| {
        // 允许直接以 id 引用
        if lookup.values().any(|v| v == token) {
            Some(token.to_string())
        } else {
            None
        }
    })
}

fn build_facts(
    world_id: &str,
    inputs: &[ImportFact],
    lookup: &mut HashMap<String, String>,
) -> Result<Vec<Fact>, AgentError> {
    // 先解析主语并去重同 (subject,predicate,chapter)，后者覆盖前者。
    struct Row {
        subject_id: String,
        predicate: String,
        object: String,
        fact_type: FactType,
        confidence: f32,
        chapter: i32,
        locked: bool,
    }
    let mut rows: Vec<Row> = Vec::new();
    for f in inputs {
        let subject_id = lookup_id(lookup, &f.subject)
            .ok_or_else(|| AgentError::MissingEntity(format!("fact subject `{}`", f.subject)))?;
        if f.predicate.trim().is_empty() {
            tracing::warn!(subject = %f.subject, "导入事实缺少 predicate，已跳过");
            continue;
        }
        let canon = f.fact_type.trim().eq_ignore_ascii_case("canon");
        let row = Row {
            subject_id,
            predicate: f.predicate.clone(),
            object: f.object.clone(),
            fact_type: if canon {
                FactType::Canon
            } else {
                parse_fact_type(&f.fact_type)
            },
            confidence: f.confidence.clamp(0.0, 1.0),
            chapter: f.chapter.max(1),
            locked: canon,
        };
        // 同 (subject,predicate,chapter) 去重：后者覆盖。
        if let Some(exist) = rows.iter_mut().find(|r| {
            r.subject_id == row.subject_id
                && r.predicate == row.predicate
                && r.chapter == row.chapter
        }) {
            *exist = row;
        } else {
            rows.push(row);
        }
    }

    // 按 (subject,predicate) 分组，按章号升序，给早期值设 valid_until = 下一章 - 1。
    let mut order: Vec<(String, String)> = Vec::new();
    for r in &rows {
        let key = (r.subject_id.clone(), r.predicate.clone());
        if !order.contains(&key) {
            order.push(key);
        }
    }
    let mut until: HashMap<(String, String, i32), Option<i32>> = HashMap::new();
    for key in &order {
        let mut chapters: Vec<i32> = rows
            .iter()
            .filter(|r| r.subject_id == key.0 && r.predicate == key.1)
            .map(|r| r.chapter)
            .collect();
        chapters.sort_unstable();
        chapters.dedup();
        for (w, &ch) in chapters.iter().enumerate() {
            let end = chapters.get(w + 1).map(|next| (*next - 1).max(ch));
            until.insert((key.0.clone(), key.1.clone(), ch), end);
        }
    }

    let mut facts = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        facts.push(Fact {
            id: format!("fact_{i:04}"),
            world_id: world_id.to_string(),
            subject_id: r.subject_id.clone(),
            predicate: r.predicate.clone(),
            object_text: r.object.clone(),
            fact_type: r.fact_type,
            confidence: r.confidence,
            origin: if r.locked {
                Origin::Imported
            } else {
                Origin::Derived
            },
            source_chapter: r.chapter,
            valid_from_chapter: r.chapter,
            valid_until_chapter: until
                .get(&(r.subject_id.clone(), r.predicate.clone(), r.chapter))
                .copied()
                .flatten(),
            locked: r.locked,
            created_at: now(),
        });
    }
    Ok(facts)
}

fn build_relations(
    world_id: &str,
    inputs: &[RelationSeed],
    lookup: &HashMap<String, String>,
) -> Vec<Relation> {
    let mut out: Vec<Relation> = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    for r in inputs {
        let (Some(src), Some(dst)) = (lookup_id(lookup, &r.src), lookup_id(lookup, &r.dst)) else {
            tracing::warn!(src = %r.src, dst = %r.dst, "导入关系端点缺失，已跳过");
            continue;
        };
        let base = format!("rel_{}_{}", slug(&src), slug(&dst));
        let count = used.entry(base.clone()).or_insert(0);
        *count += 1;
        let id = if *count == 1 {
            base
        } else {
            format!("{base}_{}", *count)
        };
        out.push(Relation {
            id,
            world_id: world_id.to_string(),
            src_id: src,
            dst_id: dst,
            kind: r.kind.clone(),
            label: r.label.clone(),
            strength: r.strength.clamp(0.0, 1.0),
            since_chapter: Some(1),
            until_chapter: None,
            note: String::new(),
        });
    }
    out
}

fn build_hooks(world_id: &str, inputs: &[ImportHook], last_chapter: i32) -> Vec<Hook> {
    let mut out = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    for (i, h) in inputs.iter().enumerate() {
        let stem = {
            let s = slug(&h.title);
            if s.is_empty() {
                format!("{i:04}")
            } else {
                s
            }
        };
        let base = format!("hook_{stem}");
        let count = used.entry(base.clone()).or_insert(0);
        *count += 1;
        let id = if *count == 1 {
            base
        } else {
            format!("{base}_{}", *count)
        };
        let start = if h.start_chapter > 0 {
            h.start_chapter
        } else {
            last_chapter.max(1)
        };
        out.push(Hook {
            id,
            world_id: world_id.to_string(),
            title: h.title.clone(),
            kind: h.kind.clone(),
            status: HookStatus::Open,
            start_chapter: start,
            last_advanced_chapter: start,
            expected_payoff: h.expected_payoff.clone(),
            notes: String::new(),
            depends_on: Vec::new(),
            pays_off_in_arc: None,
        });
    }
    out
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
