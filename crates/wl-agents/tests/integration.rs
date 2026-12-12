//! 端到端集成测试：全部用 [`MockProvider`] + [`mock_fixtures`]，**不联网**。
//!
//! 覆盖：architect→id 映射、build_baseline、archivist 连续 3 章 apply、四层 audit、
//! 回归审查、reconcile、token 归因、空输入不 panic、引文伪造丢弃。

use serde_json::Value;
use std::collections::HashMap;

use wl_agents::*;
use wl_core::{
    apply_delta, Entity, EntityKind, EntityStatus, Hook, HookStatus, Issue, IssueStatus, Origin,
    Severity, World, WorldState,
};
use wl_llm::{MockConfig, MockProvider};
use wl_text::LintConfig;

fn provider_with(mut fixtures: HashMap<String, Vec<String>>) -> MockProvider {
    // 确保每个 task 都有 fixture：直接复用 mock_fixtures 兜底。
    for (k, v) in mock_fixtures() {
        fixtures.entry(k).or_insert(v);
    }
    MockProvider::new(MockConfig {
        seed: 0,
        latency_ms: 0,
        fixtures,
    })
}

fn empty_world(id: &str) -> World {
    World {
        id: id.into(),
        title: "测试世界".into(),
        premise: "一句设定".into(),
        genre: "奇幻".into(),
        tags: vec!["奇幻".into()],
        tone: "冷峻".into(),
        entry_mode: wl_core::EntryMode::Scratch,
        canon_rules: vec![],
        config: serde_json::json!({}),
        created_at: "2026-01-01T00:00:00Z".into(),
    }
}

#[tokio::test]
async fn architect_roundtrip_and_id_mapping() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let out = architect(&ctx, "记忆交易的城市", "奇幻", "冷峻")
        .await
        .unwrap();
    assert_eq!(out.world_title, "记忆之城");

    let ids = resolve_architect_ids(&out).unwrap();
    assert_eq!(ids.id_for("linzhao"), Some("char_linzhao"));
    assert_eq!(ids.id_for("blackmarket"), Some("loc_blackmarket"));
    assert_eq!(ids.id_for("copper_coin"), Some("item_copper_coin"));
}

#[tokio::test]
async fn architect_missing_reference_is_error() {
    let bad = r#"{"world_title":"t","logline":"l",
        "entities":[{"key":"a","kind":"character","name":"甲"}],
        "relations":[{"src":"a","dst":"ghost","kind":"rival"}],
        "facts":[],"hooks":[]}"#;
    let mut fixtures = HashMap::new();
    fixtures.insert("architect".to_string(), vec![bad.to_string()]);
    let provider = provider_with(fixtures);
    let ctx = AgentCtx::new(&provider, "mock");
    let err = architect(&ctx, "x", "y", "z").await.unwrap_err();
    assert!(matches!(err, AgentError::MissingEntity(_)), "got {err:?}");
}

#[tokio::test]
async fn extract_then_build_baseline_passes_finalize() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let chapters = vec![
        (1, "第一章正文".to_string()),
        (2, "第二章正文".to_string()),
        (3, "第三章正文".to_string()),
    ];
    let extract = extract_batch(&ctx, &chapters, Some("设定：林昭 27 岁"))
        .await
        .unwrap();
    assert!(!extract.entities.is_empty());

    let world = empty_world("w1");
    let state = build_baseline(&world, &extract).unwrap();
    // 章号取 max(事实章, 伏笔起始章) = 3
    assert_eq!(state.last_applied_chapter, 3);
    // 实体全部 imported / active
    assert!(state.entities.iter().all(|e| e.origin == Origin::Imported));
    assert!(state
        .entities
        .iter()
        .all(|e| e.status == EntityStatus::Active));
    // canon 事实 locked，derived 不 locked
    let age = state
        .facts
        .iter()
        .find(|f| f.predicate == "年龄")
        .expect("应有年龄事实");
    assert!(age.locked);
    assert_eq!(age.fact_type, wl_core::FactType::Canon);
    let hair = state
        .facts
        .iter()
        .find(|f| f.predicate == "发色")
        .expect("应有发色事实");
    assert!(!hair.locked);
    // 基线必须过 finalize（build_baseline 内部已调用，这里再校验一次不 panic）
    assert!(wl_core::finalize(state.clone()).is_ok());
}

