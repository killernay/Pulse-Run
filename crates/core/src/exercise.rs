//! Exercise dashboard payload: today's readiness, recent workouts with laps,
//! trends and plan adherence. JSON field names match the original dashboard
//! API, so the UI consumes it unchanged.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime};
use serde::Serialize;
use serde_json::Value;
use store::{Activity, ActivityKind, ActivityLap, PlanDay, PlanKind, Sport, Store};

use crate::Result;
use crate::doctor::Profile;
use crate::num::{round, round_int, truthy};
use crate::plan::EASY_HR;
use crate::source::{APPLE, GARMIN};

/// Garmin HR zones (fenix: Z2 116–134 bpm) line up with this athlete's talk
/// test: Z2 is moderate (full sentences), Z3+ (>= 135, talk breaks) is
/// vigorous for WHO weekly-minute targets.
pub const MODERATE_ZONE: i64 = 2;
/// Free-run laps (no structured intensity) below this cadence are walking.
pub const WALK_CADENCE_MAX: f64 = 140.0;
pub const FORM_TREND_DAYS: u64 = 120;
/// Apple activities within this many seconds of a Garmin start are the same session.
const DUPLICATE_WINDOW_S: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WhoTargets {
    pub good: u32,
    pub best: u32,
    pub too_much: u32,
}

/// WHO 2020 weekly moderate-equivalent minutes.
pub const WHO_TARGETS: WhoTargets = WhoTargets {
    good: 150,
    best: 300,
    too_much: 600,
};

/// Garmin Training Readiness band.
pub fn readiness_level(score: f64) -> &'static str {
    match score {
        s if s >= 95.0 => "PRIME",
        s if s >= 75.0 => "HIGH",
        s if s >= 50.0 => "MODERATE",
        s if s >= 25.0 => "LOW",
        _ => "POOR",
    }
}

/// Lap kind: structured intensity first, else cadence (>= 140 spm is running).
pub fn lap_kind(intensity: Option<&str>, cadence: Option<f64>) -> &'static str {
    match intensity.unwrap_or("") {
        "WARMUP" => "warmup",
        "COOLDOWN" => "cooldown",
        "ACTIVE" => "run",
        "RECOVERY" | "REST" => "walk",
        _ => match truthy(cadence) {
            Some(c) if c >= WALK_CADENCE_MAX => "run",
            Some(_) => "walk",
            None => "other",
        },
    }
}

/// Lap kind of a cycling activity: warm-up and cool-down as marked, rest laps `other`,
/// everything else `ride` (cadence says nothing about walking on a bike).
pub fn ride_lap_kind(intensity: Option<&str>) -> &'static str {
    match intensity.unwrap_or("") {
        "WARMUP" => "warmup",
        "COOLDOWN" => "cooldown",
        "RECOVERY" | "REST" => "other",
        _ => "ride",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lap {
    pub index: usize,
    pub kind: &'static str,
    pub minutes: f64,
    pub meters: i64,
    pub pace_sec_per_km: Option<i64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub cadence: Option<i64>,
    pub stride_cm: Option<i64>,
    pub gct_ms: Option<i64>,
    pub vo_cm: Option<f64>,
    pub vr_pct: Option<f64>,
    pub balance_left: Option<f64>,
    pub power_w: Option<i64>,
}

/// Display lap `i` (0-based position) of an activity.
pub fn lap(raw: &ActivityLap, i: usize) -> Lap {
    let seconds = raw.seconds.unwrap_or(0.0);
    let meters = raw.meters.unwrap_or(0.0);
    Lap {
        index: i + 1,
        kind: lap_kind(raw.intensity.as_deref(), raw.cadence),
        minutes: round(seconds / 60.0, 2),
        meters: round_int(meters),
        pace_sec_per_km: (meters > 0.0).then(|| round_int(seconds / (meters / 1000.0))),
        avg_hr: raw.avg_hr,
        max_hr: raw.max_hr,
        cadence: truthy(raw.cadence).map(round_int),
        stride_cm: truthy(raw.stride_cm).map(round_int),
        gct_ms: truthy(raw.gct_ms).map(round_int),
        vo_cm: truthy(raw.vo_cm).map(|v| round(v, 1)),
        vr_pct: truthy(raw.vr_pct).map(|v| round(v, 1)),
        balance_left: truthy(raw.balance_left).map(|v| round(v, 1)),
        power_w: truthy(raw.power_w).map(round_int),
    }
}

/// Display lap `i` of a cycling activity (see [`ride_lap_kind`]).
pub fn ride_lap(raw: &ActivityLap, i: usize) -> Lap {
    Lap {
        kind: ride_lap_kind(raw.intensity.as_deref()),
        ..lap(raw, i)
    }
}

/// Time-weighted running form over run laps.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Form {
    pub cadence: Option<f64>,
    pub stride_cm: Option<f64>,
    pub gct_ms: Option<f64>,
    pub vo_cm: Option<f64>,
    pub vr_pct: Option<f64>,
    pub balance_left: Option<f64>,
    pub power_w: Option<f64>,
}

