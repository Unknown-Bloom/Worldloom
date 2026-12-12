//! 导入：单文件预览、文件夹规划、启动导入任务。
//!
//! Android 上用户通过 SAF 选文件，拿到的是 `content://` URI 而不是路径，
//! 所以优先接收前端读出的 base64 字节；桌面端仍可直接传路径。
//!
//! 文件夹导入分成两步：
//! 1. `import_plan`：把整摞文件解码、解析、按「设定集 / 正文 / 编辑区草稿」归类，
//!    能让 Agent 先看一眼就让它看（Mock 模式走确定性规则），结果缓存在内存里；
//! 2. `import_run_plan`：用户在预览里确认后，用同一份缓存启动抽取任务。
//!
//! 缓存的意义不只是省一次上传：切章预览、改角色、换切章正则都要反复读同一批文本，
//! 每次都让前端重传几十兆字节并不现实。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use wl_agents::{AgentCtx, ImportFileRole, ImportPlanOutput, ToolEvent, ToolObserver};
use wl_core::{EntityKind, EntryMode, World};
use wl_engine::EventSink;
use wl_ingest::{count_words_zh, parse_bytes, split, SplitOptions};
use wl_llm::LlmProvider;
use wl_store::Db;

use crate::error::AppError;
use crate::jobs::JobManager;
use crate::settings::Settings;
use crate::sink::TauriSink;
use crate::AppState;

/// 一次导入的总字数兜底：防止把整个网盘目录当成一本书读进内存。
const MAX_TOTAL_CHARS: usize = 12_000_000;
/// 交给规划 Agent 的单文件摘要长度。
const SAMPLE_CHARS: usize = 700;
/// 交给规划 Agent 的文件数上限（其余只列文件名）。
const BRIEF_MAX_FILES: usize = 40;

// ---------------------------------------------------------------------------
// 实时事件：规划/切章阶段也把 Agent 的动作与思考推给界面
// ---------------------------------------------------------------------------

/// 发一条导入思考事件。`scope` 取 `plan`（规划/切章）或 `run`（抽取）。
#[allow(clippy::too_many_arguments)]
fn emit_thought(
    app: &AppHandle,
    scope: &str,
    agent: &str,
    stage: &str,
    kind: &str,
    step: u32,
    title: &str,
    detail: &str,
) {
    let _ = app.emit(
        "import://thought",
        json!({
            "ts": chrono::Local::now().format("%H:%M:%S").to_string(),
            "scope": scope,
            "agent": agent,
            "stage": stage,
            "kind": kind,
            "step": step,
            "title": title,
            "detail": detail
        }),
    );
}

/// 把工具循环事件翻译成前端事件。
fn tool_observer(app: &AppHandle, agent: &str, show_thinking: bool) -> ToolObserver {
    let app = app.clone();
    let agent = agent.to_string();
    Arc::new(move |event: ToolEvent| {
        if !show_thinking && matches!(event.kind.as_str(), "thought" | "reasoning") {
            return;
        }
        emit_thought(
            &app,
            "plan",
            &agent,
            "split",
            &event.kind,
            event.step,
            &event.title,
            &event.detail,
        );
    })
}

/// 把规划/切章阶段的流式 reasoning 节流后推到导入页。
struct PlanObserver {
    app: AppHandle,
    show_thinking: bool,
    buffer: Mutex<(String, String, Instant)>, // (task, text, last_flush)
}

impl PlanObserver {
    fn new(app: AppHandle, show_thinking: bool) -> Self {
        Self {
            app,
            show_thinking,
            buffer: Mutex::new((String::new(), String::new(), Instant::now())),
        }
    }

    fn flush(&self) {
        let (task, text) = {
            let mut guard = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            let text = std::mem::take(&mut guard.1);
            guard.2 = Instant::now();
            (guard.0.clone(), text)
        };
        if text.is_empty() {
            return;
        }
        let agent = wl_agents::prompts::meta(&task)
            .map(|m| m.name)
            .unwrap_or(task.as_str());
        let stage = if task == "chapter_split" {
            "split"
        } else {
            "plan"
        };
        emit_thought(
            &self.app,
            "plan",
            agent,
            stage,
            "reasoning_delta",
            0,
            "思考中",
            &text,
        );
    }
}

impl wl_agents::AgentObserver for PlanObserver {
    fn on_reasoning(&self, task: &str, delta: &str) {
        if !self.show_thinking || delta.is_empty() {
            return;
        }
        let should_flush;
        {
            let mut guard = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
            if guard.0 != task {
                // 切换 Agent：先把上一位的尾巴发出去。
                drop(guard);
                self.flush();
                guard = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
                guard.0 = task.to_string();
            }
            guard.1.push_str(delta);
            should_flush =
                guard.1.chars().count() >= 200 || guard.2.elapsed() >= Duration::from_millis(400);
        }
        if should_flush {
            self.flush();
        }
    }
}

/// 在模型调用期间定时发心跳，避免界面以为卡死。
fn spawn_heartbeat(
    app: &AppHandle,
    scope: &str,
    agent: &str,
    stage: &str,
    label: String,
) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let app = app.clone();
    let agent = agent.to_string();
    let stage = stage.to_string();
    let scope = scope.to_string();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(5));
        ticker.tick().await;
        let started = std::time::Instant::now();
        while !flag.load(Ordering::SeqCst) {
            ticker.tick().await;
            if flag.load(Ordering::SeqCst) {
                break;
            }
            emit_thought(
                &app,
                &scope,
                &agent,
                &stage,
                "heartbeat",
                0,
                &label,
                &format!(
                    "已等待 {} 秒，模型仍在生成；中断后可从断点继续。",
                    started.elapsed().as_secs()
                ),
            );
        }
    });
    stop
}

// ---------------------------------------------------------------------------
// 会话缓存
// ---------------------------------------------------------------------------

/// Agent 给出的一个章节起点。行号从 1 开始。
#[derive(Debug, Clone)]
pub struct ChapterRegion {
    pub title: String,
    pub start_line: u32,
    /// 结束行（含）；`None` 表示由下一章起点或文件末尾决定。
    pub end_line: Option<u32>,
    /// 结构层级，仅用于展示。
    pub level: u32,
}

#[derive(Debug, Clone)]
pub struct CachedFile {
    /// 唯一键：优先相对路径，没有文件夹信息时是文件名。
    pub key: String,
    pub name: String,
    pub relative_path: String,
    pub text: String,
    pub format: String,
    pub encoding: String,
    pub word_count: usize,
    pub role: ImportFileRole,
    pub reason: String,
    /// Agent 切章结果；为空时回退到正则切章。
    pub regions: Option<Vec<ChapterRegion>>,
}

