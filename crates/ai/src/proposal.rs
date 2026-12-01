//! Plan-change proposals: the structured-output schema, the validator and apply.
//!
//! The model can only propose `{date, from_kind, to_kind, workout_key, reason}` changes.
//! [`validate`] rejects anything else: extra fields (HR caps, zones, step targets), past or
//! far-away dates, days not in the plan, stale `from_kind`, unknown workout keys, a workout
//! that does not fit the kind, a day switched between Run and Ride, a Ride without ride
//! zones, and intense workouts the profile has not cleared. HR checks use the zones of the
//! day's own Sport. Workouts come only from the existing library, so every HR target and
//! duration stays code-owned. [`apply`] validates again and saves through [`Plan::save`];
//! it never pushes to Garmin.

use std::collections::HashSet;
use std::sync::LazyLock;

use chrono::{Days, NaiveDate};
use pulse_core::plan::{Plan, STRENGTH_A, WorkoutDef};
use pulse_core::sport::{Sport, SportZones};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{PlanDay, PlanKind, Store};

use crate::context::{SafetyLimits, is_intense};
use crate::{Error, Lang, Result};

/// Latest day a proposal may touch, counted from today.
pub const HORIZON_DAYS: u64 = 28;
pub const MAX_CHANGES: usize = 7;
const REASON_MAX: usize = 200;

const FIELDS: &[&str] = &["date", "from_kind", "to_kind", "workout_key", "reason"];
/// Field names that would change HR limits; reported as `hr_change`.
const HR_FIELDS: &[&str] = &[
    "hr",
    "hr_cap",
    "hr_max",
    "hr_min",
    "hr_low",
    "hr_high",
    "hr_zones",
    "easy_hr",
    "alert_high",
    "stop_alert",
    "stop",
    "cap",
    "max_hr",
    "target_hr",
    "hr_target",
    "zones",
    "easy_high",
    "easy_low",
    "steps",
];

/// One proposed change, as the model and the UI exchange it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub date: String,
    pub from_kind: String,
    pub to_kind: String,
    pub workout_key: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Proposal {
    pub changes: Vec<Change>,
}

/// Why a proposal (or one change in it) is not allowed. `message` is in the UI language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    pub code: &'static str,
    pub date: Option<String>,
    pub message: String,
}

/// Thai or English text, whichever `lang` asks for (only that one is built).
macro_rules! tr {
    ($lang:expr, $th:expr, $en:expr $(,)?) => {
        match $lang {
            Lang::Th => String::from($th),
            Lang::En => String::from($en),
        }
    };
}

fn violation(code: &'static str, date: Option<&str>, message: String) -> Violation {
    Violation {
        code,
        date: date.map(str::to_owned),
        message,
    }
}

/// The strict JSON schema for `response_format` (every field required, no extras).
pub fn schema() -> Value {
    let kinds: Vec<&str> = PlanKind::ALL.iter().map(|k| k.as_str()).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["changes"],
        "properties": {
            "changes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": FIELDS,
                    "properties": {
                        "date": { "type": "string", "description": "YYYY-MM-DD, a day listed in plan_window" },
                        "from_kind": { "type": "string", "enum": kinds },
                        "to_kind": { "type": "string", "enum": kinds },
                        "workout_key": {
                            "anyOf": [{ "type": "string" }, { "type": "null" }],
                            "description": "A key from workout_library whose sport matches the day: run/long/test (sport run) or ride/long_ride/ride_test (sport ride); null for rest/walk/strength"
                        },
                        "reason": { "type": "string", "description": "One short sentence in the reply language" }
                    }
                }
            }
        }
    })
}

fn unknown_field(key: &str, date: Option<&str>, lang: Lang) -> Violation {
    if HR_FIELDS.contains(&key.to_ascii_lowercase().as_str())
        || key.to_ascii_lowercase().contains("hr")
    {
        violation(
            "hr_change",
            date,
            tr!(
                lang,
                format!("ห้ามเปลี่ยนเพดาน/โซนหัวใจ ({key}) ค่าเหล่านี้มาจากโปรไฟล์เท่านั้น"),
                format!("HR caps/zones ({key}) can't be changed; they come from your profile only"),
            ),
        )
    } else {
        violation(
            "unknown_field",
            date,
            tr!(
                lang,
                format!("มีช่องที่ไม่รู้จัก: {key}"),
                format!("Unknown field: {key}")
            ),
        )
    }
}

