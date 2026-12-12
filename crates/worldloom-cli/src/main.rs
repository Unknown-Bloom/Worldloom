//! 织界无头命令行：离线演示、导入、续写、稽核。
//!
//! 这不是附属工具。`wl demo` 是端到端验收脚本：不联网、可复现，
//! 跑完能证明状态层、契约层、Agent 编排、稽核四门是通的。

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use chrono::Utc;
use wl_core::{EntryMode, World};
use wl_engine::{
    AuditReportLite, EngineDeps, EngineEvent, EventSink, ImportChapter, ImportOptions, RunOptions,
};
use wl_ingest::{count_words_zh, split, SplitOptions};
use wl_llm::{LlmProvider, MockConfig, MockProvider, OpenAiConfig, OpenAiProvider};
use wl_store::Db;

const MANUSCRIPT: &str = include_str!("../assets/demo_manuscript.txt");
const SETTINGS_DOC: &str = include_str!("../assets/demo_settings.md");

struct CliSink {
    quiet: bool,
}

impl EventSink for CliSink {
    fn emit(&self, event: EngineEvent) {
        match event {
            EngineEvent::Log {
                agent,
                action,
                tokens,
                ms,
            } => {
                if !self.quiet {
                    println!("  · {agent:<10} {action}  ({tokens} tok / {ms} ms)");
                }
            }
            EngineEvent::Thought {
                agent,
                stage,
                title,
                detail,
                ..
            } => {
                if !self.quiet {
                    println!("  ¤ {agent} [{stage}] {title}：{detail}");
                }
            }
            EngineEvent::Progress {
                stage,
                progress,
                message,
                cost_cny,
            } => {
                if !self.quiet {
                    println!(
                        "  [{stage}] {:.0}% {message}  ¥{cost_cny:.4}",
                        progress * 100.0
                    );
                }
            }
            EngineEvent::Heartbeat {
                stage,
                message,
                elapsed_secs,
            } => {
                if !self.quiet {
                    println!("  ~ [{stage}] {message}（{elapsed_secs}s）");
                }
            }
            EngineEvent::ChapterCreated { chapter_id, idx } => {
                println!("  ✓ 第 {idx} 章完成（{chapter_id}）");
            }
            EngineEvent::IssuesFound {
                blocker,
                major,
                minor,
                pending,
                ..
            } => {
                println!(
                    "  ⚑ 稽核：{blocker} 阻断 / {major} 待确认 / {minor} 建议 / {pending} 存疑"
                );
            }
            EngineEvent::Paused { reason, chapter } => {
                println!("  ⏸ 第 {chapter} 章暂停：{reason}");
            }
            EngineEvent::Done { chapters, cost_cny } => {
                println!("  · 结束：{chapters} 章，花费 ¥{cost_cny:.4}");
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("help");

    match cmd {
        "demo" => {
            let out = arg_value(&args, "--out")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("demo_out"));
            let chapters = arg_value(&args, "--chapters")
                .and_then(|v| v.parse().ok())
                .unwrap_or(2u32);
            demo(out, chapters).await
        }
        "import" => {
            let file = args
                .get(1)
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| {
                    anyhow::anyhow!("用法：wl import <稿件路径> [--settings 设定.md] [--db 数据库]")
                })?;
            let db_path = arg_value(&args, "--db").unwrap_or_else(|| "worldloom.db".into());
            let settings_path = arg_value(&args, "--settings");
            let min_chars = arg_value(&args, "--min-chars").and_then(|v| v.parse().ok());
            import_file(
                Path::new(file),
                settings_path.as_deref(),
                Path::new(&db_path),
                min_chars,
            )
            .await
        }
        "gen" => {
            let world_id = args
                .get(1)
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| anyhow::anyhow!("用法：wl gen <world_id> [--chapters 2]"))?;
            let db_path = arg_value(&args, "--db").unwrap_or_else(|| "worldloom.db".into());
            let chapters = arg_value(&args, "--chapters")
                .and_then(|v| v.parse().ok())
                .unwrap_or(2);
            generate(Path::new(&db_path), world_id, chapters).await
        }
        "audit" => {
            let world_id = args
                .get(1)
                .filter(|s| !s.starts_with("--"))
                .ok_or_else(|| anyhow::anyhow!("用法：wl audit <world_id> [--db 数据库]"))?;
            let db_path = arg_value(&args, "--db").unwrap_or_else(|| "worldloom.db".into());
            audit(Path::new(&db_path), world_id).await
        }
        "help" | "--help" | "-h" => {
            println!(
                "织界 wl\n\n  wl demo [--out DIR] [--chapters N]   离线跑完整验收（导入 4 章 → 续写 → 稽核）\n  wl import <file> [--settings F]      导入旧稿并重建世界状态（--min-chars 调切章阈值）\n  wl gen <world_id> [--chapters N]     继续写\n  wl audit <world_id>                  稽核最后一章\n\n数据默认写入 worldloom.db。"
            );
            Ok(())
        }
        other => bail!("未知命令：{other}（试试 wl help）"),
    }
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn mock_provider() -> MockProvider {
    MockProvider::new(MockConfig {
        seed: 0,
        latency_ms: 0,
        fixtures: wl_agents::mock_fixtures(),
    })
}

async fn demo(out: PathBuf, chapters: u32) -> Result<()> {
    std::fs::create_dir_all(&out)?;
    for f in ["worldloom.db", "worldloom.db-wal", "worldloom.db-shm"] {
        let _ = std::fs::remove_file(out.join(f));
    }
    let db = Db::open(&out.join("worldloom.db"))?;
    db.migrate()?;
    println!("◈ 织界 · 离线验收\n");

    let world = World {
        id: "world_demo".into(),
        title: "拾忆城".into(),
        premise: "一座靠记忆交易的城市，主角是被抹去名字的抄写员。".into(),
        genre: "幻想".into(),
        tags: vec!["奇幻".into(), "记忆".into()],
        tone: "克制".into(),
        entry_mode: EntryMode::Import,
        canon_rules: vec![
            "记忆可以被交易，卖出后原主永远失去它。".into(),
            "名字是最贵的记忆，无名者不得进入档案馆。".into(),
        ],
        config: serde_json::json!({}),
        created_at: Utc::now().to_rfc3339(),
    };
    db.create_world(&world)?;

    // 1. 切章
    let preview = split(
        MANUSCRIPT,
        &SplitOptions {
            // 演示稿每章约 600 字，默认 800 会全部并章；真实长篇用默认值即可
            min_chapter_chars: 300,
            ..Default::default()
        },
    );
    println!(
        "① 读稿：{} 章，{} 字（识别策略：{}）",
        preview.chapters.len(),
        count_words_zh(MANUSCRIPT),
        preview.detected_pattern
    );
    for c in &preview.chapters {
        println!("   - 第{}章 {}（{} 字）", c.idx, c.title, c.word_count);
    }

    let provider = mock_provider();
    let cancel = Arc::new(AtomicBool::new(false));
    let sink: Arc<dyn EventSink> = Arc::new(CliSink { quiet: false });

    // 2. 导入
    println!("\n② 抽取与基线化（Mock 模型，0 成本）");
    let chapters_in: Vec<ImportChapter> = preview
        .chapters
        .iter()
        .map(|c| ImportChapter {
            idx: c.idx,
            title: c.title.clone(),
            body: c.body.clone(),
            draft: false,
        })
        .collect();
    let deps = EngineDeps {
        db: &db,
        provider: &provider,
        model: "mock-writer",
        temperature: 0.3,
        agents: Default::default(),
        observer: None,
        sink: sink.clone(),
        cancel: cancel.clone(),
    };
    let report = wl_engine::run_import(
        deps,
        ImportOptions {
            world_id: world.id.clone(),
            chapters: chapters_in,
            settings_text: SETTINGS_DOC.into(),
            budget_cny: 0.0,
            max_output_tokens: 8192,
            max_repairs: 2,
            max_tokens_ceiling: 16_384,
            batch_chapters: 3,
            checkpoint_path: None,
            show_thinking: true,
        },
    )
    .await
    .context("导入失败")?;
    println!(
        "   实体 {} / 关系 {} / 事实 {} / 伏笔 {}；对齐冲突 {} 处，疑似重名 {} 组",
        report.entities,
        report.relations,
        report.facts,
        report.hooks,
        report.conflicts.len(),
        report.duplicates.len()
    );
    for c in &report.conflicts {
        println!(
            "   ! {} · {}：设定「{}」 vs 正文「{}」",
            c.entity, c.field, c.setting, c.text
        );
    }

    // 3. 续写
    println!("\n③ 续写 {chapters} 章（全自动，Mock）");
    let deps = EngineDeps {
        db: &db,
        provider: &provider,
        model: "mock-writer",
        temperature: 0.8,
        agents: Default::default(),
        observer: None,
        sink: sink.clone(),
        cancel,
    };
    let run = wl_engine::run(
        deps,
        RunOptions {
            world_id: world.id.clone(),
            chapters,
            autonomy: wl_engine::Autonomy::Auto,
            seed: 42,
            target_words: 2000,
            rewrite_limit: 2,
            budget_cny: 0.0,
            guidance: "继续写林昭在第七层发现名字之后的处境".into(),
            producer_review: true,
            limits: wl_engine::EngineLimits::default(),
        },
    )
    .await
    .context("续写失败")?;
    println!("   新增章节：{:?}，累计 ¥{:.4}", run.chapters, run.cost_cny);

    // 4. 稽核 + 导出
    println!("\n④ 稽核与落盘");
    let audit_report = wl_engine::audit_latest(&db, &provider, "mock-writer", &world.id).await?;
    print_audit(&audit_report);

    write_outputs(&db, &out, &world.id, &report, &run, &audit_report)?;
    println!("\n✓ 验收完成。产物目录：{}", out.display());
    println!("  report.md / state.json / chapters/*.md / issues.json");
    Ok(())
}

async fn import_file(
    file: &Path,
    settings_path: Option<&str>,
    db_path: &Path,
    min_chars: Option<usize>,
) -> Result<()> {
    let db = Db::open(db_path)?;
    db.migrate()?;
    let bytes = std::fs::read(file).with_context(|| format!("读不到 {}", file.display()))?;
    let name = file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("manuscript.txt");
    let doc = wl_ingest::parse_bytes(&bytes, name)?;
    let opts = SplitOptions {
        min_chapter_chars: min_chars.unwrap_or_else(|| SplitOptions::default().min_chapter_chars),
        ..Default::default()
    };
    let preview = split(&doc.text, &opts);
    println!(
        "读稿：{} 章，编码 {}，策略 {}",
        preview.chapters.len(),
        doc.encoding,
        preview.detected_pattern
    );
    // 切分告警必须原样打出来：用户得知道自己那本书被怎么处理了。
    for w in &preview.warnings {
        println!("  ! {w}");
    }

    let world_id = format!("world_{}", Utc::now().timestamp());
    let title = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("未命名世界");
    let world = World {
        id: world_id.clone(),
        title: title.to_string(),
        premise: String::new(),
        genre: String::new(),
        tags: Vec::new(),
        tone: String::new(),
        entry_mode: EntryMode::Import,
        canon_rules: Vec::new(),
        config: serde_json::json!({}),
        created_at: Utc::now().to_rfc3339(),
    };
    db.create_world(&world)?;

    let settings_text = match settings_path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_default(),
        None => String::new(),
    };
    let provider = mock_provider();
    let cancel = Arc::new(AtomicBool::new(false));
    let sink: Arc<dyn EventSink> = Arc::new(CliSink { quiet: false });
    let deps = EngineDeps {
        db: &db,
        provider: &provider,
        model: "mock-writer",
        temperature: 0.3,
        agents: Default::default(),
        observer: None,
        sink,
        cancel,
    };
    let chapters: Vec<ImportChapter> = preview
        .chapters
        .iter()
        .map(|c| ImportChapter {
            idx: c.idx,
            title: c.title.clone(),
            body: c.body.clone(),
            draft: false,
        })
        .collect();
    let report = wl_engine::run_import(
        deps,
        ImportOptions {
            world_id: world_id.clone(),
            chapters,
            settings_text,
            budget_cny: 0.0,
            max_output_tokens: 8192,
            max_repairs: 2,
            max_tokens_ceiling: 16_384,
            batch_chapters: 3,
            checkpoint_path: None,
            show_thinking: true,
        },
    )
    .await?;
    println!(
        "完成：实体 {} / 事实 {} / 伏笔 {}；冲突 {}。world_id = {world_id}",
        report.entities,
        report.facts,
        report.hooks,
        report.conflicts.len()
    );
    Ok(())
}

