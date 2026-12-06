//! 一拍（tick）调度。
//!
//! 顺序见 `docs/ENGINE_SPEC.md` §1。两条不可协商：
//! 1. 骰子必须在调用 Arbiter 之前由 Rust 掷出，模型只在既定结果内叙述；
//! 2. Judge 是纯 Rust 四道门，模型不参与定案。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;
use wl_agents::{AgentCtx, ArbiterOutput, AuditRequest, DiceRoll, WriterOutput};
use wl_core::{Chapter, ChapterStatus, Issue, Origin, Severity};
use wl_llm::LlmProvider;
use wl_store::{AgentRun, Db};

use crate::budget::{roll, Budget};
use crate::context::{build as build_context, ContextRequest};
use crate::events::{EngineEvent, EventSink};
use crate::map::to_delta;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("存储：{0}")]
    Store(#[from] wl_store::StoreError),
    #[error("状态：{0}")]
    State(#[from] wl_core::StateError),
    #[error("Agent：{0}")]
    Agent(#[from] wl_agents::AgentError),
    #[error("世界不存在：{0}")]
    WorldNotFound(String),
    #[error("已取消")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Autonomy {
    Confirm,
    Semi,
    Auto,
}

pub struct RunOptions {
    pub world_id: String,
    pub chapters: u32,
    pub autonomy: Autonomy,
    pub seed: u64,
    pub target_words: u32,
    pub rewrite_limit: u32,
    /// <= 0 表示不限。
    pub budget_cny: f64,
    pub guidance: String,
}

#[derive(Debug)]
pub struct RunReport {
    pub chapters: Vec<i32>,
    pub cost_cny: f64,
    pub issues: usize,
    pub paused: Option<String>,
}

pub struct EngineDeps<'a> {
    pub db: &'a Db,
    pub provider: &'a dyn LlmProvider,
    pub model: &'a str,
    pub temperature: f32,
    pub sink: Arc<dyn EventSink>,
    pub cancel: Arc<AtomicBool>,
}

struct Ticker<'a, 'b> {
    deps: &'a EngineDeps<'b>,
    ctx: AgentCtx<'b>,
    budget: Budget,
    cost: f64,
    world_id: String,
    chapter_id: String,
}

impl<'a, 'b> Ticker<'a, 'b> {
    fn new(deps: &'a EngineDeps<'b>, world_id: String) -> Self {
        let mut ctx = AgentCtx::new(deps.provider, deps.model);
        ctx.temperature = deps.temperature;
        Self {
            deps,
            ctx,
            budget: Budget::new(0.0),
            cost: 0.0,
            world_id,
            chapter_id: String::new(),
        }
    }

    fn set_chapter(&mut self, idx: i32, id: &str) {
        self.chapter_id = id.to_string();
        let _ = idx;
    }

    fn with_budget(mut self, limit: f64) -> Self {
        self.budget = Budget::new(limit);
        self
    }

    fn flush(&mut self) {
        for t in self.ctx.take_traces() {
            let usage = wl_llm::Usage {
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
            };
            let cost = wl_llm::cost_cny(&t.model, usage);
            self.budget.charge(cost);
            self.cost += cost;
            let _ = self.deps.db.log_run(&AgentRun {
                id: format!("run_{}", uuid::Uuid::new_v4().simple()),
                world_id: self.world_id.clone(),
                chapter_id: if self.chapter_id.is_empty() {
                    None
                } else {
                    Some(self.chapter_id.clone())
                },
                role: t.task.clone(),
                model: t.model.clone(),
                provider: self.deps.provider.name().to_string(),
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
                cost_cny: cost,
                latency_ms: t.latency_ms,
                correction_layer: t.repairs,
                status: if t.degraded { "degraded" } else { "ok" }.into(),
                error: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            });
            self.deps.sink.emit(EngineEvent::Log {
                agent: t.task,
                action: if t.repairs > 0 {
                    format!("完成（自愈 {} 次）", t.repairs)
                } else {
                    "完成".into()
                },
                tokens: t.prompt_tokens + t.completion_tokens,
                ms: t.latency_ms,
            });
        }
    }
}

/// Issue id 只有 `iss_{seq}_{code}`，跨章会撞。入库前加章节前缀。
pub fn namespace_issues(chapter_id: &str, issues: &mut [Issue]) {
    for issue in issues {
        issue.id = format!("{chapter_id}_{}", issue.id);
    }
}

pub async fn run(deps: EngineDeps<'_>, opts: RunOptions) -> Result<RunReport, EngineError> {
    let world = deps
        .db
        .get_world(&opts.world_id)?
        .ok_or_else(|| EngineError::WorldNotFound(opts.world_id.clone()))?;
    let mut state = deps.db.load_state(&opts.world_id)?;
    let mut ticker = Ticker::new(&deps, opts.world_id.clone()).with_budget(opts.budget_cny);

    let mut created = Vec::new();
    let mut issue_total = 0usize;

    for _ in 0..opts.chapters {
        if deps.cancel.load(Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        if !ticker.budget.allows() {
            let reason = "预算已用完".to_string();
            deps.sink.emit(EngineEvent::Paused {
                reason: reason.clone(),
                chapter: state.last_applied_chapter,
            });
            return Ok(RunReport {
                chapters: created,
                cost_cny: ticker.cost,
                issues: issue_total,
                paused: Some(reason),
            });
        }

        let chapter_idx = state.last_applied_chapter + 1;
        deps.sink.emit(EngineEvent::Progress {
            stage: "showrunner".into(),
            progress: 0.05,
            message: format!("第 {chapter_idx} 章：定节拍"),
            cost_cny: ticker.cost,
        });

        let summaries = state.summaries.clone();
        let show =
            wl_agents::showrunner(&ticker.ctx, &state, chapter_idx, &summaries, &opts.guidance)
                .await?;
        ticker.flush();
        let beat = show.beat;

        // 自治闸门：半自动在“需要新主要角色”处停下
        let unknown_cast: Vec<String> = beat
            .cast
            .iter()
            .filter(|id| !state.entities.iter().any(|e| &e.id == *id))
            .cloned()
            .collect();
        if opts.autonomy == Autonomy::Semi && !unknown_cast.is_empty() {
            let reason = format!("节拍需要尚未登场的角色：{}", unknown_cast.join("、"));
            deps.sink.emit(EngineEvent::Paused {
                reason: reason.clone(),
                chapter: chapter_idx,
            });
            return Ok(RunReport {
                chapters: created,
                cost_cny: ticker.cost,
                issues: issue_total,
                paused: Some(reason),
            });
        }

        // Actor：互相隔离，只给各自的角色卡与公开事件
        deps.sink.emit(EngineEvent::Progress {
            stage: "actors".into(),
            progress: 0.2,
            message: format!("{} 个角色各自行动", beat.cast.len()),
            cost_cny: ticker.cost,
        });
        let cast: Vec<String> = if beat.cast.is_empty() {
            state
                .entities
                .iter()
                .filter(|e| e.kind == wl_core::EntityKind::Character)
                .take(2)
                .map(|e| e.id.clone())
                .collect()
        } else {
            beat.cast
                .iter()
                .filter(|id| state.entities.iter().any(|e| &e.id == *id))
                .cloned()
                .collect()
        };
        let public_events = vec![format!("上一拍结束于：{}", beat.conflict)];
        let futures = cast
            .iter()
            .map(|id| wl_agents::actor(&ticker.ctx, &state, id, &beat, &public_events));
        let results = futures::future::join_all(futures).await;
        // 任一 Actor 失败即整章失败：角色意图缺失会让 Arbiter 凭空编人，
        // 宁可这一拍重试，也不要写出一章“少了一个人”的正文。
        let mut intents: Vec<wl_agents::ActorOutput> = Vec::with_capacity(results.len());
        for r in results {
            intents.push(r?);
        }
        ticker.flush();

        // 骰子：Rust 先掷
        let dice: Vec<DiceRoll> = intents
            .iter()
            .map(|i| {
                let check = format!(
                    "{}→{}",
                    i.intent.action.chars().take(12).collect::<String>(),
                    i.intent.target
                );
                let r = roll(opts.seed, chapter_idx, &check);
                DiceRoll {
                    check,
                    roll: r,
                    dc: 55,
                    result: if r >= 55 {
                        "success".into()
                    } else {
                        "fail".into()
                    },
                }
            })
            .collect();

        deps.sink.emit(EngineEvent::Progress {
            stage: "arbiter".into(),
            progress: 0.35,
            message: "裁决冲突".into(),
            cost_cny: ticker.cost,
        });
        let arbiter: ArbiterOutput =
            wl_agents::arbiter(&ticker.ctx, &beat, &intents, &dice).await?;
        ticker.flush();

        // 上下文装配
        let query = format!("{} {} {}", beat.chapter_goal, beat.conflict, cast.join(" "));
        let style_sample = style_sample(deps.db, &opts.world_id)?;
        let ctx_bundle = build_context(&ContextRequest {
            world: &world,
            state: &state,
            chapter: chapter_idx,
            query: &query,
            cast: &cast,
            style_sample: &style_sample,
            recent: 3,
            settings_budget: 8000,
            memory_budget: 5000,
        });

        deps.sink.emit(EngineEvent::Progress {
            stage: "writer".into(),
            progress: 0.5,
            message: "落笔".into(),
            cost_cny: ticker.cost,
        });
        let mut constraints: Vec<String> = Vec::new();
        let mut draft: WriterOutput = wl_agents::writer(
            &ticker.ctx,
            &beat,
            &arbiter.outcome,
            &format!("{}\n\n{}", ctx_bundle.settings_text, ctx_bundle.memory_text),
            &style_sample,
            opts.target_words,
            &constraints,
        )
        .await?;
        ticker.flush();

        let chapter_id = format!("ch_{}_{:03}", opts.world_id, chapter_idx);
        ticker.set_chapter(chapter_idx, &chapter_id);
        let mut rewrites = 0u32;
        let mut report;

        loop {
            let prior = deps.db.issues_for_chapter(&chapter_id).unwrap_or_default();
            let lint = wl_text::LintConfig {
                target_words: opts.target_words as usize,
                ..Default::default()
            };
            let audit_req = AuditRequest {
                world_id: opts.world_id.clone(),
                chapter_id: chapter_id.clone(),
                chapter_idx,
                text: &draft.chapter.body_md,
                state: &state,
                prior_issues: &prior,
                lint: &lint,
            };
            deps.sink.emit(EngineEvent::Progress {
                stage: "audit".into(),
                progress: 0.65,
                message: "稽核与评审并行".into(),
                cost_cny: ticker.cost,
            });
            let (audit_res, critic_res) = tokio::join!(
                wl_agents::audit(&ticker.ctx, audit_req),
                wl_agents::critic(&ticker.ctx, &draft.chapter.body_md)
            );
            report = audit_res?;
            namespace_issues(&chapter_id, &mut report.issues);
            let _critic = critic_res?;
            ticker.flush();

            let blockers: Vec<&Issue> = report
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Blocker)
                .collect();
            if blockers.is_empty() || rewrites >= opts.rewrite_limit {
                break;
            }
            rewrites += 1;
            constraints = blockers
                .iter()
                .map(|i| format!("必须修复：{}。建议：{}", i.explanation, i.suggested_fix))
                .collect();
            deps.sink.emit(EngineEvent::Progress {
                stage: "rewrite".into(),
                progress: 0.7,
                message: format!("阻断项 {} 条，第 {} 次重写", blockers.len(), rewrites),
                cost_cny: ticker.cost,
            });
            draft = wl_agents::writer(
                &ticker.ctx,
                &beat,
                &arbiter.outcome,
                &format!("{}\n\n{}", ctx_bundle.settings_text, ctx_bundle.memory_text),
                &style_sample,
                opts.target_words,
                &constraints,
            )
            .await?;
            ticker.flush();
        }

        deps.sink.emit(EngineEvent::Progress {
            stage: "archivist".into(),
            progress: 0.82,
            message: "抽取事实、更新伏笔".into(),
            cost_cny: ticker.cost,
        });
        let archived =
            wl_agents::archivist(&ticker.ctx, &draft.chapter.body_md, chapter_idx, &state).await?;
        ticker.flush();
        let (delta, dropped) = crate::map::sanitize(
            to_delta(archived.delta, &opts.world_id, chapter_idx),
            &state,
        );
        for d in dropped {
            deps.sink.emit(EngineEvent::Log {
                agent: "archivist".into(),
                action: format!("丢弃无效引用：{d}"),
                tokens: 0,
                ms: 0,
            });
        }
        state = wl_core::apply_delta(&state, &delta)?;

        // 落库：章节、状态、快照、问题、运行记录
        let words = wl_ingest::count_words_zh(&draft.chapter.body_md) as i32;
        let hash = blake3::hash(draft.chapter.body_md.as_bytes())
            .to_hex()
            .to_string();
        let chapter = Chapter {
            id: chapter_id.clone(),
            world_id: opts.world_id.clone(),
            idx: chapter_idx,
            title: draft.chapter.title.clone(),
            outline: json!(beat),
            body_md: draft.chapter.body_md.clone(),
            word_count: words,
            content_hash: hash,
            status: ChapterStatus::Final,
            origin: Origin::Generated,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        deps.db.insert_chapter(&chapter)?;
        deps.db.save_state(&state)?;
        deps.db.save_snapshot(&wl_core::make_snapshot(&state))?;
        deps.db
            .replace_issues_for_chapter(&chapter_id, &report.issues)?;
        issue_total += report.issues.len();

        let blocker = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Blocker)
            .count();
        let major = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Major)
            .count();
        let minor = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Minor)
            .count();
        let pending = report
            .issues
            .iter()
            .filter(|i| i.severity == Severity::Pending)
            .count();
        deps.sink.emit(EngineEvent::IssuesFound {
            chapter_id: chapter_id.clone(),
            blocker,
            major,
            minor,
            pending,
        });
        created.push(chapter_idx);
        deps.sink.emit(EngineEvent::ChapterCreated {
            chapter_id,
            idx: chapter_idx,
        });

        if opts.autonomy == Autonomy::Confirm {
            let reason = "逐章确认：等待人工批准".to_string();
            deps.sink.emit(EngineEvent::Paused {
                reason: reason.clone(),
                chapter: chapter_idx,
            });
            return Ok(RunReport {
                chapters: created,
                cost_cny: ticker.cost,
                issues: issue_total,
                paused: Some(reason),
            });
        }
    }

    deps.sink.emit(EngineEvent::Done {
        chapters: created.len() as u32,
        cost_cny: ticker.cost,
    });
    Ok(RunReport {
        chapters: created,
        cost_cny: ticker.cost,
        issues: issue_total,
        paused: None,
    })
}