fn time_weighted(laps: &[&Lap], key: impl Fn(&Lap) -> Option<f64>) -> Option<f64> {
    let with: Vec<(f64, f64)> = laps
        .iter()
        .filter_map(|l| key(l).map(|v| (v, l.minutes)))
        .collect();
    let mins: f64 = with.iter().map(|(_, m)| m).sum();
    (mins != 0.0).then(|| round(with.iter().map(|(v, m)| v * m).sum::<f64>() / mins, 1))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunSummary {
    pub run_laps: usize,
    pub avg_pace_sec_per_km: Option<i64>,
    pub avg_hr: Option<i64>,
    pub max_hr: Option<f64>,
    pub laps_over_cap: usize,
    pub form: Form,
}

/// Summary of the run laps (kind `run`, at least one minute); `None` if none.
pub fn run_summary(laps: &[Lap], cap: f64) -> Option<RunSummary> {
    let runs: Vec<&Lap> = laps
        .iter()
        .filter(|l| l.kind == "run" && l.minutes >= 1.0)
        .collect();
    if runs.is_empty() {
        return None;
    }
    let secs: f64 = runs.iter().map(|l| l.minutes * 60.0).sum();
    let meters: i64 = runs.iter().map(|l| l.meters).sum();
    let hr_laps: Vec<(&Lap, f64)> = runs
        .iter()
        .filter_map(|l| truthy(l.avg_hr).map(|hr| (*l, hr)))
        .collect();
    let hr_secs: f64 = hr_laps.iter().map(|(l, _)| l.minutes * 60.0).sum();
    let as_f = |v: Option<i64>| v.map(|x| x as f64);
    Some(RunSummary {
        run_laps: runs.len(),
        avg_pace_sec_per_km: (meters > 0).then(|| round_int(secs / (meters as f64 / 1000.0))),
        avg_hr: (hr_secs != 0.0).then(|| {
            round_int(
                hr_laps
                    .iter()
                    .map(|(l, hr)| hr * l.minutes * 60.0)
                    .sum::<f64>()
                    / hr_secs,
            )
        }),
        max_hr: runs
            .iter()
            .filter_map(|l| truthy(l.max_hr))
            .reduce(f64::max),
        laps_over_cap: hr_laps.iter().filter(|(_, hr)| *hr > cap).count(),
        form: Form {
            cadence: time_weighted(&runs, |l| as_f(l.cadence)),
            stride_cm: time_weighted(&runs, |l| as_f(l.stride_cm)),
            gct_ms: time_weighted(&runs, |l| as_f(l.gct_ms)),
            vo_cm: time_weighted(&runs, |l| l.vo_cm),
            vr_pct: time_weighted(&runs, |l| l.vr_pct),
            balance_left: time_weighted(&runs, |l| l.balance_left),
            power_w: time_weighted(&runs, |l| as_f(l.power_w)),
        },
    })
}

/// The lap check of a ride: ride laps of at least one minute against the ride HR cap.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RideSummary {
    pub ride_laps: usize,
    pub avg_speed_kmh: Option<f64>,
    pub avg_hr: Option<i64>,
    pub max_hr: Option<f64>,
    pub laps_over_cap: usize,
    pub power_w: Option<f64>,
}