async fn generate(db_path: &Path, world_id: &str, chapters: u32) -> Result<()> {
    let db = Db::open(db_path)?;
    db.migrate()?;
    let provider = mock_provider();
    let cancel = Arc::new(AtomicBool::new(false));
    let sink: Arc<dyn EventSink> = Arc::new(CliSink { quiet: false });
    let deps = EngineDeps {
        db: &db,
        provider: &provider,
        model: "mock-writer",
        temperature: 0.8,
        agents: Default::default(),
        observer: None,
        sink,
        cancel,
    };
    let report = wl_engine::run(
        deps,
        RunOptions {
            world_id: world_id.to_string(),
            chapters,
            autonomy: wl_engine::Autonomy::Auto,
            seed: 42,
            target_words: 2000,
            rewrite_limit: 2,
            budget_cny: 0.0,
            guidance: String::new(),
            producer_review: true,
            limits: wl_engine::EngineLimits::default(),
        },
    )
    .await?;
    println!("完成：{:?}，¥{:.4}", report.chapters, report.cost_cny);
    Ok(())
}

async fn audit(db_path: &Path, world_id: &str) -> Result<()> {
    let db = Db::open(db_path)?;
    db.migrate()?;
    let provider = mock_provider();
    let report = wl_engine::audit_latest(&db, &provider, "mock-writer", world_id).await?;
    print_audit(&report);
    Ok(())
}

