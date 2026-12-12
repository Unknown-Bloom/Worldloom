//! 一拍（tick）调度。
//!
//! 顺序见 `docs/ENGINE_SPEC.md` §1。两条不可协商：
//! 1. 骰子必须在调用 Arbiter 之前由 Rust 掷出，模型只在既定结果内叙述；
//! 2. Judge 是纯 Rust 四道门，模型不参与定案。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;
use wl_agents::{AgentCtx, ArbiterOutput, AuditRequest, DiceRoll, WriterOutput};
use wl_core::{Chapter, ChapterStatus, EntryMode, Issue, Origin, Severity, World, WorldState};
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
    #[error("对象不存在：{0}")]
    NotFound(String),
    #[error("已取消")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Autonomy {
    Confirm,
    Semi,
    Auto,
}

/// 生成链路的可调上限。
///
/// 默认值与旧行为一致；设置页把「不差钱」的选项交给用户，而不是写死在代码里。
#[derive(Debug, Clone, Copy)]
pub struct EngineLimits {
    /// 单次 Agent 输出的 token 上限。
    pub max_output_tokens: u32,
    /// 结构化输出自愈次数。
    pub max_repairs: u32,
    /// 截断后允许抬到的 token 上限。
    pub max_tokens_ceiling: u32,
    /// 一次设定扩充最多几个新实体。
    pub max_entities_per_expand: usize,
    /// 上下文带最近几章摘要。
    pub context_recent: usize,
    /// 设定上下文最多多少字。
    pub context_settings: usize,
    /// 记忆上下文最多多少字。
    pub context_memory: usize,
    /// 检索候选实体数。
    pub context_search_hits: usize,
    /// 最终注入的实体数。
    pub context_entities: usize,
    /// 注入的未收伏笔数。
    pub context_hooks: usize,
}

impl Default for EngineLimits {
    fn default() -> Self {
        Self {
            max_output_tokens: 8192,
            max_repairs: 2,
            max_tokens_ceiling: 16_384,
            max_entities_per_expand: 6,
            context_recent: 3,
            context_settings: 8000,
            context_memory: 5000,
            context_search_hits: 16,
            context_entities: 14,
            context_hooks: 8,
        }
    }
}

