//! The minimized context sent to the model.
//!
//! [`CoachContext`] holds computed summaries only. It never carries the profile name or
//! birth date, medication or condition names, lab values, ECG results, GPS, activity names
//! or ids, or free-text plan notes. Condition context is three generic booleans, included
//! only when the user turned on "share condition context".

use chrono::{Days, NaiveDate};
use pulse_core::exercise::{self, Band, ExerciseDashboard, FormZones, RunSummary, WhoTargets};
use pulse_core::plan::{ALERT_HIGH, Plan, Step, WorkoutDef};
use pulse_core::sport::{self as sports, Sport, SportZones};
use serde::Serialize;
use serde_json::Value;
use store::{PlanKind, Store};

use crate::Result;

/// Days of history the context summarizes (the dashboard window).
pub const HISTORY_DAYS: u32 = 28;
/// Profile flag (bool, default false) that clears intervals and strides, e.g. after the
/// cardiologist's OK. Without it, proposals may not schedule intense workouts.
pub const ALLOW_INTENSITY_KEY: &str = "allow_intensity";

/// Safety numbers owned by code: each Sport's HR zones from the profile (AF Base running
/// defaults otherwise; ride zones only when set), the primary Sport and whether intense
/// workouts are allowed. The model sees the primary Sport's zones; it can never change them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafetyLimits {
    pub primary_sport: Sport,
    pub run: SportZones,
    /// `None` while the profile has no ride zones.
    pub ride: Option<SportZones>,
    pub allow_intensity: bool,
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self {
            primary_sport: Sport::Run,
            run: SportZones::RUN_DEFAULT,
            ride: None,
            allow_intensity: false,
        }
    }
}

impl SafetyLimits {
    /// Reads the `profile` setting JSON (missing or malformed parts keep the defaults);
    /// the primary Sport is running.
    pub fn from_profile(profile: &Value) -> Self {
        Self {
            primary_sport: Sport::Run,
            run: sports::run_zones(profile),
            ride: sports::ride_zones(profile),
            allow_intensity: profile
                .get(ALLOW_INTENSITY_KEY)
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }

    pub fn with_primary(self, primary_sport: Sport) -> Self {
        Self {
            primary_sport,
            ..self
        }
    }

    pub fn load(store: &Store) -> Result<Self> {
        Ok(Self::from_profile(&profile_value(store)?)
            .with_primary(sports::primary_sport(store)?))
    }

    /// Zones of `sport` (`None` for a Ride without ride zones).
    pub fn zones(&self, sport: Sport) -> Option<SportZones> {
        match sport {
            Sport::Run => Some(self.run),
            Sport::Ride => self.ride,
        }
    }

    /// What the model sees: the primary Sport's zones, `None` without them.
    pub fn primary(&self) -> Option<HrZonesCtx> {
        let z = self.zones(self.primary_sport)?;
        Some(HrZonesCtx {
            sport: self.primary_sport,
            easy_low: z.easy_low,
            easy_high: z.easy_high,
            alert_high: z.alert_high,
            stop: z.stop,
            allow_intensity: self.allow_intensity,
        })
    }
}

/// The primary Sport's HR zones as the model sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HrZonesCtx {
    pub sport: Sport,
    pub easy_low: u32,
    /// Lap-average ceiling (the HR cap).
    pub easy_high: u32,
    /// Watch alert ceiling.
    pub alert_high: u32,
    /// Stop (walk or stop pedalling) and check ECG above this.
    pub stop: u32,
    pub allow_intensity: bool,
}

/// The raw `profile` setting (`null` when unset or unreadable).
pub fn profile_value(store: &Store) -> Result<Value> {
    Ok(sports::profile_json(store)?)
}

/// True when any `interval` step has no HR target or a ceiling above the watch alert of the
/// workout's Sport (strides, hard intervals): [`ALERT_HIGH`] for the run library, the ride
/// zones' alert for rides ([`ALERT_HIGH`] while there are none). Every run/walk, ride and
/// test workout carries the easy or test alert range, so only these count as intense.
pub fn is_intense(w: &WorkoutDef, limits: &SafetyLimits) -> bool {
    fn walk(steps: &[Step], ceiling: u32) -> bool {
        steps.iter().any(|s| match s {
            Step::Interval(t) => t.hr.is_none_or(|hr| hr.high > ceiling),
            Step::Repeat { steps, .. } => walk(steps, ceiling),
            _ => false,
        })
    }
    let ceiling = match w.sport {
        Sport::Run => ALERT_HIGH,
        Sport::Ride => limits.ride.map_or(ALERT_HIGH, |z| z.alert_high),
    };
    walk(&w.steps, ceiling)
}