#[derive(Debug, Clone, Default)]
pub struct SessionMeta {
    pub title: String,
    pub premise: String,
    pub genre: String,
    pub tags: Vec<String>,
    pub tone: String,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct ImportSession {
    pub files: Vec<CachedFile>,
    pub meta: SessionMeta,
    pub hint: String,
    pub used_agent: bool,
    /// 是否至少有一个文件成功用 Agent 切了章。
    pub agent_split: bool,
    pub warnings: Vec<String>,
    /// 设定集合并上限（字数），来自设置页。
    pub max_settings_chars: usize,
    /// 规划 + 切章已经花掉的费用（人民币）。
    pub plan_cost: f64,
    pub created_at: std::time::Instant,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFileInput {
    pub name: String,
    #[serde(default)]
    pub relative_path: String,
    pub bytes_base64: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleOverride {
    pub path: String,
    pub role: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportMetaInput {
    pub title: Option<String>,
    pub premise: Option<String>,
    pub genre: Option<String>,
    pub tags: Option<Vec<String>>,
    pub tone: Option<String>,
}

// ---------------------------------------------------------------------------
// 视图
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanFileView {
    pub path: String,
    pub name: String,
    pub relative_path: String,
    pub format: String,
    pub encoding: String,
    pub word_count: usize,
    pub role: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanChapterView {
    pub idx: i32,
    pub title: String,
    pub word_count: usize,
    pub draft: bool,
    pub source_file: String,
    /// 结构层级（1 为最外层），仅用于展示。
    pub level: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlanView {
    pub session_id: String,
    pub title: String,
    pub premise: String,
    pub genre: String,
    pub tags: Vec<String>,
    pub tone: String,
    pub notes: String,
    pub files: Vec<PlanFileView>,
    pub chapters: Vec<PlanChapterView>,
    pub settings_text: String,
    pub total_words: usize,
    pub warnings: Vec<String>,
    pub used_agent: bool,
    pub agent_split: bool,
    /// 规划与切章阶段的花费。
    pub plan_cost: f64,
}

struct BuiltChapter {
    idx: i32,
    title: String,
    body: String,
    word_count: usize,
    draft: bool,
    source_file: String,
    level: u32,
}

struct BuiltPreview {
    chapters: Vec<BuiltChapter>,
    settings_text: String,
    total_words: usize,
    warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// 原先的单文件入口
// ---------------------------------------------------------------------------

fn read_input(
    path: Option<String>,
    name: Option<String>,
    bytes_base64: Option<String>,
) -> Result<(Vec<u8>, String), AppError> {
    if let Some(b64) = bytes_base64 {
        let raw = STANDARD
            .decode(b64.as_bytes())
            .map_err(|e| AppError::bad_request("文件内容解码失败").with_detail(e.to_string()))?;
        let filename = name.unwrap_or_else(|| "manuscript.txt".into());
        return Ok((raw, filename));
    }
    let Some(p) = path else {
        return Err(AppError::bad_request("没有选择文件"));
    };
    let raw = std::fs::read(&p)
        .map_err(|e| AppError::bad_request("读取文件失败").with_detail(e.to_string()))?;
    let filename = name.unwrap_or_else(|| {
        std::path::Path::new(&p)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("manuscript.txt")
            .to_string()
    });
    Ok((raw, filename))
}

#[tauri::command]
pub fn import_preview(
    path: Option<String>,
    name: Option<String>,
    bytes_base64: Option<String>,
    pattern: Option<String>,
) -> Result<Value, AppError> {
    let (bytes, filename) = read_input(path, name, bytes_base64)?;
    let doc = parse_bytes(&bytes, &filename)
        .map_err(|e| AppError::bad_request("解析失败").with_detail(e.to_string()))?;
    let preview = split(
        &doc.text,
        &SplitOptions {
            pattern: pattern.filter(|p| !p.trim().is_empty()),
            ..Default::default()
        },
    );
    let chapters: Vec<Value> = preview
        .chapters
        .iter()
        .map(|c| {
            json!({
                "idx": c.idx,
                "title": c.title,
                "wordCount": c.word_count,
                "excluded": false
            })
        })
        .collect();
    Ok(json!({
        "filename": filename,
        "format": format_str(doc.format),
        "encoding": doc.encoding,
        "wordCount": count_words_zh(&doc.text),
        "totalChars": preview.total_chars,
        "detectedPattern": preview.detected_pattern,
        "warnings": preview.warnings,
        "chapters": chapters,
    }))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn import_run(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    path: Option<String>,
    name: Option<String>,
    bytes_base64: Option<String>,
    pattern: Option<String>,
    settings_text: Option<String>,
) -> Result<Value, AppError> {
    if state.db.get_world(&world_id)?.is_none() {
        return Err(AppError::not_found("世界"));
    }
    let (bytes, filename) = read_input(path, name, bytes_base64)?;
    let doc = parse_bytes(&bytes, &filename)
        .map_err(|e| AppError::bad_request("解析失败").with_detail(e.to_string()))?;
    let preview = split(
        &doc.text,
        &SplitOptions {
            pattern: pattern.filter(|p| !p.trim().is_empty()),
            ..Default::default()
        },
    );
    if preview.chapters.is_empty() {
        return Err(AppError::bad_request("没有切出任何章节"));
    }
    let chapters: Vec<wl_engine::ImportChapter> = preview
        .chapters
        .iter()
        .map(|c| wl_engine::ImportChapter {
            idx: c.idx,
            title: c.title.clone(),
            body: c.body.clone(),
            draft: false,
        })
        .collect();

    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let settings_text = settings_text.unwrap_or_default();
    let checkpoint_path = import_checkpoint_path(
        &app,
        &checkpoint_key(
            &world_id,
            &chapters,
            &settings_text,
            settings.import.batch_chapters as usize,
            &settings.provider.model,
        ),
    );
    let job_id = spawn_import_job(
        app.clone(),
        state.db.clone(),
        state.jobs.clone(),
        world_id,
        chapters,
        settings_text,
        provider,
        settings.provider.model.clone(),
        settings.import_profiles(),
        settings.import.max_output_tokens,
        settings.limits.max_repairs,
        settings.limits.truncation_max_tokens,
        settings.import.batch_chapters as usize,
        checkpoint_path,
        settings.import.show_thinking,
    );
    Ok(json!({ "jobId": job_id }))
}

// ---------------------------------------------------------------------------
// 文件夹规划
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn import_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    files: Vec<ImportFileInput>,
    hint: Option<String>,
    use_agent: Option<bool>,
) -> Result<Value, AppError> {
    if files.is_empty() {
        return Err(AppError::bad_request("没有选择任何文件"));
    }
    let settings = Settings::load(&state.db)?;
    let max_files = settings.import.max_files;
    if files.len() > max_files {
        return Err(AppError::bad_request(format!(
            "一次最多导入 {max_files} 个文件，当前选了 {} 个（可在设置 → 导入里调整）",
            files.len()
        )));
    }
    let hint = hint.unwrap_or_default();
    let mut warnings = Vec::new();
    let mut cached = decode_files(files, settings.import.max_file_mb, &mut warnings)?;
    cached.sort_by(|a, b| natural_cmp(&a.key, &b.key));
    if cached.is_empty() {
        return Err(AppError::bad_request(
            "没有可导入的稿子：选中的文件都不是 txt / md / docx / epub，或内容为空",
        ));
    }

    let mut meta = heuristic_meta(&cached, &hint);
    let mut used_agent = false;
    let mut agent_split = false;
    let mut plan_cost = 0.0f64;
    let show_thinking = settings.import.show_thinking;

    if use_agent.unwrap_or(true) {
        if crate::providers::is_mock(&settings) {
            warnings.push("当前是离线演示模型：文件分类与标签来自本地规则".into());
        } else {
            match crate::providers::build(&settings) {
                Ok(provider) => {
                    let plan_observer = Arc::new(PlanObserver::new(app.clone(), show_thinking));
                    let mut ctx = AgentCtx::new(provider.as_ref(), &settings.provider.model)
                        .with_profiles(settings.import_profiles())
                        .with_observer(plan_observer.clone());
                    ctx.temperature = 0.2;
                    ctx.max_tokens = settings.import.max_output_tokens.max(512);
                    ctx.max_repairs = settings.limits.max_repairs;
                    ctx.max_tokens_ceiling = settings.limits.truncation_max_tokens;
                    emit_thought(
                        &app,
                        "plan",
                        "Librarian",
                        "plan",
                        "thinking",
                        0,
                        "开始阅读文件",
                        &format!("共 {} 个文件，先分清设定集、正文与草稿。", cached.len()),
                    );
                    let stop = spawn_heartbeat(
                        &app,
                        "plan",
                        "Librarian",
                        "plan",
                        "Librarian 正在规划".into(),
                    );
                    let planned = wl_agents::plan_import(&ctx, &build_brief(&cached), &hint).await;
                    stop.store(true, Ordering::SeqCst);
                    plan_observer.flush();
                    match planned {
                        Ok(out) => {
                            used_agent = true;
                            let notes = out.notes.clone();
                            merge_agent_plan(&mut meta, &mut cached, out);
                            emit_thought(
                                &app,
                                "plan",
                                "Librarian",
                                "plan",
                                "done",
                                0,
                                "文件归类完成",
                                &format!("{}；{}", meta.title, notes),
                            );
                        }
                        Err(e) => {
                            warnings.push(format!("Agent 规划失败，已按本地规则整理：{e}"));
                            emit_thought(
                                &app,
                                "plan",
                                "Librarian",
                                "plan",
                                "error",
                                0,
                                "Agent 规划失败",
                                &e.to_string(),
                            );
                        }
                    }
                    for t in ctx.take_traces() {
                        let usage = wl_llm::Usage {
                            prompt_tokens: t.prompt_tokens,
                            completion_tokens: t.completion_tokens,
                        };
                        plan_cost += wl_llm::cost_cny(&t.model, usage);
                        if !show_thinking || t.reasoning.trim().is_empty() {
                            continue;
                        }
                        emit_thought(
                            &app,
                            "plan",
                            "Librarian",
                            "plan",
                            "thought",
                            0,
                            "Librarian 的思考",
                            &t.reasoning,
                        );
                    }
                    if cached.iter().any(|f| {
                        matches!(f.role, ImportFileRole::Manuscript | ImportFileRole::Draft)
                    }) {
                        agent_split = plan_chapters_with_agent(
                            &app,
                            &ctx,
                            &mut cached,
                            settings.import.max_split_files,
                            show_thinking,
                            &mut plan_cost,
                            &mut warnings,
                        )
                        .await;
                        plan_observer.flush();
                    }
                }
                Err(e) => warnings.push(format!("Agent 规划不可用（{e}），已按本地规则整理")),
            }
        }
    }

    let session = Arc::new(ImportSession {
        files: cached,
        meta,
        hint,
        used_agent,
        agent_split,
        warnings,
        max_settings_chars: settings.import.max_settings_chars,
        plan_cost,
        created_at: std::time::Instant::now(),
    });
    let session_id = format!("import_{}", uuid::Uuid::new_v4().simple());
    let view = plan_view(&session_id, &session, &HashMap::new(), None);
    {
        let mut map = state
            .import_sessions
            .lock()
            .map_err(|_| AppError::new("import", "导入会话锁失效"))?;
        prune_sessions(&mut map);
        map.insert(session_id, session);
    }
    Ok(json!(view))
}

#[tauri::command]
pub fn import_resplit(
    state: State<'_, AppState>,
    session_id: String,
    pattern: Option<String>,
    roles: Option<Vec<RoleOverride>>,
) -> Result<Value, AppError> {
    let session = get_session(&state, &session_id)?;
    let overrides = role_map(roles);
    Ok(json!(plan_view(
        &session_id,
        &session,
        &overrides,
        pattern.as_deref()
    )))
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn import_run_plan(
    app: AppHandle,
    state: State<'_, AppState>,
    world_id: String,
    session_id: String,
    pattern: Option<String>,
    settings_text: Option<String>,
    roles: Option<Vec<RoleOverride>>,
    exclude: Option<Vec<i32>>,
    meta: Option<ImportMetaInput>,
) -> Result<Value, AppError> {
    let session = get_session(&state, &session_id)?;
    let overrides = role_map(roles);
    let exclude = exclude.unwrap_or_default();
    let built = build_preview(&session, &overrides, pattern.as_deref(), &exclude);
    if built.chapters.is_empty() {
        return Err(AppError::bad_request("没有可导入的正文，请检查文件归类"));
    }

    let mut world = state
        .db
        .get_world(&world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    apply_meta(&state.db, &mut world, &session, meta.as_ref())?;

    let settings_text = cap_settings(
        settings_text.unwrap_or_else(|| built.settings_text.clone()),
        session.max_settings_chars,
        &mut Vec::new(),
    )
    .0;
    let chapters: Vec<wl_engine::ImportChapter> = built
        .chapters
        .into_iter()
        .map(|c| wl_engine::ImportChapter {
            idx: c.idx,
            title: c.title,
            body: c.body,
            draft: c.draft,
        })
        .collect();

    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let checkpoint_path = import_checkpoint_path(
        &app,
        &checkpoint_key(
            &world_id,
            &chapters,
            &settings_text,
            settings.import.batch_chapters as usize,
            &settings.provider.model,
        ),
    );
    let job_id = spawn_import_job(
        app.clone(),
        state.db.clone(),
        state.jobs.clone(),
        world_id,
        chapters,
        settings_text,
        provider,
        settings.provider.model.clone(),
        settings.import_profiles(),
        settings.import.max_output_tokens,
        settings.limits.max_repairs,
        settings.limits.truncation_max_tokens,
        settings.import.batch_chapters as usize,
        checkpoint_path,
        settings.import.show_thinking,
    );
    Ok(json!({ "jobId": job_id }))
}

/// 断点文件路径：应用私有目录 + 内容指纹。
fn import_checkpoint_path(app: &AppHandle, key: &str) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("import-checkpoints").join(format!("{key}.json")))
}

/// 断点键：内容指纹而不是随机 session id。
///
/// 这样即便 App 重启、重新选同一摞文件、Agent 切出同样的章节，也能找到上次的断点。
fn checkpoint_key(
    world_id: &str,
    chapters: &[wl_engine::ImportChapter],
    settings_text: &str,
    batch_chapters: usize,
    model: &str,
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(world_id.as_bytes());
    hasher.update(model.as_bytes());
    hasher.update(&(batch_chapters as u64).to_le_bytes());
    hasher.update(settings_text.as_bytes());
    for chapter in chapters {
        hasher.update(&chapter.idx.to_le_bytes());
        hasher.update(chapter.title.as_bytes());
        hasher.update(&[u8::from(chapter.draft)]);
        hasher.update(chapter.body.as_bytes());
    }
    let hash = hasher.finalize().to_hex().to_string();
    format!("import-{}", &hash[..32])
}

fn get_session(state: &AppState, id: &str) -> Result<Arc<ImportSession>, AppError> {
    let map = state
        .import_sessions
        .lock()
        .map_err(|_| AppError::new("import", "导入会话锁失效"))?;
    map.get(id)
        .cloned()
        .ok_or_else(|| AppError::bad_request("导入会话已失效，请重新选择文件"))
}

/// 只保留最近 3 个会话：用户通常在「选文件夹 → 改归类」之间来回，不需要更多。
fn prune_sessions(map: &mut HashMap<String, Arc<ImportSession>>) {
    while map.len() >= 3 {
        let oldest = map
            .iter()
            .min_by_key(|(_, s)| s.created_at)
            .map(|(id, _)| id.clone());
        match oldest {
            Some(id) => {
                map.remove(&id);
            }
            None => break,
        }
    }
}

fn decode_files(
    inputs: Vec<ImportFileInput>,
    max_file_mb: usize,
    warnings: &mut Vec<String>,
) -> Result<Vec<CachedFile>, AppError> {
    let max_file_bytes = max_file_mb.max(1) * 1024 * 1024;
    let mut out = Vec::new();
    let mut total_chars = 0usize;
    for input in inputs {
        let key = if input.relative_path.trim().is_empty() {
            input.name.clone()
        } else {
            input.relative_path.replace('\\', "/")
        };
        let ext = Path::new(&input.name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "txt" | "text" | "md" | "markdown" | "docx" | "epub"
        ) {
            warnings.push(format!("{key}：格式不支持，已跳过"));
            continue;
        }
        let bytes = match STANDARD.decode(input.bytes_base64.as_bytes()) {
            Ok(b) => b,
            Err(e) => {
                warnings.push(format!("{key}：内容解码失败，已跳过（{e}）"));
                continue;
            }
        };
        if bytes.len() > max_file_bytes {
            warnings.push(format!(
                "{key}：超过 {} MB，已跳过（可在设置 → 导入里调整）",
                max_file_mb.max(1)
            ));
            continue;
        }
        let doc = match parse_bytes(&bytes, &input.name) {
            Ok(d) => d,
            Err(e) => {
                warnings.push(format!("{key}：解析失败，已跳过（{e}）"));
                continue;
            }
        };
        if doc.text.trim().is_empty() {
            warnings.push(format!("{key}：没有文字内容，已跳过"));
            continue;
        }
        let chars = doc.text.chars().count();
        if total_chars + chars > MAX_TOTAL_CHARS {
            warnings.push(format!(
                "稿件总量超过 {} 万字，后面的文件没有再读；请分批导入",
                MAX_TOTAL_CHARS / 10_000
            ));
            break;
        }
        total_chars += chars;
        let word_count = count_words_zh(&doc.text);
        let (role, reason) = heuristic_role(&key, &doc.text);
        out.push(CachedFile {
            key,
            name: input.name,
            relative_path: input.relative_path,
            text: doc.text,
            format: format_str(doc.format).to_string(),
            encoding: doc.encoding,
            word_count,
            role,
            reason,
            regions: None,
        });
    }
    Ok(out)
}

fn format_str(f: wl_ingest::DocFormat) -> &'static str {
    match f {
        wl_ingest::DocFormat::Txt => "txt",
        wl_ingest::DocFormat::Markdown => "md",
        wl_ingest::DocFormat::Docx => "docx",
        wl_ingest::DocFormat::Epub => "epub",
    }
}

// ---------------------------------------------------------------------------
// 本地规则：文件夹很脏，Agent 不可用时也得能给出合理结果
// ---------------------------------------------------------------------------

fn heuristic_role(path: &str, text: &str) -> (ImportFileRole, String) {
    let lower = path.to_lowercase();
    const DRAFT_HINTS: &[&str] = &[
        "草稿",
        "编辑区",
        "未入正文",
        "未发布",
        "未定稿",
        "片段",
        "废稿",
        "临时",
        "draft",
        "scratch",
        "editing",
        "wip",
    ];
    const SETTINGS_HINTS: &[&str] = &[
        "设定",
        "设置",
        "世界观",
        "人物",
        "角色",
        "人设",
        "大纲",
        "细纲",
        "剧情",
        "势力",
        "组织",
        "地图",
        "年表",
        "时间线",
        "纪元",
        "背景",
        "资料",
        "笔记",
        "档案",
        "setting",
        "world",
        "character",
        "outline",
        "lore",
        "profile",
        "note",
        "bible",
    ];
    for hint in DRAFT_HINTS {
        if lower.contains(hint) {
            return (
                ImportFileRole::Draft,
                format!("路径含「{hint}」，按编辑区/草稿处理"),
            );
        }
    }
    for hint in SETTINGS_HINTS {
        if lower.contains(hint) {
            return (
                ImportFileRole::Settings,
                format!("路径含「{hint}」，按设定集处理"),
            );
        }
    }
    let headings = count_chapter_headings(text);
    if headings >= 2 {
        return (
            ImportFileRole::Manuscript,
            format!("正文里有 {headings} 个章节标题，按正文处理"),
        );
    }
    let sheet_lines = count_sheet_lines(text);
    if sheet_lines >= 4 {
        return (
            ImportFileRole::Settings,
            format!("检测到 {sheet_lines} 行人物/设定条目，按设定集处理"),
        );
    }
    (
        ImportFileRole::Manuscript,
        "未发现设定集特征，按正文处理".into(),
    )
}

fn is_heading_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.chars().count() > 60 {
        return false;
    }
    if matches!(t, "序章" | "楔子" | "引子" | "序幕" | "尾声" | "后记") {
        return true;
    }
    if t.to_ascii_lowercase().starts_with("chapter ") {
        return true;
    }
    let Some(rest) = t.strip_prefix('第') else {
        return false;
    };
    let rest = rest.trim_start_matches(|c: char| {
        c.is_ascii_digit() || "零一二三四五六七八九十百千万两".contains(c)
    });
    matches!(
        rest.chars().next(),
        Some('章')
            | Some('回')
            | Some('节')
            | Some('卷')
            | Some('幕')
            | Some('篇')
            | Some('部')
            | Some('集')
            | Some('折')
            | Some('话')
            | Some('日')
    )
}

fn count_chapter_headings(text: &str) -> usize {
    text.lines()
        .take(600)
        .filter(|l| is_heading_line(l))
        .count()
}

fn count_sheet_lines(text: &str) -> usize {
    const FIELDS: &[&str] = &[
        "姓名", "性别", "年龄", "身高", "身份", "职业", "外貌", "性格", "能力", "背景", "阵营",
        "势力", "关系", "弱点", "欲望", "恐惧",
    ];
    text.lines()
        .take(600)
        .filter(|line| {
            let t = line.trim();
            FIELDS.iter().any(|f| {
                t.strip_prefix(f)
                    .is_some_and(|rest| rest.starts_with('：') || rest.starts_with(':'))
            })
        })
        .count()
}

fn heuristic_meta(files: &[CachedFile], hint: &str) -> SessionMeta {
    let body_text = files
        .iter()
        .filter(|f| !matches!(f.role, ImportFileRole::Settings))
        .map(|f| f.text.as_str())
        .chain(files.iter().map(|f| f.text.as_str()))
        .collect::<Vec<_>>()
        .join("\n");
    let scan: String = body_text.chars().take(60_000).collect();

    let tags = infer_tags(&scan);
    let genre = tags
        .iter()
        .find(|t| is_genre_tag(t))
        .cloned()
        .or_else(|| tags.first().cloned())
        .unwrap_or_else(|| "未分类".into());

    let mut meta = SessionMeta {
        title: common_root(files).unwrap_or_else(|| {
            files
                .iter()
                .find(|f| !matches!(f.role, ImportFileRole::Ignore))
                .map(|f| clean_file_stem(&f.name))
                .filter(|t| !t.is_empty())
                .unwrap_or_default()
        }),
        premise: first_paragraph(&scan),
        genre,
        tags,
        tone: infer_tone(&scan),
        notes: String::new(),
    };
    if !hint.trim().is_empty() && meta.title.is_empty() {
        meta.title = clean_inline(hint, 24);
    }
    meta.tags = sanitize_tags(std::mem::take(&mut meta.tags), &meta.genre);
    meta
}

fn common_root(files: &[CachedFile]) -> Option<String> {
    let mut firsts: Vec<&str> = Vec::new();
    for f in files {
        if f.relative_path.trim().is_empty() {
            return None;
        }
        let mut parts = f.key.split('/');
        let first = parts.next()?;
        parts.next()?;
        firsts.push(first);
    }
    let first = *firsts.first()?;
    if firsts.iter().all(|f| *f == first) {
        let cleaned = clean_inline(first, 24);
        if !cleaned.is_empty() && !is_generic_folder(&cleaned) {
            return Some(cleaned);
        }
    }
    None
}

fn is_generic_folder(name: &str) -> bool {
    matches!(
        name.trim(),
        "小说" | "正文" | "文档" | "新建文件夹" | "下载" | "Downloads" | "download"
    )
}

fn clean_file_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let mut t = stem.trim();
    t = t.trim_start_matches(|c: char| {
        c.is_ascii_digit() || c == '-' || c == '_' || c == '.' || c == ' '
    });
    for suffix in [
        "全本",
        "完本",
        "正文",
        "设定集",
        "设定",
        "终稿",
        "初稿",
        "草稿",
        "存稿",
    ] {
        if let Some(stripped) = t.strip_suffix(suffix) {
            t = stripped.trim_end_matches(['-', '_', ' ']);
            break;
        }
    }
    let cleaned = clean_inline(t, 40);
    if cleaned.is_empty() {
        clean_inline(stem, 40)
    } else {
        cleaned
    }
}

fn clean_inline(text: &str, max_chars: usize) -> String {
    let s = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s
        .trim()
        .trim_matches(|c| c == '#' || c == '《' || c == '》');
    if s.chars().count() > max_chars {
        s.chars().take(max_chars).collect()
    } else {
        s.to_string()
    }
}

/// 清洗一段散文：只 trim 并折叠多余空白，**不截断**。
///
/// 世界页的「一句话前提」要完整展示 Agent 给出的前提，`clean_inline` 的硬截断
/// 会让长句变成半句话，所以这里保留全部内容。
fn clean_prose(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_paragraph(text: &str) -> String {
    let mut picked: Vec<&str> = Vec::new();
    let mut total = 0usize;
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || is_heading_line(t) || t.chars().count() < 8 {
            continue;
        }
        picked.push(t);
        total += t.chars().count();
        if total >= 80 {
            break;
        }
    }
    let joined = picked.join(" ");
    if joined.chars().count() > 800 {
        let mut s: String = joined.chars().take(800).collect();
        s.push('…');
        s
    } else {
        joined
    }
}

/// 类型标签用词表。分数不是科学，只用来给「离线模式」一个像样的起点。
const TAG_HINTS: &[(&str, &[&str], u32)] = &[
    (
        "硬科幻",
        &["硬科幻", "轨道", "推进器", "热力学", "曲率", "工程", "物理"],
        1,
    ),
    (
        "科幻",
        &[
            "科幻",
            "星际",
            "宇宙",
            "飞船",
            "殖民",
            "量子",
            "机器人",
            "基因",
        ],
        1,
    ),
    ("赛博朋克", &["赛博", "义体", "霓虹", "黑客", "财阀"], 2),
    (
        "末世",
        &["末世", "废土", "丧尸", "灾变", "幸存者", "避难所"],
        1,
    ),
    ("太空歌剧", &["星舰", "帝国", "星区", "舰队"], 1),
    (
        "悬疑",
        &[
            "悬疑", "案件", "凶手", "真相", "线索", "推理", "失踪", "尸体",
        ],
        1,
    ),
    ("惊悚", &["惊悚", "恐怖", "诡异", "怪谈", "诅咒"], 1),
    ("克苏鲁", &["克苏鲁", "不可名状", "旧日", "古神"], 2),
    ("奇幻", &["魔法", "巫师", "精灵", "巨龙", "咒语", "法师"], 1),
    ("玄幻", &["修炼", "灵气", "宗门", "丹药", "元婴", "飞升"], 1),
    ("武侠", &["江湖", "门派", "秘籍", "内力", "镖局"], 1),
    ("历史", &["王朝", "皇帝", "将军", "史书", "宫廷"], 1),
    ("言情", &["爱情", "心动", "告白", "恋人", "暗恋", "婚约"], 1),
    ("BL", &["BL", "耽美", "双男主", "两个男人"], 2),
    ("GL", &["GL", "百合", "双女主"], 2),
    ("群像", &["群像", "多主角", "众人"], 1),
    ("无限流", &["无限流", "主神", "轮回", "副本"], 2),
    ("军事", &["军队", "战争", "战场", "番号", "战役"], 1),
    ("政治", &["议会", "政权", "派系", "选举", "官僚"], 1),
    ("校园", &["校园", "高中", "大学", "教室", "社团"], 1),
    ("都市", &["都市", "公司", "写字楼", "地铁", "公寓"], 1),
];

fn infer_tags(text: &str) -> Vec<String> {
    let mut scored: Vec<(&str, u32)> = TAG_HINTS
        .iter()
        .filter_map(|(tag, words, weight)| {
            let score: u32 = words
                .iter()
                .map(|w| text.matches(w).count() as u32)
                .sum::<u32>()
                * weight;
            (score > 0).then_some((*tag, score))
        })
        .collect();
    // 出现次数接近时按词表顺序，避免「悬疑」因为一个词反复出现压过整本书的类型。
    scored.sort_by_key(|a| std::cmp::Reverse(a.1));
    scored
        .into_iter()
        .take(6)
        .map(|(t, _)| t.to_string())
        .collect()
}

fn is_genre_tag(tag: &str) -> bool {
    matches!(
        tag,
        "科幻"
            | "硬科幻"
            | "赛博朋克"
            | "末世"
            | "太空歌剧"
            | "悬疑"
            | "惊悚"
            | "克苏鲁"
            | "奇幻"
            | "玄幻"
            | "武侠"
            | "历史"
            | "言情"
            | "都市"
            | "校园"
            | "军事"
            | "无限流"
    )
}

fn infer_tone(text: &str) -> String {
    let score = |words: &[&str]| -> usize { words.iter().map(|w| text.matches(w).count()).sum() };
    let candidates = [
        (
            "冷峻克制",
            score(&["冷", "灰", "雨", "沉默", "铁", "血", "锈"]),
        ),
        ("明亮轻快", score(&["阳光", "笑", "春", "暖", "花", "亮"])),
        ("荒诞", score(&["荒诞", "滑稽", "荒谬", "古怪"])),
        ("史诗厚重", score(&["史诗", "王朝", "战争", "命运", "纪元"])),
        ("低饱和 · 潮湿", score(&["潮湿", "雾", "霉", "湿", "阴"])),
    ];
    candidates
        .into_iter()
        .max_by_key(|(_, s)| *s)
        .filter(|(_, s)| *s >= 3)
        .map(|(t, _)| t.to_string())
        .unwrap_or_else(|| "未定".into())
}

fn sanitize_tags(raw: Vec<String>, genre: &str) -> Vec<String> {
    const EMPTY: &[&str] = &["小说", "故事", "长篇", "作品", "未分类", "无"];
    let mut out: Vec<String> = Vec::new();
    let push = |list: &mut Vec<String>, t: String| {
        let t = t
            .trim()
            .trim_start_matches('#')
            .trim_matches(|c| c == '《' || c == '》')
            .trim()
            .to_string();
        if t.is_empty() || t.chars().count() > 16 || EMPTY.contains(&t.as_str()) {
            return;
        }
        if !list.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
            list.push(t);
        }
    };
    let g = genre.trim();
    if !g.is_empty() && !EMPTY.contains(&g) {
        push(&mut out, g.to_string());
    }
    for t in raw {
        push(&mut out, t);
        if out.len() >= 8 {
            break;
        }
    }
    out.truncate(8);
    out
}

fn build_brief(files: &[CachedFile]) -> String {
    let mut brief = String::new();
    for (i, f) in files.iter().take(BRIEF_MAX_FILES).enumerate() {
        let sample: String = f.text.chars().take(SAMPLE_CHARS).collect();
        brief.push_str(&format!(
            "{}. path：{}\n   文件名：{}｜格式：{}｜字数：{}\n   开头：{}\n",
            i + 1,
            f.key,
            f.name,
            f.format,
            f.word_count,
            sample.replace('\n', " / ")
        ));
    }
    if files.len() > BRIEF_MAX_FILES {
        brief.push_str(&format!(
            "\n另有 {} 个文件未附摘要，请同样按文件名给出 role。",
            files.len() - BRIEF_MAX_FILES
        ));
    }
    brief
}

fn merge_agent_plan(meta: &mut SessionMeta, files: &mut [CachedFile], out: ImportPlanOutput) {
    if !out.title.trim().is_empty() {
        meta.title = clean_inline(&out.title, 120);
    }
    if !out.premise.trim().is_empty() {
        // premise 是「一句话前提」的主体，绝不能被截断。
        meta.premise = clean_prose(&out.premise);
    }
    if !out.genre.trim().is_empty() {
        meta.genre = clean_inline(&out.genre, 16);
    }
    if !out.tone.trim().is_empty() {
        meta.tone = clean_inline(&out.tone, 24);
    }
    if !out.notes.trim().is_empty() {
        meta.notes = clean_inline(&out.notes, 200);
    }
    let mut tags = out.tags;
    tags.extend(std::mem::take(&mut meta.tags));
    meta.tags = sanitize_tags(tags, &meta.genre);

    for planned in out.files {
        let Some(role) = ImportFileRole::parse(&planned.role) else {
            continue;
        };
        let Some(idx) = find_file_index(files, &planned.path) else {
            continue;
        };
        files[idx].role = role;
        if !planned.reason.trim().is_empty() {
            files[idx].reason = clean_inline(&planned.reason, 60);
        }
    }
}

fn find_file_index(files: &[CachedFile], path: &str) -> Option<usize> {
    let key = path.trim().replace('\\', "/");
    if key.is_empty() {
        return None;
    }
    if let Some(i) = files
        .iter()
        .position(|f| f.key.replace('\\', "/") == key || f.relative_path.replace('\\', "/") == key)
    {
        return Some(i);
    }
    let base = key.rsplit('/').next().unwrap_or(&key);
    let matches: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.name == base)
        .map(|(i, _)| i)
        .collect();
    (matches.len() == 1).then(|| matches[0])
}

// ---------------------------------------------------------------------------
// 预览与落库
// ---------------------------------------------------------------------------

async fn plan_chapters_with_agent(
    app: &AppHandle,
    ctx: &AgentCtx<'_>,
    files: &mut [CachedFile],
    max_split_files: usize,
    show_thinking: bool,
    plan_cost: &mut f64,
    warnings: &mut Vec<String>,
) -> bool {
    let mut any = false;
    let mut calls = 0usize;
    for f in files.iter_mut() {
        if !matches!(f.role, ImportFileRole::Manuscript | ImportFileRole::Draft) {
            continue;
        }
        if calls >= max_split_files.max(1) {
            warnings.push(format!(
                "{}：超过 {} 个文件，后面的改用正则切章",
                f.key,
                max_split_files.max(1)
            ));
            break;
        }
        let total_lines = f.text.lines().count();
        if total_lines < 2 {
            continue;
        }
        calls += 1;
        emit_thought(
            app,
            "plan",
            "Editor",
            "split",
            "thinking",
            0,
            "开始切章",
            &format!(
                "{}（{} 行 / {} 字）：Agent 会自己读结构、决定导入层级与范围。",
                f.key, total_lines, f.word_count
            ),
        );
        let observer = tool_observer(app, "Editor", show_thinking);
        let result = wl_agents::split_chapters(ctx, &f.key, &f.text, Some(&observer)).await;
        // 工具循环每一轮都会留下 trace；统一结算，规划页能看到这笔钱花在哪。
        let traces = ctx.take_traces();
        let mut tokens = 0u32;
        let mut spend = 0.0f64;
        for t in &traces {
            let usage = wl_llm::Usage {
                prompt_tokens: t.prompt_tokens,
                completion_tokens: t.completion_tokens,
            };
            spend += wl_llm::cost_cny(&t.model, usage);
            tokens += t.prompt_tokens + t.completion_tokens;
        }
        *plan_cost += spend;
        if !traces.is_empty() {
            emit_thought(
                app,
                "plan",
                "Editor",
                "split",
                "done",
                0,
                "切章调用完成",
                &format!(
                    "{}：{} 轮调用，{tokens} tokens，¥{spend:.4}",
                    f.key,
                    traces.len()
                ),
            );
        }
        match result {
            Ok(out) => {
                let notes = out.notes.clone();
                let regions = normalize_regions(out, total_lines, &f.name);
                if regions.is_empty() {
                    warnings.push(format!("{}：Agent 没给出可用章节区间，改用正则", f.key));
                    emit_thought(
                        app,
                        "plan",
                        "Editor",
                        "split",
                        "error",
                        0,
                        "切章结果不可用",
                        &format!("{}：没有合法区间，已回退正则", f.key),
                    );
                } else {
                    emit_thought(
                        app,
                        "plan",
                        "Editor",
                        "split",
                        "done",
                        0,
                        "切章完成",
                        &format!(
                            "{}：{} 个导入单元{}",
                            f.key,
                            regions.len(),
                            if notes.trim().is_empty() {
                                String::new()
                            } else {
                                format!("（{notes}）")
                            }
                        ),
                    );
                    f.regions = Some(regions);
                    any = true;
                }
            }
            Err(e) => {
                warnings.push(format!("{}：Agent 切章失败，改用正则（{e}）", f.key));
                emit_thought(
                    app,
                    "plan",
                    "Editor",
                    "split",
                    "error",
                    0,
                    "切章失败",
                    &format!("{}：{e}", f.key),
                );
            }
        }
    }
    any
}

/// 归一化 Agent 返回的区间：
/// - 行号必须在文件范围内，按 start_line 升序；
/// - 每章结束行取 `end_line` 与「下一章起点 - 1」的较小值，不重叠；
/// - 模型没给标题时用文件名/序号兜底。
fn normalize_regions(
    out: wl_agents::ChapterSplitOutput,
    total_lines: usize,
    file_name: &str,
) -> Vec<ChapterRegion> {
    let mut picked: Vec<ChapterRegion> = Vec::new();
    for item in out.chapters {
        let start = item.start_line as usize;
        if start == 0 || start > total_lines {
            continue;
        }
        if picked.iter().any(|r| r.start_line == item.start_line) {
            continue;
        }
        let end = item
            .end_line
            .map(|v| v as usize)
            .filter(|v| *v >= start)
            .map(|v| v.min(total_lines));
        let title = item.title.trim().to_string();
        picked.push(ChapterRegion {
            title,
            start_line: item.start_line,
            end_line: end.map(|v| v as u32),
            level: item.level.unwrap_or(1).clamp(1, 9),
        });
        if picked.len() >= 2_000 {
            break;
        }
    }
    picked.sort_by_key(|r| r.start_line);
    for i in 0..picked.len() {
        let next_start = picked.get(i + 1).map(|r| r.start_line);
        if let Some(next_start) = next_start {
            let limit = next_start.saturating_sub(1);
            let end = picked[i]
                .end_line
                .unwrap_or(limit)
                .min(limit)
                .max(picked[i].start_line);
            picked[i].end_line = Some(end);
        } else if picked[i].end_line.is_none() {
            picked[i].end_line = Some(total_lines.min(u32::MAX as usize) as u32);
        }
        picked[i].end_line = picked[i]
            .end_line
            .map(|end| end.min(total_lines.min(u32::MAX as usize) as u32));
    }
    picked.retain(|r| r.end_line.is_some_and(|end| end >= r.start_line));
    let single = picked.len() == 1;
    for (i, r) in picked.iter_mut().enumerate() {
        if r.title.is_empty() {
            r.title = if single && !file_name.is_empty() {
                clean_file_stem(file_name)
            } else {
                String::new()
            };
            if r.title.is_empty() {
                r.title = format!("第{}章", i + 1);
            }
        }
    }
    picked
}

fn same_heading(title: &str, line: &str) -> bool {
    fn norm(s: &str) -> String {
        s.trim()
            .trim_matches(|c: char| {
                matches!(
                    c,
                    '《' | '》' | '「' | '」' | '『' | '』' | '"' | '\'' | '【' | '】'
                )
            })
            .trim()
            .to_string()
    }
    norm(title) == norm(line)
}

fn role_map(roles: Option<Vec<RoleOverride>>) -> HashMap<String, ImportFileRole> {
    roles
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            ImportFileRole::parse(&r.role).map(|role| (r.path.replace('\\', "/"), role))
        })
        .collect()
}

