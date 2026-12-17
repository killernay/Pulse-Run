//! Incremental and backfill sync.

use std::fmt::Display;
use std::sync::Mutex;

use chrono::{Days, NaiveDate, Utc};
use garmin::Client;
use pulse_core::source::GARMIN;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store::{MetricDaily, NewSyncLog, SleepNight, SleepStage, Store};

use crate::{Error, Result, lock, map};

/// `sync_log.source` of every Garmin sync attempt.
pub const LOG_SOURCE: &str = "garmin";

/// How much to fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The last few days of daily data, the most recent activities, and the details of
    /// activities that have none yet.
    Incremental,
    /// First sync: months of daily data and activities with their details.
    Backfill,
}

/// Window sizes; [`Default`] is what the app uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncConfig {
    /// Days of daily data (metrics, readiness, sleep) in [`Mode::Incremental`], today included.
    pub incremental_days: u64,
    /// Days of daily data in [`Mode::Backfill`].
    pub backfill_days: u64,
    /// Newest activities listed in [`Mode::Incremental`].
    pub recent_activities: u32,
    /// Days of activities listed in [`Mode::Backfill`].
    pub backfill_activity_days: u64,
    /// Activities started within this many days get their laps and HR zones fetched
    /// when they have none yet.
    pub detail_window_days: u64,
    /// Days of ECG recordings listed in [`Mode::Incremental`], today included.
    pub incremental_ecg_days: u64,
    /// Days of ECG recordings listed in [`Mode::Backfill`].
    pub backfill_ecg_days: u64,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            incremental_days: 3,
            backfill_days: 60,
            recent_activities: 20,
            backfill_activity_days: 120,
            detail_window_days: 120,
            incremental_ecg_days: 30,
            backfill_ecg_days: 730,
        }
    }
}

/// Rows written by one run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncCounts {
    pub mode: Mode,
    /// `metric_daily` rows upserted.
    pub metrics: usize,
    /// `activity` rows upserted.
    pub activities: usize,
    /// Activities whose laps and HR zones were fetched.
    pub details: usize,
    pub laps: usize,
    pub hr_zones: usize,
    pub sleep_nights: usize,
    pub sleep_stages: usize,
    /// Garmin ECG recordings written (new ones, or ones whose samples were missing).
    #[serde(default)]
    pub ecgs: usize,
    /// Of those, the recordings that got their waveform.
    #[serde(default)]
    pub ecg_waveforms: usize,
    /// Requests that failed without stopping the run (`what: error`).
    pub skipped: Vec<String>,
}

impl SyncCounts {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            metrics: 0,
            activities: 0,
            details: 0,
            laps: 0,
            hr_zones: 0,
            sleep_nights: 0,
            sleep_stages: 0,
            ecgs: 0,
            ecg_waveforms: 0,
            skipped: Vec::new(),
        }
    }

    /// One-line summary stored in `sync_log.message`.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} metrics, {} activities, {} details, {} nights",
            self.metrics, self.activities, self.details, self.sleep_nights
        );
        if self.ecgs > 0 {
            s.push_str(&format!(", {} ECGs", self.ecgs));
        }
        if !self.skipped.is_empty() {
            s.push_str(&format!(" ({} requests skipped)", self.skipped.len()));
        }
        s
    }
}

/// Errors after which further requests are pointless: the login is dead, Garmin is
/// throttling or blocking us, or the network is down.
fn is_fatal(e: &garmin::Error) -> bool {
    matches!(
        e,
        garmin::Error::SessionDead(_)
            | garmin::Error::RateLimited { .. }
            | garmin::Error::Blocked(_)
            | garmin::Error::Network(_)
            | garmin::Error::Io(_)
    )
}

fn is_not_found(e: &garmin::Error) -> bool {
    matches!(e, garmin::Error::Http { status: 404, .. })
}

/// Garmin asks for a fresh two-step verification before it shows ECG data (HTTP 400,
/// `errorType: mfa_required`); signing in again with the code fixes it.
fn is_mfa_required(e: &garmin::Error) -> bool {
    matches!(e, garmin::Error::Http { status: 400, body } if body.contains("mfa_required"))
}

/// Recordings asked per ECG list request.
const ECG_PAGE: u32 = 20;

