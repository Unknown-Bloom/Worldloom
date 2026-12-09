//! 导入：预览切章、启动导入任务。
//!
//! Android 上用户通过 SAF 选文件，拿到的是 `content://` URI 而不是路径，
//! 所以优先接收前端读出的 base64 字节；桌面端仍可直接传路径。

use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use wl_ingest::{count_words_zh, parse_bytes, split, SplitOptions};

use crate::error::AppError;
use crate::settings::Settings;
use crate::sink::TauriSink;
use crate::AppState;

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
            // 阈值用默认 800，由切分器按全书中位数自适应（短章集会自动降阈值）；
            // 不要在这里硬编码小阈值，否则真实长篇会失去"短桩补合并"的保护。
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

// 参数多是因为它就是一个 IPC 端点：前端一次性把选择、路径、基线与设定全递进来，
// 拆成结构体只会让 JS 侧多一层嵌套，没有收益。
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
            // 阈值用默认 800，由切分器按全书中位数自适应（短章集会自动降阈值）；
            // 不要在这里硬编码小阈值，否则真实长篇会失去"短桩补合并"的保护。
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
        })
        .collect();

    let settings = Settings::load(&state.db)?;
    let provider = crate::providers::build(&settings).map_err(AppError::bad_request)?;
    let (job_id, cancel) = state.jobs.create("import", &world_id);
    let db = state.db.clone();
    let jobs = state.jobs.clone();
    let model = settings.provider.model.clone();
    let agents = settings.profiles();
    let budget = 0.0;
    let job = job_id.clone();

    tauri::async_runtime::spawn(async move {
        let sink = Arc::new(TauriSink {
            app: app.clone(),
            job_id: job.clone(),
        });
        let deps = wl_engine::EngineDeps {
            db: &db,
            provider: provider.as_ref(),
            model: &model,
            temperature: 0.3,
            agents,
            sink,
            cancel,
        };
        let opts = wl_engine::ImportOptions {
            world_id,
            chapters,
            settings_text: settings_text.unwrap_or_default(),
            budget_cny: budget,
        };
        match wl_engine::run_import(deps, opts).await {
            Ok(report) => {
                jobs.finish(&job);
                tracing::info!("import done: {:?}", report);
            }
            Err(err) => {
                jobs.finish(&job);
                tracing::error!("import failed: {err}");
                // 必须让前端知道失败了，否则进度条永远停在原地。
                let _ = app.emit(
                    "job://error",
                    json!({ "jobId": job, "message": err.to_string() }),
                );
            }
        }
    });

    Ok(json!({ "jobId": job_id }))
}

fn format_str(f: wl_ingest::DocFormat) -> &'static str {
    match f {
        wl_ingest::DocFormat::Txt => "txt",
        wl_ingest::DocFormat::Markdown => "md",
        wl_ingest::DocFormat::Docx => "docx",
        wl_ingest::DocFormat::Epub => "epub",
    }
}
