//! ECG viewer: the recordings list and one recording's voltage samples. Both are read from the
//! local database (Apple Health export, Garmin Connect sync); nothing is interpreted here.

use serde::Serialize;

use crate::commands::blocking;
use crate::error::{CmdError, CmdResult};
use crate::state::AppState;
use tauri::State;

/// Rows `ecg_list` returns when `limit` is omitted.
const DEFAULT_LIMIT: usize = 500;
const MAX_LIMIT: usize = 5000;

#[derive(Debug, Serialize)]
pub struct EcgListItem {
    /// `apple` or `garmin`; with `recorded_at` it identifies the recording.
    source: String,
    /// Local time of the recording, the same key as `latest_ecg.recorded_at`.
    recorded_at: String,
    /// The device's classification (Garmin's mapped to the Apple labels).
    classification: String,
    device: Option<String>,
    /// False for Apple recordings imported before waveforms were stored, and for Garmin
    /// recordings whose samples Garmin did not send.
    has_waveform: bool,
}

#[derive(Debug, Serialize)]
pub struct EcgWaveformView {
    source: String,
    recorded_at: String,
    classification: String,
    lead: String,
    sample_rate_hz: f64,
    unit: String,
    samples: Vec<f32>,
}

/// Recordings, newest first.
#[tauri::command(rename_all = "snake_case")]
pub async fn ecg_list(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> CmdResult<Vec<EcgListItem>> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    blocking(state.inner(), move |s| {
        Ok(s.ecg_list(limit)?
            .into_iter()
            .map(|e| EcgListItem {
                source: e.source,
                recorded_at: e.recorded_local,
                classification: e.classification,
                device: e.device,
                has_waveform: e.has_waveform,
            })
            .collect())
    })
    .await
}

/// One recording's samples; `not_found` when it has none stored.
#[tauri::command(rename_all = "snake_case")]
pub async fn ecg_waveform(
    state: State<'_, AppState>,
    source: String,
    recorded_at: String,
) -> CmdResult<EcgWaveformView> {
    blocking(state.inner(), move |s| {
        let found = s
            .ecg(&source, &recorded_at)?
            .zip(s.ecg_waveform(&source, &recorded_at)?);
        let (ecg, w) = found.ok_or_else(|| {
            CmdError::not_found(format!("no {source} ECG waveform at {recorded_at}"))
        })?;
        Ok(EcgWaveformView {
            source: ecg.source,
            recorded_at: ecg.recorded_local,
            classification: ecg.classification,
            lead: w.lead,
            sample_rate_hz: w.sample_rate_hz,
            unit: w.unit,
            samples: w.samples,
        })
    })
    .await
}