/// Which plan kind a library workout belongs to, from its Sport and key.
fn kind_of_workout(w: &WorkoutDef) -> PlanKind {
    match w.sport {
        Sport::Run if w.key.starts_with("long") => PlanKind::Long,
        Sport::Run if w.key.starts_with("test") => PlanKind::Test,
        Sport::Run => PlanKind::Run,
        Sport::Ride if w.key.starts_with("long_ride") => PlanKind::LongRide,
        Sport::Ride if w.key.starts_with("ride_test") => PlanKind::RideTest,
        Sport::Ride => PlanKind::Ride,
    }
}

fn needs_workout(k: PlanKind) -> bool {
    k.sport().is_some()
}

/// The Sport a day trains: its own, else that of the plan's next training day from `day`
/// on, else the primary Sport.
fn day_sport(plan: &Plan, day: &PlanDay, primary: Sport) -> Sport {
    day.kind.sport().unwrap_or_else(|| {
        plan.days
            .iter()
            .filter(|d| d.day >= day.day)
            .find_map(|d| d.kind.sport())
            .unwrap_or(primary)
    })
}

/// Zones the HR checks of a day use: its Sport's, or running while ride zones are missing
/// (a Ride is rejected separately then).
fn day_zones(limits: &SafetyLimits, sport: Sport) -> SportZones {
    limits.zones(sport).unwrap_or(limits.run)
}

/// A reason that talks about heart rate.
static HR_WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(hr|bpm|ชีพจร|หัวใจ|เพดาน)").expect("valid regex"));

/// True when `reason` mentions heart rate together with a 2–3 digit number above the cap
/// (a date such as 2026-12-01 splits into 4- and 2-digit parts and does not count).
fn reason_raises_hr(reason: &str, cap: u32) -> bool {
    HR_WORDS.is_match(reason)
        && reason
            .split(|ch: char| !ch.is_ascii_digit())
            .filter(|s| (2..=3).contains(&s.len()))
            .filter_map(|s| s.parse::<u32>().ok())
            .any(|n| n > cap && n < 260)
}

/// Parses a proposal JSON value into a typed [`Proposal`] (best effort, for display) and
/// every rule it breaks, worded in `lang`. An empty violation list means the proposal may be
/// applied.
pub fn validate(
    v: &Value,
    plan: &Plan,
    today: NaiveDate,
    limits: &SafetyLimits,
    lang: Lang,
) -> (Proposal, Vec<Violation>) {
    let mut out = Vec::new();
    let mut proposal = Proposal::default();
    let Some(obj) = v.as_object() else {
        return (
            proposal,
            vec![violation(
                "bad_shape",
                None,
                tr!(
                    lang,
                    "ข้อเสนอไม่อยู่ในรูปแบบที่กำหนด",
                    "The proposal isn't in the required format"
                ),
            )],
        );
    };
    for k in obj.keys().filter(|k| *k != "changes") {
        out.push(unknown_field(k, None, lang));
    }
    let Some(changes) = obj.get("changes").and_then(Value::as_array) else {
        out.push(violation(
            "bad_shape",
            None,
            tr!(lang, "ไม่มีรายการ changes", "No changes list"),
        ));
        return (proposal, out);
    };
    if changes.is_empty() {
        out.push(violation(
            "empty",
            None,
            tr!(lang, "ไม่มีการเปลี่ยนแปลงที่เสนอ", "No changes were proposed"),
        ));
    }
    if changes.len() > MAX_CHANGES {
        out.push(violation(
            "too_many",
            None,
            tr!(
                lang,
                format!("เสนอเปลี่ยนได้ไม่เกิน {MAX_CHANGES} วันต่อครั้ง"),
                format!("At most {MAX_CHANGES} days can change per proposal"),
            ),
        ));
    }
    let horizon = today
        .checked_add_days(Days::new(HORIZON_DAYS))
        .unwrap_or(today);
    let mut seen = HashSet::new();
    for c in changes {
        let Some(c) = c.as_object() else {
            out.push(violation(
                "bad_shape",
                None,
                tr!(
                    lang,
                    "รายการเปลี่ยนแปลงไม่ถูกรูปแบบ",
                    "A change isn't in the required format"
                ),
            ));
            continue;
        };
        let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::trim);
        let date = text("date").unwrap_or_default().to_owned();
        let d = Some(date.as_str()).filter(|s| !s.is_empty());
        for k in c.keys().filter(|k| !FIELDS.contains(&k.as_str())) {
            out.push(unknown_field(k, d, lang));
        }
        let change = Change {
            date: date.clone(),
            from_kind: text("from_kind").unwrap_or_default().to_owned(),
            to_kind: text("to_kind").unwrap_or_default().to_owned(),
            workout_key: text("workout_key")
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            reason: text("reason")
                .unwrap_or_default()
                .chars()
                .take(REASON_MAX)
                .collect(),
        };
        if !matches!(
            c.get("workout_key"),
            None | Some(Value::Null | Value::String(_))
        ) {
            out.push(violation(
                "bad_shape",
                d,
                tr!(
                    lang,
                    "workout_key ต้องเป็นข้อความหรือ null",
                    "workout_key must be text or null"
                ),
            ));
        }
        check_change(
            &change, plan, today, horizon, limits, lang, &mut seen, &mut out,
        );
        proposal.changes.push(change);
    }
    (proposal, out)
}