/// Passes `Ok` through, stops on a fatal error, and records any other error in
/// `counts.skipped`.
fn soft<T>(counts: &mut SyncCounts, what: impl Display, r: garmin::Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if is_fatal(&e) => Err(e.into()),
        Err(e) => {
            counts.skipped.push(format!("{what}: {e}"));
            Ok(None)
        }
    }
}

fn minus(d: NaiveDate, days: u64) -> NaiveDate {
    d.checked_sub_days(Days::new(days)).unwrap_or(d)
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn rows<'a>(v: &'a Value, key: Option<&str>) -> impl Iterator<Item = &'a Value> {
    key.map_or(Some(v), |k| v.get(k))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Which daily series still have to come from the sign-in endpoints.
struct Pending {
    summary: bool,
    hrv: bool,
    sleep: bool,
}

/// Runs syncs for one "today".
#[derive(Debug, Clone)]
pub struct SyncEngine {
    today: NaiveDate,
    config: SyncConfig,
}

impl SyncEngine {
    /// `today` is the local date the windows end on.
    pub fn new(today: NaiveDate) -> Self {
        Self::with_config(today, SyncConfig::default())
    }

    pub fn with_config(today: NaiveDate, config: SyncConfig) -> Self {
        Self { today, config }
    }

    /// Syncs Garmin into `store` and appends a `sync_log` row (source [`LOG_SOURCE`])
    /// whether it succeeded or not.
    ///
    /// Daily summaries, HRV and sleep come from the Personal API when the tokens hold a key,
    /// otherwise (or when that fails) from the sign-in endpoints. Training readiness,
    /// activities, laps and HR zones need a sign-in and are skipped without one.
    ///
    /// A dead session, rate limiting, a block or a network failure stops the run with an
    /// error; any other failed request is listed in [`SyncCounts::skipped`] and the run
    /// continues. Rows written before an error stay written.
    pub async fn run(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        mode: Mode,
    ) -> Result<SyncCounts> {
        let mut counts = SyncCounts::new(mode);
        let result = self.sync(client, store, &mut counts).await;
        let (ok, message) = match &result {
            Ok(()) => (true, counts.summary()),
            Err(e) => (false, e.to_string()),
        };
        let entry = NewSyncLog {
            at: Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            source: LOG_SOURCE.into(),
            ok,
            message,
            counts: serde_json::to_value(&counts).unwrap_or(Value::Null),
        };
        lock(store).append_sync_log(&entry)?;
        result.map(|()| counts)
    }

    async fn sync(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let tokens = client.tokens().await;
        let login = tokens.has_session();
        if !login && !tokens.has_personal() {
            return Err(Error::NotConnected);
        }
        let days = match counts.mode {
            Mode::Incremental => self.config.incremental_days,
            Mode::Backfill => self.config.backfill_days,
        };
        let start = minus(self.today, days.max(1) - 1);

        let mut pending = Pending {
            summary: true,
            hrv: true,
            sleep: true,
        };
        if tokens.has_personal() {
            self.personal_daily(client, store, start, login, &mut pending, counts)
                .await?;
        }
        if login {
            self.login_daily(client, store, start, &pending, counts)
                .await?;
            self.activities(client, store, counts).await?;
            self.details(client, store, counts).await?;
            self.ecgs(client, store, counts).await?;
        }
        Ok(())
    }

    /// Daily summaries, HRV and sleep from the Personal API. With a sign-in available any
    /// failure falls back to the sign-in endpoints.
    async fn personal_daily(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        start: NaiveDate,
        login: bool,
        pending: &mut Pending,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let today = self.today;
        let fallback = |counts: &mut SyncCounts,
                        what: &str,
                        r: garmin::Result<Value>|
         -> Result<Option<Value>> {
            match r {
                Err(e) if login => {
                    counts
                        .skipped
                        .push(format!("{what} (Personal API, using sign-in): {e}"));
                    Ok(None)
                }
                r => soft(counts, what, r),
            }
        };

        if let Some(v) = fallback(
            counts,
            "daily summaries",
            client.personal_daily_summaries(start, today).await,
        )? {
            let metrics: Vec<MetricDaily> = rows(&v, Some("data"))
                .flat_map(map::daily_summary)
                .collect();
            write_metrics(store, &metrics, counts)?;
            pending.summary = false;
        }
        if let Some(v) = fallback(counts, "hrv", client.personal_hrv(start, today).await)? {
            let metrics: Vec<MetricDaily> = rows(&v, Some("hrvSummaries"))
                .filter_map(map::hrv)
                .collect();
            write_metrics(store, &metrics, counts)?;
            pending.hrv = false;
        }
        // Rows are keyed by wake-up date; the night before `start` belongs to `start`.
        if let Some(v) = fallback(counts, "sleep", client.personal_sleep(start, today).await)? {
            let nights: Vec<_> = rows(&v, None).filter_map(map::sleep).collect();
            write_sleep(store, &nights, counts)?;
            pending.sleep = false;
        }
        Ok(())
    }