#[tokio::test]
async fn archivist_applies_three_consecutive_chapters() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");

    let arch_raw = mock_fixtures();
    let arch: ArchitectOutput = serde_json::from_str(&arch_raw["architect"][0]).unwrap();
    let (entities, _, _) = resolve_seed_entities("w1", &arch.entities, Origin::Generated);
    let mut state = WorldState::empty("w1");
    state.entities = entities;

    for ch in 1..=3 {
        let delta = archivist_delta(&ctx, "本章正文", ch, &state).await.unwrap();
        assert_eq!(delta.chapter, ch);
        state = apply_delta(&state, &delta).unwrap_or_else(|e| panic!("第{ch}章 apply 失败: {e}"));
        assert_eq!(state.last_applied_chapter, ch);
    }
    let hook = state
        .hooks
        .iter()
        .find(|h| h.id == "hook_name_search")
        .expect("应有名字伏笔");
    assert_eq!(hook.status, HookStatus::Resolved);
}

#[tokio::test]
async fn audit_runs_all_layers_and_regression() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");

    // 状态：一个已死角色 + 一条严重超期伏笔。
    let mut state = WorldState::empty("w1");
    state.entities.push(Entity {
        id: "char_moyu".into(),
        world_id: "w1".into(),
        kind: EntityKind::Character,
        name: "墨雨".into(),
        aliases: vec![],
        one_liner: String::new(),
        sheet: serde_json::json!({}),
        origin: Origin::Generated,
        status: EntityStatus::Dead,
        first_appearance_chapter: Some(1),
        updated_at: String::new(),
    });
    state.hooks.push(Hook {
        id: "hook_old".into(),
        world_id: "w1".into(),
        title: "旧伏笔".into(),
        kind: "mystery".into(),
        status: HookStatus::Open,
        start_chapter: 1,
        last_advanced_chapter: 1,
        expected_payoff: String::new(),
        notes: String::new(),
        depends_on: vec![],
        pays_off_in_arc: None,
    });

    // 第 2 行含已死角色 + 3 次疲劳词（>阈值 2）。
    let text = "夜色沉下来，街市空了。\n墨雨站在门口，嘴角勾起，又嘴角勾起，最后嘴角勾起。";

    let prior = vec![Issue {
        id: "prev".into(),
        world_id: "w1".into(),
        chapter_id: Some("ch9".into()),
        code: "timeline_gap".into(),
        issue_type: "timeline".into(),
        severity: Severity::Major,
        confidence: 0.8,
        evidence: vec![],
        conflicting_fact_ids: vec![],
        explanation: "上章的时间线问题".into(),
        suggested_fix: String::new(),
        user_note: String::new(),
        status: IssueStatus::Open,
        layer: wl_core::AuditLayer::L2,
        created_at: String::new(),
    }];

    let report = audit(
        &ctx,
        AuditRequest {
            world_id: "w1".into(),
            chapter_id: "ch10".into(),
            chapter_idx: 10,
            text,
            state: &state,
            prior_issues: &prior,
            lint: &LintConfig::default(),
        },
    )
    .await
    .unwrap();

    let codes: Vec<&str> = report.issues.iter().map(|i| i.code.as_str()).collect();
    assert!(
        codes.contains(&"l0.fatigue_word"),
        "应抓到疲劳词: {codes:?}"
    );
    assert!(
        codes.contains(&"l1.dead_character"),
        "应抓到已死角色: {codes:?}"
    );
    assert!(
        codes.contains(&"l1.hook_overdue"),
        "应抓到超期伏笔: {codes:?}"
    );
    assert!(
        codes.contains(&"l2.regression_missing"),
        "应追加回归缺失: {codes:?}"
    );
    assert!(report.stats.l0 >= 1);
    assert!(report.stats.l1 >= 2);
    assert_eq!(report.stats.l2, 1);
    assert!(report.stats.pending >= 1);
    // auditor fixture 的引文指向第 2 行，合法，不应被丢弃
    assert_eq!(report.stats.dropped_citations, 0);
}

#[tokio::test]
async fn audit_on_empty_text_drops_citation_without_panic() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let state = WorldState::empty("w1");
    let report = audit(
        &ctx,
        AuditRequest {
            world_id: "w1".into(),
            chapter_id: "ch1".into(),
            chapter_idx: 1,
            text: "",
            state: &state,
            prior_issues: &[],
            lint: &LintConfig::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(report.stats.dropped_citations, 1);
}

#[tokio::test]
async fn reconcile_roundtrip() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let extract = extract_batch(&ctx, &[(1, "正文".to_string())], None)
        .await
        .unwrap();
    let rec = reconcile(&ctx, &extract, "设定：林昭 24 岁").await.unwrap();
    assert_eq!(rec.conflicts.len(), 1);
    assert_eq!(rec.conflicts[0].field, "年龄");
    assert_eq!(rec.duplicates.len(), 1);
    assert_eq!(rec.missing.len(), 1);
}

