//! One-page clinician summary: exercise dose, rhythm (ECG / AF burden),
//! vitals, findings and lab/medication talking points.
//!
//! Device-agnostic: it reads only normalized store rows, whichever device
//! produced them. Patient profile and medications come from the `profile`
//! setting.

use std::collections::BTreeMap;

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use store::Store;

use crate::Result;
use crate::exercise::{iso, minus_days, parse_local, plus_days, week_start};
use crate::labs::{LabSummary, lab_summary};
use crate::num::{fmt_g, round, round_int, truthy};

/// Below this a "running" activity is walking pace.
pub const RUN_CADENCE_SPM: f64 = 140.0;
/// Default stop-alert threshold.
pub const HR_FLAG_BPM: f64 = 150.0;
/// WHO 2020: 150–300 min/week moderate activity.
pub const WHO_WEEKLY_MIN: i64 = 150;
/// Settings key holding the [`Profile`] JSON.
pub const PROFILE_KEY: &str = "profile";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Medication {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// HR zones from the patient's talk test. Values are kept as given (numbers
/// or text) and echoed into the report.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HrZones {
    /// `[low, high]` bpm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub easy: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talk_test_break: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub very_hard: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_alert: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The `profile` setting.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub birth_date: Option<String>,
    #[serde(default)]
    pub conditions: Option<Value>,
    #[serde(default)]
    pub medications: Option<Vec<Medication>>,
    #[serde(default)]
    pub hr_zones: Option<HrZones>,
    /// Watch alert ceiling for running steps.
    #[serde(default)]
    pub alert_high: Option<Value>,
    /// Ride zones and where they came from (see [`crate::sport::ride_zones`]), kept as given.
    #[serde(default)]
    pub ride_zones: Option<Value>,
}

impl Profile {
    /// Reads the profile; a missing or malformed setting yields an empty profile.
    pub fn load(store: &Store) -> Result<Self> {
        match store.setting::<Profile>(PROFILE_KEY) {
            Ok(p) => Ok(p.unwrap_or_default()),
            Err(store::Error::Json(_)) => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn zones(&self) -> HrZones {
        self.hr_zones.clone().unwrap_or_default()
    }

    fn medications(&self) -> &[Medication] {
        self.medications.as_deref().unwrap_or(&[])
    }

    fn has_class(&self, class: &str) -> bool {
        self.medications()
            .iter()
            .any(|m| m.class.as_deref() == Some(class))
    }
}

/// Python `str()` of a JSON scalar.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.fract() == 0.0 && f.abs() < 1e16 {
                format!("{f:.1}")
            } else {
                f.to_string()
            }
        }
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    #[serde(skip)]
    start: NaiveDateTime,
    pub date: String,
    pub time: String,
    pub logged_as: String,
    /// `run`, `walk`, `ride`, or the activity kind for anything else.
    pub kind: String,
    pub source: String,
    pub minutes: i64,
    pub km: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub cadence: Option<i64>,
}

/// Sessions with local date in `[start, end]`. Garmin syncs into Apple
/// Health, so a session with the same duration (±1 min) starting within 10
/// minutes of a kept one is dropped; Garmin rows are kept first.
fn sessions(store: &Store, start: NaiveDate, end: NaiveDate) -> Result<Vec<Session>> {
    let mut rows = store.activities_range(&iso(start), &iso(end), None)?;
    rows.sort_by(|a, b| b.source.cmp(&a.source)); // stable: 'garmin' before 'apple'
    let mut kept: Vec<Session> = Vec::new();
    for r in rows {
        let Some(local) = parse_local(&r.start_local) else {
            continue;
        };
        if !(start <= local.date() && local.date() <= end) {
            continue;
        }
        let duration = r.duration_s.unwrap_or(0.0);
        if kept.iter().any(|k| {
            (k.minutes as f64 * 60.0 - duration).abs() <= 60.0
                && (k.start - local).num_seconds().abs() <= 600
        }) {
            continue;
        }
        let logged_as = r.kind.as_str();
        let kind = match logged_as {
            "running" if r.avg_cadence.is_none_or(|c| c >= RUN_CADENCE_SPM) => "run",
            "running" | "walking" | "hiking" => "walk",
            "cycling" => "ride",
            other => other,
        };
        kept.push(Session {
            start: local,
            date: iso(local.date()),
            time: local.format("%H:%M").to_string(),
            logged_as: logged_as.into(),
            kind: kind.into(),
            source: r.source,
            minutes: round_int(duration / 60.0),
            km: truthy(r.distance_m).map(|m| round(m / 1000.0, 1)),
            avg_hr: r.avg_hr,
            max_hr: r.max_hr,
            cadence: truthy(r.avg_cadence).map(round_int),
        });
    }
    kept.sort_by_key(|s| s.start);
    Ok(kept)
}