    /// Per-day sign-in endpoints from `start` to today: whatever the Personal API did not
    /// supply, plus training readiness.
    async fn login_daily(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        start: NaiveDate,
        pending: &Pending,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let display_name = if pending.summary || pending.sleep {
            soft(counts, "profile", client.display_name().await)?
        } else {
            None
        };
        let mut day = start;
        while day <= self.today {
            let mut metrics = Vec::new();
            let mut nights = Vec::new();
            // Await before formatting: `fmt::Arguments` is not `Send`, so it must not live
            // across an await point.
            if let (true, Some(dn)) = (pending.summary, &display_name) {
                let r = client.daily_stats(dn, day).await;
                if let Some(v) = soft(counts, format_args!("daily summary {day}"), r)? {
                    metrics.extend(map::daily_summary(&v));
                }
            }
            if pending.hrv {
                let r = client.hrv(day).await;
                if let Some(v) = soft(counts, format_args!("hrv {day}"), r)? {
                    metrics.extend(map::hrv(&v));
                }
            }
            if let (true, Some(dn)) = (pending.sleep, &display_name) {
                let r = client.sleep(dn, day).await;
                if let Some(v) = soft(counts, format_args!("sleep {day}"), r)? {
                    nights.extend(map::sleep(&v));
                }
            }
            let r = client.training_readiness(day).await;
            if let Some(v) = soft(counts, format_args!("training readiness {day}"), r)? {
                metrics.extend(map::training_readiness(&v));
            }
            let r = client.max_metrics(day).await;
            if let Some(v) = soft(counts, format_args!("vo2 max {day}"), r)? {
                metrics.extend(map::vo2max(&v));
            }
            write_metrics(store, &metrics, counts)?;
            write_sleep(store, &nights, counts)?;
            day = match day.succ_opt() {
                Some(d) => d,
                None => break,
            };
        }
        Ok(())
    }

    async fn activities(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let list: Vec<Value> = match counts.mode {
            Mode::Incremental => {
                let r = client
                    .activities(0, self.config.recent_activities.max(1))
                    .await;
                soft(counts, "activity list", r)?
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
            }
            Mode::Backfill => {
                let from = minus(self.today, self.config.backfill_activity_days);
                let r = client
                    .activities_by_date(from, Some(self.today), None)
                    .await;
                soft(counts, "activity list", r)?.unwrap_or_default()
            }
        };
        let rows: Vec<_> = list.iter().filter_map(map::activity).collect();
        let s = lock(store);
        for a in &rows {
            s.upsert_activity(a)?;
        }
        counts.activities += rows.len();
        Ok(())
    }

    /// Laps and HR zones of every Garmin activity in the detail window that has none yet,
    /// oldest first. An activity Garmin no longer has (404) is stamped with empty detail so
    /// it is not asked for again.
    async fn details(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let since = iso(minus(self.today, self.config.detail_window_days));
        let missing = lock(store).activities_missing_detail(&since, None)?;
        for a in missing {
            let Some(id) = map::garmin_activity_id(&a.id) else {
                continue;
            };
            let laps = match client.activity_splits(id).await {
                Err(e) if is_not_found(&e) => Some(Vec::new()),
                r => soft(counts, format_args!("laps {id}"), r)?.map(|v| map::laps(&v)),
            };
            let zones = match client.activity_hr_zones(id).await {
                Err(e) if is_not_found(&e) => Some(Vec::new()),
                r => soft(counts, format_args!("hr zones {id}"), r)?.map(|v| map::hr_zones(&v)),
            };
            if let (Some(laps), Some(zones)) = (laps, zones) {
                let s = lock(store);
                s.replace_laps(&a.id, &laps)?;
                s.replace_hr_zones(&a.id, &zones)?;
                counts.details += 1;
                counts.laps += laps.len();
                counts.hr_zones += zones.len();
            }
        }
        Ok(())
    }

