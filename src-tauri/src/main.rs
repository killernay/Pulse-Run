//! Pulse Run desktop app.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_commands;
mod commands;
mod ecg_commands;
mod error;
mod lab_commands;
mod recovery;
mod state;
mod sync_task;
mod tray;

use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{Local, Utc};
use garmin::{Auth, Tokens};
use store::Store;
#[cfg(target_os = "macos")]
use tauri::RunEvent;
use tauri::{AppHandle, Manager, WindowEvent};

use crate::state::{AppState, Garmin, client_for};

/// Database file in the app data dir.
const DB_FILE: &str = "pulse.db";
/// Garmin token file in the app data dir (python-garminconnect format, mode 0600).
const TOKENS_FILE: &str = "garmin_tokens.json";
/// OpenRouter API key in the app data dir (mode 0600), like the Garmin tokens.
const AI_KEY_FILE: &str = "openrouter_key";
/// Dev convenience: a python-garminconnect token file to copy in when none is saved yet.
const IMPORT_TOKENS_ENV: &str = "PULSE_IMPORT_TOKENS";

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app in the menu bar; "Quit" in the tray quits.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::onboarding_status,
            commands::garmin_login,
            commands::garmin_complete_mfa,
            commands::garmin_set_api_key,
            commands::garmin_disconnect,
            commands::profile_get,
            commands::profile_set,
            commands::ui_language_get,
            commands::ui_language_set,
            commands::sync_now,
            commands::sync_status,
            commands::exercise_dashboard,
            commands::doctor_report,
            commands::print_window,
            commands::recovery,
            ecg_commands::ecg_list,
            ecg_commands::ecg_waveform,
            commands::plan_get,
            commands::plan_push_garmin,
            commands::import_apple_export,
            commands::import_labs,
            commands::lab_summary,
            lab_commands::lab_report_extensions,
            lab_commands::lab_report_read,
            lab_commands::lab_report_extract,
            lab_commands::lab_report_save,
            commands::efficiency_tag_set,
            ai_commands::ai_settings_get,
            ai_commands::ai_settings_set,
            ai_commands::ai_set_key,
            ai_commands::ai_clear_key,
            ai_commands::ai_test,
            ai_commands::ai_models,
            ai_commands::ai_weekly_review,
            ai_commands::ai_ask,
            ai_commands::ai_propose_plan_change,
            ai_commands::ai_apply_proposal,
            ai_commands::ai_proposal_cancel,
            ai_commands::ai_reviews,
            ai_commands::ai_threads,
            ai_commands::ai_thread,
            ai_commands::ai_thread_delete,
            ai_commands::ai_history_clear,
            ai_commands::ai_set_custom_key,
            ai_commands::ai_clear_custom_key,
            ai_commands::ai_custom_models,
            commands::screening_status,
            commands::screening_submit,
            commands::screening_record_clearance,
            commands::sport_get,
            commands::sport_set,
        ])
        .build(tauri::generate_context!())
        .expect("failed to build Pulse Run")
        .run(|_app, _event| {
            // Clicking the Dock icon with the window hidden (macOS only).
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen { .. } = _event {
                tray::show_main(_app);
            }
        });
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let tokens_path = dir.join(TOKENS_FILE);
    if let Some(src) = std::env::var_os(IMPORT_TOKENS_ENV) {
        import_tokens(Path::new(&src), &tokens_path);
    }

    let store = Store::open(dir.join(DB_FILE))?;
    // New installs get the plan once a submitted Screening allows one.
    pulse_core::screening::seed_plan_if_allowed(&store, Local::now().date_naive())?;
    let status = sync_task::initial_status(&store)?;
    let client = Tokens::load(&tokens_path)
        .ok()
        .map(|t| client_for(t, &tokens_path));

    app.manage(AppState {
        store: Arc::new(Mutex::new(store)),
        tokens_path,
        auth: Auth::new(),
        garmin: tokio::sync::Mutex::new(Garmin {
            client,
            pending_mfa: None,
        }),
        sync: Mutex::new(status),
        next_sync: Mutex::new(Utc::now()),
        tray_readiness: Mutex::new(None),
        ai_key: Mutex::new(None),
        ai_key_path: dir.join(AI_KEY_FILE),
        ai_http: ai::client::http_client(),
    });
    tray::build(app)?;
    sync_task::spawn_scheduler(app.clone());
    Ok(())
}

/// Copies a token file from `src` into the app data dir when none is saved yet. Reads `src`
/// only; never writes to it.
fn import_tokens(src: &Path, dest: &Path) {
    if dest.exists() {
        return;
    }
    match Tokens::load(src).and_then(|t| t.save(dest)) {
        Ok(()) => eprintln!("pulse-run: imported Garmin tokens from {IMPORT_TOKENS_ENV}"),
        Err(e) => eprintln!("pulse-run: {IMPORT_TOKENS_ENV} not imported: {e}"),
    }
}