fn est_min(w: &WorkoutDef) -> i64 {
    pulse_core::num::round_int(w.duration_secs() as f64 / 60.0)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlannedCtx {
    pub kind: PlanKind,
    pub workout_key: Option<String>,
    pub workout_label: Option<String>,
    pub est_min: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TodayCtx {
    pub readiness_score: Option<f64>,
    pub readiness_level: Option<&'static str>,
    pub recovery_hours: Option<f64>,
    pub body_battery_high: Option<f64>,
    pub rhr: Option<f64>,
    pub hrv: Option<f64>,
    pub last_sleep_hours: Option<f64>,
    pub last_sleep_score: Option<f64>,
    pub planned: Option<PlannedCtx>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayCtx {
    pub date: String,
    pub readiness: Option<f64>,
    pub rhr: Option<f64>,
    pub hrv: Option<f64>,
    pub sleep_hours: Option<f64>,
    pub sleep_score: Option<f64>,
    pub load: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Averages {
    pub rhr: Option<f64>,
    pub hrv: Option<f64>,
    pub sleep_hours: Option<f64>,
}

/// One running-dynamics metric on Garmin's colour gauge.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FormItem {
    pub metric: &'static str,
    pub value: f64,
    /// Garmin band colour (`purple` best … `red` worst; balance: `green` / `orange` / `red`).
    pub band: Option<&'static str>,
    /// Garmin's percentile text for that band.
    pub percentile: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunCtx {
    pub date: String,
    pub duration_min: f64,
    pub distance_km: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub training_load: Option<f64>,
    pub aerobic_te: Option<f64>,
    /// `[zone, minutes]` pairs.
    pub hr_zone_minutes: Vec<(i64, f64)>,
    pub run_summary: RunSummary,
    pub form_review: Vec<FormItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeekCtx {
    pub week_start: String,
    pub who_min: f64,
    pub moderate_min: f64,
    pub vigorous_min: f64,
    pub minutes: f64,
    pub run_km: f64,
    pub runs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanDayCtx {
    pub date: String,
    pub weekday: String,
    pub kind: PlanKind,
    pub workout_key: Option<String>,
    pub workout_label: Option<String>,
    pub est_min: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adherence {
    pub planned_runs: usize,
    pub done: usize,
    pub missed: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkoutCtx {
    pub key: String,
    pub label: String,
    pub sport: Sport,
    pub est_min: i64,
    /// Contains strides or intervals without an easy HR target.
    pub intense: bool,
}

/// Generic condition flags (only with "share condition context").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Conditions {
    pub af: bool,
    pub beta_blocker: bool,
    pub anticoagulant: bool,
}

/// Everything the model may see.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoachContext {
    pub date: String,
    pub today: TodayCtx,
    pub last_7_days: Vec<DayCtx>,
    pub averages_7d: Averages,
    pub recent_runs: Vec<RunCtx>,
    pub weekly_who: Vec<WeekCtx>,
    pub who_targets: WhoTargets,
    pub plan_adherence_14d: Adherence,
    pub plan_next_7_days: Vec<PlanDayCtx>,
    /// The Sport the plan is built for.
    pub primary_sport: Sport,
    /// The primary Sport's zones; `None` for Ride before the profile has ride zones.
    pub hr_zones: Option<HrZonesCtx>,
    /// Every Sport's limits, for validating proposals; never sent to the model.
    #[serde(skip)]
    pub limits: SafetyLimits,
    pub workout_library: Vec<WorkoutCtx>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Conditions>,
}

fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn plus(d: NaiveDate, n: u64) -> NaiveDate {
    d.checked_add_days(Days::new(n)).unwrap_or(d)
}

fn minus(d: NaiveDate, n: u64) -> NaiveDate {
    d.checked_sub_days(Days::new(n)).unwrap_or(d)
}

fn mean(xs: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let v: Vec<f64> = xs.flatten().collect();
    (!v.is_empty()).then(|| pulse_core::num::round(v.iter().sum::<f64>() / v.len() as f64, 1))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.to_lowercase()],
        Some(Value::Array(a)) => a
            .iter()
            .flat_map(|x| match x {
                Value::Object(o) => o
                    .values()
                    .filter_map(Value::as_str)
                    .map(str::to_lowercase)
                    .collect(),
                other => other
                    .as_str()
                    .map(str::to_lowercase)
                    .into_iter()
                    .collect::<Vec<_>>(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Generic condition flags from the profile's `conditions` and `medications`.
pub fn conditions(profile: &Value) -> Conditions {
    const BETA: &[&str] = &[
        "beta",
        "bisoprolol",
        "concor",
        "metoprolol",
        "atenolol",
        "propranolol",
        "carvedilol",
        "nebivolol",
        "sotalol",
    ];
    const ANTICOAG: &[&str] = &[
        "anticoag",
        "doac",
        "pradaxa",
        "dabigatran",
        "warfarin",
        "apixaban",
        "eliquis",
        "rivaroxaban",
        "xarelto",
        "edoxaban",
        "lixiana",
    ];
    let conds = strings(profile.get("conditions"));
    let meds = strings(profile.get("medications"));
    let has =
        |list: &[String], terms: &[&str]| list.iter().any(|s| terms.iter().any(|t| s.contains(t)));
    Conditions {
        af: conds.iter().any(|c| {
            c.split(|ch: char| !ch.is_alphanumeric())
                .any(|w| w == "af" || w == "afib")
                || c.contains("atrial fib")
                || c.contains("สั่นพลิ้ว")
        }),
        beta_blocker: has(&meds, BETA),
        anticoagulant: has(&meds, ANTICOAG),
    }
}

fn band_of(bands: &[Band], value: f64) -> (Option<&'static str>, Option<&'static str>) {
    bands
        .iter()
        .find(|b| b.min.is_none_or(|m| value >= m) && b.max.is_none_or(|m| value < m))
        .map_or((None, None), |b| (Some(b.color), Some(b.label)))
}

fn form_review(s: &RunSummary, zones: &FormZones) -> Vec<FormItem> {
    let f = &s.form;
    let rows: [(&'static str, Option<f64>, &[Band], bool); 6] = [
        ("cadence_spm", f.cadence, &zones.cadence, false),
        ("ground_contact_ms", f.gct_ms, &zones.gct_ms, false),
        ("vertical_oscillation_cm", f.vo_cm, &zones.vo_cm, false),
        ("vertical_ratio_pct", f.vr_pct, &zones.vr_pct, false),
        ("balance_left_pct", f.balance_left, &zones.balance, true),
        ("stride_cm", f.stride_cm, &[], false),
    ];
    rows.into_iter()
        .filter_map(|(metric, value, bands, balance)| {
            let value = value?;
            let on_gauge = if balance { (value - 50.0).abs() } else { value };
            let (band, percentile) = band_of(bands, on_gauge);
            Some(FormItem {
                metric,
                value: pulse_core::num::round(value, 1),
                band,
                percentile,
            })
        })
        .collect()
}

fn planned_ctx(plan: &Plan, kind: PlanKind, key: Option<&str>) -> PlannedCtx {
    let w = key.and_then(|k| plan.workout(k));
    PlannedCtx {
        kind,
        workout_key: key.map(str::to_owned),
        workout_label: w.map(|w| w.name.clone()),
        est_min: w.map(est_min),
    }
}

/// Builds the context from already computed payloads (pure; see [`build`]).
pub fn from_parts(
    dash: &ExerciseDashboard,
    plan: &Plan,
    profile: &Value,
    primary_sport: Sport,
    today: NaiveDate,
    share_conditions: bool,
) -> CoachContext {
    let limits = SafetyLimits::from_profile(profile).with_primary(primary_sport);
    let t = &dash.today;
    let week_ago = iso(minus(today, 6));
    let last7: Vec<DayCtx> = dash
        .daily
        .iter()
        .filter(|d| d.date >= week_ago && d.date <= iso(today))
        .map(|d| DayCtx {
            date: d.date.clone(),
            readiness: d.readiness,
            rhr: d.rhr,
            hrv: d.hrv,
            sleep_hours: d.sleep_hours,
            sleep_score: d.sleep_score,
            load: d.load,
        })
        .collect();
    let zones = exercise::form_zones();
    let recent_runs = dash
        .workouts
        .iter()
        .filter(|w| w.activity_type == "running")
        .filter_map(|w| {
            let s = w.run_summary.clone()?;
            Some(RunCtx {
                date: w.start_time.get(..10).unwrap_or_default().to_owned(),
                duration_min: w.duration_min,
                distance_km: w.distance_km,
                avg_hr: w.avg_hr,
                max_hr: w.max_hr,
                training_load: w.training_load,
                aerobic_te: w.aerobic_te,
                hr_zone_minutes: w.zones.iter().map(|z| (z.zone, z.minutes)).collect(),
                form_review: form_review(&s, &zones),
                run_summary: s,
            })
        })
        .take(3)
        .collect();
    let two_weeks_ago = iso(minus(today, 14));
    let past_runs: Vec<_> = dash
        .plan
        .iter()
        .filter(|p| p.date >= two_weeks_ago && p.date < iso(today))
        .filter(|p| p.kind.sport().is_some())
        .collect();
    let end = iso(plus(today, 6));
    CoachContext {
        date: iso(today),
        today: TodayCtx {
            readiness_score: t.readiness.as_ref().map(|r| r.score),
            readiness_level: t.readiness.as_ref().map(|r| r.level),
            recovery_hours: t.readiness.as_ref().and_then(|r| r.recovery_hours),
            body_battery_high: t.body_battery_high,
            rhr: t.rhr,
            hrv: t.hrv,
            last_sleep_hours: t.last_sleep.as_ref().and_then(|s| s.night.hours),
            last_sleep_score: t.last_sleep.as_ref().and_then(|s| s.night.score),
            planned: t
                .planned
                .as_ref()
                .map(|p| planned_ctx(plan, p.kind, p.workout_key.as_deref())),
        },
        averages_7d: Averages {
            rhr: mean(last7.iter().map(|d| d.rhr)),
            hrv: mean(last7.iter().map(|d| d.hrv)),
            sleep_hours: mean(last7.iter().map(|d| d.sleep_hours)),
        },
        last_7_days: last7,
        recent_runs,
        weekly_who: dash
            .weekly
            .iter()
            .rev()
            .take(4)
            .rev()
            .map(|w| WeekCtx {
                week_start: w.week_start.clone(),
                who_min: w.who_min,
                moderate_min: w.moderate_min,
                vigorous_min: w.vigorous_min,
                minutes: w.minutes,
                run_km: w.run_km,
                runs: w.runs,
            })
            .collect(),
        who_targets: dash.who_targets,
        plan_adherence_14d: Adherence {
            planned_runs: past_runs.len(),
            done: past_runs.iter().filter(|p| p.done == Some(true)).count(),
            missed: past_runs.iter().filter(|p| p.done == Some(false)).count(),
        },
        plan_next_7_days: plan_days(plan, &iso(today), &end),
        primary_sport,
        hr_zones: limits.primary(),
        limits,
        workout_library: plan
            .workouts
            .iter()
            .map(|w| WorkoutCtx {
                key: w.key.clone(),
                label: w.name.clone(),
                sport: w.sport,
                est_min: est_min(w),
                intense: is_intense(w, &limits),
            })
            .collect(),
        conditions: share_conditions.then(|| conditions(profile)),
    }
}

/// Plan days in `[from, to]` (kind and workout only; titles and notes stay local).
pub fn plan_days(plan: &Plan, from: &str, to: &str) -> Vec<PlanDayCtx> {
    plan.days
        .iter()
        .filter(|d| d.day.as_str() >= from && d.day.as_str() <= to)
        .map(|d| {
            let p = planned_ctx(plan, d.kind, d.workout_key.as_deref());
            PlanDayCtx {
                date: d.day.clone(),
                weekday: NaiveDate::parse_from_str(&d.day, "%Y-%m-%d")
                    .map(|x| x.format("%a").to_string())
                    .unwrap_or_default(),
                kind: d.kind,
                workout_key: p.workout_key,
                workout_label: p.workout_label,
                est_min: p.est_min,
            }
        })
        .collect()
}

/// Builds the context for `today` from the store.
pub fn build(store: &Store, today: NaiveDate, share_conditions: bool) -> Result<CoachContext> {
    let dash = exercise::dashboard(store, today, HISTORY_DAYS)?;
    let plan = Plan::load(store)?;
    let profile = profile_value(store)?;
    let primary = sports::primary_sport(store)?;
    Ok(from_parts(
        &dash,
        &plan,
        &profile,
        primary,
        today,
        share_conditions,
    ))
}
