//! 单章重写：用户在问题清单里点「让 AI 重写」时走这条路。
//!
//! 与整章生成的区别：骰子、Actor、Arbiter 都不重跑，只把「这一章要改什么」
//! 作为硬约束交给 Writer，再用同一套 Auditor 复检。复检仍有 blocker 就保留原文，
//! 不让一次按钮点击把章节写坏。

use serde::Serialize;
use wl_agents::{Beat, Outcome, OutcomeEvent};
use wl_core::{Chapter, Issue};

use crate::context::{build as build_context, ContextRequest};
use crate::engine::{EngineDeps, EngineError, EngineLimits};
use crate::events::EngineEvent;

pub struct RewriteOptions {
    pub world_id: String,
    pub chapter_id: String,
    pub issue_id: String,
    /// 用户在问题卡片外补充的额外指导。
    pub guidance: String,
    /// 0 表示沿用原章节字数。
    pub target_words: u32,
    /// 输出、自愈与上下文上限。
    pub limits: EngineLimits,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewriteReport {
    pub saved: bool,
    pub blockers: usize,
    pub issues: usize,
    pub cost_cny: f64,
    pub message: String,
}

pub async fn rewrite_chapter(
    deps: EngineDeps<'_>,
    opts: RewriteOptions,
) -> Result<RewriteReport, EngineError> {
    let world = deps
        .db
        .get_world(&opts.world_id)?
        .ok_or_else(|| EngineError::WorldNotFound(opts.world_id.clone()))?;
    let mut chapter = deps
        .db
        .get_chapter(&opts.chapter_id)?
        .ok_or_else(|| EngineError::NotFound(format!("章节 {}", opts.chapter_id)))?;
    let issue = deps
        .db
        .get_issue(&opts.issue_id)?
        .ok_or_else(|| EngineError::NotFound(format!("问题 {}", opts.issue_id)))?;
    let state = deps.db.load_state(&opts.world_id)?;

    let beat = beat_for(&chapter, &issue);
    let cast = beat
        .cast
        .iter()
        .filter(|id| state.entities.iter().any(|e| &e.id == *id))
        .cloned()
        .collect::<Vec<_>>();
    let style = style_sample(&deps, &opts.world_id, &chapter.id)?;
    let query = format!(
        "{} {} {}",
        beat.chapter_goal, issue.explanation, issue.suggested_fix
    );
    let bundle = build_context(&ContextRequest {
        world: &world,
        state: &state,
        chapter: chapter.idx,
        query: &query,
        cast: &cast,
        style_sample: &style,
        recent: opts.limits.context_recent,
        settings_budget: opts.limits.context_settings,
        memory_budget: opts.limits.context_memory,
        search_hits: opts.limits.context_search_hits,
        entities: opts.limits.context_entities,
        hooks: opts.limits.context_hooks,
    });

    let outcome = Outcome {
        events: vec![OutcomeEvent {
            summary: format!("按编辑意见重写本章：{}", issue.explanation),
            actors: cast.clone(),
            result: "rewrite".into(),
            consequence: issue.suggested_fix.clone(),
        }],
        notes: "这次只改这一章，不推进时间线，也不新增未经裁定的剧情。".into(),
    };
    let mut constraints = vec![
        format!("必须解决：{}", issue.explanation),
        format!("可采用的修复方向：{}", issue.suggested_fix),
    ];
    if !issue.user_note.trim().is_empty() {
        constraints.push(format!("用户意见（优先服从）：{}", issue.user_note.trim()));
    }
    if !opts.guidance.trim().is_empty() {
        constraints.push(format!("额外指导：{}", opts.guidance.trim()));
    }
    constraints.push("保持既有情节与人物关系不变，只修复问题涉及的部分。".into());

    deps.sink.emit(EngineEvent::Progress {
        stage: "rewrite".into(),
        progress: 0.15,
        message: format!("第 {} 章按编辑意见重写", chapter.idx),
        cost_cny: 0.0,
    });

    let mut ctx =
        wl_agents::AgentCtx::new(deps.provider, deps.model).with_profiles(deps.agents.clone());
    if let Some(observer) = &deps.observer {
        ctx = ctx.with_observer(observer.clone());
    }
    ctx.temperature = deps.temperature;
    opts.limits.apply(&mut ctx);
    let target_words = if opts.target_words > 0 {
        opts.target_words
    } else {
        chapter.word_count.max(800) as u32
    };
    let draft = wl_agents::writer(
        &ctx,
        &beat,
        &outcome,
        &format!("{}\n\n{}", bundle.settings_text, bundle.memory_text),
        &style,
        target_words,
        &constraints,
    )
    .await?;

    deps.sink.emit(EngineEvent::Progress {
        stage: "audit".into(),
        progress: 0.7,
        message: "复检重写结果".into(),
        cost_cny: 0.0,
    });
    let lint = wl_text::LintConfig {
        target_words: target_words as usize,
        ..Default::default()
    };
    let prior = deps.db.issues_for_chapter(&chapter.id).unwrap_or_default();
    let mut report = wl_agents::audit(
        &ctx,
        wl_agents::AuditRequest {
            world_id: opts.world_id.clone(),
            chapter_id: chapter.id.clone(),
            chapter_idx: chapter.idx,
            text: &draft.chapter.body_md,
            state: &state,
            prior_issues: &prior,
            lint: &lint,
        },
    )
    .await?;
    crate::engine::namespace_issues(&chapter.id, &mut report.issues);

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
        let _ = deps.db.log_run(&wl_store::AgentRun {
            id: format!("run_{}", uuid::Uuid::new_v4().simple()),
            world_id: opts.world_id.clone(),
            chapter_id: Some(chapter.id.clone()),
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
            action: "重写链路完成".into(),
            tokens: t.prompt_tokens + t.completion_tokens,
            ms: t.latency_ms,
        });
    }

