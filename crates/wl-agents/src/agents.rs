//! 11 类 Agent 的薄封装：负责拼 user prompt、调用 [`AgentCtx`]、返回强类型。
//!
//! 纯编排，不碰数据库、不写 tick 循环、不改 canon——一切落库与推进由引擎实现。

use serde_json::json;

use wl_core::{ChapterSummary, Issue, IssueStatus, World, WorldState};

use crate::ctx::AgentCtx;
use crate::ids::{assign_entity_ids, ResolvedIds};
use crate::prompts;
use crate::schema;
use crate::types::*;
use crate::AgentError;

/// 把世界状态压成便于模型阅读的纯文本（只列 id/名称/关键事实/未收伏笔）。
pub(crate) fn render_state(state: &WorldState) -> String {
    let mut s = String::new();
    s.push_str("【实体】\n");
    for e in &state.entities {
        s.push_str(&format!(
            "- {} （{}，{}）{}\n",
            e.id,
            e.name,
            kind_label_str(e),
            if e.aliases.is_empty() {
                String::new()
            } else {
                format!(" 又称：{}", e.aliases.join("、"))
            }
        ));
    }
    s.push_str("【有效事实】\n");
    for f in state.active_facts() {
        s.push_str(&format!(
            "- ({}, {}) = {} [{:?}]\n",
            f.subject_id, f.predicate, f.object_text, f.fact_type
        ));
    }
    s.push_str("【未收伏笔】\n");
    for h in &state.hooks {
        if !wl_core::HookStatus::is_terminal(h.status) {
            s.push_str(&format!(
                "- {} 《{}》 状态{:?} 埋于第{}章 最后推进第{}章\n",
                h.id, h.title, h.status, h.start_chapter, h.last_advanced_chapter
            ));
        }
    }
    s
}

fn kind_label_str(e: &wl_core::Entity) -> &'static str {
    match e.kind {
        wl_core::EntityKind::Character => "角色",
        wl_core::EntityKind::Location => "地点",
        wl_core::EntityKind::Faction => "势力",
        wl_core::EntityKind::Item => "物品",
        wl_core::EntityKind::Concept => "概念",
        wl_core::EntityKind::Event => "事件",
        wl_core::EntityKind::Other => "其他",
    }
}

