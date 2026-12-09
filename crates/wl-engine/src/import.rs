//! 导入编排：分批抽取 → 对齐 → 基线化 → 落库。
//!
//! 关键取舍：抽取按 4 章一批、重叠 1 章。重叠是为了让跨章人物/伏笔在相邻批
//! 之间能被“看见”，否则第 5 章新登场的人物在第 4 章批里完全不存在。

use std::sync::atomic::Ordering;

use wl_agents::{AgentCtx, ImportOutput, ReconcileOutput};
use wl_core::{Chapter, ChapterStatus, EntityPatch, Origin, WorldState};
use wl_store::AgentRun;

use crate::engine::{EngineDeps, EngineError};
use crate::events::EngineEvent;

pub struct ImportChapter {
    pub idx: i32,
    pub title: String,
    pub body: String,
    /// 来自「编辑区 / 草稿」的章节：落在正文末尾，标记为草稿，方便接着写但不会冒充定稿。
    pub draft: bool,
}

pub struct ImportOptions {
    pub world_id: String,
    pub chapters: Vec<ImportChapter>,
    pub settings_text: String,
    pub budget_cny: f64,
    /// 单次模型调用的输出上限（token），由设置页控制。
    pub max_output_tokens: u32,
    /// 抽取时每批章节数，由设置页控制。
    pub batch_chapters: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ConflictView {
    pub entity: String,
    pub field: String,
    pub setting: String,
    pub text: String,
    pub chapter: i32,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DuplicateView {
    pub names: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ImportReport {
    pub entities: usize,
    pub relations: usize,
    pub facts: usize,
    pub hooks: usize,
    pub conflicts: Vec<ConflictView>,
    pub duplicates: Vec<DuplicateView>,
    pub cost_cny: f64,
    pub degraded: usize,
    /// 非致命告警：某批/某章输出被截断后重试、最终跳过等，必须让用户看见。
    pub warnings: Vec<String>,
}

pub async fn run_import(
    deps: EngineDeps<'_>,
    opts: ImportOptions,
) -> Result<ImportReport, EngineError> {
    let world = deps
        .db
        .get_world(&opts.world_id)?
        .ok_or_else(|| EngineError::WorldNotFound(opts.world_id.clone()))?;
    if opts.chapters.is_empty() {
        return Ok(ImportReport::default());
    }

    let mut ctx = AgentCtx::new(deps.provider, deps.model);
    ctx.max_tokens = opts.max_output_tokens.max(512);
    let mut cost = 0.0f64;
    let mut degraded = 0usize;
    let mut warnings: Vec<String> = Vec::new();

    let pairs: Vec<(i32, String)> = opts
        .chapters
        .iter()
        .map(|c| (c.idx, format!("【第{}章 {}】\n{}", c.idx, c.title, c.body)))
        .collect();
    let batches = wl_agents::batch_chapters(&pairs, opts.batch_chapters.max(1), 1);
    let total = batches.len().max(1);
    let settings = if opts.settings_text.is_empty() {
        None
    } else {
        Some(opts.settings_text.as_str())
    };

    let mut merged = ImportOutput::default();
    for (i, batch) in batches.iter().enumerate() {
        if deps.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        deps.sink.emit(EngineEvent::Progress {
            stage: "extract".into(),
            progress: (i as f32 / total as f32) * 0.8,
            message: format!("抽取第 {} 批（{} 章）", i + 1, batch.len()),
            cost_cny: cost,
        });
        let out = match wl_agents::extract_batch(&ctx, batch, settings).await {
            Ok(out) => out,
            Err(err) if is_output_error(&err) && batch.len() > 1 => {
                // 输出被截断时整批重试通常还是超长；拆成单章，每章都有完整的输出预算。
                warnings.push(format!("第 {} 批输出不完整，已改为逐章抽取", i + 1));
                let mut retried = ImportOutput::default();
                let mut failed = 0usize;
                for (idx, text) in batch {
                    match wl_agents::extract_batch(&ctx, &[(*idx, text.clone())], settings).await {
                        Ok(out) => merge_into(&mut retried, out),
                        Err(e) => {
                            failed += 1;
                            warnings.push(format!("第 {idx} 章抽取失败，已跳过：{e}"));
                        }
                    }
                }
                if failed == batch.len() {
                    degraded += 1;
                }
                retried
            }
            Err(err) if is_output_error(&err) => {
                warnings.push(format!("第 {} 批抽取失败，已跳过：{err}", i + 1));
                degraded += 1;
                ImportOutput::default()
            }
            Err(err) => return Err(err.into()),
        };
        merge_into(&mut merged, out);
        for t in ctx.take_traces() {
            let usage = wl_llm::Usage {
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
            };
            cost += wl_llm::cost_cny(&t.model, usage);
            if t.degraded {
                degraded += 1;
            }
            let _ = deps.db.log_run(&AgentRun {
                id: format!("run_{}", uuid::Uuid::new_v4().simple()),
                world_id: opts.world_id.clone(),
                chapter_id: None,
                role: t.task.clone(),
                model: t.model.clone(),
                provider: deps.provider.name().to_string(),
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
                cost_cny: wl_llm::cost_cny(&t.model, usage),
                latency_ms: t.latency_ms,
                correction_layer: t.repairs,
                status: if t.degraded { "degraded" } else { "ok" }.into(),
                error: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            });
        }
    }

    // 对齐（有设定文档才做，否则纯属浪费 token）
    let reconcile = if opts.settings_text.trim().is_empty() {
        ReconcileOutput::default()
    } else {
        deps.sink.emit(EngineEvent::Progress {
            stage: "reconcile".into(),
            progress: 0.85,
            message: "与设定集对齐".into(),
            cost_cny: cost,
        });
        let r = wl_agents::reconcile(&ctx, &merged, &opts.settings_text).await?;
        for t in ctx.take_traces() {
            let usage = wl_llm::Usage {
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
            };
            cost += wl_llm::cost_cny(&t.model, usage);
        }
        r
    };

    // 基线化
    deps.sink.emit(EngineEvent::Progress {
        stage: "baseline".into(),
        progress: 0.92,
        message: "锁定世界基线".into(),
        cost_cny: cost,
    });
    let mut state = wl_agents::build_baseline(&world, &merged)?;
    let max_idx = opts.chapters.iter().map(|c| c.idx).max().unwrap_or(1);
    if state.last_applied_chapter < max_idx {
        state.last_applied_chapter = max_idx;
        state = wl_core::finalize(state)?;
    }

    // 章节落库
    for ch in &opts.chapters {
        let words = wl_ingest::count_words_zh(&ch.body) as i32;
        let hash = blake3::hash(ch.body.as_bytes()).to_hex().to_string();
        deps.db.insert_chapter(&Chapter {
            id: format!("ch_{}_{:03}", opts.world_id, ch.idx),
            world_id: opts.world_id.clone(),
            idx: ch.idx,
            title: ch.title.clone(),
            outline: serde_json::json!({}),
            body_md: ch.body.clone(),
            word_count: words,
            content_hash: hash,
            status: if ch.draft {
                ChapterStatus::Draft
            } else {
                ChapterStatus::Final
            },
            origin: Origin::Imported,
            created_at: chrono::Utc::now().to_rfc3339(),
        })?;
    }

    deps.db.save_state(&state)?;
    deps.db.save_snapshot(&wl_core::make_snapshot(&state))?;
    let manuscript: Vec<(i32, String, String, usize)> = opts
        .chapters
        .iter()
        .map(|c| {
            (
                c.idx,
                c.title.clone(),
                c.body.clone(),
                wl_ingest::count_words_zh(&c.body),
            )
        })
        .collect();
    let _ = deps
        .db
        .save_manuscript_chapters(&opts.world_id, &manuscript);

    let report = ImportReport {
        entities: merged.entities.len(),
        relations: merged.relations.len(),
        facts: merged.facts.len(),
        hooks: merged.hooks.len(),
        conflicts: reconcile
            .conflicts
            .iter()
            .map(|c| ConflictView {
                entity: c.entity.clone(),
                field: c.field.clone(),
                setting: c.from_setting.clone(),
                text: c.from_text.clone(),
                chapter: c.chapters.first().copied().unwrap_or(0),
            })
            .collect(),
        duplicates: reconcile
            .duplicates
            .iter()
            .map(|d| DuplicateView {
                names: d.names.clone(),
                reason: d.reason.clone(),
            })
            .collect(),
        cost_cny: cost,
        degraded,
        warnings,
    };

    deps.sink.emit(EngineEvent::Progress {
        stage: "done".into(),
        progress: 1.0,
        message: format!("基线完成：{} 实体 / {} 事实", report.entities, report.facts),
        cost_cny: cost,
    });
    Ok(report)
}

/// 只对「模型输出不完整/不合 schema」做降级重试；鉴权、网络错误直接上抛。
fn is_output_error(err: &wl_agents::AgentError) -> bool {
    matches!(
        err,
        wl_agents::AgentError::Schema(_) | wl_agents::AgentError::InvalidOutput(_)
    )
}

fn merge_into(into: &mut ImportOutput, from: ImportOutput) {
    for e in from.entities {
        if let Some(existing) = into.entities.iter_mut().find(|x| x.key == e.key) {
            for a in e.aliases {
                if !existing.aliases.contains(&a) {
                    existing.aliases.push(a);
                }
            }
            if existing.one_liner.is_empty() {
                existing.one_liner = e.one_liner;
            }
        } else {
            into.entities.push(e);
        }
    }
    into.facts.extend(from.facts);
    into.relations.extend(from.relations);
    into.hooks.extend(from.hooks);
}

/// 把导入结果转成一条可重放的第一章 delta（未来增量导入用）。
pub fn baseline_as_patch(state: &WorldState) -> Vec<EntityPatch> {
    state
        .entities
        .iter()
        .map(|e| EntityPatch {
            id: e.id.clone(),
            kind: e.kind,
            name: e.name.clone(),
            aliases: e.aliases.clone(),
            one_liner: e.one_liner.clone(),
            sheet: e.sheet.clone(),
            status: Some(e.status),
            first_appearance_chapter: e.first_appearance_chapter,
        })
        .collect()
}
