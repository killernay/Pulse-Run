//! Raw Garmin Connect JSON → store rows. Pure functions; every field is optional on
//! Garmin's side, so a missing or malformed value becomes `None` (or no row) instead of an
//! error.
//!
//! Units follow the store conventions: seconds, metres, bpm, steps per minute, centimetres
//! (stride, vertical oscillation), milliseconds (ground contact), percent (vertical ratio,
//! ground-contact balance), watts.

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime};
use pulse_core::source::GARMIN;
use serde_json::Value;
use store::{
    Activity, ActivityKind, ActivityLap, Ecg, EcgWaveform, HrZone, MetricDaily, SleepNight,
    SleepStage,
};

/// Metric names and units written by the sync (see the core README).
pub mod metric {
    pub const RESTING_HR: (&str, &str) = ("resting_hr", "bpm");
    pub const BODY_BATTERY_HIGH: (&str, &str) = ("body_battery_high", "score");
    pub const STRESS_AVG: (&str, &str) = ("stress_avg", "score");
    pub const STEPS: (&str, &str) = ("steps", "count");
    pub const HRV: (&str, &str) = ("hrv", "ms");
    pub const TRAINING_READINESS: (&str, &str) = ("training_readiness", "score");
    pub const RECOVERY_HOURS: (&str, &str) = ("recovery_hours", "h");
    pub const VO2MAX: (&str, &str) = ("vo2max", "ml/kg/min");
}

/// A finite number at `key` (an object key or a JSON pointer starting with `/`).
fn num(v: &Value, key: &str) -> Option<f64> {
    let x = if key.starts_with('/') {
        v.pointer(key)
    } else {
        v.get(key)
    }?;
    x.as_f64().filter(|f| f.is_finite())
}

/// The first finite number among `keys`.
fn num_any(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| num(v, k))
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    let x = if key.starts_with('/') {
        v.pointer(key)
    } else {
        v.get(key)
    }?;
    x.as_str().filter(|s| !s.is_empty())
}