fn effective_role(
    file: &CachedFile,
    overrides: &HashMap<String, ImportFileRole>,
) -> ImportFileRole {
    overrides
        .get(&file.key.replace('\\', "/"))
        .or_else(|| overrides.get(&file.name))
        .copied()
        .unwrap_or(file.role)
}

fn build_preview(
    session: &ImportSession,
    overrides: &HashMap<String, ImportFileRole>,
    pattern: Option<&str>,
    exclude: &[i32],
) -> BuiltPreview {
    let mut warnings = session.warnings.clone();
    let mut sorted: Vec<&CachedFile> = session.files.iter().collect();
    sorted.sort_by(|a, b| natural_cmp(&a.key, &b.key));

    let mut settings = String::new();
    for f in sorted
        .iter()
        .filter(|f| effective_role(f, overrides) == ImportFileRole::Settings)
    {
        if !settings.is_empty() {
            settings.push_str("\n\n");
        }
        settings.push_str(&format!("## {}\n{}", f.key, f.text));
    }
    let settings_text = cap_settings(settings, session.max_settings_chars, &mut warnings).0;

    let mut chapters: Vec<BuiltChapter> = Vec::new();
    let mut idx = 0i32;
    let use_agent_regions = pattern.is_none_or(|p| p.trim().is_empty());
    for draft in [false, true] {
        for f in sorted.iter().filter(|f| {
            let role = effective_role(f, overrides);
            if draft {
                role == ImportFileRole::Draft
            } else {
                role == ImportFileRole::Manuscript
            }
        }) {
            if use_agent_regions {
                if let Some(regions) = f.regions.as_ref() {
                    let lines: Vec<&str> = f.text.lines().collect();
                    if regions.first().is_some_and(|r| r.start_line > 1) {
                        warnings.push(format!(
                            "{}：Agent 判定开头 {} 行为书名/目录等前置内容，已跳过",
                            f.key,
                            regions[0].start_line - 1
                        ));
                    }
                    for (ri, region) in regions.iter().enumerate() {
                        let start = (region.start_line as usize)
                            .saturating_sub(1)
                            .min(lines.len());
                        let end = region
                            .end_line
                            .map(|v| v as usize)
                            .or_else(|| {
                                regions
                                    .get(ri + 1)
                                    .map(|r| (r.start_line as usize).saturating_sub(1))
                            })
                            .unwrap_or(lines.len())
                            .min(lines.len());
                        if end <= start {
                            continue;
                        }
                        let body_start = if same_heading(&region.title, lines[start]) {
                            start + 1
                        } else {
                            start
                        };
                        let body = lines[body_start.min(end)..end].join("\n");
                        if body.trim().is_empty() {
                            continue;
                        }
                        idx += 1;
                        let title = if region.title.trim().is_empty() {
                            format!("第{idx}章")
                        } else {
                            region.title.trim().to_string()
                        };
                        chapters.push(BuiltChapter {
                            idx,
                            title,
                            word_count: count_words_zh(&body),
                            body,
                            draft,
                            source_file: f.key.clone(),
                            level: region.level,
                        });
                    }
                    continue;
                }
                warnings.push(format!("{}：没有 Agent 切章结果，改用正则", f.key));
            }
            let preview = split(
                &f.text,
                &SplitOptions {
                    pattern: pattern.filter(|p| !p.trim().is_empty()).map(str::to_string),
                    ..Default::default()
                },
            );
            for w in &preview.warnings {
                warnings.push(format!("{}：{}", f.key, w));
            }
            let single = preview.chapters.len() == 1;
            for c in preview.chapters {
                idx += 1;
                let mut title = c.title.trim().to_string();
                if single && is_fallback_title(&title) {
                    let stem = clean_file_stem(&f.name);
                    if !stem.is_empty() {
                        title = stem;
                    }
                }
                if title.is_empty() {
                    title = format!("第{idx}章");
                }
                chapters.push(BuiltChapter {
                    idx,
                    title,
                    word_count: c.word_count,
                    body: c.body,
                    draft,
                    source_file: f.key.clone(),
                    level: 1,
                });
            }
        }
    }

    // 排除后重新编号，保证章节严格连续（状态层要求上一章 +1）。
    let mut out = Vec::with_capacity(chapters.len());
    let mut next = 0i32;
    for mut ch in chapters {
        if exclude.contains(&ch.idx) {
            continue;
        }
        next += 1;
        ch.idx = next;
        out.push(ch);
    }
    let total_words = out.iter().map(|c| c.word_count).sum();
    BuiltPreview {
        chapters: out,
        settings_text,
        total_words,
        warnings,
    }
}