fn j(value: &impl serde::Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

/// Architect：从一句设定长出世界骨架。
pub async fn architect(
    ctx: &AgentCtx<'_>,
    premise: &str,
    genre: &str,
    tone: &str,
) -> Result<ArchitectOutput, AgentError> {
    let user = format!(
        "种子设定：{premise}\n类型：{genre}\n基调：{tone}\n\n请据此生成世界骨架。\
         实体 key 用 ASCII slug；关系和事实用 key 引用实体。"
    );
    let out: ArchitectOutput = ctx
        .json(
            "architect",
            &prompts::system("architect"),
            &user,
            schema::architect(),
        )
        .await?;
    validate_architect_refs(&out)?;
    Ok(out)
}

/// 校验 Architect 的关系 / 事实引用都能落到实体（key 或名称 / 别名皆可）。
pub(crate) fn validate_architect_refs(out: &ArchitectOutput) -> Result<ResolvedIds, AgentError> {
    let resolved = assign_entity_ids(&out.entities);
    let mut names: Vec<(&str, &str)> = Vec::new();
    for e in &out.entities {
        let id = resolved.id_for(&e.key);
        names.push((e.name.as_str(), id.unwrap_or(e.key.as_str())));
        for a in &e.aliases {
            names.push((a.as_str(), id.unwrap_or(e.key.as_str())));
        }
    }
    let lookup = |token: &str| -> Option<String> {
        if let Some(id) = resolved.id_for(token) {
            return Some(id.to_string());
        }
        names
            .iter()
            .find(|(n, _)| *n == token)
            .map(|(_, id)| (*id).to_string())
    };
    for r in &out.relations {
        if lookup(&r.src).is_none() {
            return Err(AgentError::MissingEntity(format!(
                "relation src `{}`",
                r.src
            )));
        }
        if lookup(&r.dst).is_none() {
            return Err(AgentError::MissingEntity(format!(
                "relation dst `{}`",
                r.dst
            )));
        }
    }
    for f in &out.facts {
        if lookup(&f.subject).is_none() {
            return Err(AgentError::MissingEntity(format!(
                "fact subject `{}`",
                f.subject
            )));
        }
    }
    Ok(resolved)
}

/// 统一从 Architect 输出解析引用（供引擎建实体时复用）。
pub fn resolve_architect_ids(out: &ArchitectOutput) -> Result<ResolvedIds, AgentError> {
    validate_architect_refs(out)
}

/// Producer（产品经理）：控制台里唯一直接与用户对话的 Agent。
///
/// 输入刻意做成「人话简报」而不是完整世界 dump：PM 要的是方向感，
/// 不是把每个事实都背下来；上下文越干净，回复越像人在说话。
#[allow(clippy::too_many_arguments)]
pub async fn producer(
    ctx: &AgentCtx<'_>,
    world: &World,
    state: &WorldState,
    issues: &[Issue],
    history: &[(String, String)],
    active_tasks: &[String],
    selection: Option<&ProducerSuggestion>,
    message: &str,
    max_suggestions: usize,
) -> Result<ProducerOutput, AgentError> {
    let mut brief = String::new();
    let tags = if world.tags.is_empty() {
        "未标".to_string()
    } else {
        world.tags.join(" + ")
    };
    let entry = match world.entry_mode {
        wl_core::EntryMode::Scratch => "从零孵化",
        wl_core::EntryMode::Import => "接管续写",
    };
    brief.push_str(&format!(
        "【作品】《{}》\n一句话设定：{}\n类型：{}｜标签：{}｜基调：{}\n入口：{}｜已写：{} 章｜实体：{} 个｜未收伏笔：{} 条\n",
        world.title,
        if world.premise.trim().is_empty() {
            "（尚未填写）"
        } else {
            world.premise.trim()
        },
        if world.genre.trim().is_empty() {
            "未定"
        } else {
            world.genre.trim()
        },
        tags,
        if world.tone.trim().is_empty() {
            "未定"
        } else {
            world.tone.trim()
        },
        entry,
        state.last_applied_chapter,
        state.entities.len(),
        state
            .hooks
            .iter()
            .filter(|h| !wl_core::HookStatus::is_terminal(h.status))
            .count(),
    ));
    if !world.canon_rules.is_empty() {
        brief.push_str("【世界铁律】\n");
        for rule in world.canon_rules.iter().take(6) {
            brief.push_str(&format!("- {rule}\n"));
        }
    }

    brief.push_str("\n【主要角色】\n");
    for e in state
        .entities
        .iter()
        .filter(|e| e.kind == wl_core::EntityKind::Character)
        .take(10)
    {
        brief.push_str(&format!("- {}（{}）：{}\n", e.name, e.id, e.one_liner));
    }

    let open_hooks: Vec<_> = state
        .hooks
        .iter()
        .filter(|h| !wl_core::HookStatus::is_terminal(h.status))
        .take(8)
        .collect();
    if !open_hooks.is_empty() {
        brief.push_str("\n【未收伏笔】\n");
        for h in open_hooks {
            brief.push_str(&format!(
                "- 《{}》（第{}章埋下）\n",
                h.title, h.start_chapter
            ));
        }
    }

    let open_issues: Vec<&Issue> = issues
        .iter()
        .filter(|i| matches!(i.status, IssueStatus::Open | IssueStatus::HumanPending))
        .take(10)
        .collect();
    if !open_issues.is_empty() {
        brief.push_str("\n【待处理问题】\n");
        for i in open_issues {
            brief.push_str(&format!(
                "- [{:?}] {}｜建议：{}\n",
                i.severity, i.explanation, i.suggested_fix
            ));
            if !i.user_note.trim().is_empty() {
                brief.push_str(&format!("  用户意见：{}\n", i.user_note.trim()));
            }
        }
    }

    if !active_tasks.is_empty() {
        brief.push_str("\n【团队正在执行】\n");
        for task in active_tasks.iter().take(6) {
            brief.push_str(&format!("- {task}\n"));
        }
        brief.push_str("（这一轮不要重复派同类任务；先告诉用户在等什么。）\n");
    }

    let recent: Vec<&ChapterSummary> = state.summaries.iter().rev().take(3).collect();
    if !recent.is_empty() {
        brief.push_str("\n【最近三章】\n");
        for s in recent.into_iter().rev() {
            brief.push_str(&format!(
                "- 第{}章《{}》：{}\n",
                s.chapter,
                s.title,
                s.events.join("；")
            ));
        }
    }

    if !history.is_empty() {
        brief.push_str("\n【最近对话】\n");
        for (role, content) in history.iter().rev().take(10).rev() {
            let who = if role == "user" { "用户" } else { "你" };
            brief.push_str(&format!("{who}：{content}\n"));
        }
    }

    if let Some(selected) = selection {
        brief.push_str("\n【用户刚点了你上一条建议】\n");
        brief.push_str(&format!(
            "- kind={}｜label={}｜detail={}\n",
            selected.kind.trim(),
            selected.label.trim(),
            selected.detail.trim()
        ));
        if let Some(params) = selected.params.as_object() {
            if !params.is_empty() {
                brief.push_str(&format!(
                    "- params={}\n",
                    serde_json::to_string(params).unwrap_or_default()
                ));
            }
        }
        brief.push_str(
            "请判断这张单子对不对、现在该不该做：要执行就把修正后的建议 auto 设为 true，\
             并给出 decision=execute；需要用户再确认就 decision=ask；现在不该做就 decision=decline。\n",
        );
    }

    let user = format!(
        "{brief}\n【本轮建议上限】{}\n\n【用户这次说】\n{message}\n\n请以产品经理的身份回复，并给出下一步选项。",
        max_suggestions.max(1)
    );
    ctx.json(
        "producer",
        &prompts::system("producer"),
        &user,
        schema::producer_with(max_suggestions),
    )
    .await
}

/// Producer 终审：在协作结果落库前做最后一道产品审查。
///
/// 这个调用刻意不复用 PM 的对话上下文：它只看本轮成品与证据，
/// 避免被前面 Agent 的互相说服带偏。
#[allow(clippy::too_many_arguments)]
pub async fn producer_review(
    ctx: &AgentCtx<'_>,
    world: &World,
    state: &WorldState,
    beat: &Beat,
    body_md: &str,
    issues: &[Issue],
    critic: &CriticOutput,
    guidance: &str,
) -> Result<ProducerReview, AgentError> {
    let mut brief = String::new();
    let tags = if world.tags.is_empty() {
        "未标".to_string()
    } else {
        world.tags.join(" + ")
    };
    brief.push_str(&format!(
        "【作品】《{}》\n一句话设定：{}\n类型：{}｜标签：{}｜基调：{}\n",
        world.title,
        if world.premise.trim().is_empty() {
            "（尚未填写）"
        } else {
            world.premise.trim()
        },
        if world.genre.trim().is_empty() {
            "未定"
        } else {
            world.genre.trim()
        },
        tags,
        if world.tone.trim().is_empty() {
            "未定"
        } else {
            world.tone.trim()
        }
    ));
    brief.push_str(&format!(
        "【用户这一轮想要】{}\n",
        if guidance.trim().is_empty() {
            "顺着现有节拍继续写"
        } else {
            guidance.trim()
        }
    ));
    brief.push_str(&format!(
        "【本章节拍】第 {} 章\n目标：{}\n冲突：{}\n转折：{}\n",
        state.last_applied_chapter + 1,
        beat.chapter_goal,
        beat.conflict,
        beat.turn
    ));
    if !world.canon_rules.is_empty() {
        brief.push_str("【世界铁律】\n- ");
        brief.push_str(&world.canon_rules.join("\n- "));
        brief.push('\n');
    }

    brief.push_str("\n【正文】\n");
    brief.push_str(body_md.trim());
    brief.push('\n');

    let open: Vec<&Issue> = issues
        .iter()
        .filter(|i| {
            matches!(
                i.severity,
                wl_core::Severity::Blocker | wl_core::Severity::Major | wl_core::Severity::Pending
            )
        })
        .take(12)
        .collect();
    if open.is_empty() {
        brief.push_str("\n【稽核问题】\n无阻断项。\n");
    } else {
        brief.push_str("\n【稽核问题】\n");
        for issue in open {
            brief.push_str(&format!(
                "- [{:?}] {}｜建议：{}\n",
                issue.severity, issue.explanation, issue.suggested_fix
            ));
        }
    }

    brief.push_str(&format!(
        "\n【Critic】verdict={}｜AI 味={}｜评分={:?}\n",
        critic.verdict, critic.ai_flavor, critic.scores
    ));
    for note in critic.notes.iter().take(8) {
        brief.push_str(&format!("- {note}\n"));
    }

    let user = format!(
        "{brief}\n请只做产品终审：判断这一章能不能落库，或给出最多 3 条硬约束让 Writer 再改一次。"
    );
    ctx.json(
        "producer_review",
        &prompts::system("producer_review"),
        &user,
        schema::producer_review(),
    )
    .await
}

/// Worldsmith：按用户指定的方向扩充世界观，只返回新增内容。
pub async fn worldsmith(
    ctx: &AgentCtx<'_>,
    world: &World,
    state: &WorldState,
    instruction: &str,
    max_entities: usize,
) -> Result<WorldExtendOutput, AgentError> {
    let mut user = format!(
        "【作品】《{}》\n一句话设定：{}\n类型：{}｜基调：{}\n\n\
         【现有世界】\n{}\n\n【用户想扩充的方向】\n{}\n\n\
         【本次上限】最多 {} 个新实体；其余条目按提示词里的默认上限。\n\n\
         只提交新增的实体、关系、事实与伏笔；不要重复已有条目，不要改现有 canon。",
        world.title,
        world.premise.trim(),
        world.genre.trim(),
        world.tone.trim(),
        render_state(state),
        instruction.trim(),
        max_entities.max(1)
    );
    if !world.canon_rules.is_empty() {
        user.push_str("\n\n【世界铁律（不可改）】\n- ");
        user.push_str(&world.canon_rules.join("\n- "));
    }
    ctx.json(
        "worldsmith",
        &prompts::system("worldsmith"),
        &user,
        schema::worldsmith_with(max_entities),
    )
    .await
}

/// Casting：是否需要新角色。
pub async fn casting(
    ctx: &AgentCtx<'_>,
    state: &WorldState,
    beat: &Beat,
) -> Result<CastingOutput, AgentError> {
    let user = format!(
        "当前世界：\n{}\n\n本章节拍：\n{}\n\n判断是否需要引入新主要角色。",
        render_state(state),
        j(beat)
    );
    ctx.json(
        "casting",
        &prompts::system("casting"),
        &user,
        schema::casting(),
    )
    .await
}

/// Showrunner：定这一拍的节拍。
pub async fn showrunner(
    ctx: &AgentCtx<'_>,
    state: &WorldState,
    chapter: i32,
    recent: &[ChapterSummary],
    guidance: &str,
) -> Result<ShowrunnerOutput, AgentError> {
    let recent_text = recent
        .iter()
        .map(|s| {
            format!(
                "第{}章《{}》：事件={}；变化={}；伏笔={}",
                s.chapter,
                s.title,
                s.events.join("；"),
                s.state_changes.join("；"),
                s.hook_activity.join("；")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!(
        "目标章：第{chapter}章\n用户指导：{guidance}\n\n最近章节摘要：\n{recent_text}\n\n当前世界：\n{}\n\n请给出本章节拍。",
        render_state(state)
    );
    ctx.json(
        "showrunner",
        &prompts::system("showrunner"),
        &user,
        schema::showrunner(),
    )
    .await
}

/// Actor：单个角色视角提意图（输入隔离）。
pub async fn actor(
    ctx: &AgentCtx<'_>,
    state: &WorldState,
    character_id: &str,
    beat: &Beat,
    public_events: &[String],
) -> Result<ActorOutput, AgentError> {
    let me = state.entities.iter().find(|e| e.id == character_id);
    let sheet = me
        .map(|e| {
            format!(
                "id={} 名称={} 简介={} 角色卡={}",
                e.id,
                e.name,
                e.one_liner,
                j(&e.sheet)
            )
        })
        .unwrap_or_else(|| format!("id={character_id}（角色卡缺失）"));
    let user = format!(
        "你扮演的角色：{sheet}\n\n本章节拍：\n{}\n\n你已知的公开事件：\n- {}\n\n请只从这个角色视角给出意图。",
        j(beat),
        if public_events.is_empty() {
            "（暂无）".to_string()
        } else {
            public_events.join("\n- ")
        }
    );
    ctx.json("actor", &prompts::system("actor"), &user, schema::actor())
        .await
}

/// Arbiter：在既定骰子内裁定结果。
pub async fn arbiter(
    ctx: &AgentCtx<'_>,
    beat: &Beat,
    intents: &[ActorOutput],
    dice: &[DiceRoll],
) -> Result<ArbiterOutput, AgentError> {
    let user = format!(
        "节拍：\n{}\n\n各方意图：\n{}\n\n已掷定的骰子（不得改判）：\n{}\n\n请叙述结果。",
        j(beat),
        j(&intents),
        j(&dice)
    );
    ctx.json(
        "arbiter",
        &prompts::system("arbiter"),
        &user,
        schema::arbiter(),
    )
    .await
}

/// Writer：事件 → 正文。
#[allow(clippy::too_many_arguments)]
pub async fn writer(
    ctx: &AgentCtx<'_>,
    beat: &Beat,
    outcome: &Outcome,
    context: &str,
    style_sample: &str,
    target_words: u32,
    constraints: &[String],
) -> Result<WriterOutput, AgentError> {
    let constraints_text = if constraints.is_empty() {
        "（无额外硬约束）".to_string()
    } else {
        constraints
            .iter()
            .map(|c| format!("- {c}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    // 目标字数给成明确区间：只说「约 N 字」时，模型普遍会写到一半就收尾。
    let target = target_words.max(200);
    let floor = (target as f32 * 0.9).round() as u32;
    let ceiling = (target as f32 * 1.1).round() as u32;
    let scene_count = beat.scenes.len().clamp(4, 6) as u32;
    let per_scene = (target / scene_count).max(300);
    let user = format!(
        "目标字数：{target} 字（硬性区间 {floor}-{ceiling} 字）。\n\
         分场：先拆 {scene_count} 个场景，每场约 {per_scene} 字；每场都要有具体地点、动作、对话和一个小转折。\n\
         如果主线提前写完，扩写已有场景的后果、对话与感官细节，不要用概述跳时间，也不要新增未经裁定的大转折。\n\
         低于 {floor} 字视为未完成，会被打回重写。\n\n\
         节拍：\n{}\n\n裁定结果：\n{}\n\n上下文（前情与设定）：\n{context}\n\n\
         文风样本：\n{style_sample}\n\n硬约束：\n{constraints_text}\n\n请写本章正文。",
        j(beat),
        j(outcome)
    );
    ctx.json(
        "writer",
        &prompts::system("writer"),
        &user,
        schema::writer(),
    )
    .await
}

/// Critic：只评文笔。
pub async fn critic(ctx: &AgentCtx<'_>, text: &str) -> Result<CriticOutput, AgentError> {
    let user = format!("请评价以下章节正文：\n\n{text}");
    ctx.json(
        "critic",
        &prompts::system("critic"),
        &user,
        schema::critic(),
    )
    .await
}

/// Auditor：只找矛盾、给行号（输入为已编号正文）。
pub async fn auditor(
    ctx: &AgentCtx<'_>,
    numbered_text: &str,
    state: &WorldState,
    prior: &[Issue],
) -> Result<AuditorOutput, AgentError> {
    let prior_text = if prior.is_empty() {
        "（无历史问题）".to_string()
    } else {
        prior
            .iter()
            .map(|i| {
                let mut line = format!("- code={} 说明={}", i.code, i.explanation);
                if !i.user_note.trim().is_empty() {
                    line.push_str(&format!("；用户意见（必须回应）：{}", i.user_note.trim()));
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let user = format!(
        "已知世界事实与状态：\n{}\n\n上一轮问题（必须复查，逐条交代）：\n{prior_text}\n\n待稽核正文（行号|内容）：\n{numbered_text}\n\n请找出矛盾，给出行号。",
        render_state(state)
    );
    ctx.json(
        "auditor",
        &prompts::system("auditor"),
        &user,
        schema::auditor(),
    )
    .await
}

/// Advocate：为问题逐条辩护。
pub async fn advocate(
    ctx: &AgentCtx<'_>,
    numbered_text: &str,
    issues: &[Issue],
) -> Result<AdvocateOutput, AgentError> {
    let issues_text = issues
        .iter()
        .map(|i| {
            let mut line = format!(
                "- code={} 类型={} claim={} 解释={}",
                i.code, i.issue_type, i.explanation, i.suggested_fix
            );
            if !i.user_note.trim().is_empty() {
                line.push_str(&format!("；用户意见：{}", i.user_note.trim()));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!(
        "待辩驳的问题：\n{issues_text}\n\n正文（行号|内容）：\n{numbered_text}\n\n请逐条给出 verdict。"
    );
    ctx.json(
        "advocate",
        &prompts::system("advocate"),
        &user,
        schema::advocate(),
    )
    .await
}

/// Archivist：抽取本章 delta（返回草稿，由 [`crate::archivist::delta_from_draft`] 映射）。
pub async fn archivist(
    ctx: &AgentCtx<'_>,
    text: &str,
    chapter: i32,
    state: &WorldState,
) -> Result<ArchivistOutput, AgentError> {
    let user = format!(
        "第{chapter}章正文：\n{text}\n\n当前世界（只用这些 id）：\n{}\n\n请提交本章 delta。",
        render_state(state)
    );
    ctx.json(
        "archivist",
        &prompts::system("archivist"),
        &user,
        schema::archivist(),
    )
    .await
}

/// 便捷：直接产出可应用到的 `wl_core::Delta`。
pub async fn archivist_delta(
    ctx: &AgentCtx<'_>,
    text: &str,
    chapter: i32,
    state: &WorldState,
) -> Result<wl_core::Delta, AgentError> {
    let out = archivist(ctx, text, chapter, state).await?;
    crate::archivist::delta_from_draft(&out.delta, chapter, state)
}

/// 供引擎快捷构造 meta：把关键输入打成 JSON（便于日志与断点）。
pub fn meta_json<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).unwrap_or(json!(null))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(key: &str, kind: &str, name: &str) -> EntitySeed {
        EntitySeed {
            key: key.into(),
            kind: kind.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn missing_reference_is_reported() {
        let out = ArchitectOutput {
            world_title: "t".into(),
            logline: "l".into(),
            entities: vec![seed("linzhao", "character", "林昭")],
            relations: vec![RelationSeed {
                src: "linzhao".into(),
                dst: "ghost".into(),
                kind: "rival".into(),
                ..Default::default()
            }],
            facts: vec![],
            hooks: vec![],
        };
        let err = validate_architect_refs(&out).unwrap_err();
        assert!(matches!(err, AgentError::MissingEntity(_)));
    }

    #[test]
    fn name_can_stand_in_for_key() {
        let out = ArchitectOutput {
            world_title: "t".into(),
            logline: "l".into(),
            entities: vec![seed("linzhao", "character", "林昭")],
            relations: vec![],
            facts: vec![FactSeed {
                subject: "林昭".into(),
                predicate: "身份".into(),
                object: "抄写员".into(),
                fact_type: "canon".into(),
                locked: true,
            }],
            hooks: vec![],
        };
        assert!(validate_architect_refs(&out).is_ok());
    }
}
