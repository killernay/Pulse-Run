//! Background Garmin sync: on launch, every [`INTERVAL`], and on demand. Emits
//! [`EVENT_STATUS`] (with a [`SyncMessage`] code the UI words in its language) and
//! [`EVENT_DATA`], refreshes the tray and sends the low-readiness notification in the
//! `ui_language` setting.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use ai::Lang;
use chrono::{Local, NaiveDate, Utc};
use garmin::Client;
use pulse_core::exercise::readiness_level;
use pulse_core::source::GARMIN;
use serde_json::json;
use store::Store;
use sync::{LOG_SOURCE, Mode, SyncCounts, SyncEngine};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::state::{AppState, SyncMessage, SyncStatus, utc_iso};
use crate::tray;

pub const EVENT_STATUS: &str = "sync://status";
pub const EVENT_DATA: &str = "data://changed";
/// Time between scheduled syncs.
pub const INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);
/// How often the scheduler checks whether a sync is due (robust to the Mac sleeping).
const TICK: Duration = Duration::from_secs(30);
/// Setting holding the last day a readiness notification was considered.
const NOTIFIED_KEY: &str = "readiness_notified_day";

pub fn emit_status(app: &AppHandle) {
    let status = app.state::<AppState>().sync_status().clone();
    let _ = app.emit(EVENT_STATUS, status);
}

/// Tells the UI to reload; `source` says what changed (`sync`, `garmin`, `profile`, `plan`,
/// `apple`, `labs`).
pub fn data_changed(app: &AppHandle, source: &str) {
    let _ = app.emit(EVENT_DATA, json!({ "source": source }));
}

/// Status at launch, from the sync log.
pub fn initial_status(store: &Store) -> store::Result<SyncStatus> {
    let last = store.last_sync(LOG_SOURCE, false)?;
    let last_ok = store.last_sync(LOG_SOURCE, true)?;
    Ok(SyncStatus {
        running: false,
        last_ok: last_ok.map(|l| l.at),
        message: last.as_ref().and_then(|l| {
            if l.ok {
                serde_json::from_value::<SyncCounts>(l.counts.clone())
                    .ok()
                    .map(|c| ok_message(&c))
            } else {
                Some(SyncMessage::Failed {
                    detail: l.message.clone(),
                })
            }
        }),
        last_run: last.map(|l| l.at),
        next_run: None,
    })
}

/// Starts a sync unless one is running. Returns `started`, `already_running` or
/// `not_connected`.
pub async fn start(app: AppHandle) -> &'static str {
    let state = app.state::<AppState>();
    let next = Utc::now() + INTERVAL;
    *state
        .next_sync
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = next;
    state.sync_status().next_run = Some(utc_iso(next));

    let Some(client) = state.client().await else {
        emit_status(&app);
        return "not_connected";
    };
    {
        let mut st = state.sync_status();
        if st.running {
            return "already_running";
        }
        st.running = true;
        st.message = Some(SyncMessage::Running);
    }
    emit_status(&app);
    tauri::async_runtime::spawn(run(app.clone(), client));
    "started"
}

async fn run(app: AppHandle, client: Arc<Client>) {
    let state = app.state::<AppState>();
    let today = Local::now().date_naive();
    let mode = match state.store().last_sync(LOG_SOURCE, true) {
        Ok(Some(_)) => Mode::Incremental,
        _ => Mode::Backfill,
    };
    let result = SyncEngine::new(today)
        .run(&client, &state.store, mode)
        .await;
    let message = match &result {
        Ok(c) => ok_message(c),
        Err(e) => error_message(e),
    };
    let last_ok = state
        .store()
        .last_sync(LOG_SOURCE, true)
        .ok()
        .flatten()
        .map(|l| l.at);
    {
        let mut st = state.sync_status();
        st.running = false;
        st.last_run = Some(utc_iso(Utc::now()));
        st.last_ok = last_ok;
        st.message = Some(message);
    }
    emit_status(&app);
    data_changed(&app, "sync");
    tray::refresh(&app);
    if result.is_ok() {
        notify_low_readiness(&app, today);
    }
}

fn ok_message(c: &SyncCounts) -> SyncMessage {
    SyncMessage::Ok {
        metrics: c.metrics,
        activities: c.activities,
        sleep_nights: c.sleep_nights,
        skipped: c.skipped.len(),
    }
}