fn is_fallback_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty() || (t.starts_with('第') && t.ends_with('节')) || matches!(t, "按长度切分" | "片段")
}

fn cap_settings(mut text: String, limit: usize, warnings: &mut Vec<String>) -> (String, bool) {
    if text.chars().count() > limit {
        let truncated: String = text.chars().take(limit).collect();
        text = truncated;
        warnings.push(format!(
            "设定集超过 {limit} 字，已截断；可在设置 → 导入里调高上限"
        ));
        return (text, true);
    }
    (text, false)
}

fn plan_view(
    session_id: &str,
    session: &ImportSession,
    overrides: &HashMap<String, ImportFileRole>,
    pattern: Option<&str>,
) -> ImportPlanView {
    let built = build_preview(session, overrides, pattern, &[]);
    let files: Vec<PlanFileView> = session
        .files
        .iter()
        .map(|f| {
            let role = effective_role(f, overrides);
            PlanFileView {
                path: f.key.clone(),
                name: f.name.clone(),
                relative_path: f.relative_path.clone(),
                format: f.format.clone(),
                encoding: f.encoding.clone(),
                word_count: f.word_count,
                role: role.as_str().to_string(),
                reason: if role == f.role {
                    f.reason.clone()
                } else {
                    "你在预览里手动指定".into()
                },
            }
        })
        .collect();
    ImportPlanView {
        session_id: session_id.to_string(),
        title: session.meta.title.clone(),
        premise: session.meta.premise.clone(),
        genre: session.meta.genre.clone(),
        tags: session.meta.tags.clone(),
        tone: session.meta.tone.clone(),
        notes: session.meta.notes.clone(),
        files,
        chapters: built
            .chapters
            .iter()
            .map(|c| PlanChapterView {
                idx: c.idx,
                title: c.title.clone(),
                word_count: c.word_count,
                draft: c.draft,
                source_file: c.source_file.clone(),
                level: c.level,
            })
            .collect(),
        settings_text: built.settings_text,
        total_words: built.total_words,
        warnings: built.warnings,
        used_agent: session.used_agent,
        agent_split: session.agent_split,
        plan_cost: session.plan_cost,
    }
}

