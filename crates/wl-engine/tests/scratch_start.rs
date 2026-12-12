//! 从零开始的世界必须能自己长出第一章。
//!
//! 这条路径以前是断的：`architect` 只在单元测试里被调用，新建的 scratch 世界是个空壳，
//! 第一次「开始」必然在 Showrunner 之后撞上「需要尚未登场的角色」而暂停 ——
//! 日志里三个 Agent 都「完成」，正文却一个字没有。

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use chrono::Utc;
use wl_core::{EntryMode, World};
use wl_engine::{Autonomy, EngineDeps, EngineEvent, EventSink, RunOptions};
use wl_llm::{MockConfig, MockProvider};
use wl_store::Db;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _event: EngineEvent) {}
}

fn scratch_world() -> World {
    World {
        id: "world_scratch".into(),
        title: "空世界".into(),
        premise: "一座靠记忆交易的城市，抄写员被抹去了名字。".into(),
        genre: "幻想".into(),
        tags: vec!["幻想".into()],
        tone: "克制".into(),
        entry_mode: EntryMode::Scratch,
        canon_rules: Vec::new(),
        config: serde_json::json!({}),
        created_at: Utc::now().to_rfc3339(),
    }
}

async fn run_once(
    db: &Db,
    world_id: &str,
    autonomy: Autonomy,
    chapters: u32,
) -> wl_engine::RunReport {
    let provider = MockProvider::new(MockConfig {
        seed: 7,
        latency_ms: 0,
        fixtures: wl_agents::mock_fixtures(),
    });
    wl_engine::run(
        EngineDeps {
            db,
            provider: &provider,
            model: "mock-writer",
            temperature: 0.3,
            agents: Default::default(),
            observer: None,
            sink: Arc::new(Quiet),
            cancel: Arc::new(AtomicBool::new(false)),
        },
        RunOptions {
            world_id: world_id.to_string(),
            chapters,
            autonomy,
            seed: 42,
            target_words: 800,
            rewrite_limit: 2,
            budget_cny: 0.0,
            guidance: String::new(),
            producer_review: false,
            limits: Default::default(),
        },
    )
    .await
    .expect("跑一拍不该直接报错")
}

#[tokio::test]
async fn scratch_world_grows_its_own_first_chapter() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    let world = scratch_world();
    db.create_world(&world).unwrap();

    let report = run_once(&db, &world.id, Autonomy::Auto, 1).await;

    assert!(report.paused.is_none(), "不该中途暂停：{:?}", report.paused);
    assert_eq!(report.chapters, vec![1], "应该正好写出一章");

    // 骨架先落地，章节才可能成立。
    let state = db.load_state(&world.id).unwrap();
    assert!(!state.entities.is_empty(), "Architect 应该造出实体");
    assert_eq!(state.last_applied_chapter, 1);
    assert_eq!(db.list_chapter_metas(&world.id).unwrap().len(), 1);
}

#[tokio::test]
async fn producer_review_block_prevents_saving() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    let world = scratch_world();
    db.create_world(&world).unwrap();

    let mut fixtures = wl_agents::mock_fixtures();
    fixtures.insert(
        "producer_review".into(),
        vec![
            r#"{"verdict":"block","reason":"这一章为了收束冲突，让主角放弃了自己的核心目标。"}"#
                .into(),
        ],
    );
    let provider = MockProvider::new(MockConfig {
        seed: 7,
        latency_ms: 0,
        fixtures,
    });
    let report = wl_engine::run(
        EngineDeps {
            db: &db,
            provider: &provider,
            model: "mock-writer",
            temperature: 0.3,
            agents: Default::default(),
            observer: None,
            sink: Arc::new(Quiet),
            cancel: Arc::new(AtomicBool::new(false)),
        },
        RunOptions {
            world_id: world.id.clone(),
            chapters: 1,
            autonomy: Autonomy::Auto,
            seed: 42,
            target_words: 800,
            rewrite_limit: 2,
            budget_cny: 0.0,
            guidance: String::new(),
            producer_review: true,
            limits: Default::default(),
        },
    )
    .await
    .expect("终审 block 应正常返回暂停报告");

    assert!(report.paused.is_some(), "终审 block 必须暂停");
    assert!(report.chapters.is_empty(), "终审 block 不应落章节");
    assert!(
        db.list_chapter_metas(&world.id).unwrap().is_empty(),
        "终审 block 后数据库里不应有章节"
    );
}

#[tokio::test]
async fn semi_stops_with_the_beat_on_record() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    let world = scratch_world();
    db.create_world(&world).unwrap();

    // mock 的节拍固定要 char_linzhao / char_moyu，而 Architect 造的 id 未必同名；
    // 半自动应在这一拍停下，并且把「下一拍要写什么」留下来。
    let report = run_once(&db, &world.id, Autonomy::Semi, 1).await;
    if report.paused.is_some() {
        let saved = db.get_world(&world.id).unwrap().unwrap();
        let beat = saved.config.get("last_beat").expect("暂停也要留下节拍");
        assert!(beat.get("chapter_goal").is_some(), "节拍要有目标");
    } else {
        // Architect 恰好造出了 Showrunner 想要的角色，跑通也合理。
        assert_eq!(report.chapters, vec![1]);
    }
}