fn error_message(e: &sync::Error) -> SyncMessage {
    match e {
        sync::Error::Garmin(garmin::Error::SessionDead(_)) => SyncMessage::SessionDead,
        sync::Error::Garmin(garmin::Error::RateLimited { .. }) => SyncMessage::RateLimited,
        sync::Error::Garmin(garmin::Error::Blocked(_)) => SyncMessage::Blocked,
        sync::Error::Garmin(garmin::Error::Network(_)) => SyncMessage::Network,
        sync::Error::NotConnected => SyncMessage::NotConnected,
        e => SyncMessage::Failed {
            detail: e.to_string(),
        },
    }
}

/// Title and body of the low-readiness notification.
fn low_readiness_text(lang: Lang, readiness: f64, level: &str) -> (&'static str, String) {
    match lang {
        Lang::Th => (
            "Readiness ต่ำวันนี้",
            format!("Training Readiness {readiness:.0} ({level}) — วันนี้ควรพักหรือเดินเบา ๆ แทนการวิ่ง"),
        ),
        Lang::En => (
            "Low readiness today",
            format!(
                "Training Readiness {readiness:.0} ({level}) — rest or take an easy walk today instead of running"
            ),
        ),
    }
}

/// Once per day, on the first sync that has today's Garmin readiness: notify when it is
/// LOW or POOR.
fn notify_low_readiness(app: &AppHandle, today: NaiveDate) {
    let state = app.state::<AppState>();
    let day = today.format("%Y-%m-%d").to_string();
    let (readiness, lang) = {
        let s = state.store();
        if s.setting::<String>(NOTIFIED_KEY).ok().flatten().as_deref() == Some(day.as_str()) {
            return;
        }
        let Some(m) = s
            .metrics_range("training_readiness", Some(GARMIN), &day, &day)
            .ok()
            .and_then(|v| v.into_iter().next())
        else {
            return;
        };
        let _ = s.set_setting(NOTIFIED_KEY, &day);
        (m.value, Lang::load(&s))
    };
    let level = readiness_level(readiness);
    if matches!(level, "LOW" | "POOR") {
        let (title, body) = low_readiness_text(lang, readiness, level);
        let result = app.notification().builder().title(title).body(body).show();
        if let Err(e) = result {
            eprintln!("pulse-run: notification failed: {e}");
        }
    }
}

/// Runs a sync at launch and then every [`INTERVAL`] (checked every [`TICK`]).
pub fn spawn_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let due = {
                let state = app.state::<AppState>();
                let next = *state
                    .next_sync
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                Utc::now() >= next
            };
            if due {
                start(app.clone()).await;
            }
            tokio::time::sleep(TICK).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UI (`SyncMessage` in app/src/api.ts) reads `code` plus these fields.
    #[test]
    fn sync_messages_serialize_as_code_and_params() {
        let v = |m: SyncMessage| serde_json::to_value(m).unwrap();
        assert_eq!(
            v(SyncMessage::Ok {
                metrics: 1,
                activities: 2,
                sleep_nights: 3,
                skipped: 4
            }),
            json!({ "code": "ok", "metrics": 1, "activities": 2, "sleep_nights": 3, "skipped": 4 })
        );
        assert_eq!(v(SyncMessage::Running), json!({ "code": "running" }));
        assert_eq!(
            v(SyncMessage::SessionDead),
            json!({ "code": "session_dead" })
        );
        assert_eq!(
            v(SyncMessage::RateLimited),
            json!({ "code": "rate_limited" })
        );
        assert_eq!(
            v(SyncMessage::NotConnected),
            json!({ "code": "not_connected" })
        );
        assert_eq!(
            v(SyncMessage::Failed { detail: "x".into() }),
            json!({ "code": "failed", "detail": "x" })
        );
    }

    #[test]
    fn low_readiness_notification_follows_the_language() {
        let (th_title, th_body) = low_readiness_text(Lang::Th, 31.4, "LOW");
        let (en_title, en_body) = low_readiness_text(Lang::En, 31.4, "LOW");
        assert_eq!(th_title, "Readiness ต่ำวันนี้");
        assert!(th_body.starts_with("Training Readiness 31 (LOW) — วันนี้"));
        assert_eq!(en_title, "Low readiness today");
        assert!(en_body.starts_with("Training Readiness 31 (LOW) — rest"));
    }
}