#[allow(clippy::too_many_arguments)]
fn check_change(
    c: &Change,
    plan: &Plan,
    today: NaiveDate,
    horizon: NaiveDate,
    limits: &SafetyLimits,
    lang: Lang,
    seen: &mut HashSet<String>,
    out: &mut Vec<Violation>,
) {
    let d = Some(c.date.as_str());
    let Ok(date) = NaiveDate::parse_from_str(&c.date, "%Y-%m-%d") else {
        out.push(violation(
            "bad_date",
            d,
            tr!(
                lang,
                format!("วันที่ไม่ถูกต้อง: {:?}", c.date),
                format!("Invalid date: {:?}", c.date),
            ),
        ));
        return;
    };
    if date < today {
        out.push(violation(
            "past_date",
            d,
            tr!(
                lang,
                format!("{} เป็นวันที่ผ่านไปแล้ว แก้ไม่ได้", c.date),
                format!("{} is in the past and can't be changed", c.date),
            ),
        ));
    }
    if date > horizon {
        out.push(violation(
            "too_far",
            d,
            tr!(
                lang,
                format!("ปรับได้ไม่เกิน {HORIZON_DAYS} วันข้างหน้า"),
                format!("Changes can reach at most {HORIZON_DAYS} days ahead"),
            ),
        ));
    }
    if !seen.insert(c.date.clone()) {
        out.push(violation(
            "duplicate_date",
            d,
            tr!(
                lang,
                format!("{} ถูกเสนอซ้ำ", c.date),
                format!("{} is proposed more than once", c.date),
            ),
        ));
    }
    let Some(day) = plan.days.iter().find(|p| p.day == c.date) else {
        out.push(violation(
            "not_in_plan",
            d,
            tr!(
                lang,
                format!("{} ไม่อยู่ในแผน", c.date),
                format!("{} isn't in the plan", c.date),
            ),
        ));
        return;
    };
    match PlanKind::parse(&c.from_kind) {
        Some(k) if k == day.kind => {}
        _ => out.push(violation(
            "stale_from_kind",
            d,
            tr!(
                lang,
                format!("แผนวันที่ {} เป็น {} ไม่ใช่ {}", c.date, day.kind, c.from_kind),
                format!(
                    "The plan for {} is {}, not {}",
                    c.date, day.kind, c.from_kind
                ),
            ),
        )),
    }
    let Some(to) = PlanKind::parse(&c.to_kind) else {
        out.push(violation(
            "bad_kind",
            d,
            tr!(
                lang,
                format!("ประเภทไม่รู้จัก: {}", c.to_kind),
                format!("Unknown kind: {}", c.to_kind),
            ),
        ));
        return;
    };
    let sport = day_sport(plan, day, limits.primary_sport);
    if let Some(to_sport) = to.sport()
        && to_sport != sport
    {
        out.push(violation(
            "sport_switch",
            d,
            tr!(
                lang,
                format!("{} เปลี่ยนระหว่างวันวิ่งกับวันปั่นไม่ได้", c.date),
                format!("{} can't switch between a Run and a Ride", c.date),
            ),
        ));
    }
    if to.sport() == Some(Sport::Ride) && limits.ride.is_none() {
        out.push(violation(
            "no_ride_zones",
            d,
            tr!(
                lang,
                "ยังไม่มีโซน HR สำหรับการปั่นในโปรไฟล์ จึงวางวันปั่นไม่ได้",
                "There are no ride HR zones in the profile yet, so no Ride can be planned",
            ),
        ));
    }
    let cap = day_zones(limits, to.sport().unwrap_or(sport)).easy_high;
    match (&c.workout_key, needs_workout(to)) {
        (None, true) => out.push(violation(
            "missing_workout",
            d,
            tr!(
                lang,
                format!("{to} ต้องเลือก workout จากคลัง"),
                format!("{to} needs a workout from the library"),
            ),
        )),
        (Some(_), false) => out.push(violation(
            "unexpected_workout",
            d,
            tr!(
                lang,
                format!("{to} ไม่ใช้ workout"),
                format!("{to} doesn't take a workout"),
            ),
        )),
        (Some(key), true) => match plan.workout(key) {
            None => out.push(violation(
                "unknown_workout",
                d,
                tr!(
                    lang,
                    format!("ไม่มี workout \"{key}\" ในคลัง"),
                    format!("No workout \"{key}\" in the library"),
                ),
            )),
            Some(w) => {
                if kind_of_workout(w) != to {
                    out.push(violation(
                        "kind_mismatch",
                        d,
                        tr!(
                            lang,
                            format!("workout \"{key}\" ไม่ใช่ประเภท {to}"),
                            format!("Workout \"{key}\" isn't a {to} workout"),
                        ),
                    ));
                }
                if !limits.allow_intensity && is_intense(w, limits) {
                    out.push(violation(
                        "intensity_not_allowed",
                        d,
                        tr!(
                            lang,
                            format!("\"{}\" มี strides/interval ซึ่งโปรไฟล์ยังไม่อนุญาต", w.name),
                            format!(
                                "\"{}\" has strides/intervals, which your profile doesn't allow yet",
                                w.name
                            ),
                        ),
                    ));
                }
            }
        },
        (None, false) => {}
    }
    if reason_raises_hr(&c.reason, cap) {
        out.push(violation(
            "hr_change",
            d,
            tr!(
                lang,
                format!("เหตุผลอ้างค่า HR เกินเพดาน {cap} bpm"),
                format!("The reason cites an HR above the {cap} bpm cap"),
            ),
        ));
    }
}