/// 把 Agent / 用户的元信息补进世界：只填空位，不覆盖用户已经写下的内容。
fn apply_meta(
    db: &Db,
    world: &mut World,
    session: &ImportSession,
    input: Option<&ImportMetaInput>,
) -> Result<(), AppError> {
    let meta = &session.meta;
    // 一旦导入过稿子，入口方式就不再是「从零孵化」。
    world.entry_mode = EntryMode::Import;
    let pick = |value: &Option<String>, fallback: &str, current: &str| -> String {
        let value = value.as_deref().map(str::trim).unwrap_or("");
        if !value.is_empty() {
            return value.to_string();
        }
        let fallback = fallback.trim();
        if !fallback.is_empty() {
            return fallback.to_string();
        }
        current.to_string()
    };
    let blank = |s: &str| {
        let s = s.trim();
        s.is_empty() || matches!(s, "未命名世界" | "未定" | "未分类")
    };

    let title = pick(
        &input.and_then(|m| m.title.clone()),
        &meta.title,
        &world.title,
    );
    if blank(&world.title) || input.and_then(|m| m.title.as_ref()).is_some() {
        world.title = title;
    }
    if blank(&world.premise) {
        world.premise = pick(
            &input.and_then(|m| m.premise.clone()),
            &meta.premise,
            &world.premise,
        );
    }
    if blank(&world.genre) {
        world.genre = pick(
            &input.and_then(|m| m.genre.clone()),
            &meta.genre,
            &world.genre,
        );
    }
    if blank(&world.tone) {
        world.tone = pick(&input.and_then(|m| m.tone.clone()), &meta.tone, &world.tone);
    }
    let mut tags = std::mem::take(&mut world.tags);
    if let Some(extra) = input.and_then(|m| m.tags.clone()) {
        tags.extend(extra);
    }
    tags.extend(meta.tags.clone());
    world.tags = sanitize_tags(tags, &world.genre);
    if world.title.trim().is_empty() {
        world.title = "未命名世界".into();
    }
    db.update_world_meta(world)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 任务与报告
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn spawn_import_job(
    app: AppHandle,
    db: Db,
    jobs: JobManager,
    world_id: String,
    chapters: Vec<wl_engine::ImportChapter>,
    settings_text: String,
    provider: Arc<dyn LlmProvider>,
    model: String,
    agents: wl_agents::AgentProfiles,
    max_output_tokens: u32,
    max_repairs: u32,
    max_tokens_ceiling: u32,
    batch_chapters: usize,
    checkpoint_path: Option<PathBuf>,
    show_thinking: bool,
) -> String {
    let (job_id, cancel) = jobs.create("import", &world_id);
    let job = job_id.clone();
    let resumable = checkpoint_path.is_some();

    tauri::async_runtime::spawn(async move {
        let _guard = crate::jobs::JobGuard::new(&jobs, &job);
        let before = entity_counts(&db, &world_id);
        let sink = Arc::new(TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
        sink.emit(wl_engine::EngineEvent::Progress {
            stage: "parse".into(),
            progress: 0.02,
            message: "整理章节与设定".into(),
            cost_cny: 0.0,
        });
        let deps = wl_engine::EngineDeps {
            db: &db,
            provider: provider.as_ref(),
            model: &model,
            temperature: 0.3,
            agents,
            observer: None,
            sink,
            cancel,
        };
        let opts = wl_engine::ImportOptions {
            world_id: world_id.clone(),
            chapters,
            settings_text,
            budget_cny: 0.0,
            max_output_tokens,
            max_repairs,
            max_tokens_ceiling,
            batch_chapters,
            checkpoint_path,
            show_thinking,
        };
        match wl_engine::run_import(deps, opts).await {
            Ok(report) => {
                jobs.set_report(&job, frontend_report(&db, &world_id, &report, &before));
                jobs.finish(&job);
                tracing::info!("import done: {:?}", report);
            }
            Err(err) => {
                jobs.fail(&job);
                tracing::error!("import failed: {err}");
                // 必须让前端知道失败了，否则进度条永远停在原地。
                let _ = app.emit(
                    "job://error",
                    json!({
                        "jobId": job,
                        "message": err.to_string(),
                        "resumable": resumable
                    }),
                );
            }
        }
    });

    job_id
}

fn entity_counts(db: &Db, world_id: &str) -> HashMap<&'static str, usize> {
    let mut counts = HashMap::new();
    if let Ok(state) = db.load_state(world_id) {
        for e in &state.entities {
            *counts.entry(kind_key(e.kind)).or_insert(0) += 1;
        }
    }
    counts
}

fn kind_key(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Character => "character",
        EntityKind::Location => "location",
        EntityKind::Faction => "faction",
        EntityKind::Item => "item",
        _ => "concept",
    }
}