#[tokio::test]
async fn take_traces_accumulates_tokens() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let _ = architect(&ctx, "a", "b", "c").await.unwrap();
    let _ = architect(&ctx, "d", "e", "f").await.unwrap();

    let traces = ctx.traces();
    assert_eq!(traces.len(), 2);
    assert!(traces.iter().all(|t| t.task == "architect"));
    assert!(traces
        .iter()
        .all(|t| t.prompt_tokens > 0 && t.completion_tokens > 0));

    let taken = ctx.take_traces();
    assert_eq!(taken.len(), 2);
    assert!(ctx.traces().is_empty(), "take 后应清空");
}

#[test]
fn empty_inputs_do_not_panic() {
    assert_eq!(line_number(""), "");
    assert!(batch_chapters(&[], 3, 1).is_empty());
}

#[test]
fn all_fixtures_are_valid_json_objects() {
    for (task, list) in mock_fixtures() {
        for raw in list {
            let v: Value = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("{task} fixture 非 JSON: {e}"));
            assert!(v.is_object(), "{task} fixture 不是对象");
        }
    }
}

#[tokio::test]
async fn chapter_split_runs_tool_loop_and_finishes() {
    let provider = provider_with(HashMap::new());
    let ctx = AgentCtx::new(&provider, "mock");
    let text = "《书名》\n目录\n第一章程 —— 理想\n正文一\n第二章程 —— 门\n正文二\n";
    let out = split_chapters(&ctx, "book.txt", text, None)
        .await
        .expect("Mock 应通过 finish 动作结束工具循环");
    assert!(!out.chapters.is_empty(), "应返回至少一个导入单元");
    assert!(out.chapters[0].start_line >= 1);
}

#[tokio::test]
async fn chapter_split_can_read_before_finishing() {    let mut fixtures = HashMap::new();
    fixtures.insert(
        "chapter_split".to_string(),
        vec![
            r#"{"thought":"先看开头","action":"read_lines","args":{"start":1,"end":3}}"#.to_string(),
            r#"{"thought":"结构清楚了","action":"finish","args":{"chapters":[{"title":"第一章程","start_line":3,"level":1}],"notes":"按章程"}}"#.to_string(),
        ],
    );
    let provider = MockProvider::new(MockConfig {
        seed: 0,
        latency_ms: 0,
        fixtures,
    });
    let ctx = AgentCtx::new(&provider, "mock");
    let text = "书名\n目录\n第一章程\n正文\n第二章程\n正文";
    let out = split_chapters(&ctx, "book.txt", text, None)
        .await
        .expect("read_lines 后应能继续 finish");
    assert_eq!(out.chapters.len(), 1);
    assert_eq!(out.chapters[0].start_line, 3);
    assert_eq!(ctx.traces().len(), 2, "两轮调用都要留下 trace");
}

/// dsh 式缓存的核心：下一批请求必须以上一批请求为字节级前缀。
#[tokio::test]
async fn extract_transcript_is_append_only_for_prefix_cache() {
    struct Recording {
        calls: std::sync::Mutex<Vec<Vec<wl_llm::Message>>>,
    }

    #[async_trait::async_trait]
    impl wl_llm::LlmProvider for Recording {
        fn name(&self) -> &str {
            "recording"
        }
        fn capabilities(&self) -> wl_llm::Capabilities {
            wl_llm::Capabilities {
                json_schema: false,
                streaming: false,
                max_context: 128_000,
            }
        }
        async fn complete(
            &self,
            req: wl_llm::CompletionRequest,
        ) -> Result<wl_llm::CompletionResponse, wl_llm::LlmError> {
            self.calls
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(req.messages.clone());
            Ok(wl_llm::CompletionResponse {
                text: r#"{"entities":[],"facts":[],"relations":[],"hooks":[]}"#.into(),
                model: "recording".into(),
                usage: wl_llm::Usage {
                    prompt_tokens: 10,
                    completion_tokens: 5,
                },
                finish_reason: Some("stop".into()),
                reasoning: Some("thinking".into()),
                cache_hit_tokens: 0,
                cache_miss_tokens: 0,
                latency_ms: 1,
            })
        }
    }

    let provider = Recording {
        calls: std::sync::Mutex::new(Vec::new()),
    };
    let ctx = AgentCtx::new(&provider, "recording");
    let mut transcript = ExtractTranscript::new("设定 canon", DEFAULT_TRANSCRIPT_CHARS);
    extract_batch_in_session(&ctx, &mut transcript, &[(1, "第一段".into())])
        .await
        .unwrap();
    extract_batch_in_session(&ctx, &mut transcript, &[(2, "第二段".into())])
        .await
        .unwrap();

    let calls = provider
        .calls
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    assert_eq!(calls.len(), 2);
    let first = &calls[0];
    let second = &calls[1];
    assert_eq!(
        &second[..first.len()],
        &first[..],
        "第二批请求必须以第一批为前缀"
    );
    assert_eq!(second[first.len()].role, wl_llm::Role::Assistant);
    assert!(second
        .last()
        .is_some_and(|m| m.content.contains("第二段")));
    assert_eq!(transcript.messages.len(), 5, "根消息 + 两批 user/assistant");
}

