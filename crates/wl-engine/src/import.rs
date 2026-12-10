//! 导入编排：分批抽取 → 对齐 → 基线化 → 落库。
//!
//! 关键取舍：抽取按设置分批（默认 3 章一批）、重叠 1 章。重叠是为了让跨章人物/伏笔
//! 在相邻批之间能被“看见”，否则第 5 章新登场的人物在第 4 章批里完全不存在。
//! 每批成功后把结果写入断点文件；网络中断后从已完成批次继续，不重复计费。

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wl_agents::{AgentCtx, ImportOutput, ReconcileOutput};
use wl_core::{Chapter, ChapterStatus, EntityPatch, Origin, WorldState};
use wl_store::AgentRun;

use crate::engine::{EngineDeps, EngineError};
use crate::events::{EngineEvent, EventSink};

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
    /// 断点文件路径；`None` 表示不持久化（CLI / 测试）。
    pub checkpoint_path: Option<PathBuf>,
    /// 是否把 Agent 的 reasoning 通过 `Thought` 事件推到界面。
    pub show_thinking: bool,
}

/// 导入断点：每批抽取成功后落盘，网络中断后从已完成批次继续，不重复计费。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImportCheckpoint {
    version: u32,
    /// 章节集合 + 设定集 + 模型/批量参数的指纹；不匹配就不复用，避免串书。
    fingerprint: String,
    completed_batches: usize,
    merged: ImportOutput,
    cost_cny: f64,
    degraded: usize,
    warnings: Vec<String>,
    reconcile: Option<ReconcileOutput>,
    updated_at: String,
}

const CHECKPOINT_VERSION: u32 = 1;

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

