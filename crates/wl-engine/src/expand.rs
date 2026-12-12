//! 世界观扩充：用户点名「再补点设定」时走这条路。
//!
//! 和续写不同，这里**不推进章节号**：它只往状态库里加实体、事实、关系与新伏笔，
//! 相当于在写作前把设定本补厚。因此不能复用 `apply_delta`（那个函数强制
//! `chapter == last + 1`），而是走 [`merge_expansion`] 的保守合并：
//! - 只新增，不覆盖现有 canon；
//! - `(主体, 谓词)` 已有有效事实时跳过，避免悄悄改掉旧设定；
//! - 合并后仍要过 `wl_core::finalize` 的全量不变量。

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use wl_agents::{AgentCtx, WorldExtendOutput};
use wl_core::{
    Entity, EntityStatus, Fact, FactType, Hook, HookStatus, Origin, Relation, WorldState,
};
use wl_store::AgentRun;

use crate::engine::{EngineDeps, EngineError, EngineLimits};
use crate::events::EngineEvent;

pub struct ExpandOptions {
    pub world_id: String,
    /// 用户想扩充的方向，原话即可。
    pub instruction: String,
    /// 输出、自愈与实体数量上限。
    pub limits: EngineLimits,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandReport {
    pub summary: String,
    pub entities: usize,
    pub relations: usize,
    pub facts: usize,
    pub hooks: usize,
    pub skipped: Vec<String>,
    pub cost_cny: f64,
}

pub async fn expand_world(
    deps: EngineDeps<'_>,
    opts: ExpandOptions,
) -> Result<ExpandReport, EngineError> {
    let world = deps
        .db
        .get_world(&opts.world_id)?
        .ok_or_else(|| EngineError::WorldNotFound(opts.world_id.clone()))?;
    let mut state = deps.db.load_state(&opts.world_id)?;

    deps.sink.emit(EngineEvent::Progress {
        stage: "worldsmith".into(),
        progress: 0.1,
        message: "正在按你的方向补世界设定".into(),
        cost_cny: 0.0,
    });

    let mut ctx = AgentCtx::new(deps.provider, deps.model).with_profiles(deps.agents.clone());
    if let Some(observer) = &deps.observer {
        ctx = ctx.with_observer(observer.clone());
    }
    ctx.temperature = 0.55;
    // 输出预算由设置页决定；默认 8192，绝不至于在中文长字段上轻易截断。
    opts.limits.apply(&mut ctx);
    let max_entities = opts.limits.max_entities_per_expand;
    let out: WorldExtendOutput =
        match wl_agents::worldsmith(&ctx, &world, &state, &opts.instruction, max_entities).await {
            Ok(out) => out,
            // 自愈耗尽多半是一次想写的条目太多、输出被截断。与其让整轮扩充失败，
            // 不如收缩范围再要一次：只要最关键的两个实体，其余数组允许为空。
            Err(wl_agents::AgentError::InvalidOutput(_)) => {
                deps.sink.emit(EngineEvent::Progress {
                    stage: "worldsmith".into(),
                    progress: 0.2,
                    message: "上次输出没能通过校验，正在收缩范围重试".into(),
                    cost_cny: 0.0,
                });
                let compact_entities = max_entities.min(2);
                let compact = format!(
                    "{}\n\n【系统修正】上一次的结构化输出未通过校验。\
                     这一次只返回最关键的内容：最多 {} 个新实体，relations/facts/hooks \
                     可以是空数组；先保证 JSON 完整，再谈丰富。",
                    opts.instruction, compact_entities
                );
                wl_agents::worldsmith(&ctx, &world, &state, &compact, compact_entities).await?
            }
            Err(err) => return Err(err.into()),
        };
    if let Some(observer) = &ctx.observer {
        observer.flush();
    }
    let mut cost = 0.0f64;
    for t in ctx.take_traces() {
        let usage = wl_llm::Usage {
            prompt_tokens: t.prompt_tokens,
            completion_tokens: t.completion_tokens,
        };
        let call_cost = wl_llm::cost_cny(&t.model, usage);
        cost += call_cost;
        let _ = deps.db.log_run(&AgentRun {
            id: format!("run_{}", uuid::Uuid::new_v4().simple()),
            world_id: opts.world_id.clone(),
            chapter_id: None,
            role: t.task.clone(),
            model: t.model.clone(),
            provider: deps.provider.name().to_string(),
            prompt_tokens: t.prompt_tokens,
            completion_tokens: t.completion_tokens,
            cost_cny: call_cost,
            latency_ms: t.latency_ms,
            correction_layer: t.repairs,
            status: if t.degraded { "degraded" } else { "ok" }.into(),
            error: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        });
        deps.sink.emit(EngineEvent::Log {
            agent: t.task,
            action: "完成设定扩充".into(),
            tokens: t.prompt_tokens + t.completion_tokens,
            ms: t.latency_ms,
        });
    }

    let mut report = merge_expansion(&opts.world_id, &mut state, &out)?;
    report.cost_cny = cost;
    // 合并后跑一遍全量不变量，失败就整份丢弃，不写库。
    wl_core::finalize(state.clone())?;
    deps.db.save_state(&state)?;
    deps.db.save_snapshot(&wl_core::make_snapshot(&state))?;

    deps.sink.emit(EngineEvent::Progress {
        stage: "worldsmith".into(),
        progress: 1.0,
        message: format!(
            "设定已扩充：+{} 实体 · +{} 事实 · +{} 伏笔",
            report.entities, report.facts, report.hooks
        ),
        cost_cny: cost,
    });
    Ok(report)
}

/// 把 Agent 的新增内容并进状态。公开出来便于单测。
pub fn merge_expansion(
    world_id: &str,
    state: &mut WorldState,
    out: &WorldExtendOutput,
) -> Result<ExpandReport, EngineError> {
    let chapter = state.last_applied_chapter.max(1);
    let mut report = ExpandReport {
        summary: out.summary.clone(),
        ..Default::default()
    };

    let mut lookup: HashMap<String, String> = HashMap::new();
    for e in &state.entities {
        lookup.insert(e.id.clone(), e.id.clone());
        lookup.insert(e.name.clone(), e.id.clone());
        for alias in &e.aliases {
            lookup.entry(alias.clone()).or_insert_with(|| e.id.clone());
        }
    }
    let mut used_ids: HashSet<String> = state.entities.iter().map(|e| e.id.clone()).collect();

    // 与 Architect 开局保持同一种 id 命名空间：已有 id 带世界后缀时，新 id 也带。
    let suffix = format!("_{}", wl_agents::world_scope(world_id));
    let scoped = state.entities.iter().any(|e| e.id.ends_with(&suffix));
    let resolved = wl_agents::ids::assign_entity_ids(&out.entities);

    let mut new_entities: Vec<Entity> = Vec::new();
    for seed in &out.entities {
        let mut id = resolved
            .id_for(&seed.key)
            .map(str::to_string)
            .unwrap_or_else(|| seed.id());
        if scoped {
            id.push_str(&suffix);
        }
        let existing = state
            .entities
            .iter()
            .chain(new_entities.iter())
            .find(|e| {
                e.id == id || (!seed.name.trim().is_empty() && e.name.trim() == seed.name.trim())
            })
            .map(|e| e.id.clone());
        if let Some(existing_id) = existing {
            lookup.insert(seed.key.clone(), existing_id.clone());
            continue;
        }
        if used_ids.contains(&id) {
            // 极端情况：id 撞了但名字不同，追加序号，不让一次扩充整份失败。
            let mut n = 2;
            while used_ids.contains(&format!("{id}_{n}")) {
                n += 1;
            }
            id = format!("{id}_{n}");
        }
        used_ids.insert(id.clone());
        lookup.insert(seed.key.clone(), id.clone());
        if !seed.name.trim().is_empty() {
            lookup.insert(seed.name.clone(), id.clone());
        }
        for alias in &seed.aliases {
            lookup.insert(alias.clone(), id.clone());
        }
        new_entities.push(Entity {
            id,
            world_id: world_id.to_string(),
            kind: wl_agents::parse_entity_kind(&seed.kind),
            name: seed.name.clone(),
            aliases: seed.aliases.clone(),
            one_liner: seed.one_liner.clone(),
            sheet: if seed.sheet.is_null() {
                serde_json::json!({})
            } else {
                seed.sheet.clone()
            },
            origin: Origin::Generated,
            status: EntityStatus::Active,
            first_appearance_chapter: None,
            updated_at: now(),
        });
    }
    report.entities = new_entities.len();
    state.entities.extend(new_entities);

    // 关系：两端必须能解析；同 id 已存在则跳过。
    let mut used_relations: HashSet<String> =
        state.relations.iter().map(|r| r.id.clone()).collect();
    for r in &out.relations {
        let (Some(src), Some(dst)) = (lookup.get(&r.src), lookup.get(&r.dst)) else {
            report
                .skipped
                .push(format!("关系 {}→{} 指向未知实体", r.src, r.dst));
            continue;
        };
        if src == dst {
            continue;
        }
        let base = format!(
            "rel_{}_{}",
            wl_agents::ids::slug(src),
            wl_agents::ids::slug(dst)
        );
        let mut id = base.clone();
        let mut n = 2;
        while used_relations.contains(&id) {
            id = format!("{base}_{n}");
            n += 1;
        }
        used_relations.insert(id.clone());
        state.relations.push(Relation {
            id,
            world_id: world_id.to_string(),
            src_id: src.clone(),
            dst_id: dst.clone(),
            kind: if r.kind.trim().is_empty() {
                "related".into()
            } else {
                r.kind.clone()
            },
            label: r.label.clone(),
            strength: r.strength.clamp(0.0, 1.0),
            since_chapter: Some(chapter),
            until_chapter: None,
            note: String::new(),
        });
        report.relations += 1;
    }

    // 事实：只加新的 (subject, predicate)，不改现有有效值。
    let mut active_pairs: HashSet<(String, String)> = state
        .facts
        .iter()
        .filter(|f| f.valid_until_chapter.is_none())
        .map(|f| (f.subject_id.clone(), f.predicate.clone()))
        .collect();
    for f in &out.facts {
        let Some(subject) = lookup.get(&f.subject) else {
            report
                .skipped
                .push(format!("事实主语 {} 不存在，已跳过", f.subject));
            continue;
        };
        let predicate = f.predicate.trim().to_string();
        if predicate.is_empty() {
            continue;
        }
        if active_pairs.contains(&(subject.clone(), predicate.clone())) {
            report.skipped.push(format!(
                "已有有效设定 ({}, {})，为避免覆盖 canon 未写入",
                subject, predicate
            ));
            continue;
        }
        let canon = f.fact_type.eq_ignore_ascii_case("canon");
        active_pairs.insert((subject.clone(), predicate.clone()));
        state.facts.push(Fact {
            id: format!("fact_{}", uuid::Uuid::new_v4().simple()),
            world_id: world_id.to_string(),
            subject_id: subject.clone(),
            predicate,
            object_text: f.object.clone(),
            fact_type: if canon {
                FactType::Canon
            } else {
                wl_agents::parse_fact_type(&f.fact_type)
            },
            confidence: 0.95,
            origin: Origin::Generated,
            source_chapter: chapter,
            valid_from_chapter: chapter,
            valid_until_chapter: None,
            locked: canon || f.locked,
            created_at: now(),
        });
        report.facts += 1;
    }

    // 伏笔：id 唯一，起章不超过当前进度 +1。
    let mut used_hooks: HashSet<String> = state.hooks.iter().map(|h| h.id.clone()).collect();
    for h in &out.hooks {
        let title = h.title.trim();
        if title.is_empty() {
            continue;
        }
        let slug = wl_agents::ids::slug(title);
        let stem = if slug.is_empty() {
            uuid::Uuid::new_v4().simple().to_string()
        } else {
            slug
        };
        let mut id = format!("hook_{stem}");
        let mut n = 2;
        while used_hooks.contains(&id) {
            id = format!("hook_{stem}_{n}");
            n += 1;
        }
        used_hooks.insert(id.clone());
        state.hooks.push(Hook {
            id,
            world_id: world_id.to_string(),
            title: title.to_string(),
            kind: h.kind.clone(),
            status: HookStatus::Open,
            start_chapter: chapter,
            last_advanced_chapter: chapter,
            expected_payoff: h.expected_payoff.clone(),
            notes: String::new(),
            depends_on: Vec::new(),
            pays_off_in_arc: None,
        });
        report.hooks += 1;
    }

    Ok(report)
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wl_agents::{EntitySeed, FactSeed, HookSeed, RelationSeed};

    fn base_state() -> WorldState {
        let mut state = WorldState::empty("w1");
        state.last_applied_chapter = 3;
        state
    }

    #[test]
    fn expansion_adds_without_bumping_chapter() {
        let mut state = base_state();
        state.entities.push(Entity {
            id: "char_linzhao".into(),
            world_id: "w1".into(),
            kind: wl_core::EntityKind::Character,
            name: "林昭".into(),
            aliases: vec!["阿昭".into()],
            one_liner: String::new(),
            sheet: serde_json::json!({}),
            origin: Origin::Imported,
            status: EntityStatus::Active,
            first_appearance_chapter: None,
            updated_at: now(),
        });
        let out = WorldExtendOutput {
            summary: "补一条黑市规矩".into(),
            entities: vec![EntitySeed {
                key: "night_market".into(),
                kind: "location".into(),
                name: "夜市".into(),
                ..Default::default()
            }],
            relations: vec![RelationSeed {
                src: "char_linzhao".into(),
                dst: "night_market".into(),
                kind: "frequents".into(),
                ..Default::default()
            }],
            facts: vec![FactSeed {
                subject: "char_linzhao".into(),
                predicate: "常去".into(),
                object: "夜市".into(),
                fact_type: "canon".into(),
                locked: true,
            }],
            hooks: vec![HookSeed {
                title: "夜市账本".into(),
                expected_payoff: "账本暴露黑市幕后".into(),
                ..Default::default()
            }],
        };
        let report = merge_expansion("w1", &mut state, &out).unwrap();
        assert_eq!(report.entities, 1);
        assert_eq!(report.facts, 1);
        assert_eq!(report.hooks, 1);
        assert_eq!(state.last_applied_chapter, 3, "扩充设定不能推进章号");
        assert!(wl_core::validate_state(&state).is_empty());
    }

    #[test]
    fn existing_fact_is_not_overwritten() {
        let mut state = base_state();
        state.entities.push(Entity {
            id: "char_a".into(),
            world_id: "w1".into(),
            kind: wl_core::EntityKind::Character,
            name: "甲".into(),
            aliases: vec![],
            one_liner: String::new(),
            sheet: serde_json::json!({}),
            origin: Origin::Imported,
            status: EntityStatus::Active,
            first_appearance_chapter: None,
            updated_at: now(),
        });
        state.facts.push(Fact {
            id: "fact_1".into(),
            world_id: "w1".into(),
            subject_id: "char_a".into(),
            predicate: "年龄".into(),
            object_text: "二十".into(),
            fact_type: FactType::Canon,
            confidence: 1.0,
            origin: Origin::Imported,
            source_chapter: 1,
            valid_from_chapter: 1,
            valid_until_chapter: None,
            locked: true,
            created_at: now(),
        });
        let out = WorldExtendOutput {
            facts: vec![FactSeed {
                subject: "char_a".into(),
                predicate: "年龄".into(),
                object: "三十".into(),
                fact_type: "canon".into(),
                locked: true,
            }],
            ..Default::default()
        };
        let report = merge_expansion("w1", &mut state, &out).unwrap();
        assert_eq!(report.facts, 0);
        assert_eq!(state.facts[0].object_text, "二十");
        assert_eq!(report.skipped.len(), 1);
    }
}
