//! Worldsmith 自愈耗尽不该让整轮扩充停摆。
//!
//! 真实模型在「一次补太多」时很容易把 JSON 写截断，契约层回灌两次仍不达标。
//! 这条路径以前直接把错误抛给控制台，用户看到的就是「任务中断」；现在应
//! 收缩范围再要一次，宁可少补几条，也要把任务做完。

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use chrono::Utc;
use wl_core::{EntryMode, World};
use wl_engine::{EngineDeps, EngineEvent, EventSink, ExpandOptions};
use wl_llm::{MockConfig, MockProvider};
use wl_store::Db;

struct Quiet;

impl EventSink for Quiet {
    fn emit(&self, _event: EngineEvent) {}
}

fn world() -> World {
    World {
        id: "world_expand".into(),
        title: "雾港".into(),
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
async fn expansion_retries_with_a_smaller_ask_after_repair_exhausted() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    let world = world();
    db.create_world(&world).unwrap();

    // 前三次缺 `entities`，正好耗尽契约层的一次完整自愈（首发 + 两次回灌）；
    // 第四次是收缩重试后的合格输出。
    let bad = r#"{"summary":"这次想写太多，结果忘了实体"}"#;
    let good = r#"{"summary":"补了一座钟楼","entities":[{"key":"clocktower","kind":"location","name":"钟楼","one_liner":"港口唯一的报时点"}],"relations":[],"facts":[],"hooks":[]}"#;
    let mut fixtures = HashMap::new();
    fixtures.insert(
        "worldsmith".to_string(),
        vec![
            bad.to_string(),
            bad.to_string(),
            bad.to_string(),
            good.to_string(),
        ],
    );
    let provider = MockProvider::new(MockConfig {
        seed: 0,
        latency_ms: 0,
        fixtures,
    });

    let report = wl_engine::expand_world(
        EngineDeps {
            db: &db,
            provider: &provider,
            model: "mock-writer",
            temperature: 0.55,
            agents: Default::default(),
            observer: None,
            sink: Arc::new(Quiet),
            cancel: Arc::new(AtomicBool::new(false)),
        },
        ExpandOptions {
            world_id: world.id.clone(),
            instruction: "补一座钟楼".into(),
            limits: Default::default(),
        },
    )
    .await
    .expect("自愈耗尽后应收缩重试，而不是让任务中断");

    assert_eq!(report.entities, 1);
    let state = db.load_state(&world.id).unwrap();
    assert!(
        state.entities.iter().any(|e| e.name == "钟楼"),
        "收缩重试的结果应真正落库"
    );
}