/// 稽核一次只辩驳一轮，而不是每条问题都带着整章正文再请求一次。
#[tokio::test]
async fn audit_batches_all_issues_into_one_advocate_call() {
    struct Counting {
        tasks: std::sync::Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl wl_llm::LlmProvider for Counting {
        fn name(&self) -> &str {
            "counting"
        }
        fn capabilities(&self) -> wl_llm::Capabilities {
            wl_llm::Capabilities {
                json_schema: false,
                streaming: false,
                max_context: 128_000,
            }
        }
        async fn complete(
            &self,
            req: wl_llm::CompletionRequest,
        ) -> Result<wl_llm::CompletionResponse, wl_llm::LlmError> {
            let task = req.task.clone().unwrap_or_default();
            self.tasks
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(task.clone());
            let text = match task.as_str() {
                "auditor" => serde_json::json!({
                    "issues": [
                        {"code": "a", "type": "timeline", "claim": "c1", "confidence": 0.8,
                         "evidence": [{"source_id": "ch1", "start_line": 2, "end_line": 2}],
                         "explanation": "e1"},
                        {"code": "b", "type": "ability", "claim": "c2", "confidence": 0.8,
                         "evidence": [{"source_id": "ch1", "start_line": 2, "end_line": 2}],
                         "explanation": "e2"},
                        {"code": "c", "type": "item", "claim": "c3", "confidence": 0.8,
                         "evidence": [{"source_id": "ch1", "start_line": 2, "end_line": 2}],
                         "explanation": "e3"}
                    ],
                    "checked": ["timeline", "ability", "item"]
                })
                .to_string(),
                "advocate" => serde_json::json!({
                    "rebuttals": [
                        {"issue_code": "a", "verdict": "uphold"},
                        {"issue_code": "b", "verdict": "uphold"},
                        {"issue_code": "c", "verdict": "uphold"}
                    ]
                })
                .to_string(),
                _ => "{}".into(),
            };
            Ok(wl_llm::CompletionResponse {
                text,
                model: "counting".into(),
                usage: wl_llm::Usage {
                    prompt_tokens: 10,
                    completion_tokens: 5,
                },
                finish_reason: Some("stop".into()),
                reasoning: None,
                cache_hit_tokens: 0,
                cache_miss_tokens: 0,
                latency_ms: 1,
            })
        }
    }

    let provider = Counting {
        tasks: std::sync::Mutex::new(Vec::new()),
    };
    let ctx = AgentCtx::new(&provider, "counting");
    let state = WorldState::empty("w1");
    let report = audit(
        &ctx,
        AuditRequest {
            world_id: "w1".into(),
            chapter_id: "ch1".into(),
            chapter_idx: 1,
            text: "第一行\n第二行\n第三行",
            state: &state,
            prior_issues: &[],
            lint: &LintConfig::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(report.stats.l2, 3);

    let tasks = provider.tasks.lock().expect("tasks");
    assert_eq!(
        tasks
            .iter()
            .filter(|task| task.as_str() == "auditor")
            .count(),
        1
    );
    assert_eq!(
        tasks
            .iter()
            .filter(|task| task.as_str() == "advocate")
            .count(),
        1,
        "3 条问题应合并为一次辩驳，实际调用：{tasks:?}"
    );
}
