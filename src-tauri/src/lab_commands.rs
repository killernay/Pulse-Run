//! Check-up report upload: read the photo or PDF on this device (`labscan`), optionally let
//! the configured AI turn the header-stripped results text into rows, then save the rows the
//! user reviewed through the same lab import path as the JSON import.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pulse_core::labs::{self, ImportCounts, KNOWN_TESTS, KnownTest, ReviewedRow};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::ai_commands::ready;
use crate::commands::{LABS_SOURCE, blocking, log_import};
use crate::error::{CmdError, CmdResult};
use crate::state::AppState;
use crate::sync_task;

#[derive(Debug, Serialize)]
pub struct PageView {
    /// `data:image/jpeg;base64,…`
    image: String,
    width: u32,
    height: u32,
}

/// `lab_report_read` answer.
#[derive(Debug, Serialize)]
pub struct LabReportScan {
    method: labscan::Method,
    pages: Vec<PageView>,
    pages_skipped: usize,
    lines: Vec<labscan::Line>,
    /// Everything read, for copying into the manual form.
    text: String,
    /// Exactly what `lab_report_extract` sends (header lines removed).
    ai_text: String,
    known_tests: &'static [KnownTest],
}

/// File extensions the picker offers.
#[tauri::command(rename_all = "snake_case")]
pub fn lab_report_extensions() -> &'static [&'static str] {
    labscan::supported_extensions()
}

/// Reads a check-up report on this device. Nothing leaves the machine.
#[tauri::command(rename_all = "snake_case")]
pub async fn lab_report_read(app: AppHandle, path: String) -> CmdResult<LabReportScan> {
    let res = labscan::Resources::in_dir(&app.path().resource_dir()?);
    let report = tauri::async_runtime::spawn_blocking(move || {
        labscan::read_report(std::path::Path::new(&path), &res)
    })
    .await
    .map_err(CmdError::internal)??;
    Ok(LabReportScan {
        method: report.method,
        pages: report
            .pages
            .iter()
            .map(|p| PageView {
                image: format!("data:image/jpeg;base64,{}", STANDARD.encode(&p.jpeg)),
                width: p.width,
                height: p.height,
            })
            .collect(),
        pages_skipped: report.pages_skipped,
        lines: report.lines,
        text: report.text,
        ai_text: report.ai_text,
        known_tests: KNOWN_TESTS,
    })
}

/// Sends the results text to the configured AI (needs a key and consent, like every AI
/// call) and returns rows to review. The header stripping runs again here, so only lines
/// it keeps can leave the device whatever the caller passes.
#[tauri::command(rename_all = "snake_case")]
pub async fn lab_report_extract(
    state: State<'_, AppState>,
    text: String,
) -> CmdResult<ai::lab_report::LabExtraction> {
    let (client, settings, lang) = ready(state.inner()).await?;
    let text = labscan::redact::results_only(&text);
    Ok(ai::lab_report::extract(&client, settings.active_model(), &text, lang).await?)
}

/// Saves reviewed rows (AI-extracted or typed in) as one check-up.
#[tauri::command(rename_all = "snake_case")]
pub async fn lab_report_save(
    app: AppHandle,
    state: State<'_, AppState>,
    collected_on: String,
    source: String,
    rows: Vec<ReviewedRow>,
) -> CmdResult<ImportCounts> {
    let counts = blocking(state.inner(), move |s| {
        let r = labs::import_reviewed(s, &collected_on, &source, &rows).map_err(CmdError::from);
        let logged = r
            .as_ref()
            .map(|c| serde_json::to_value(c).unwrap_or_default())
            .map_err(|e| CmdError::new(e.code, e.message.clone()));
        log_import(s, LABS_SOURCE, &logged)?;
        r
    })
    .await?;
    sync_task::data_changed(&app, "labs");
    Ok(counts)
}