/// Daily values of `metric` averaged over sources, by day.
fn metric(
    store: &Store,
    name: &str,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<Vec<(String, f64)>> {
    let mut by_day: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for m in store.metrics_range(name, None, &iso(start), &iso(end))? {
        let e = by_day.entry(m.day).or_insert((0.0, 0.0));
        e.0 += m.value;
        e.1 += 1.0;
    }
    Ok(by_day
        .into_iter()
        .map(|(d, (sum, n))| (d, sum / n))
        .collect())
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| round(values.iter().sum::<f64>() / values.len() as f64, 1))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    pub week: String,
    pub days: i64,
    pub sessions: usize,
    pub run_min: i64,
    pub walk_min: i64,
    /// Rides, Garmin and Apple Health alike.
    pub ride_min: i64,
    pub other_min: i64,
    pub km: f64,
    pub avg_hr: Option<i64>,
    pub max_hr: Option<f64>,
    pub steps_per_day: Option<i64>,
}

fn weeks(
    sessions: &[Session],
    steps: &[(String, f64)],
    start: NaiveDate,
    end: NaiveDate,
) -> Vec<Week> {
    let mut out = Vec::new();
    let mut ws = week_start(start);
    while ws <= end {
        let lo = ws.max(start);
        let hi = plus_days(ws, 6).min(end);
        let (lo_s, hi_s) = (iso(lo), iso(hi));
        let ss: Vec<&Session> = sessions
            .iter()
            .filter(|s| lo_s <= s.date && s.date <= hi_s)
            .collect();
        let hr_minutes: Vec<(f64, f64)> = ss
            .iter()
            .filter_map(|s| truthy(s.avg_hr).map(|h| (h, s.minutes as f64)))
            .collect();
        let st: Vec<f64> = steps
            .iter()
            .filter(|(d, _)| lo_s <= *d && *d <= hi_s)
            .map(|(_, v)| *v)
            .collect();
        let minutes = |pred: &dyn Fn(&str) -> bool| -> i64 {
            ss.iter().filter(|s| pred(&s.kind)).map(|s| s.minutes).sum()
        };
        let hr_total: f64 = hr_minutes.iter().map(|(_, m)| m).sum();
        out.push(Week {
            week: format!("{lo_s} → {hi_s}"),
            days: (hi - lo).num_days() + 1,
            sessions: ss.len(),
            run_min: minutes(&|k| k == "run"),
            walk_min: minutes(&|k| k == "walk"),
            ride_min: minutes(&|k| k == "ride"),
            other_min: minutes(&|k| k != "run" && k != "walk" && k != "ride"),
            km: round(ss.iter().map(|s| s.km.unwrap_or(0.0)).sum(), 1),
            avg_hr: (!hr_minutes.is_empty())
                .then(|| round_int(hr_minutes.iter().map(|(h, m)| h * m).sum::<f64>() / hr_total)),
            max_hr: ss.iter().filter_map(|s| truthy(s.max_hr)).reduce(f64::max),
            steps_per_day: (!st.is_empty())
                .then(|| round_int(st.iter().sum::<f64>() / st.len() as f64)),
        });
        ws = plus_days(ws, 7);
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabToDiscuss {
    pub test: &'static str,
    pub why: &'static str,
    pub last: Option<String>,
}

fn labs_to_discuss(profile: &Profile, results: Option<&LabSummary>) -> Vec<LabToDiscuss> {
    let last = |keys: &[&str]| -> Option<String> {
        let r = results?;
        let found: Vec<String> = keys
            .iter()
            .filter_map(|k| r.results.iter().find(|x| x.key == *k))
            .map(|x| {
                let flag = x.flag.map(|f| format!(" ({f})")).unwrap_or_default();
                format!("{} {} {}{flag}", x.name, fmt_g(x.value), x.unit)
            })
            .collect();
        (!found.is_empty()).then(|| format!("{} · {}", found.join(", "), r.collected_on))
    };
    let item = |test, why, last| LabToDiscuss { test, why, last };
    let amiodarone = profile.has_class("antiarrhythmic_amiodarone");
    let doac = profile.has_class("anticoagulant_doac");
    let mut labs = Vec::new();
    if amiodarone {
        labs.extend([
            item(
                "TSH, free T4",
                "Amiodarone thyroid toxicity: baseline and about every 6 months",
                last(&["tsh"]),
            ),
            item(
                "AST/ALT",
                "Amiodarone hepatotoxicity: about every 6 months",
                last(&["ast", "alt"]),
            ),
            item(
                "12-lead ECG (QTc), K⁺, Mg²⁺",
                "Amiodarone QT prolongation; check electrolytes",
                None,
            ),
            item(
                "Chest X-ray / PFT if new cough or dyspnoea; annual eye exam",
                "Amiodarone pulmonary and ocular toxicity",
                None,
            ),
        ]);
    }
    if doac {
        labs.extend([
            item(
                "Creatinine → CrCl (Cockcroft–Gault)",
                "Dabigatran is ~80% renally cleared: at least yearly, more often if CrCl ≤ 60",
                last(&["creatinine", "egfr"]),
            ),
            item(
                "CBC (Hb)",
                "Bleeding surveillance on anticoagulation: at least yearly",
                last(&["hb", "mcv", "platelet"]),
            ),
        ]);
    }
    if amiodarone && doac {
        labs.push(item(
            "Review dabigatran dose",
            "Amiodarone (P-gp inhibitor) raises dabigatran levels",
            None,
        ));
    }
    labs
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// `info`, `watch` or `action`.
    pub level: &'static str,
    pub text: String,
}

fn finding(level: &'static str, text: String) -> Finding {
    Finding { level, text }
}

fn opt_g(v: Option<f64>) -> String {
    v.map(fmt_g).unwrap_or_else(|| "None".into())
}

/// Findings and visit questions from the latest check-up's out-of-range results.
fn lab_findings(
    results: Option<&LabSummary>,
    on_anticoagulant: bool,
) -> (Vec<Finding>, Vec<String>) {
    let Some(r) = results else {
        return (Vec::new(), Vec::new());
    };
    let by_key = |k: &str| r.results.iter().find(|x| x.key == k);
    let (mut findings, mut questions) = (Vec::new(), Vec::new());
    if let Some(hb) = by_key("hb").filter(|h| h.flag == Some("L")) {
        let mut text = format!(
            "Hb {} g/dL (ref {}–{})",
            fmt_g(hb.value),
            opt_g(hb.ref_low),
            opt_g(hb.ref_high)
        );
        if let Some(mcv) = by_key("mcv").filter(|m| m.flag == Some("L")) {
            text += &format!(", MCV {} fL: microcytic anaemia", fmt_g(mcv.value));
            if let Some(rbc) = by_key("rbc") {
                text += &format!(
                    " (Mentzer {:.1}; thalassaemia trait vs iron deficiency)",
                    mcv.value / rbc.value
                );
            }
        }
        if on_anticoagulant {
            text += ". On dabigatran: exclude occult blood loss";
        }
        findings.push(finding("action", format!("{text} — {}.", r.collected_on)));
        questions.push(
            "Anaemia work-up: ferritin / iron studies, Hb typing, occult GI blood loss on dabigatran?"
                .to_string(),
        );
    }
    let other: Vec<String> = r
        .results
        .iter()
        .filter(|x| x.flag.is_some() && x.key != "hb" && x.key != "mcv")
        .map(|x| {
            format!(
                "{} {} {} ({})",
                x.name,
                fmt_g(x.value),
                x.unit,
                x.flag.unwrap_or("")
            )
        })
        .collect();
    if !other.is_empty() {
        findings.push(finding(
            "watch",
            format!(
                "Other out-of-range labs {}: {}.",
                r.collected_on,
                other.join(", ")
            ),
        ));
    }
    (findings, questions)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Period {
    pub start: String,
    pub end: String,
    pub days: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Patient {
    pub display_name: Option<String>,
    pub birth_date: Option<String>,
    pub conditions: Option<Value>,
    pub medications: Option<Vec<Medication>>,
    pub hr_zones: Option<HrZones>,
    pub ride_zones: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Totals {
    pub sessions: usize,
    pub total_min: i64,
    pub run_min: i64,
    pub walk_min: i64,
    pub ride_min: i64,
    pub other_min: i64,
    pub weekly_avg_min: i64,
    pub km: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EcgItem {
    pub recorded_at: String,
    pub classification: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BurdenPoint {
    pub week_start: String,
    pub pct: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rhythm {
    pub ecg_counts_6mo: BTreeMap<String, usize>,
    pub ecgs_in_period: Vec<EcgItem>,
    pub af_burden_6mo: Vec<BurdenPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PeriodPrior {
    pub period: Option<f64>,
    pub prior_90d: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstLast {
    pub first: Option<(String, f64)>,
    pub last: Option<(String, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vitals {
    pub resting_hr: PeriodPrior,
    pub walking_hr: PeriodPrior,
    pub weight_kg: FirstLast,
    pub spo2_min_pct: Option<i64>,
    pub sleep_avg_h: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DoctorReport {
    pub generated_at: String,
    pub period: Period,
    pub patient: Patient,
    pub totals: Totals,
    pub weeks: Vec<Week>,
    pub sessions: Vec<Session>,
    pub rhythm: Rhythm,
    pub vitals: Vitals,
    pub findings: Vec<Finding>,
    pub adjustments: Vec<String>,
    pub questions: Vec<String>,
    pub lab_results: Option<LabSummary>,
    pub labs_to_discuss: Vec<LabToDiscuss>,
    /// Pre-exercise screening: latest answers, outcome and Clearance; `None` before any.
    pub screening: Option<crate::screening::Status>,
}

/// Builds the report for the `days` days ending `end`.
pub fn report(store: &Store, end: NaiveDate, days: u32) -> Result<DoctorReport> {
    let days = days.max(1);
    let start = minus_days(end, u64::from(days) - 1);
    let labs = lab_summary(store)?;
    let prior_start = minus_days(start, 90);
    let profile = Profile::load(store)?;
    let zones = profile.zones();
    let stop_alert = zones
        .stop_alert
        .as_ref()
        .and_then(Value::as_f64)
        .unwrap_or(HR_FLAG_BPM);
    let stop_alert_s = zones
        .stop_alert
        .as_ref()
        .map_or_else(|| fmt_g(HR_FLAG_BPM), py_str);

    let sessions = sessions(store, start, end)?;
    let steps = metric(store, "steps", start, end)?;
    let weeks = weeks(&sessions, &steps, start, end);

    let six_months = iso(minus_days(end, 180));
    let mut ecgs = store.ecg_range(&six_months, "9999-12-31")?;
    ecgs.reverse();
    let start_s = iso(start);
    let in_period: Vec<EcgItem> = ecgs
        .iter()
        .filter(|e| e.recorded_local.get(..10).unwrap_or("") >= start_s.as_str())
        .map(|e| EcgItem {
            recorded_at: e.recorded_local.clone(),
            classification: e.classification.clone(),
            source: e.source.clone(),
        })
        .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for e in &ecgs {
        *counts.entry(e.classification.clone()).or_default() += 1;
    }
    let burden: Vec<BurdenPoint> = metric(store, "afib_burden", minus_days(end, 180), end)?
        .into_iter()
        .map(|(d, v)| BurdenPoint {
            week_start: d,
            pct: round_int(v * 100.0),
        })
        .collect();

    let series = |name: &str| -> Result<(Vec<f64>, Vec<f64>)> {
        let vals = |from, to| -> Result<Vec<f64>> {
            Ok(metric(store, name, from, to)?
                .into_iter()
                .map(|(_, v)| v)
                .collect())
        };
        Ok((vals(start, end)?, vals(prior_start, minus_days(start, 1))?))
    };
    let (rhr, rhr_prior) = series("resting_hr")?;
    let (whr, whr_prior) = series("walking_hr")?;
    let weight = metric(store, "weight", minus_days(start, 60), end)?;
    let (spo2, _) = series("spo2")?;
    // Garmin and Apple both log most nights: take the longest per night.
    let mut nights: BTreeMap<String, f64> = BTreeMap::new();
    for n in store.sleep_nights_range(&start_s, &iso(end))? {
        let e = nights.entry(n.night).or_insert(f64::MIN);
        *e = e.max(n.total_s);
    }
    let sleep_h = (!nights.is_empty())
        .then(|| nights.values().sum::<f64>() / nights.len() as f64 / 3600.0)
        .filter(|h| *h != 0.0);

    let total_min: i64 = sessions.iter().map(|s| s.minutes).sum();
    let run_min: i64 = sessions
        .iter()
        .filter(|s| s.kind == "run")
        .map(|s| s.minutes)
        .sum();
    let walk_min: i64 = sessions
        .iter()
        .filter(|s| s.kind == "walk")
        .map(|s| s.minutes)
        .sum();
    let ride_min: i64 = sessions
        .iter()
        .filter(|s| s.kind == "ride")
        .map(|s| s.minutes)
        .sum();
    let weekly_avg = round_int(total_min as f64 / f64::from(days) * 7.0);
    // Each session is checked against its own Sport's stop alert: rides against the ride
    // zones (the running value while the profile has none), everything else against running.
    let ride_stop = crate::sport::ride_zones(&crate::sport::profile_json(store)?)
        .map(|z| f64::from(z.stop));
    let ride_cap = ride_stop.unwrap_or(stop_alert);
    let ride_cap_s = ride_stop.map_or_else(|| stop_alert_s.clone(), fmt_g);
    let over = |s: &Session, cap: f64| truthy(s.max_hr).is_some_and(|m| m > cap);
    let hr_flags: Vec<&Session> = sessions
        .iter()
        .filter(|s| s.kind != "ride" && over(s, stop_alert))
        .collect();
    let ride_flags: Vec<&Session> = sessions
        .iter()
        .filter(|s| s.kind == "ride" && over(s, ride_cap))
        .collect();
    let mislabelled: Vec<&Session> = sessions
        .iter()
        .filter(|s| s.logged_as == "running" && s.kind == "walk")
        .collect();
    let af_period = in_period
        .iter()
        .filter(|e| e.classification == "Atrial Fibrillation")
        .count();

    let mut findings = vec![finding(
        if weekly_avg >= WHO_WEEKLY_MIN {
            "info"
        } else {
            "watch"
        },
        format!(
            "Recorded exercise ≈ {weekly_avg} min/week (WHO target 150–300 min/week moderate). \
             Run {run_min} min, walk {walk_min} min{} over {days} days.",
            if ride_min > 0 {
                format!(", ride {ride_min} min")
            } else {
                String::new()
            }
        ),
    )];
    if !mislabelled.is_empty() {
        let cadence = mislabelled
            .iter()
            .map(|s| s.cadence.unwrap_or(0) as f64)
            .sum::<f64>()
            / mislabelled.len() as f64;
        findings.push(finding(
            "info",
            format!(
                "{} sessions logged as 'running' are walking pace (cadence ~{} spm).",
                mislabelled.len(),
                round_int(cadence)
            ),
        ));
    }
    let flag_list = |flags: &[&Session]| -> String {
        flags
            .iter()
            .map(|s| {
                format!(
                    "{} ({} bpm, avg {})",
                    s.date,
                    round_int(s.max_hr.unwrap_or(0.0)),
                    round_int(s.avg_hr.unwrap_or(0.0))
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !hr_flags.is_empty() {
        findings.push(finding(
            "action",
            format!(
                "Max HR above {stop_alert_s} bpm during low-intensity sessions on β-blocker: {}. \
                 Possible AF with rapid ventricular response vs. optical artefact.",
                flag_list(&hr_flags)
            ),
        ));
    }
    if !ride_flags.is_empty() {
        findings.push(finding(
            "action",
            format!(
                "Max HR above the ride stop alert {ride_cap_s} bpm during rides: {}. \
                 Possible AF with rapid ventricular response vs. optical artefact.",
                flag_list(&ride_flags)
            ),
        ));
    }
    if af_period > 0 {
        let latest = &in_period[0];
        findings.push(finding(
            "action",
            format!(
                "ECG classified AF on {af_period} of {} recordings this period; latest {} = {}.",
                in_period.len(),
                latest
                    .recorded_at
                    .get(..16)
                    .unwrap_or(&latest.recorded_at)
                    .replace('T', " "),
                latest.classification
            ),
        ));
    }
    if !burden.is_empty() {
        let recent: Vec<String> = burden[burden.len().saturating_sub(6)..]
            .iter()
            .map(|b| format!("{} {}%", b.week_start.get(5..).unwrap_or(""), b.pct))
            .collect();
        findings.push(finding(
            "watch",
            format!(
                "Apple AFib History burden (last 6 months, weekly): {}.",
                recent.join(", ")
            ),
        ));
    }
    findings.push(finding(
        "info",
        "HRV (SDNN) is not interpreted as a recovery marker: irregular AF rhythm inflates it."
            .into(),
    ));
    if let Some(h) = sleep_h.filter(|h| *h < 7.0) {
        findings.push(finding(
            "watch",
            format!("Average sleep {h:.1} h/night ({} nights).", nights.len()),
        ));
    }
    let (lab_f, lab_q) = lab_findings(labs.as_ref(), profile.has_class("anticoagulant_doac"));
    findings.extend(lab_f);

    let (easy_lo, easy_hi) = match zones.easy.as_ref().and_then(Value::as_array) {
        Some(a) if a.len() >= 2 => (py_str(&a[0]), py_str(&a[1])),
        _ => ("115".into(), "128".into()),
    };
    let adjustments = vec![
        format!(
            "Keep weekly volume ≥ {WHO_WEEKLY_MIN} min but spread over ≥ 4 days instead of single 2-hour sessions."
        ),
        format!(
            "Introduce run-walk at talk-test HR {easy_lo}–{easy_hi} bpm, 3×/week; no intervals."
        ),
        "Train only after a sinus-rhythm ECG that morning; walk-only (HR ≤ 105–110) on AF days."
            .into(),
        "Strength 2×/week, no breath-holding; flat, lit routes (anticoagulated).".into(),
    ];
    let talk_break = zones
        .talk_test_break
        .as_ref()
        .map_or_else(|| "—".into(), py_str);
    let mut questions = vec![
        format!(
            "Confirm upper HR / effort limit (patient talk-test break ≈ {talk_break} bpm, stop alert {stop_alert_s} bpm)."
        ),
        "Is short-interval / stride work permitted, or easy aerobic only?".into(),
        "Action plan when AF is detected before or during exercise.".into(),
        "Do the max-HR spikes listed above need Holter / event monitoring?".into(),
    ];
    questions.extend(lab_q);

    let labs_to_discuss = labs_to_discuss(&profile, labs.as_ref());
    Ok(DoctorReport {
        generated_at: chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string(),
        period: Period {
            start: start_s,
            end: iso(end),
            days,
        },
        patient: Patient {
            display_name: profile.display_name.clone(),
            birth_date: profile.birth_date.clone(),
            conditions: profile.conditions.clone(),
            medications: profile.medications.clone(),
            hr_zones: profile.hr_zones.clone(),
            ride_zones: profile.ride_zones.clone(),
        },
        totals: Totals {
            sessions: sessions.len(),
            total_min,
            run_min,
            walk_min,
            ride_min,
            other_min: total_min - run_min - walk_min - ride_min,
            weekly_avg_min: weekly_avg,
            km: round(sessions.iter().map(|s| s.km.unwrap_or(0.0)).sum(), 1),
        },
        weeks,
        sessions,
        rhythm: Rhythm {
            ecg_counts_6mo: counts,
            ecgs_in_period: in_period,
            af_burden_6mo: burden,
        },
        vitals: Vitals {
            resting_hr: PeriodPrior {
                period: mean(&rhr),
                prior_90d: mean(&rhr_prior),
            },
            walking_hr: PeriodPrior {
                period: mean(&whr),
                prior_90d: mean(&whr_prior),
            },
            weight_kg: FirstLast {
                first: weight.first().cloned(),
                last: weight.last().cloned(),
            },
            spo2_min_pct: spo2
                .iter()
                .copied()
                .reduce(f64::min)
                .map(|v| round_int(v * 100.0)),
            sleep_avg_h: sleep_h.map(|h| round(h, 1)),
        },
        findings,
        adjustments,
        questions,
        lab_results: labs,
        labs_to_discuss,
        screening: crate::screening::report_section(store, end)?,
    })
}