/// 把引擎报告翻译成前端 `ImportReport` 契约（camelCase、按实体类别分组）。
fn frontend_report(
    db: &Db,
    world_id: &str,
    report: &wl_engine::ImportReport,
    before: &HashMap<&'static str, usize>,
) -> Value {
    let after = entity_counts(db, world_id);
    let entity_stats: Vec<Value> = [
        ("character", "角色"),
        ("location", "地点"),
        ("faction", "势力"),
        ("item", "物品"),
        ("concept", "概念"),
    ]
    .iter()
    .map(|(kind, label)| {
        let count = after.get(kind).copied().unwrap_or(0);
        let prev = before.get(kind).copied().unwrap_or(0);
        json!({
            "kind": kind,
            "label": label,
            "count": count,
            "added": count.saturating_sub(prev),
        })
    })
    .collect();

    let conflicts: Vec<Value> = report
        .conflicts
        .iter()
        .enumerate()
        .map(|(i, c)| {
            json!({
                "id": format!("cf{i}"),
                "entityName": c.entity,
                "field": c.field,
                "settingText": c.setting,
                "manuscriptText": c.text,
                "chapterIdx": c.chapter,
                "lineStart": 0,
                "lineEnd": 0,
                "quote": "",
            })
        })
        .collect();

    let duplicates: Vec<Value> = report
        .duplicates
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let primary = d.names.first().cloned().unwrap_or_else(|| "未知".into());
            let secondary = d.names.get(1).cloned().unwrap_or_default();
            json!({
                "id": format!("dup{i}"),
                "primary": {"name": primary, "aliases": [], "chapter": 0},
                "secondary": {"name": secondary, "aliases": [], "chapter": 0},
                "confidence": 0.6,
            })
        })
        .collect();

    json!({
        "entityStats": entity_stats,
        "conflicts": conflicts,
        "duplicates": duplicates,
        "factsAdded": report.facts,
        "hooksFound": report.hooks,
        "costCny": report.cost_cny,
        "cacheHitTokens": report.cache_hit_tokens,
        "cacheMissTokens": report.cache_miss_tokens,
        "warnings": report.warnings,
    })
}