fn style_sample(db: &Db, world_id: &str) -> Result<String, EngineError> {
    let chapters = db.list_chapters(world_id)?;
    let mut sample = String::new();
    for ch in chapters.iter().rev().take(2).rev() {
        let take = ch.body_md.chars().take(900).collect::<String>();
        sample.push_str(&take);
        sample.push_str("\n\n");
    }
    Ok(sample)
}

/// 稽核最后一章（不生成新内容），供 CLI 与“全量体检”用。
pub async fn audit_latest(
    db: &Db,
    provider: &dyn LlmProvider,
    model: &str,
    world_id: &str,
) -> Result<AuditReportLite, EngineError> {
    let state = db.load_state(world_id)?;
    let metas = db.list_chapter_metas(world_id)?;
    let Some(last) = metas.iter().max_by_key(|c| c.idx) else {
        return Ok(AuditReportLite::default());
    };
    let chapter = db
        .get_chapter(&last.id)?
        .ok_or_else(|| EngineError::WorldNotFound(world_id.into()))?;
    let prior = db.issues_for_chapter(&chapter.id).unwrap_or_default();
    let mut ctx = AgentCtx::new(provider, model);
    ctx.temperature = 0.2;
    let lint = wl_text::LintConfig::default();
    let report = wl_agents::audit(
        &ctx,
        AuditRequest {
            world_id: world_id.to_string(),
            chapter_id: chapter.id.clone(),
            chapter_idx: chapter.idx,
            text: &chapter.body_md,
            state: &state,
            prior_issues: &prior,
            lint: &lint,
        },
    )
    .await?;
    let mut report = report;
    namespace_issues(&chapter.id, &mut report.issues);
    db.replace_issues_for_chapter(&chapter.id, &report.issues)?;
    Ok(AuditReportLite::from_report(&report))
}

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct AuditReportLite {
    pub issues: Vec<Issue>,
    pub blocker: usize,
    pub major: usize,
    pub minor: usize,
    pub pending: usize,
    pub dropped_citations: usize,
}

impl AuditReportLite {
    pub fn from_report(r: &wl_agents::AuditReport) -> Self {
        Self {
            issues: r.issues.clone(),
            blocker: r
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Blocker)
                .count(),
            major: r
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Major)
                .count(),
            minor: r
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Minor)
                .count(),
            pending: r
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Pending)
                .count(),
            dropped_citations: r.stats.dropped_citations,
        }
    }
}
