//! 目标字数不是建议：正文明显偏短时，必须再补写一次，而不是把三千字当八千字交付。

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
        id: "world_length".into(),
        title: "补写测试".into(),
        premise: "一座靠记忆交易的城市。".into(),
        genre: "幻想".into(),
        tags: vec!["幻想".into()],
        tone: "克制".into(),
        entry_mode: EntryMode::Scratch,
        canon_rules: Vec::new(),
        config: serde_json::json!({}),
        created_at: Utc::now().to_rfc3339(),
    }
}

#[tokio::test]
async fn short_draft_is_expanded_once() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    let world = scratch_world();
    db.create_world(&world).unwrap();

    let short = r#"{"chapter":{"title":"短章","body_md":"他推开门，风灌进来。"}}"#;
    let long_body = (1..=40)
        .map(|i| format!("第{i}次，他推开门，风从走廊尽头灌进来，吹动墙上的旧纸。"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let long = serde_json::json!({
        "chapter": {"title": "短章", "body_md": long_body}
    })
    .to_string();

    let mut fixtures = wl_agents::mock_fixtures();
    fixtures.insert("writer".into(), vec![short.to_string(), long]);
    let provider = MockProvider::new(MockConfig {
        seed: 0,
        latency_ms: 0,
        fixtures,
    });

    wl_engine::run(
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
            producer_review: false,
            limits: Default::default(),
        },
    )
    .await
    .expect("补写应该正常完成");

    let chapters = db.list_chapters(&world.id).unwrap();
    assert_eq!(chapters.len(), 1);
    let words = wl_ingest::count_words_zh(&chapters[0].body_md);
    assert!(words >= 680, "正文只有 {words} 字，说明偏短时没有触发补写");
}
