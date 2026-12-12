//! 导入断点续跑：第 2 批网络失败后，第二次运行必须跳过第 1 批并补齐剩余批次。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use wl_core::{EntryMode, World};
use wl_engine::{
    EngineDeps, EngineEvent, EventSink, ImportChapter, ImportOptions,
};
use wl_llm::{Capabilities, CompletionRequest, CompletionResponse, LlmError, LlmProvider, Usage};
use wl_store::Db;

struct FlakyProvider {
    calls: AtomicUsize,
}

#[async_trait]
impl LlmProvider for FlakyProvider {
    fn name(&self) -> &str {
        "flaky"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            json_schema: false,
            streaming: false,
            max_context: 32_000,
        }
    }

    async fn complete(
        &self,
        _req: CompletionRequest,
    ) -> Result<CompletionResponse, LlmError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 2 {
            return Err(LlmError::Io("模拟断网".into()));
        }
        Ok(CompletionResponse {
            text: r#"{"entities":[],"facts":[],"relations":[],"hooks":[]}"#.into(),
            model: "flaky".into(),
            usage: Usage {
                prompt_tokens: 10,
                completion_tokens: 10,
            },
            finish_reason: Some("stop".into()),
            reasoning: Some("先看这一批里有哪些人和事。".into()),
            cache_hit_tokens: 0,
            cache_miss_tokens: 0,
            latency_ms: 1,
        })
    }
}

#[derive(Default)]
struct Collector {
    thoughts: Mutex<Vec<String>>,
}

impl EventSink for Collector {
    fn emit(&self, event: EngineEvent) {
        if let EngineEvent::Thought { detail, .. } = event {
            self.thoughts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(detail);
        }
    }
}

fn world() -> World {
    World {
        id: "world_resume".into(),
        title: "断点测试".into(),
        premise: "测试导入续跑。".into(),
        genre: "幻想".into(),
        tags: vec![],
        tone: "克制".into(),
        entry_mode: EntryMode::Import,
        canon_rules: Vec::new(),
        config: serde_json::json!({}),
        created_at: Utc::now().to_rfc3339(),
    }
}

fn chapters() -> Vec<ImportChapter> {
    (1..=4)
        .map(|idx| ImportChapter {
            idx,
            title: format!("第{idx}章"),
            body: format!("正文 {idx}"),
            draft: false,
        })
        .collect()
}

async fn run(
    db: &Db,
    provider: &FlakyProvider,
    checkpoint: std::path::PathBuf,
    sink: Arc<Collector>,
) -> Result<wl_engine::ImportReport, wl_engine::EngineError> {
    wl_engine::run_import(
        EngineDeps {
            db,
            provider,
            model: "flaky",
            temperature: 0.0,
            agents: Default::default(),
            observer: None,
            sink,
            cancel: Arc::new(AtomicBool::new(false)),
        },
        ImportOptions {
            world_id: "world_resume".into(),
            chapters: chapters(),
            settings_text: String::new(),
            budget_cny: 0.0,
            max_output_tokens: 4096,
            max_repairs: 2,
            max_tokens_ceiling: 16_384,
            batch_chapters: 2,
            checkpoint_path: Some(checkpoint),
            show_thinking: true,
        },
    )
    .await
}

#[tokio::test]
async fn network_failure_keeps_finished_batches_and_resumes() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    db.create_world(&world()).unwrap();

    let dir = std::env::temp_dir().join(format!(
        "worldloom-resume-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let checkpoint = dir.join("import.json");

    let provider = FlakyProvider {
        calls: AtomicUsize::new(0),
    };
    let thoughts = Arc::new(Collector::default());

    let first = run(&db, &provider, checkpoint.clone(), thoughts.clone()).await;
    assert!(first.is_err(), "第 2 批应因网络错误中断");
    assert!(checkpoint.exists(), "已完成的批次必须落盘");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);

    let second = run(&db, &provider, checkpoint.clone(), thoughts.clone())
        .await
        .expect("第二次运行应能续跑");
    assert_eq!(
        provider.calls.load(Ordering::SeqCst),
        3,
        "只该补跑未完成的第 2 批"
    );
    assert!(
        second.warnings.iter().any(|w| w.contains("从中断处继续")),
        "报告里要告诉用户复用了断点：{:?}",
        second.warnings
    );
    assert!(!checkpoint.exists(), "成功后断点应被清理");
    assert_eq!(db.list_chapter_metas("world_resume").unwrap().len(), 4);
    assert!(
        thoughts
            .thoughts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
            >= 2,
        "思考过程应通过 Thought 事件到达界面"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
