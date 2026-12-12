//! 织界桌面 / Android 入口。
//!
//! 命令层只做参数校验与转发；业务在 wl-engine / wl-agents / wl-store。

mod commands;
mod error;
mod jobs;
mod providers;
mod settings;
mod sink;
mod views;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jobs::JobManager;
use tauri::Manager;
use wl_store::Db;

use commands::import::ImportSession;

pub struct AppState {
    pub db: Db,
    pub jobs: JobManager,
    /// 文件夹导入的暂存会话：解析后的文本只传一次，预览 / 改归类 / 启动任务都读它。
    pub import_sessions: Mutex<HashMap<String, Arc<ImportSession>>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        // Android 官方 dialog 插件不支持选文件夹，用 SAF 目录选择器补齐。
        .plugin(tauri_plugin_android_fs::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db = Db::open(&dir.join("worldloom.db"))?;
            db.migrate()?;
            app.manage(AppState {
                db,
                jobs: JobManager::new(),
                import_sessions: Mutex::new(HashMap::new()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::world::world_list,
            commands::world::world_create,
            commands::world::world_get,
            commands::world::world_delete,
            commands::backup::world_export,
            commands::backup::world_export_all,
            commands::backup::world_import,
            commands::content::entities_list,
            commands::content::facts_list,
            commands::content::hooks_list,
            commands::content::relations_list,
            commands::content::graph_get,
            commands::content::chapters_list,
            commands::content::chapter_get,
            commands::content::chapter_save,
            commands::content::world_stats,
            commands::content::style_get,
            commands::issue::issues_list,
            commands::issue::issue_update,
            commands::issue::issue_comment,
            commands::issue::issue_rewrite,
            commands::pm::pm_history,
            commands::pm::pm_chat,
            commands::pm::pm_clear,
            commands::settings_cmd::agent_catalog,
            commands::settings_cmd::settings_get,
            commands::settings_cmd::settings_set,
            commands::settings_cmd::provider_probe,
            commands::import::import_preview,
            commands::import::import_run,
            commands::import::import_plan,
            commands::import::import_resplit,
            commands::import::import_run_plan,
            commands::run::generate_start,
            commands::run::world_expand,
            commands::run::audit_run,
            commands::run::job_cancel,
            commands::run::jobs_list,
            commands::run::job_status,
            commands::run::console_state,
        ])
        .run(tauri::generate_context!())
        .expect("error while running worldloom");
}