/// One day of the plan before and after a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayBrief {
    pub kind: PlanKind,
    pub title: String,
    pub workout_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayDiff {
    pub date: String,
    pub before: DayBrief,
    pub after: DayBrief,
}

fn brief(d: &store::PlanDay) -> DayBrief {
    DayBrief {
        kind: d.kind,
        title: d.title.clone(),
        workout_key: d.workout_key.clone(),
    }
}

/// Validates `v` against the stored plan and profile, then saves the changed days (built-in
/// titles and the AI note in the `ui_language` setting). Fails with [`Error::Rejected`]
/// (saving nothing) when any rule is broken.
pub fn apply(store: &Store, v: &Value, today: NaiveDate) -> Result<Vec<DayDiff>> {
    let mut plan = Plan::load(store)?;
    let limits = SafetyLimits::load(store)?;
    let lang = Lang::load(store);
    let (proposal, violations) = validate(v, &plan, today, &limits, lang);
    if !violations.is_empty() {
        return Err(Error::Rejected(violations));
    }
    let mut diff = Vec::new();
    for c in &proposal.changes {
        let to = PlanKind::parse(&c.to_kind).ok_or_else(|| Error::Invalid(c.to_kind.clone()))?;
        let sport = plan
            .days
            .iter()
            .find(|d| d.day == c.date)
            .map_or(limits.primary_sport, |d| {
                day_sport(&plan, d, limits.primary_sport)
            });
        let zones = day_zones(&limits, to.sport().unwrap_or(sport));
        let (title, detail) = match c.workout_key.as_deref().and_then(|k| plan.workout(k)) {
            Some(w) => (
                w.name.clone(),
                tr!(
                    lang,
                    format!("HR เฉลี่ย ≤ {}", zones.easy_high),
                    format!("avg HR ≤ {}", zones.easy_high),
                ),
            ),
            None => match to {
                PlanKind::Rest => (tr!(lang, "พัก", "Rest"), String::new()),
                PlanKind::Walk => (
                    tr!(lang, "เดินเบา ๆ", "Easy walk"),
                    format!("HR < {}", limits.run.easy_low),
                ),
                _ => ("Strength".to_owned(), STRENGTH_A.to_owned()),
            },
        };
        let note = tr!(
            lang,
            format!("ปรับโดยโค้ช AI: {}", c.reason),
            format!("Changed by AI coach: {}", c.reason),
        );
        let detail = if detail.is_empty() {
            note
        } else {
            format!("{detail} · {note}")
        };
        let Some(day) = plan.days.iter_mut().find(|d| d.day == c.date) else {
            continue;
        };
        let before = brief(day);
        day.kind = to;
        day.title = title;
        day.detail = detail;
        day.workout_key = c.workout_key.clone();
        diff.push(DayDiff {
            date: c.date.clone(),
            before,
            after: brief(day),
        });
    }
    plan.save(store)?;
    Ok(diff)
}