    /// ECG recordings of the window, newest first, each with its waveform. A recording that
    /// already has samples stored is not fetched again. Accounts without the ECG feature
    /// (404) have nothing to sync; a missing two-step verification is listed in
    /// [`SyncCounts::skipped`].
    ///
    /// Garmin's list is paged by date: when a page is full the next request ends on the
    /// oldest day it returned.
    async fn ecgs(
        &self,
        client: &Client,
        store: &Mutex<Store>,
        counts: &mut SyncCounts,
    ) -> Result<()> {
        let days = match counts.mode {
            Mode::Incremental => self.config.incremental_ecg_days,
            Mode::Backfill => self.config.backfill_ecg_days,
        };
        let first = minus(self.today, days.max(1) - 1);
        let mut last = self.today;
        let mut devices: Option<Value> = None;
        loop {
            let r = client.ecg_list(first, last, ECG_PAGE, None).await;
            let page = match r {
                Err(e) if is_not_found(&e) => return Ok(()),
                Err(e) if is_mfa_required(&e) => {
                    counts.skipped.push(
                        "ecg list: Garmin wants two-step verification again; sign in to Garmin in Settings"
                            .into(),
                    );
                    return Ok(());
                }
                r => match soft(counts, "ecg list", r)? {
                    Some(p) => p,
                    None => return Ok(()),
                },
            };
            let items: Vec<&Value> = rows(&page, Some("content")).collect();
            let mut oldest: Option<NaiveDate> = None;
            for item in &items {
                let Some(summary) = map::ecg_summary(item) else {
                    continue;
                };
                let local = &summary.ecg.recorded_local;
                if let Some(d) = local
                    .get(..10)
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                {
                    oldest = Some(oldest.map_or(d, |o| o.min(d)));
                }
                if lock(store).has_ecg_waveform(GARMIN, local)? {
                    continue;
                }
                let r = client.ecg(&summary.id).await;
                let Some(detail) = soft(counts, format_args!("ecg {local}"), r)? else {
                    continue;
                };
                let mut ecg = summary.ecg.clone();
                // The recording's own header wins when the detail carries one.
                if let Some(d) = detail.get("summary").and_then(map::ecg_summary) {
                    ecg = d.ecg;
                }
                if ecg.device.is_none()
                    && let Some(part) = &summary.part_number
                {
                    if devices.is_none() {
                        let r = client.devices().await;
                        devices = soft(counts, "devices", r)?;
                    }
                    ecg.device = devices
                        .as_ref()
                        .and_then(|d| map::device_name(d, part))
                        .or_else(|| Some("Garmin".into()));
                }
                let waveform = map::ecg_waveform(&detail, &ecg.recorded_local);
                lock(store).upsert_ecg_recording(&ecg, waveform.as_ref())?;
                counts.ecgs += 1;
                counts.ecg_waveforms += usize::from(waveform.is_some());
            }
            match oldest {
                Some(o) if items.len() >= ECG_PAGE as usize && o < last && o >= first => last = o,
                _ => return Ok(()),
            }
        }
    }
}

fn write_metrics(
    store: &Mutex<Store>,
    metrics: &[MetricDaily],
    counts: &mut SyncCounts,
) -> Result<()> {
    if !metrics.is_empty() {
        lock(store).upsert_metrics(metrics)?;
        counts.metrics += metrics.len();
    }
    Ok(())
}

/// Garmin's answer for a night is authoritative (it re-scores nights), so a re-fetch
/// overwrites the stored row even when it is shorter.
fn write_sleep(
    store: &Mutex<Store>,
    nights: &[(SleepNight, Vec<SleepStage>)],
    counts: &mut SyncCounts,
) -> Result<()> {
    if nights.is_empty() {
        return Ok(());
    }
    let s = lock(store);
    for (night, stages) in nights {
        s.upsert_sleep_night(night, false)?;
        s.replace_sleep_stages(&night.source, &night.night, stages)?;
        counts.sleep_nights += 1;
        counts.sleep_stages += stages.len();
    }
    Ok(())
}