// ---------------------------------------------------------------------------
// 排序工具
// ---------------------------------------------------------------------------

/// 自然排序：`第2章` 排在 `第10章` 前面，而不是字典序反过来。
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let ta = natural_tokens(a);
    let tb = natural_tokens(b);
    for (x, y) in ta.iter().zip(tb.iter()) {
        let ord = match (x, y) {
            (NatToken::Num(x), NatToken::Num(y)) => x.cmp(y),
            (NatToken::Text(x), NatToken::Text(y)) => x.cmp(y),
            _ => x.is_num().cmp(&y.is_num()),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    ta.len().cmp(&tb.len()).then_with(|| a.cmp(b))
}

enum NatToken {
    Num(u64),
    Text(String),
}

impl NatToken {
    fn is_num(&self) -> bool {
        matches!(self, NatToken::Num(_))
    }
}

fn natural_tokens(s: &str) -> Vec<NatToken> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut digits = None;
    for ch in s.chars() {
        let is_digit = ch.is_ascii_digit();
        if let Some(prev) = digits {
            if prev != is_digit && !buf.is_empty() {
                out.push(make_token(std::mem::take(&mut buf), prev));
            }
        }
        digits = Some(is_digit);
        buf.push(ch);
    }
    if let Some(d) = digits {
        if !buf.is_empty() {
            out.push(make_token(buf, d));
        }
    }
    out
}