/// `YYYY-MM-DD` at `key`, validated.
fn day(v: &Value, key: &str) -> Option<NaiveDate> {
    let s = text(v, key)?;
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

fn iso_day(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Milliseconds since the epoch → `2026-11-22T09:27:11Z`.
pub fn utc_from_millis(ms: f64) -> Option<String> {
    DateTime::from_timestamp_millis(ms as i64).map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Garmin's `2026-11-22 09:27:11` / `2026-11-22T09:27:11.0` → `2026-11-22T09:27:11`.
pub fn naive_iso(s: &str) -> Option<String> {
    let head = s.get(..19)?.replacen(' ', "T", 1);
    NaiveDateTime::parse_from_str(&head, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some(head)
}

/// A GMT timestamp string → `…Z`.
fn utc_from_text(s: &str) -> Option<String> {
    naive_iso(s).map(|t| t + "Z")
}

fn row(m: (&str, &str), day: &str, value: f64) -> MetricDaily {
    MetricDaily {
        source: GARMIN.into(),
        metric: m.0.into(),
        day: day.into(),
        value,
        unit: m.1.into(),
    }
}

/// Daily summary (`/usersummary-service/usersummary/daily/…`, also each row of the Personal
/// API `dailysummaries`): resting HR, highest Body Battery, average stress and steps.
/// Garmin marks missing stress with negative values; those are skipped.
pub fn daily_summary(v: &Value) -> Vec<MetricDaily> {
    let Some(d) = day(v, "calendarDate") else {
        return Vec::new();
    };
    let d = iso_day(d);
    let mut out = Vec::new();
    if let Some(x) =
        num_any(v, &["restingHeartRate", "restingHeartRateInBeatsPerMinute"]).filter(|x| *x > 0.0)
    {
        out.push(row(metric::RESTING_HR, &d, x));
    }
    if let Some(x) =
        num_any(v, &["bodyBatteryHighestValue", "bodyBatteryHighValue"]).filter(|x| *x > 0.0)
    {
        out.push(row(metric::BODY_BATTERY_HIGH, &d, x));
    }
    if let Some(x) = num(v, "averageStressLevel").filter(|x| *x >= 0.0) {
        out.push(row(metric::STRESS_AVG, &d, x));
    }
    if v.get("includesWellnessData").and_then(Value::as_bool) != Some(false)
        && let Some(x) = num_any(v, &["totalSteps", "steps"]).filter(|x| *x >= 0.0)
    {
        out.push(row(metric::STEPS, &d, x));
    }
    out
}

/// Overnight HRV (`/hrv-service/hrv/{date}` → `hrvSummary`, or a Personal API
/// `hrvSummaries[]` row): `lastNightAvg` in ms, keyed by the wake-up date.
pub fn hrv(v: &Value) -> Option<MetricDaily> {
    let s = v.get("hrvSummary").filter(|s| s.is_object()).unwrap_or(v);
    let d = day(s, "calendarDate")?;
    let x = num(s, "lastNightAvg").filter(|x| *x > 0.0)?;
    Some(row(metric::HRV, &iso_day(d), x))
}

/// Training readiness (`/metrics-service/metrics/trainingreadiness/{date}`): Garmin returns
/// every recalculation of the day; the latest one is what the watch shows. `recoveryTime`
/// is in minutes and becomes `recovery_hours` (one decimal).
pub fn training_readiness(v: &Value) -> Vec<MetricDaily> {
    let entries: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    let stamp = |e: &Value| {
        text(e, "timestampLocal")
            .or_else(|| text(e, "timestamp"))
            .unwrap_or("")
            .to_owned()
    };
    let Some(latest) = entries
        .into_iter()
        .filter(|e| day(e, "calendarDate").is_some() && num(e, "score").is_some())
        .max_by_key(|e| stamp(e))
    else {
        return Vec::new();
    };
    let d = iso_day(day(latest, "calendarDate").expect("filtered"));
    let mut out = vec![row(
        metric::TRAINING_READINESS,
        &d,
        num(latest, "score").expect("filtered"),
    )];
    if let Some(min) = num(latest, "recoveryTime").filter(|x| *x >= 0.0) {
        out.push(row(metric::RECOVERY_HOURS, &d, (min / 6.0).round() / 10.0));
    }
    out
}

/// Running VO2 max (`/metrics-service/metrics/maxmet/daily/{d}/{d}`): a list (or one object)
/// whose `generic` block holds `vo2MaxPreciseValue` (preferred) or `vo2MaxValue`. Days without
/// a new estimate come back empty or with nulls and are skipped.
pub fn vo2max(v: &Value) -> Vec<MetricDaily> {
    let entries: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    entries
        .into_iter()
        .filter_map(|e| {
            let g = e.get("generic").filter(|g| g.is_object()).unwrap_or(e);
            let d = day(g, "calendarDate").or_else(|| day(e, "calendarDate"))?;
            let x = num_any(g, &["vo2MaxPreciseValue", "vo2MaxValue"]).filter(|x| *x > 0.0)?;
            Some(row(metric::VO2MAX, &iso_day(d), (x * 10.0).round() / 10.0))
        })
        .collect()
}

/// One night of sleep (`/wellness-service/wellness/dailySleepData/…`, or a Personal API
/// sleep row holding the `dailySleepDTO` fields directly).
///
/// Garmin's `calendarDate` is the wake-up date; the store keys a night by the evening it
/// starts, so the night is `calendarDate − 1`. Returns `None` when the watch recorded no
/// sleep. Stages come from `sleepLevels` (0 deep, 1 light, 2 REM, 3 awake).
pub fn sleep(v: &Value) -> Option<(SleepNight, Vec<SleepStage>)> {
    let dto = v
        .get("dailySleepDTO")
        .filter(|d| d.is_object())
        .unwrap_or(v);
    let wake = day(dto, "calendarDate")?;
    let night = iso_day(wake.checked_sub_days(Days::new(1))?);
    let total = num(dto, "sleepTimeSeconds").filter(|x| *x > 0.0)?;
    let start = num(dto, "sleepStartTimestampGMT").and_then(utc_from_millis)?;
    let end = num(dto, "sleepEndTimestampGMT").and_then(utc_from_millis)?;
    let n = SleepNight {
        source: GARMIN.into(),
        night,
        start_utc: start,
        end_utc: end,
        total_s: total,
        deep_s: num(dto, "deepSleepSeconds"),
        light_s: num(dto, "lightSleepSeconds"),
        rem_s: num(dto, "remSleepSeconds"),
        awake_s: num(dto, "awakeSleepSeconds"),
        score: num(dto, "/sleepScores/overall/value"),
        avg_hr: num(dto, "avgHeartRate").filter(|x| *x > 0.0),
        avg_hrv: num(v, "avgOvernightHrv")
            .or_else(|| num(dto, "avgOvernightHrv"))
            .filter(|x| *x > 0.0),
    };
    let stages = v
        .get("sleepLevels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| {
            let stage = match num(l, "activityLevel")?.round() as i64 {
                0 => "deep",
                1 => "light",
                2 => "rem",
                3 => "awake",
                _ => return None,
            };
            Some(SleepStage {
                stage: stage.into(),
                start_utc: utc_from_text(text(l, "startGMT")?)?,
                end_utc: utc_from_text(text(l, "endGMT")?)?,
            })
        })
        .collect();
    Some((n, stages))
}

/// Store kind of a Garmin `activityType.typeKey`. Motor sports and multisport transitions
/// (`motorcycling_v2`, `swimToBikeTransition_v2`, …) are `other`, never cycling or running;
/// `bmx` and the MTB types (`enduro_mtb`, `e_enduro_mtb`) are cycling.
pub fn activity_kind(type_key: &str) -> ActivityKind {
    let k = type_key.to_ascii_lowercase();
    let cardio = [
        "indoor_cardio",
        "hiit",
        "stair_climbing",
        "floor_climbing",
        "elliptical",
        "indoor_rowing",
        "rowing_v2",
        "jump_rope",
        "fitness_equipment",
    ];
    if k.starts_with("motor") || k.contains("transition") {
        ActivityKind::Other
    } else if k.contains("run") {
        ActivityKind::Running
    } else if k.contains("walk") {
        ActivityKind::Walking
    } else if k.contains("hik") || k == "mountaineering" {
        ActivityKind::Hiking
    } else if k.contains("strength") {
        ActivityKind::Strength
    } else if k.contains("cycl")
        || k.contains("bik")
        || k.contains("ride")
        || k.contains("mtb")
        || k == "bmx"
    {
        ActivityKind::Cycling
    } else if cardio.contains(&k.as_str()) {
        ActivityKind::Cardio
    } else {
        ActivityKind::Other
    }
}

/// Numeric Garmin id of a store activity id (`garmin:<id>`).
pub fn garmin_activity_id(store_id: &str) -> Option<i64> {
    store_id.strip_prefix("garmin:")?.parse().ok()
}

/// One activity-list row (`/activitylist-service/activities/search/activities`).
/// `detail_fetched_at` stays `None` so an upsert keeps the stored stamp.
pub fn activity(v: &Value) -> Option<Activity> {
    let id = v
        .get("activityId")
        .and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))?;
    let type_key = text(v, "/activityType/typeKey").unwrap_or("other");
    let start_local = naive_iso(text(v, "startTimeLocal")?)?;
    let start_utc = text(v, "startTimeGMT")
        .and_then(utc_from_text)
        .or_else(|| num(v, "beginTimestamp").and_then(utc_from_millis))?;
    Some(Activity {
        id: format!("garmin:{id}"),
        source: GARMIN.into(),
        name: text(v, "activityName").unwrap_or(type_key).into(),
        kind: activity_kind(type_key),
        sport_raw: type_key.into(),
        start_local,
        start_utc,
        duration_s: num(v, "duration"),
        distance_m: num(v, "distance"),
        avg_hr: num(v, "averageHR"),
        max_hr: num(v, "maxHR"),
        avg_cadence: num(v, "averageRunningCadenceInStepsPerMinute"),
        calories: num(v, "calories"),
        training_load: num(v, "activityTrainingLoad"),
        aerobic_te: num(v, "aerobicTrainingEffect"),
        detail_fetched_at: None,
    })
}

/// Laps of `/activity-service/activity/{id}/splits` (`lapDTOs`), including running dynamics.
pub fn laps(v: &Value) -> Vec<ActivityLap> {
    v.get("lapDTOs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, l)| ActivityLap {
            idx: l
                .get("lapIndex")
                .and_then(Value::as_i64)
                .unwrap_or(i as i64 + 1),
            intensity: text(l, "intensityType").map(Into::into),
            seconds: num(l, "duration"),
            meters: num(l, "distance"),
            avg_hr: num(l, "averageHR"),
            max_hr: num(l, "maxHR"),
            cadence: num(l, "averageRunCadence"),
            stride_cm: num(l, "strideLength"),
            gct_ms: num(l, "groundContactTime"),
            vo_cm: num(l, "verticalOscillation"),
            vr_pct: num(l, "verticalRatio"),
            balance_left: num(l, "groundContactBalanceLeft"),
            power_w: num(l, "averagePower"),
        })
        .collect()
}

/// `/activity-service/activity/{id}/hrTimeInZones`.
pub fn hr_zones(v: &Value) -> Vec<HrZone> {
    let mut out: Vec<HrZone> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|z| {
            Some(HrZone {
                zone: z.get("zoneNumber")?.as_i64()?,
                low_bpm: num(z, "zoneLowBoundary"),
                seconds: num(z, "secsInZone"),
            })
        })
        .collect();
    out.sort_by_key(|z| z.zone);
    out.dedup_by_key(|z| z.zone);
    out
}
