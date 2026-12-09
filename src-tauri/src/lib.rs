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

use jobs::JobManager;
use tauri::Manager;
use wl_store::Db;

pub struct AppState {
    pub db: Db,
    pub jobs: JobManager,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let db = Db::open(&dir.join("worldloom.db"))?;
            db.migrate()?;
            app.manage(AppState {
                db,
                jobs: JobManager::new(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::world::world_list,
            commands::world::world_create,
            commands::world::world_get,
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