fn make_token(buf: String, digits: bool) -> NatToken {
    if digits {
        NatToken::Num(buf.parse::<u64>().unwrap_or(u64::MAX))
    } else {
        NatToken::Text(buf.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached(key: &str, text: &str, role: ImportFileRole) -> CachedFile {
        CachedFile {
            key: key.into(),
            name: key.rsplit('/').next().unwrap_or(key).into(),
            relative_path: key.into(),
            text: text.into(),
            format: "txt".into(),
            encoding: "utf-8".into(),
            word_count: count_words_zh(text),
            role,
            reason: String::new(),
            regions: None,
        }
    }

    #[test]
    fn preview_merges_files_and_marks_drafts() {
        let session = ImportSession {
            files: vec![
                cached(
                    "书/正文/第一章.txt",
                    "第一章 起点\n他推开门。",
                    ImportFileRole::Manuscript,
                ),
                cached(
                    "书/正文/第二章.txt",
                    "第二章 风\n门外有风。",
                    ImportFileRole::Manuscript,
                ),
                cached(
                    "书/编辑区/片段.txt",
                    "他还没想好要不要出去。",
                    ImportFileRole::Draft,
                ),
                cached(
                    "书/设定/人物.md",
                    "姓名：林昭\n年龄：二十七",
                    ImportFileRole::Settings,
                ),
            ],
            meta: SessionMeta::default(),
            hint: String::new(),
            used_agent: false,
            agent_split: false,
            warnings: Vec::new(),
            max_settings_chars: 60_000,
            plan_cost: 0.0,
            created_at: std::time::Instant::now(),
        };
        let built = build_preview(&session, &HashMap::new(), None, &[]);
        assert_eq!(built.chapters.len(), 3);
        assert_eq!(built.chapters.iter().filter(|c| c.draft).count(), 1);
        assert_eq!(built.chapters.last().map(|c| c.idx), Some(3));
        assert!(built.settings_text.contains("姓名：林昭"));

        let kept = build_preview(&session, &HashMap::new(), None, &[2]);
        assert_eq!(kept.chapters.len(), 2);
        assert_eq!(kept.chapters[1].idx, 2);
    }

    #[test]
    fn agent_regions_skip_front_matter_and_keep_titles() {
        let mut f = cached(
            "书/正文/至末影.txt",
            "《至末影，伸手符文之声》\n目录：\n第一章程 ~ 第八章程\n\n《第一章程 —— 告诉我，你的理想》\n正文一。\n\n《第二章程 —— 门》\n正文二。\n",
            ImportFileRole::Manuscript,
        );
        f.regions = Some(vec![
            ChapterRegion {
                title: "第一章程 —— 告诉我，你的理想".into(),
                start_line: 5,
                end_line: Some(7),
                level: 1,
            },
            ChapterRegion {
                title: "第二章程 —— 门".into(),
                start_line: 8,
                end_line: Some(9),
                level: 1,
            },
        ]);
        let session = ImportSession {
            files: vec![f],
            meta: SessionMeta::default(),
            hint: String::new(),
            used_agent: true,
            agent_split: true,
            warnings: Vec::new(),
            max_settings_chars: 60_000,
            plan_cost: 0.0,
            created_at: std::time::Instant::now(),
        };
        let built = build_preview(&session, &HashMap::new(), None, &[]);
        assert_eq!(built.chapters.len(), 2);
        assert_eq!(built.chapters[0].title, "第一章程 —— 告诉我，你的理想");
        assert!(built.chapters[0].body.contains("正文一"));
        assert!(!built.chapters[0].body.contains("目录"));
        assert!(built.warnings.iter().any(|w| w.contains("前置内容")));
    }

    #[test]
    fn natural_order_puts_chapter_2_before_10() {
        let mut names = vec!["第10章.txt", "第2章.txt", "第1章.txt"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["第1章.txt", "第2章.txt", "第10章.txt"]);
    }

    #[test]
    fn draft_and_settings_are_recognised_from_paths() {
        assert_eq!(
            heuristic_role("书/设定/人物卡.md", "姓名：林昭").0,
            ImportFileRole::Settings
        );
        assert_eq!(
            heuristic_role("书/编辑区/片段1.txt", "他推开门").0,
            ImportFileRole::Draft
        );
        assert_eq!(
            heuristic_role("书/正文/第一章.txt", "第一章 雪\n正文").0,
            ImportFileRole::Manuscript
        );
    }

    #[test]
    fn tags_cover_compound_genre() {
        let text = "这是一部硬科幻，也是 BL。飞船在轨道上，两个男人隔着舷窗对望。";
        let tags = infer_tags(text);
        assert!(tags.contains(&"硬科幻".to_string()));
        assert!(tags.contains(&"BL".to_string()));
    }

    #[test]
    fn tags_are_deduped_and_bounded() {
        let tags = sanitize_tags(
            vec!["硬科幻".into(), "BL".into(), "硬科幻".into(), "小说".into()],
            "硬科幻",
        );
        assert_eq!(tags, vec!["硬科幻", "BL"]);
    }
}