    let blockers = report
        .issues
        .iter()
        .filter(|i| i.severity == wl_core::Severity::Blocker)
        .count();
    let issue_total = report.issues.len();
    if blockers > 0 {
        return Ok(RewriteReport {
            saved: false,
            blockers,
            issues: issue_total,
            cost_cny: cost,
            message: format!(
                "重写结果仍有 {blockers} 条阻断，已保留原文。建议先补设定或手动处理。"
            ),
        });
    }

    if !draft.chapter.title.trim().is_empty() {
        chapter.title = draft.chapter.title.clone();
    }
    chapter.body_md = draft.chapter.body_md;
    chapter.word_count = wl_ingest::count_words_zh(&chapter.body_md) as i32;
    chapter.content_hash = blake3::hash(chapter.body_md.as_bytes())
        .to_hex()
        .to_string();
    deps.db.update_chapter_body(
        &chapter.id,
        &chapter.title,
        &chapter.body_md,
        chapter.word_count,
        &chapter.content_hash,
    )?;
    deps.db
        .replace_issues_for_chapter(&chapter.id, &report.issues)?;

    deps.sink.emit(EngineEvent::ChapterCreated {
        chapter_id: chapter.id.clone(),
        idx: chapter.idx,
    });
    deps.sink.emit(EngineEvent::Done {
        chapters: 0,
        cost_cny: cost,
    });
    Ok(RewriteReport {
        saved: true,
        blockers: 0,
        issues: issue_total,
        cost_cny: cost,
        message: "重写已保存，原文已更新".into(),
    })
}

/// 旧章节可能没有节拍（导入稿），退化成一个「只修问题」的节拍。
fn beat_for(chapter: &Chapter, issue: &Issue) -> Beat {
    if let Ok(beat) = serde_json::from_value::<Beat>(chapter.outline.clone()) {
        if !beat.chapter_goal.trim().is_empty() {
            return beat;
        }
    }
    Beat {
        chapter_goal: format!("重写《{}》并修复被指出的问题", chapter.title),
        conflict: issue.explanation.clone(),
        stakes: "保持读者对本章的信任".into(),
        turn: issue.suggested_fix.clone(),
        scenes: Vec::new(),
        cast: Vec::new(),
        location: String::new(),
        hooks_to_advance: Vec::new(),
        forbidden: vec!["不要改动未涉及的情节".into()],
    }
}

fn style_sample(
    deps: &EngineDeps<'_>,
    world_id: &str,
    current_id: &str,
) -> Result<String, EngineError> {
    let chapters = deps.db.list_chapters(world_id)?;
    let filtered: Vec<_> = chapters.iter().filter(|c| c.id != current_id).collect();
    let mut sample = String::new();
    for ch in filtered.iter().rev().take(2).rev() {
        sample.push_str(&ch.body_md.chars().take(900).collect::<String>());
        sample.push_str("\n\n");
    }
    Ok(sample)
}