fn fingerprint(opts: &ImportOptions, model: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(model.as_bytes());
    hasher.update(&(opts.batch_chapters as u64).to_le_bytes());
    hasher.update(opts.settings_text.as_bytes());
    for ch in &opts.chapters {
        hasher.update(&ch.idx.to_le_bytes());
        hasher.update(ch.title.as_bytes());
        hasher.update(&[u8::from(ch.draft)]);
        hasher.update(ch.body.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

async fn load_checkpoint(path: &Path, fingerprint: &str) -> Option<ImportCheckpoint> {
    let raw = tokio::fs::read_to_string(path).await.ok()?;
    let checkpoint: ImportCheckpoint = serde_json::from_str(&raw).ok()?;
    if checkpoint.version != CHECKPOINT_VERSION || checkpoint.fingerprint != fingerprint {
        return None;
    }
    Some(checkpoint)
}

async fn persist_checkpoint(path: &Path, checkpoint: &ImportCheckpoint) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let raw = serde_json::to_vec(checkpoint)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    tokio::fs::write(&tmp, raw).await?;
    tokio::fs::rename(&tmp, path).await
}

/// 等待一次抽取调用，期间每 5 秒发一次心跳。
///
/// 这是给「卡死还是正在生成」一个可见答案：只要模型还在跑，消息里的秒数就会走；
/// 真正的网络错误会在 `select!` 的 future 分支立刻返回。
///
/// 心跳用独立的 `Heartbeat` 事件而不是 `Progress`：后者会推进进度条并重置界面上的
/// 「最后活动」倒计时，让用户误以为一直在动。
async fn extract_with_heartbeat(
    ctx: &AgentCtx<'_>,
    batch: &[(i32, String)],
    settings: Option<&str>,
    sink: &Arc<dyn EventSink>,
    label: String,
) -> Result<ImportOutput, wl_agents::AgentError> {
    let future = wl_agents::extract_batch(ctx, batch, settings);
    tokio::pin!(future);
    let mut ticker = tokio::time::interval(Duration::from_secs(5));
    ticker.tick().await;
    let started = Instant::now();
    loop {
        tokio::select! {
            result = &mut future => return result,
            _ = ticker.tick() => {
                let elapsed_secs = started.elapsed().as_secs();
                sink.emit(EngineEvent::Heartbeat {
                    stage: "extract".into(),
                    message: format!("{label}：模型仍在生成（已 {elapsed_secs}s）"),
                    elapsed_secs,
                });
            }
        }
    }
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

    let mut ctx = AgentCtx::new(deps.provider, deps.model).with_profiles(deps.agents.clone());
    ctx.max_tokens = opts.max_output_tokens.max(512);
    ctx.temperature = deps.temperature;
    let mut cost = 0.0f64;
    let mut degraded = 0usize;
    let mut warnings: Vec<String> = Vec::new();
    // 本轮是否收到过非空 reasoning；用来在首轮结束后判断模型是否支持思考。
    let mut reasoning_seen = false;
    let mut reasoning_notice_sent = false;

    // 让界面立刻从「整理章节与设定」进入抽取阶段，而不是长时间停在旧状态。
    deps.sink.emit(EngineEvent::Progress {
        stage: "extract".into(),
        progress: 0.0,
        message: "准备第一批：检查断点与章节".into(),
        cost_cny: cost,
    });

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

    // ---------- 断点续跑 ----------
    let checkpoint_key = fingerprint(&opts, deps.model);
    let mut merged = ImportOutput::default();
    let mut resumed_batches = 0usize;
    let mut saved_reconcile: Option<ReconcileOutput> = None;
    if let Some(path) = opts.checkpoint_path.as_deref() {
        if let Some(cp) = load_checkpoint(path, &checkpoint_key).await {
            resumed_batches = cp.completed_batches.min(batches.len());
            merged = cp.merged;
            cost = cp.cost_cny;
            degraded = cp.degraded;
            warnings = cp.warnings;
            saved_reconcile = cp.reconcile;
            if resumed_batches > 0 {
                deps.sink.emit(EngineEvent::Progress {
                    stage: "extract".into(),
                    progress: (resumed_batches as f32 / total as f32) * 0.8,
                    message: format!(
                        "找到断点：前 {resumed_batches}/{} 批已完成，从第 {} 批继续（此前花费 ¥{:.2}）",
                        batches.len(),
                        resumed_batches + 1,
                        cost
                    ),
                    cost_cny: cost,
                });
            }
        }
    }

    for (i, batch) in batches.iter().enumerate() {
        if deps.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        if i < resumed_batches {
            deps.sink.emit(EngineEvent::Progress {
                stage: "extract".into(),
                progress: (i as f32 / total as f32) * 0.8,
                message: format!("第 {} 批已在断点中完成，跳过", i + 1),
                cost_cny: cost,
            });
            continue;
        }
        deps.sink.emit(EngineEvent::Progress {
            stage: "extract".into(),
            progress: (i as f32 / total as f32) * 0.8,
            message: format!("抽取第 {} 批（{} 章）", i + 1, batch.len()),
            cost_cny: cost,
        });
        // 不受 show_thinking 影响：先给界面留一条记录，reasoning 返回后再补详情。
        deps.sink.emit(EngineEvent::Thought {
            agent: "ImportExtract".into(),
            stage: "extract".into(),
            kind: "thinking".into(),
            title: format!("开始抽取第 {} 批", i + 1),
            detail: format!(
                "{} 章；模型正在阅读，返回后会显示 reasoning",
                batch.len()
            ),
        });
        let out = match extract_with_heartbeat(
            &ctx,
            batch,
            settings,
            &deps.sink,
            format!("抽取第 {} 批", i + 1),
        )
        .await
        {
            Ok(out) => out,
            Err(err) if is_output_error(&err) && batch.len() > 1 => {
                // 输出被截断时整批重试通常还是超长；拆成单章，每章都有完整的输出预算。
                warnings.push(format!("第 {} 批输出不完整，已改为逐章抽取", i + 1));
                let mut retried = ImportOutput::default();
                let mut failed = 0usize;
                for (idx, text) in batch {
                    match extract_with_heartbeat(
                        &ctx,
                        &[(*idx, text.clone())],
                        settings,
                        &deps.sink,
                        format!("逐章重试第 {idx} 章"),
                    )
                    .await
                    {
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
            let trace_cost = wl_llm::cost_cny(&t.model, usage);
            cost += trace_cost;
            if t.degraded {
                degraded += 1;
            }
            if !t.reasoning.trim().is_empty() {
                reasoning_seen = true;
            }
            emit_thought(&deps, &opts, &t, "extract");
            let _ = deps.db.log_run(&AgentRun {
                id: format!("run_{}", uuid::Uuid::new_v4().simple()),
                world_id: opts.world_id.clone(),
                chapter_id: None,
                role: t.task.clone(),
                model: t.model.clone(),
                provider: deps.provider.name().to_string(),
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
                cost_cny: trace_cost,
                latency_ms: t.latency_ms,
                correction_layer: t.repairs,
                status: if t.degraded { "degraded" } else { "ok" }.into(),
                error: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            });
            deps.sink.emit(EngineEvent::Log {
                agent: t.task.clone(),
                action: format!("第 {} 批抽取完成", i + 1),
                tokens: t.prompt_tokens + t.completion_tokens,
                ms: t.latency_ms,
            });
        }

        // 首轮跑完还没有任何 reasoning：提示一次「模型可能不支持思考」，别每批都刷。
        if opts.show_thinking && !reasoning_seen && !reasoning_notice_sent && i == resumed_batches {
            reasoning_notice_sent = true;
            deps.sink.emit(EngineEvent::Thought {
                agent: "ImportExtract".into(),
                stage: "extract".into(),
                kind: "notice".into(),
                title: "当前模型没有返回思考内容".into(),
                detail: "服务端没有返回 reasoning_content；可能该模型不支持思考。可换用 DeepSeek reasoner / V4 等支持思考的模型。".into(),
            });
        }

        if let Some(path) = opts.checkpoint_path.as_deref() {
            let checkpoint = ImportCheckpoint {
                version: CHECKPOINT_VERSION,
                fingerprint: checkpoint_key.clone(),
                completed_batches: i + 1,
                merged: merged.clone(),
                cost_cny: cost,
                degraded,
                warnings: warnings.clone(),
                reconcile: saved_reconcile.clone(),
                updated_at: chrono::Utc::now().to_rfc3339(),
            };
            if let Err(err) = persist_checkpoint(path, &checkpoint).await {
                warnings.push(format!("断点写入失败（{err}），本次中断将无法续跑"));
            }
        }
    }

    // 对齐（有设定文档才做，否则纯属浪费 token）
    let reconcile = if let Some(saved) = saved_reconcile {
        deps.sink.emit(EngineEvent::Progress {
            stage: "reconcile".into(),
            progress: 0.85,
            message: "复用上次的设定对齐结果".into(),
            cost_cny: cost,
        });
        saved
    } else if opts.settings_text.trim().is_empty() {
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
            emit_thought(&deps, &opts, &t, "reconcile");
        }
        if let Some(path) = opts.checkpoint_path.as_deref() {
            let checkpoint = ImportCheckpoint {
                version: CHECKPOINT_VERSION,
                fingerprint: checkpoint_key.clone(),
                completed_batches: batches.len(),
                merged: merged.clone(),
                cost_cny: cost,
                degraded,
                warnings: warnings.clone(),
                reconcile: Some(r.clone()),
                updated_at: chrono::Utc::now().to_rfc3339(),
            };
            let _ = persist_checkpoint(path, &checkpoint).await;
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

    // 全部落库成功后才删除断点；中途失败/取消时断点保留，下次可续跑。
    if let Some(path) = opts.checkpoint_path.as_deref() {
        let _ = tokio::fs::remove_file(path).await;
    }
    if resumed_batches > 0 {
        warnings.insert(
            0,
            format!("已从中断处继续：前 {resumed_batches} 批次复用断点结果，未重复计费"),
        );
    }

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

/// 把 Agent 的 reasoning 推给界面（设置里关掉「显示思考过程」时静默）。
fn emit_thought(
    deps: &EngineDeps<'_>,
    opts: &ImportOptions,
    trace: &wl_agents::AgentTrace,
    stage: &str,
) {
    if !opts.show_thinking || trace.reasoning.trim().is_empty() {
        return;
    }
    let agent = wl_agents::prompts::meta(&trace.task)
        .map(|m| m.name.to_string())
        .unwrap_or_else(|| trace.task.clone());
    deps.sink.emit(EngineEvent::Thought {
        agent,
        stage: stage.to_string(),
        kind: "thought".into(),
        title: "模型的思考过程".into(),
        detail: trace.reasoning.clone(),
    });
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