impl EngineLimits {
    /// 应用到 Agent 上下文（输出预算、自愈次数、截断上限）。
    pub fn apply(&self, ctx: &mut wl_agents::AgentCtx<'_>) {
        ctx.max_tokens = self.max_output_tokens.max(1);
        ctx.max_repairs = self.max_repairs;
        ctx.max_tokens_ceiling = self.max_tokens_ceiling;
    }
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
    /// 协作完成后是否让产品经理做最后一道产品终审。
    pub producer_review: bool,
    /// 输出、自愈、上下文等上限。
    pub limits: EngineLimits,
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
    /// 每个 Agent 的思考强度与自定义提示词；空表即全部用内置默认。
    pub agents: wl_agents::AgentProfiles,
    pub sink: Arc<dyn EventSink>,
    /// 流式思考观察者；`None` 时不产生 Thought 事件。
    pub observer: Option<Arc<dyn wl_agents::AgentObserver>>,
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
    fn new(deps: &'a EngineDeps<'b>, world_id: String, limits: EngineLimits) -> Self {
        let mut ctx = AgentCtx::new(deps.provider, deps.model).with_profiles(deps.agents.clone());
        if let Some(observer) = &deps.observer {
            ctx = ctx.with_observer(observer.clone());
        }
        ctx.temperature = deps.temperature;
        limits.apply(&mut ctx);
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
        if let Some(observer) = &self.ctx.observer {
            observer.flush();
        }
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

    /// 把这一拍的节拍记进 `worlds.config.last_beat`。
    ///
    /// 一拍可能在闸门、预算或错误处停下，此时还没有章节可以反推节拍；
    /// 不落库的话控制台会一直显示「Showrunner 尚未运行」，与日志里的「完成」自相矛盾。
    fn remember_beat(&self, beat: &wl_agents::Beat) {
        let Ok(Some(mut world)) = self.deps.db.get_world(&self.world_id) else {
            return;
        };
        if !world.config.is_object() {
            world.config = json!({});
        }
        match serde_json::to_value(beat) {
            Ok(value) => world.config["last_beat"] = value,
            Err(err) => {
                tracing::warn!("节拍序列化失败：{err}");
                return;
            }
        }
        if let Err(err) = self
            .deps
            .db
            .update_world_config(&self.world_id, &world.config)
        {
            tracing::warn!("节拍落库失败：{err}");
        }
    }
}

/// 从零开始的世界还没有骨架：先让 Architect 造世界。
///
/// 这一步以前只存在于测试里（`architect` 在生产代码里从未被调用），于是新建世界
/// 的第一次「开始」必然在 Showrunner 之后撞上「需要尚未登场的角色」而暂停 ——
/// 用户看到的是「Agent 跑完却什么都没发生」。
async fn seed_scratch_world(
    ticker: &mut Ticker<'_, '_>,
    state: &mut WorldState,
    world: &World,
    guidance: &str,
) -> Result<(), EngineError> {
    if !state.entities.is_empty() || world.entry_mode != EntryMode::Scratch {
        return Ok(());
    }
    ticker.deps.sink.emit(EngineEvent::Progress {
        stage: "architect".into(),
        progress: 0.02,
        message: "从一句设定长出世界骨架".into(),
        cost_cny: ticker.cost,
    });
    let premise = if world.premise.trim().is_empty() {
        guidance
    } else {
        world.premise.as_str()
    };
    let out = wl_agents::architect(&ticker.ctx, premise, &world.genre, &world.tone).await?;
    ticker.flush();

    let extract = architect_as_import(&out);
    let seeded =
        wl_agents::build_baseline_scoped(world, &extract, None, wl_core::Origin::Generated)?;
    ticker.deps.db.save_state(&seeded)?;
    let (entities, facts, hooks) = (
        seeded.entities.len(),
        seeded.facts.len(),
        seeded.hooks.len(),
    );
    *state = seeded;

    ticker.deps.sink.emit(EngineEvent::Progress {
        stage: "architect".into(),
        progress: 0.08,
        message: format!("世界成形：{entities} 个实体、{facts} 条事实、{hooks} 个伏笔"),
        cost_cny: ticker.cost,
    });
    Ok(())
}

/// `ArchitectOutput` 与导入抽取的形状基本一致，转换后复用同一条基线落库路径。
fn architect_as_import(out: &wl_agents::ArchitectOutput) -> wl_agents::ImportOutput {
    wl_agents::ImportOutput {
        entities: out.entities.clone(),
        facts: out
            .facts
            .iter()
            .map(|f| wl_agents::ImportFact {
                subject: f.subject.clone(),
                predicate: f.predicate.clone(),
                object: f.object.clone(),
                chapter: 0,
                fact_type: f.fact_type.clone(),
                confidence: 1.0,
            })
            .collect(),
        relations: out.relations.clone(),
        hooks: out
            .hooks
            .iter()
            .map(|h| wl_agents::ImportHook {
                title: h.title.clone(),
                kind: h.kind.clone(),
                start_chapter: 0,
                expected_payoff: h.expected_payoff.clone(),
            })
            .collect(),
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
    let mut ticker = Ticker::new(&deps, opts.world_id.clone(), opts.limits).with_budget(opts.budget_cny);
    // 从零开始的世界：第一次跑之前先把骨架造出来。
    seed_scratch_world(&mut ticker, &mut state, &world, &opts.guidance).await?;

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
        // 先落库：下面任何一步停下，控制台都能看到这一拍要写什么。
        ticker.remember_beat(&beat);

        // 自治闸门：半自动在“需要新主要角色”处停下
        let unknown_cast: Vec<String> = beat
            .cast
            .iter()
            .filter(|id| !state.entities.iter().any(|e| &e.id == *id))
            .cloned()
            .collect();
        if !unknown_cast.is_empty() && opts.autonomy != Autonomy::Auto {
            let known: Vec<&str> = state
                .entities
                .iter()
                .map(|e| e.name.as_str())
                .take(6)
                .collect();
            let reason = format!(
                "节拍需要尚未登场的角色：{}。世界现有：{}。\
                 把自治档调到「全自动」会让 Showrunner 换用已有角色继续写；\
                 也可以先在「世界」页补齐角色。",
                unknown_cast.join("、"),
                if known.is_empty() {
                    "（空）".to_string()
                } else {
                    known.join("、")
                }
            );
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
        // 全自动：节拍提到的陌生角色直接忽略，不阻断这一拍。
        let beat = if unknown_cast.is_empty() {
            beat
        } else {
            let mut trimmed = beat;
            trimmed.cast.retain(|id| !unknown_cast.contains(id));
            trimmed
        };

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
            recent: opts.limits.context_recent,
            settings_budget: opts.limits.context_settings,
            memory_budget: opts.limits.context_memory,
            search_hits: opts.limits.context_search_hits,
            entities: opts.limits.context_entities,
            hooks: opts.limits.context_hooks,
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
        // 字数不足只补写一次，避免为了凑字数反复重写把成本翻倍。
        let mut length_retried = false;
        let mut report;
        let mut critic_report: Option<wl_agents::CriticOutput> = None;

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
            // Critic 只服务产品经理终审。终审关掉时不必让整章再多跑一个模型。
            if opts.producer_review {
                let (audit_res, critic_res) = tokio::join!(
                    wl_agents::audit(&ticker.ctx, audit_req),
                    wl_agents::critic(&ticker.ctx, &draft.chapter.body_md)
                );
                report = audit_res?;
                critic_report = Some(critic_res?);
            } else {
                report = wl_agents::audit(&ticker.ctx, audit_req).await?;
            }
            namespace_issues(&chapter_id, &mut report.issues);
            ticker.flush();

            let blockers: Vec<&Issue> = report
                .issues
                .iter()
                .filter(|i| i.severity == Severity::Blocker)
                .collect();
            let words = wl_ingest::count_words_zh(&draft.chapter.body_md);
            let floor = (opts.target_words as f32 * 0.85).round() as usize;
            let too_short = opts.target_words > 0 && words < floor;
            let need_length_fix = too_short && !length_retried;
            if (blockers.is_empty() && !need_length_fix) || rewrites >= opts.rewrite_limit {
                break;
            }
            rewrites += 1;
            if need_length_fix {
                length_retried = true;
            }
            constraints = blockers
                .iter()
                .map(|i| format!("必须修复：{}。建议：{}", i.explanation, i.suggested_fix))
                .collect();
            if too_short {
                constraints.push(format!(
                    "当前正文只有 {words} 字，低于目标 {} 字的下限（{floor} 字）。\
                     不要改变情节走向，扩写已有场景：补足地点、动作、对话、感官细节与人物反应；\
                     至少写到 {floor} 字，不要用概述跳时间，也不要新增未经裁定的大转折。",
                    opts.target_words
                ));
            }
            deps.sink.emit(EngineEvent::Progress {
                stage: "rewrite".into(),
                progress: 0.7,
                message: if blockers.is_empty() {
                    format!("正文 {words} 字偏短，补写到 {floor} 字")
                } else {
                    format!("阻断项 {} 条，第 {} 次重写", blockers.len(), rewrites)
                },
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

        // 产品经理终审：协作完成后、落库前的最后一道产品防线。
        // 它不参与前面的讨论，只看成品与证据，避免 Agent 们互相说服后一起跑偏。
        if opts.producer_review {
            deps.sink.emit(EngineEvent::Progress {
                stage: "producer".into(),
                progress: 0.78,
                message: "产品经理终审".into(),
                cost_cny: ticker.cost,
            });
            let critic_report = critic_report
                .as_ref()
                .expect("producer_review 开启时每轮都会跑 Critic");
            let review = wl_agents::producer_review(
                &ticker.ctx,
                &world,
                &state,
                &beat,
                &draft.chapter.body_md,
                &report.issues,
                critic_report,
                &opts.guidance,
            )
            .await?;
            ticker.flush();
            let verdict = review.verdict.trim().to_ascii_lowercase();
            deps.sink.emit(EngineEvent::Log {
                agent: "producer".into(),
                action: format!(
                    "终审{}：{}",
                    if verdict.is_empty() {
                        "未表态"
                    } else {
                        verdict.as_str()
                    },
                    if review.reason.trim().is_empty() {
                        "（无说明）"
                    } else {
                        review.reason.trim()
                    }
                ),
                tokens: 0,
                ms: 0,
            });

            match verdict.as_str() {
                "block" => {
                    let reason = format!(
                        "产品经理终审未通过：{}",
                        if review.reason.trim().is_empty() {
                            "方向或设定不符合要求"
                        } else {
                            review.reason.trim()
                        }
                    );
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
                "revise" => {
                    let mut constraints: Vec<String> = review
                        .constraints
                        .iter()
                        .map(|item| item.trim().to_string())
                        .filter(|item| !item.is_empty())
                        .take(3)
                        .collect();
                    if constraints.is_empty() {
                        constraints.push(format!("产品终审要求修改：{}", review.reason.trim()));
                    }
                    constraints.push(
                        "只修产品终审指出的问题，不要新增未经裁定的剧情或改动世界铁律。".into(),
                    );
                    let review_words = wl_ingest::count_words_zh(&draft.chapter.body_md);
                    let review_floor = (opts.target_words as f32 * 0.85).round() as usize;
                    if opts.target_words > 0 && review_words < review_floor {
                        constraints.push(format!(
                            "正文当前 {review_words} 字，重写时至少写到 {review_floor} 字；\
                             只扩写细节与场景，不改变情节走向。"
                        ));
                    }
                    deps.sink.emit(EngineEvent::Progress {
                        stage: "rewrite".into(),
                        progress: 0.79,
                        message: "终审退回，按产品约束重写".into(),
                        cost_cny: ticker.cost,
                    });
                    let revised = wl_agents::writer(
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

                    let prior = deps.db.issues_for_chapter(&chapter_id).unwrap_or_default();
                    let lint = wl_text::LintConfig {
                        target_words: opts.target_words as usize,
                        ..Default::default()
                    };
                    let mut revised_report = wl_agents::audit(
                        &ticker.ctx,
                        AuditRequest {
                            world_id: opts.world_id.clone(),
                            chapter_id: chapter_id.clone(),
                            chapter_idx,
                            text: &revised.chapter.body_md,
                            state: &state,
                            prior_issues: &prior,
                            lint: &lint,
                        },
                    )
                    .await?;
                    namespace_issues(&chapter_id, &mut revised_report.issues);
                    ticker.flush();

                    let blockers = revised_report
                        .issues
                        .iter()
                        .filter(|issue| issue.severity == Severity::Blocker)
                        .count();
                    if blockers > 0 {
                        let reason = format!(
                            "产品经理终审退回后重写仍有 {blockers} 条阻断项，未落库"
                        );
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
                    draft = revised;
                    report = revised_report;
                    deps.sink.emit(EngineEvent::Log {
                        agent: "producer".into(),
                        action: "终审退回后重写通过".into(),
                        tokens: 0,
                        ms: 0,
                    });
                }
                _ => {}
            }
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