/// Summary of the ride laps (kind `ride`, at least one minute); `None` if none.
pub fn ride_summary(laps: &[Lap], cap: f64) -> Option<RideSummary> {
    let rides: Vec<&Lap> = laps
        .iter()
        .filter(|l| l.kind == "ride" && l.minutes >= 1.0)
        .collect();
    if rides.is_empty() {
        return None;
    }
    let hours: f64 = rides.iter().map(|l| l.minutes / 60.0).sum();
    let meters: i64 = rides.iter().map(|l| l.meters).sum();
    let hr_laps: Vec<(&Lap, f64)> = rides
        .iter()
        .filter_map(|l| truthy(l.avg_hr).map(|hr| (*l, hr)))
        .collect();
    let hr_mins: f64 = hr_laps.iter().map(|(l, _)| l.minutes).sum();
    Some(RideSummary {
        ride_laps: rides.len(),
        avg_speed_kmh: (meters > 0 && hours > 0.0)
            .then(|| round(meters as f64 / 1000.0 / hours, 1)),
        avg_hr: (hr_mins != 0.0).then(|| {
            round_int(hr_laps.iter().map(|(l, hr)| hr * l.minutes).sum::<f64>() / hr_mins)
        }),
        max_hr: rides
            .iter()
            .filter_map(|l| truthy(l.max_hr))
            .reduce(f64::max),
        laps_over_cap: hr_laps.iter().filter(|(_, hr)| *hr > cap).count(),
        power_w: time_weighted(&rides, |l| l.power_w.map(|p| p as f64)),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZoneMinutes {
    pub zone: i64,
    pub low_bpm: Option<f64>,
    pub minutes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Workout {
    pub id: String,
    pub name: String,
    /// Local wall-clock start, `YYYY-MM-DDTHH:MM`.
    pub start_time: String,
    pub activity_type: &'static str,
    pub duration_min: f64,
    pub distance_km: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub training_load: Option<f64>,
    pub aerobic_te: Option<f64>,
    pub avg_cadence: Option<i64>,
    pub zones: Vec<ZoneMinutes>,
    pub laps: Vec<Lap>,
    pub run_summary: Option<RunSummary>,
    /// Lap check of a Garmin ride against the ride HR cap; `None` for anything else and
    /// while the profile has no ride zones.
    pub ride_summary: Option<RideSummary>,
    /// The HR cap the laps were checked against (running cap, or the ride cap for rides;
    /// `None` for a ride without ride zones and for Apple Health rides).
    pub hr_cap: Option<u32>,
}

/// HR caps of the lap check, per Sport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LapCaps {
    pub run: u32,
    /// `None` while the profile has no ride zones.
    pub ride: Option<u32>,
}

impl Workout {
    fn day(&self) -> &str {
        &self.start_time[..10]
    }
}

/// Parses a stored local timestamp (`YYYY-MM-DD[T ]HH:MM[:SS[.fff]]`).
pub(crate) fn parse_local(s: &str) -> Option<NaiveDateTime> {
    let s = s.replacen(' ', "T", 1);
    let head = s.get(..19).unwrap_or(&s);
    NaiveDateTime::parse_from_str(head, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s.get(..16).unwrap_or(&s), "%Y-%m-%dT%H:%M"))
        .ok()
}

pub(crate) fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

pub(crate) fn minus_days(d: NaiveDate, n: u64) -> NaiveDate {
    d.checked_sub_days(Days::new(n)).unwrap_or(d)
}

pub(crate) fn plus_days(d: NaiveDate, n: u64) -> NaiveDate {
    d.checked_add_days(Days::new(n)).unwrap_or(d)
}

pub(crate) fn week_start(d: NaiveDate) -> NaiveDate {
    minus_days(d, u64::from(d.weekday().num_days_from_monday()))
}

/// Workouts with local start date in `[start, end]`, newest first. Apple
/// sessions within 10 minutes of a Garmin start are dropped (the same
/// session recorded by the watch).
pub fn workouts(
    store: &Store,
    start: NaiveDate,
    end: NaiveDate,
    caps: LapCaps,
) -> Result<Vec<Workout>> {
    let mut rows: Vec<(NaiveDateTime, Activity)> = store
        .activities_range(&iso(minus_days(start, 1)), "9999-12-31", None)?
        .into_iter()
        .filter_map(|a| Some((parse_local(&a.start_local)?, a)))
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.id.cmp(&a.1.id)));
    let garmin_starts: Vec<NaiveDateTime> = rows
        .iter()
        .filter(|(_, a)| a.source == GARMIN)
        .map(|(t, _)| *t)
        .collect();

    let mut out = Vec::new();
    for (local, a) in rows {
        if !(start <= local.date() && local.date() <= end) {
            continue;
        }
        if a.source != GARMIN
            && garmin_starts
                .iter()
                .any(|g| (local - *g).num_seconds().abs() < DUPLICATE_WINDOW_S)
        {
            continue;
        }
        let ride = a.kind == ActivityKind::Cycling;
        let laps: Vec<Lap> = store
            .laps_for(&a.id)?
            .iter()
            .enumerate()
            .map(|(i, l)| if ride { ride_lap(l, i) } else { lap(l, i) })
            .collect();
        let zones = store
            .hr_zones_for(&a.id)?
            .into_iter()
            .map(|z| ZoneMinutes {
                zone: z.zone,
                low_bpm: z.low_bpm,
                minutes: round(z.seconds.unwrap_or(0.0) / 60.0, 1),
            })
            .collect();
        // Apple Health rides only count as exercise minutes: no lap check.
        let hr_cap = match (ride, a.source == GARMIN) {
            (true, true) => caps.ride,
            (true, false) => None,
            (false, _) => Some(caps.run),
        };
        let run_summary = if ride {
            None
        } else {
            run_summary(&laps, f64::from(caps.run))
        };
        let ride_summary = hr_cap
            .filter(|_| ride)
            .and_then(|cap| ride_summary(&laps, f64::from(cap)));
        out.push(Workout {
            name: if a.name.is_empty() {
                a.kind.as_str().to_string()
            } else {
                a.name.clone()
            },
            start_time: local.format("%Y-%m-%dT%H:%M").to_string(),
            activity_type: a.kind.as_str(),
            duration_min: round(a.duration_s.unwrap_or(0.0) / 60.0, 1),
            distance_km: truthy(a.distance_m).map(|m| round(m / 1000.0, 2)),
            avg_hr: a.avg_hr,
            max_hr: a.max_hr,
            training_load: a.training_load.map(|v| round(v, 1)),
            aerobic_te: a.aerobic_te.map(|v| round(v, 1)),
            avg_cadence: truthy(a.avg_cadence).map(round_int),
            zones,
            laps,
            run_summary,
            ride_summary,
            hr_cap,
            id: a.id,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Night {
    pub hours: Option<f64>,
    pub source: Option<String>,
    pub score: Option<f64>,
}

/// Sleep per night key (the evening it starts). Apple Watch duration wins
/// when both sources recorded the night; only Garmin scores sleep.
fn sleep_by_night(
    store: &Store,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<BTreeMap<String, Night>> {
    let mut nights: BTreeMap<String, Night> = BTreeMap::new();
    for r in store.sleep_nights_range(&iso(start), &iso(end))? {
        if r.total_s <= 0.0 {
            continue;
        }
        let night = nights.entry(r.night.clone()).or_insert(Night {
            hours: None,
            source: None,
            score: None,
        });
        if night.hours.is_none() || r.source == APPLE {
            night.hours = Some(round(r.total_s / 3600.0, 1));
            night.source = Some(r.source.clone());
        }
        if r.score.is_some() {
            night.score = r.score;
        }
    }
    Ok(nights)
}

fn metric_by_day(
    store: &Store,
    source: &str,
    metric: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<HashMap<String, f64>> {
    Ok(store
        .metrics_range(metric, Some(source), &iso(start), &iso(end))?
        .into_iter()
        .map(|m| (m.day, m.value))
        .collect())
}

fn latest(series: &HashMap<String, f64>, today: NaiveDate, max_age_days: u64) -> Option<f64> {
    (0..=max_age_days).find_map(|o| series.get(&iso(minus_days(today, o))).copied())
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Readiness {
    pub score: f64,
    pub level: &'static str,
    pub recovery_hours: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LatestEcg {
    pub recorded_at: String,
    pub classification: String,
    /// `apple` or `garmin`: the newest recording of either source.
    pub source: String,
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LastSleep {
    pub date: String,
    #[serde(flatten)]
    pub night: Night,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Planned {
    pub title: String,
    pub kind: PlanKind,
    pub detail: String,
    pub workout_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Today {
    pub date: String,
    pub readiness: Option<Readiness>,
    pub body_battery_high: Option<f64>,
    pub rhr: Option<f64>,
    pub hrv: Option<f64>,
    pub latest_ecg: Option<LatestEcg>,
    pub last_sleep: Option<LastSleep>,
    pub planned: Option<Planned>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DailyPoint {
    pub date: String,
    pub readiness: Option<f64>,
    pub rhr: Option<f64>,
    pub hrv: Option<f64>,
    pub body_battery_high: Option<f64>,
    pub sleep_hours: Option<f64>,
    pub sleep_score: Option<f64>,
    pub load: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    pub week_start: String,
    pub run_km: f64,
    pub runs: u32,
    pub minutes: f64,
    pub load: f64,
    pub moderate_min: f64,
    pub vigorous_min: f64,
    /// WHO 2020: one vigorous minute counts as two moderate minutes.
    pub who_min: f64,
}

/// Reference HR when the profile keeps the default Easy zone (the 20′ test target).
pub const REF_HR_DEFAULT: u32 = 125;
/// Run laps slower than 12:00/km are walking and stay out of the model.
pub const WALK_PACE_SEC_PER_KM: f64 = 720.0;
/// Run laps shorter than this (strides, lap-button blips) have no settled HR.
const MIN_MODEL_LAP_S: f64 = 60.0;
/// A session enters the model with at least this many laps left after filtering.
pub const MIN_MODEL_LAPS: usize = 3;
/// Fewer sessions than this: no estimates (`not_enough_data`).
pub const MIN_MODEL_SESSIONS: usize = 4;
/// The trend is the median of this many latest untagged sessions.
pub const TREND_SESSIONS: usize = 3;
/// Garmin Training Readiness below this tags the day `low_readiness`.
pub const LOW_READINESS: f64 = 50.0;
/// Settings key: JSON map activity id → manual `strength_same_day` tag.
pub const TAG_OVERRIDES_KEY: &str = "efficiency_tag_overrides";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EfficiencyState {
    Ok,
    NotEnoughData,
}

/// One Garmin run in the pace-at-reference-HR model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EfficiencySession {
    pub date: String,
    pub activity_id: String,
    pub name: String,
    /// Estimated pace at the reference HR; `None` when the fit puts it out of reach.
    pub pace_sec_per_km: Option<i64>,
    /// Laps the model used (run laps minus the first and walking-pace ones).
    pub laps_used: usize,
    /// Median run-lap duration, whole minutes.
    pub interval_min: Option<i64>,
    /// Effective tag: the manual override when set, else the automatic rule.
    pub strength_same_day: bool,
    /// The automatic rule alone (strength activity, or a strength plan day).
    pub strength_auto: bool,
    pub strength_override: Option<bool>,
    pub low_readiness: bool,
}

impl EfficiencySession {
    pub fn tagged(&self) -> bool {
        self.strength_same_day || self.low_readiness
    }
}

/// A 20′ test run: measured averages, not an estimate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EfficiencyTest {
    pub date: String,
    pub activity_id: String,
    pub name: String,
    pub pace_sec_per_km: Option<i64>,
    pub avg_hr: Option<i64>,
}

/// Pace at the reference HR per session (faster = fitter).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Efficiency {
    pub state: EfficiencyState,
    pub ref_hr: u32,
    /// Shared slope, bpm per km/h; `None` without enough data.
    pub slope_bpm_per_kmh: Option<f64>,
    /// Sessions with enough laps for the model (shown even when there are too few).
    pub qualifying_sessions: usize,
    pub min_sessions: usize,
    /// Estimated sessions, oldest first; empty when `not_enough_data`.
    pub sessions: Vec<EfficiencySession>,
    /// Median estimate of the latest untagged sessions.
    pub trend_pace_sec_per_km: Option<i64>,
    pub trend_sessions: usize,
    /// Test runs, oldest first, in any state.
    pub tests: Vec<EfficiencyTest>,
}

/// Reference HR: [`REF_HR_DEFAULT`] with the default Easy zone, else the zone's midpoint.
pub fn reference_hr(easy: Option<(u32, u32)>) -> u32 {
    match easy {
        Some((lo, hi)) if (lo, hi) != EASY_HR && hi > lo => {
            (f64::from(lo + hi) / 2.0).round() as u32
        }
        _ => REF_HR_DEFAULT,
    }
}

/// The profile's Easy zone `[low, high]` (numbers or numeric text); `None` if unset or invalid.
pub fn profile_easy_zone(profile: &Profile) -> Option<(u32, u32)> {
    let easy = profile.hr_zones.as_ref()?.easy.as_ref()?;
    let bpm = |v: Option<&Value>| {
        let v = v?;
        let n = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
        (n.is_finite() && (30.0..=250.0).contains(&n)).then(|| n.round() as u32)
    };
    Some((bpm(easy.get(0))?, bpm(easy.get(1))?))
}

fn is_run_lap(l: &ActivityLap) -> bool {
    matches!(l.intensity.as_deref(), Some("ACTIVE" | "INTERVAL"))
}

/// Model points `(speed km/h, avg HR)` of one session: run laps (`ACTIVE`/`INTERVAL`) in lap
/// order without the first one (HR still rising), walking-pace laps and sub-minute laps.
pub fn model_laps(laps: &[ActivityLap]) -> Vec<(f64, f64)> {
    let mut runs: Vec<&ActivityLap> = laps.iter().filter(|l| is_run_lap(l)).collect();
    runs.sort_by_key(|l| l.idx);
    runs.iter()
        .skip(1)
        .filter_map(|l| {
            let s = l.seconds.filter(|s| *s >= MIN_MODEL_LAP_S)?;
            let m = l.meters.filter(|m| *m > 0.0)?;
            let hr = truthy(l.avg_hr)?;
            (s / (m / 1000.0) <= WALK_PACE_SEC_PER_KM).then_some((m / s * 3.6, hr))
        })
        .collect()
}

/// Fits HR = a(session) + b·speed with one shared slope `b` by within-session least squares.
/// Returns `(b, [a per session])`; `None` without any within-session speed variation.
pub fn fit_shared_slope(sessions: &[Vec<(f64, f64)>]) -> Option<(f64, Vec<f64>)> {
    let means: Vec<(f64, f64)> = sessions
        .iter()
        .map(|pts| {
            let n = pts.len().max(1) as f64;
            let (v, h) = pts.iter().fold((0.0, 0.0), |(v, h), p| (v + p.0, h + p.1));
            (v / n, h / n)
        })
        .collect();
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for (pts, (mv, mh)) in sessions.iter().zip(&means) {
        for (v, h) in pts {
            sxy += (v - mv) * (h - mh);
            sxx += (v - mv) * (v - mv);
        }
    }
    if sxx <= f64::EPSILON {
        return None;
    }
    let b = sxy / sxx;
    Some((b, means.iter().map(|(mv, mh)| mh - b * mv).collect()))
}

/// Pace (s/km) where `a + b·speed` reaches `hr`; `None` when out of reach.
pub fn pace_at_hr(a: f64, b: f64, hr: f64) -> Option<i64> {
    let v = (hr - a) / b;
    (b > 0.0 && v.is_finite() && v > 0.0).then(|| round_int(3600.0 / v))
}

fn median(mut xs: Vec<f64>) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    Some(if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    })
}

/// Manual `strength_same_day` tags by activity id (a malformed setting reads as none).
pub fn tag_overrides(store: &Store) -> Result<BTreeMap<String, bool>> {
    match store.setting::<BTreeMap<String, bool>>(TAG_OVERRIDES_KEY) {
        Ok(m) => Ok(m.unwrap_or_default()),
        Err(store::Error::Json(_)) => Ok(BTreeMap::new()),
        Err(e) => Err(e.into()),
    }
}

/// Sets (`Some`) or clears (`None`) the manual `strength_same_day` tag of one activity.
pub fn set_strength_override(store: &Store, activity_id: &str, value: Option<bool>) -> Result<()> {
    let mut m = tag_overrides(store)?;
    match value {
        Some(v) => m.insert(activity_id.to_owned(), v),
        None => m.remove(activity_id),
    };
    Ok(store.set_setting(TAG_OVERRIDES_KEY, &m)?)
}

fn strength_plan_day(p: &PlanDay) -> bool {
    p.kind == PlanKind::Strength
        || p.title.contains("เวท")
        || p.title.to_lowercase().contains("strength")
}

fn test_run(w: &Workout, plan_day: Option<&PlanDay>) -> bool {
    plan_day
        .and_then(|p| p.workout_key.as_deref())
        .is_some_and(|k| k.starts_with("test"))
        || w.name.contains("Test")
}

/// Pace at the reference HR over `runs` (workouts in `[from, today]`, any order).
pub fn efficiency(
    store: &Store,
    from: NaiveDate,
    today: NaiveDate,
    runs: &[Workout],
) -> Result<Efficiency> {
    let ref_hr = reference_hr(profile_easy_zone(&Profile::load(store)?));
    let readiness = metric_by_day(store, GARMIN, "training_readiness", from, today)?;
    let plan: HashMap<String, PlanDay> = store
        .plan_range(&iso(from), &iso(today))?
        .into_iter()
        .map(|p| (p.day.clone(), p))
        .collect();
    let overrides = tag_overrides(store)?;
    let strength_days: HashSet<&str> = runs
        .iter()
        .filter(|w| w.activity_type == "strength")
        .map(Workout::day)
        .collect();
    let garmin_prefix = format!("{GARMIN}:");

    let mut ordered: Vec<&Workout> = runs
        .iter()
        .filter(|w| w.activity_type == "running")
        .collect();
    ordered.sort_by(|a, b| {
        a.start_time
            .cmp(&b.start_time)
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut tests = Vec::new();
    let mut candidates: Vec<(EfficiencySession, Vec<(f64, f64)>)> = Vec::new();
    for w in ordered {
        let plan_day = plan.get(w.day());
        if test_run(w, plan_day) {
            let s = w.run_summary.as_ref();
            tests.push(EfficiencyTest {
                date: w.day().into(),
                activity_id: w.id.clone(),
                name: w.name.clone(),
                pace_sec_per_km: s.and_then(|s| s.avg_pace_sec_per_km).or_else(|| {
                    let km = w.distance_km?;
                    (w.duration_min > 0.0).then(|| round_int(w.duration_min * 60.0 / km))
                }),
                avg_hr: s.and_then(|s| s.avg_hr).or(truthy(w.avg_hr).map(round_int)),
            });
            continue;
        }
        if !w.id.starts_with(&garmin_prefix) {
            continue;
        }
        let raw = store.laps_for(&w.id)?;
        let pts = model_laps(&raw);
        if pts.len() < MIN_MODEL_LAPS {
            continue;
        }
        let interval_min = median(
            raw.iter()
                .filter(|l| is_run_lap(l))
                .filter_map(|l| truthy(l.seconds))
                .collect(),
        )
        .map(|s| round_int(s / 60.0));
        let strength_auto =
            strength_days.contains(w.day()) || plan_day.is_some_and(strength_plan_day);
        let strength_override = overrides.get(&w.id).copied();
        candidates.push((
            EfficiencySession {
                date: w.day().into(),
                activity_id: w.id.clone(),
                name: w.name.clone(),
                pace_sec_per_km: None,
                laps_used: pts.len(),
                interval_min,
                strength_same_day: strength_override.unwrap_or(strength_auto),
                strength_auto,
                strength_override,
                low_readiness: readiness.get(w.day()).is_some_and(|r| *r < LOW_READINESS),
            },
            pts,
        ));
    }

    let qualifying_sessions = candidates.len();
    let fit = (qualifying_sessions >= MIN_MODEL_SESSIONS)
        .then(|| {
            fit_shared_slope(
                &candidates
                    .iter()
                    .map(|(_, p)| p.clone())
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .filter(|(b, _)| *b > 0.0);
    let Some((b, intercepts)) = fit else {
        return Ok(Efficiency {
            state: EfficiencyState::NotEnoughData,
            ref_hr,
            slope_bpm_per_kmh: None,
            qualifying_sessions,
            min_sessions: MIN_MODEL_SESSIONS,
            sessions: Vec::new(),
            trend_pace_sec_per_km: None,
            trend_sessions: 0,
            tests,
        });
    };
    let sessions: Vec<EfficiencySession> = candidates
        .into_iter()
        .zip(intercepts)
        .map(|((s, _), a)| EfficiencySession {
            pace_sec_per_km: pace_at_hr(a, b, f64::from(ref_hr)),
            ..s
        })
        .collect();
    let latest: Vec<f64> = sessions
        .iter()
        .rev()
        .filter(|s| !s.tagged())
        .filter_map(|s| s.pace_sec_per_km)
        .take(TREND_SESSIONS)
        .map(|p| p as f64)
        .collect();
    Ok(Efficiency {
        state: EfficiencyState::Ok,
        ref_hr,
        slope_bpm_per_kmh: Some(round(b, 2)),
        qualifying_sessions,
        min_sessions: MIN_MODEL_SESSIONS,
        trend_sessions: latest.len(),
        trend_pace_sec_per_km: median(latest).map(round_int),
        sessions,
        tests,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanEntry {
    pub date: String,
    pub kind: PlanKind,
    pub title: String,
    /// `None` for future days and non-run days without an activity.
    pub done: Option<bool>,
    pub activity_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FormPoint {
    pub date: String,
    pub activity_id: String,
    pub name: String,
    pub pace_sec_per_km: Option<i64>,
    #[serde(flatten)]
    pub form: Form,
    pub chest_strap: bool,
}

/// One colour band of a Garmin running-dynamics gauge: `min` inclusive,
/// `max` exclusive.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Band {
    pub color: &'static str,
    pub label: &'static str,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// Garmin running-dynamics colour gauges (fēnix 8 manual, chest-strap
/// thresholds; percentiles of Garmin runners). Balance is the deviation of
/// the left-foot GCT share from 50%.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FormZones {
    pub cadence: Vec<Band>,
    pub gct_ms: Vec<Band>,
    pub vo_cm: Vec<Band>,
    pub vr_pct: Vec<Band>,
    pub balance: Vec<Band>,
}

fn bands(b: &[(&'static str, &'static str, Option<f64>, Option<f64>)]) -> Vec<Band> {
    b.iter()
        .map(|&(color, label, min, max)| Band {
            color,
            label,
            min,
            max,
        })
        .collect()
}

pub fn form_zones() -> FormZones {
    FormZones {
        cadence: bands(&[
            ("red", "<5%", None, Some(151.0)),
            ("orange", "5–29%", Some(151.0), Some(163.0)),
            ("green", "30–69%", Some(163.0), Some(174.0)),
            ("blue", "70–95%", Some(174.0), Some(186.0)),
            ("purple", ">95%", Some(186.0), None),
        ]),
        gct_ms: bands(&[
            ("purple", ">95%", None, Some(218.0)),
            ("blue", "70–95%", Some(218.0), Some(249.0)),
            ("green", "30–69%", Some(249.0), Some(278.0)),
            ("orange", "5–29%", Some(278.0), Some(309.0)),
            ("red", "<5%", Some(309.0), None),
        ]),
        vo_cm: bands(&[
            ("purple", ">95%", None, Some(6.4)),
            ("blue", "70–95%", Some(6.4), Some(8.2)),
            ("green", "30–69%", Some(8.2), Some(9.8)),
            ("orange", "5–29%", Some(9.8), Some(11.6)),
            ("red", "<5%", Some(11.6), None),
        ]),
        vr_pct: bands(&[
            ("purple", ">95%", None, Some(6.1)),
            ("blue", "70–95%", Some(6.1), Some(7.5)),
            ("green", "30–69%", Some(7.5), Some(8.7)),
            ("orange", "5–29%", Some(8.7), Some(10.2)),
            ("red", "<5%", Some(10.2), None),
        ]),
        balance: bands(&[
            ("green", "50.7 L – 50.7 R", Some(0.0), Some(0.75)),
            ("orange", "50.8–52.2", Some(0.75), Some(2.25)),
            ("red", ">52.2", Some(2.25), None),
        ]),
    }
}

impl FormZones {
    /// Colour of `value` on gauge `bands` (`min` inclusive, `max` exclusive).
    pub fn color(bands: &[Band], value: f64) -> Option<&'static str> {
        bands
            .iter()
            .find(|b| b.min.is_none_or(|m| value >= m) && b.max.is_none_or(|m| value < m))
            .map(|b| b.color)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExerciseDashboard {
    pub generated_at: String,
    pub easy_hr: [u32; 2],
    /// Ride Easy range from the profile's ride zones; `None` until set.
    pub ride_hr: Option<[u32; 2]>,
    pub who_targets: WhoTargets,
    pub today: Today,
    pub daily: Vec<DailyPoint>,
    pub weekly: Vec<Week>,
    pub workouts: Vec<Workout>,
    pub efficiency: Efficiency,
    pub plan: Vec<PlanEntry>,
    pub form_trend: Vec<FormPoint>,
    pub form_zones: FormZones,
}

/// WHO moderate/vigorous minutes of one workout from its HR zones.
pub fn who_minutes(zones: &[ZoneMinutes]) -> (f64, f64) {
    zones.iter().fold((0.0, 0.0), |(m, v), z| match z.zone {
        MODERATE_ZONE => (m + z.minutes, v),
        n if n > MODERATE_ZONE => (m, v + z.minutes),
        _ => (m, v),
    })
}

/// Builds the dashboard for the `days` days ending `today`.
pub fn dashboard(store: &Store, today: NaiveDate, days: u32) -> Result<ExerciseDashboard> {
    let days = u64::from(days.max(1));
    let start = minus_days(today, days - 1);
    let ride_zones = crate::sport::ride_zones(&crate::sport::profile_json(store)?);
    let caps = LapCaps {
        run: EASY_HR.1,
        ride: ride_zones.map(|z| z.easy_high),
    };
    let today_s = iso(today);

    let readiness = metric_by_day(store, GARMIN, "training_readiness", start, today)?;
    let recovery = metric_by_day(store, GARMIN, "recovery_hours", start, today)?;
    let battery = metric_by_day(store, GARMIN, "body_battery_high", start, today)?;
    let rhr_garmin = metric_by_day(store, GARMIN, "resting_hr", start, today)?;
    let mut rhr = metric_by_day(store, APPLE, "resting_hr", start, today)?;
    let hrv = metric_by_day(store, APPLE, "hrv", start, today)?;
    // A night is keyed by the evening it starts, so "last night" for today is yesterday's key.
    let sleep = sleep_by_night(store, minus_days(start, 1), today)?;
    let workouts = workouts(store, start, today, caps)?;
    let form_runs = self::workouts(store, minus_days(today, FORM_TREND_DAYS - 1), today, caps)?;
    let ecg = store.latest_ecg()?;
    rhr.extend(rhr_garmin);

    let mut load_by_day: HashMap<&str, f64> = HashMap::new();
    for w in &workouts {
        if let Some(load) = w.training_load {
            *load_by_day.entry(w.day()).or_insert(0.0) += load;
        }
    }

    let daily = (0..days)
        .map(|i| {
            let d = iso(plus_days(start, i));
            let night = sleep.get(&iso(minus_days(plus_days(start, i), 1)));
            DailyPoint {
                readiness: readiness.get(&d).copied(),
                rhr: rhr.get(&d).copied(),
                hrv: hrv.get(&d).map(|v| round(*v, 1)),
                body_battery_high: battery.get(&d).copied(),
                sleep_hours: night.and_then(|n| n.hours),
                sleep_score: night.and_then(|n| n.score),
                load: load_by_day.get(d.as_str()).map(|v| round(*v, 1)),
                date: d,
            }
        })
        .collect();

    let mut weekly: BTreeMap<String, Week> = BTreeMap::new();
    for i in 0..days {
        let ws = iso(week_start(plus_days(start, i)));
        weekly.entry(ws.clone()).or_insert(Week {
            week_start: ws,
            run_km: 0.0,
            runs: 0,
            minutes: 0.0,
            load: 0.0,
            moderate_min: 0.0,
            vigorous_min: 0.0,
            who_min: 0.0,
        });
    }
    for w in &workouts {
        let Ok(d) = NaiveDate::parse_from_str(w.day(), "%Y-%m-%d") else {
            continue;
        };
        let Some(bucket) = weekly.get_mut(&iso(week_start(d))) else {
            continue;
        };
        bucket.minutes += w.duration_min;
        bucket.load += w.training_load.unwrap_or(0.0);
        for z in &w.zones {
            if z.zone == MODERATE_ZONE {
                bucket.moderate_min += z.minutes;
            } else if z.zone > MODERATE_ZONE {
                bucket.vigorous_min += z.minutes;
            }
        }
        if w.activity_type == "running" {
            bucket.runs += 1;
            bucket.run_km += w.distance_km.unwrap_or(0.0);
        }
    }
    let weekly: Vec<Week> = weekly
        .into_values()
        .map(|mut b| {
            b.who_min = b.moderate_min + 2.0 * b.vigorous_min;
            for v in [
                &mut b.run_km,
                &mut b.minutes,
                &mut b.load,
                &mut b.moderate_min,
                &mut b.vigorous_min,
                &mut b.who_min,
            ] {
                *v = round(*v, 1);
            }
            b
        })
        .collect();

    let efficiency = efficiency(
        store,
        minus_days(today, FORM_TREND_DAYS - 1),
        today,
        &form_runs,
    )?;

    let mut by_date: HashMap<&str, Vec<&Workout>> = HashMap::new();
    for w in &workouts {
        by_date.entry(w.day()).or_default().push(w);
    }
    let horizon = iso(plus_days(today, 7));
    let plan = store
        .plan_range(&iso(start), &horizon)?
        .into_iter()
        .map(|p| {
            // A Run day is done by a run, a Ride day by a ride; other days by anything.
            let sport = p.kind.sport();
            let run_day = sport.is_some();
            let done_ws: Vec<&Workout> = by_date
                .get(p.day.as_str())
                .into_iter()
                .flatten()
                .copied()
                .filter(|w| match sport {
                    Some(Sport::Run) => w.activity_type == "running",
                    Some(Sport::Ride) => w.activity_type == "cycling",
                    None => true,
                })
                .collect();
            let done = if p.day > today_s {
                None
            } else if !done_ws.is_empty() {
                Some(true)
            } else if run_day {
                Some(false)
            } else {
                None
            };
            PlanEntry {
                activity_ids: done_ws.iter().map(|w| w.id.clone()).collect(),
                date: p.day,
                kind: p.kind,
                title: p.title,
                done,
            }
        })
        .collect();
    // Without strides unless the Screening allows them.
    let planned = store
        .plan_day(&today_s)?
        .map(|p| crate::screening::training_day(store, today, p))
        .transpose()?
        .map(|p| Planned {
            title: p.title,
            kind: p.kind,
            detail: p.detail,
            workout_key: p.workout_key,
        });

    let form_trend = form_runs
        .iter()
        .rev()
        .filter_map(|w| {
            let s = w.run_summary.as_ref()?;
            (w.activity_type == "running" && truthy(s.form.cadence).is_some()).then(|| FormPoint {
                date: w.day().into(),
                activity_id: w.id.clone(),
                name: w.name.clone(),
                pace_sec_per_km: s.avg_pace_sec_per_km,
                form: s.form,
                chest_strap: s.form.balance_left.is_some(),
            })
        })
        .collect();

    let score = readiness.get(&today_s).copied();
    let last_sleep = sleep.iter().next_back().map(|(date, night)| LastSleep {
        date: date.clone(),
        night: night.clone(),
    });
    Ok(ExerciseDashboard {
        generated_at: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        easy_hr: [EASY_HR.0, EASY_HR.1],
        ride_hr: ride_zones.map(|z| [z.easy_low, z.easy_high]),
        who_targets: WHO_TARGETS,
        today: Today {
            date: today_s.clone(),
            readiness: score.map(|score| Readiness {
                score,
                level: readiness_level(score),
                recovery_hours: recovery.get(&today_s).map(|v| round(*v, 1)),
            }),
            body_battery_high: battery.get(&today_s).copied(),
            rhr: latest(&rhr, today, 2),
            hrv: latest(&hrv, today, 2).map(|v| round(v, 1)),
            latest_ecg: ecg.map(|e| LatestEcg {
                recorded_at: e.recorded_local,
                classification: e.classification,
                source: e.source,
                device: e.device,
            }),
            last_sleep,
            planned,
        },
        daily,
        weekly,
        workouts,
        efficiency,
        plan,
        form_trend,
        form_zones: form_zones(),
    })
}