fn print_audit(report: &AuditReportLite) {
    println!(
        "   共 {} 条：阻断 {} / 待确认 {} / 建议 {} / 存疑 {}；引文作废 {}",
        report.issues.len(),
        report.blocker,
        report.major,
        report.minor,
        report.pending,
        report.dropped_citations
    );
    for i in report.issues.iter().take(8) {
        println!(
            "   [{}] {} · {}",
            severity_label(i.severity),
            i.code,
            i.explanation.chars().take(60).collect::<String>()
        );
    }
}

fn severity_label(s: wl_core::Severity) -> &'static str {
    match s {
        wl_core::Severity::Blocker => "阻断",
        wl_core::Severity::Major => "待确认",
        wl_core::Severity::Minor => "建议",
        wl_core::Severity::Pending => "存疑",
    }
}

fn write_outputs(
    db: &Db,
    out: &Path,
    world_id: &str,
    import: &wl_engine::ImportReport,
    run: &wl_engine::RunReport,
    audit: &AuditReportLite,
) -> Result<()> {
    let chapters_dir = out.join("chapters");
    std::fs::create_dir_all(&chapters_dir)?;
    let chapters = db.list_chapters(world_id)?;
    for ch in &chapters {
        std::fs::write(
            chapters_dir.join(format!("{:03}_{}.md", ch.idx, sanitize(&ch.title))),
            format!("# 第{}章 {}\n\n{}", ch.idx, ch.title, ch.body_md),
        )?;
    }
    let state = db.load_state(world_id)?;
    std::fs::write(
        out.join("state.json"),
        serde_json::to_string_pretty(&state)?,
    )?;
    std::fs::write(
        out.join("issues.json"),
        serde_json::to_string_pretty(&audit.issues)?,
    )?;

    let mut md = String::new();
    md.push_str("# 织界 · 离线验收报告\n\n");
    md.push_str(&format!("- 世界：{}\n", world_id));
    md.push_str(&format!("- 章节：{} 章\n", chapters.len()));
    md.push_str(&format!(
        "- 实体：{}，事实：{}，伏笔：{}\n",
        state.entities.len(),
        state.facts.len(),
        state.hooks.len()
    ));
    md.push_str(&format!(
        "- 导入：{} 实体 / {} 事实 / {} 伏笔 / {} 冲突\n",
        import.entities,
        import.facts,
        import.hooks,
        import.conflicts.len()
    ));
    md.push_str(&format!(
        "- 续写：{:?}，¥{:.4}\n",
        run.chapters, run.cost_cny
    ));
    md.push_str(&format!(
        "- 稽核：{} 条（阻断 {}，引文作废 {}）\n\n",
        audit.issues.len(),
        audit.blocker,
        audit.dropped_citations
    ));
    md.push_str("## 对齐冲突\n\n");
    if import.conflicts.is_empty() {
        md.push_str("无。\n");
    } else {
        for c in &import.conflicts {
            md.push_str(&format!(
                "- {} · {}：设定「{}」 vs 正文「{}」\n",
                c.entity, c.field, c.setting, c.text
            ));
        }
    }
    md.push_str("\n## 章节\n\n");
    for ch in &chapters {
        md.push_str(&format!(
            "### 第{}章 {}\n\n{}\n\n",
            ch.idx, ch.title, ch.body_md
        ));
    }
    md.push_str("## 世界状态（摘）\n\n");
    for e in state.entities.iter().take(20) {
        md.push_str(&format!(
            "- [{}] {}：{}\n",
            kind_label(e.kind),
            e.name,
            e.one_liner
        ));
    }
    md.push_str("\n## 稽核问题\n\n");
    for i in audit.issues.iter().take(20) {
        md.push_str(&format!(
            "- **{}** `{}`（置信 {:.2}）：{}\n",
            severity_label(i.severity),
            i.code,
            i.confidence,
            i.explanation
        ));
        if let Some(ev) = i.evidence.first() {
            md.push_str(&format!(
                "  > {}（第 {}–{} 行）\n",
                ev.quote, ev.start_line, ev.end_line
            ));
        }
    }
    std::fs::write(out.join("report.md"), md)?;
    Ok(())
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn kind_label(k: wl_core::EntityKind) -> &'static str {
    match k {
        wl_core::EntityKind::Character => "角色",
        wl_core::EntityKind::Location => "地点",
        wl_core::EntityKind::Faction => "势力",
        wl_core::EntityKind::Item => "物品",
        wl_core::EntityKind::Concept => "概念",
        wl_core::EntityKind::Event => "事件",
        wl_core::EntityKind::Other => "其他",
    }
}

/// 预留：真实 API 模式（`wl gen --api`）。
#[allow(dead_code)]
fn real_provider(base_url: &str, key: &str, model: &str) -> Arc<dyn LlmProvider> {
    Arc::new(OpenAiProvider::new(OpenAiConfig::new(base_url, key, model)))
}
