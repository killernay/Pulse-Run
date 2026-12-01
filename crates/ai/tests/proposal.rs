//! Plan-proposal validator and apply.

use ai::context::SafetyLimits;
use ai::proposal::{apply, schema, validate};
use ai::{Error, Lang, UI_LANGUAGE_KEY};
use chrono::NaiveDate;
use pulse_core::doctor::PROFILE_KEY;
use pulse_core::plan::Plan;
use serde_json::{Value, json};
use store::{PlanKind, Store};

// The AF Base plan: 2026-11-28 walk, 2026-11-29 long (long8_3), 2026-12-04 run with strides.
fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn change(date: &str, from: &str, to: &str, key: Option<&str>) -> Value {
    json!({ "date": date, "from_kind": from, "to_kind": to, "workout_key": key, "reason": "ฟื้นตัวดี" })
}

fn codes(v: &Value, limits: &SafetyLimits) -> Vec<&'static str> {
    validate(v, &Plan::af_base(plan_start()), today(), limits, Lang::Th)
        .1
        .iter()
        .map(|x| x.code)
        .collect()
}

#[test]
fn accepts_a_library_change() {
    let v = json!({ "changes": [change("2026-11-28", "walk", "run", Some("rw3x7"))] });
    let (p, violations) = validate(
        &v,
        &Plan::af_base(plan_start()),
        today(),
        &SafetyLimits::default(),
        Lang::Th,
    );
    assert!(violations.is_empty(), "{violations:?}");
    assert_eq!(p.changes.len(), 1);
    assert_eq!(p.changes[0].workout_key.as_deref(), Some("rw3x7"));
}

#[test]
fn rejects_hr_cap_changes() {
    let l = SafetyLimits::default();
    let mut c = change("2026-11-28", "walk", "run", Some("rw3x7"));
    c["hr_cap"] = json!(140);
    assert!(codes(&json!({ "changes": [c] }), &l).contains(&"hr_change"));

    let v = json!({ "changes": [change("2026-11-28", "walk", "rest", None)], "hr_zones": { "easy": [115, 140] } });
    assert!(codes(&v, &l).contains(&"hr_change"));

    let mut c = change("2026-11-28", "walk", "run", Some("rw3x7"));
    c["reason"] = json!("เพิ่มเพดาน HR เป็น 140 bpm ได้แล้ว");
    assert!(codes(&json!({ "changes": [c] }), &l).contains(&"hr_change"));

    // A date in the reason is not an HR value.
    let mut c = change("2026-11-28", "walk", "run", Some("rw3x7"));
    c["reason"] = json!("คุม HR ≤ 128 เหมือน 2026-11-24");
    assert!(codes(&json!({ "changes": [c] }), &l).is_empty());
}

#[test]
fn rejects_unknown_workout_keys_and_kind_mismatches() {
    let l = SafetyLimits::default();
    let v = json!({ "changes": [change("2026-11-28", "walk", "run", Some("tempo10k"))] });
    assert_eq!(codes(&v, &l), ["unknown_workout"]);
    let v = json!({ "changes": [change("2026-11-28", "walk", "long", Some("rw3x7"))] });
    assert_eq!(codes(&v, &l), ["kind_mismatch"]);
    let v = json!({ "changes": [change("2026-11-28", "walk", "run", None)] });
    assert_eq!(codes(&v, &l), ["missing_workout"]);
    let v = json!({ "changes": [change("2026-11-29", "long", "rest", Some("long8_3"))] });
    assert_eq!(codes(&v, &l), ["unexpected_workout"]);
    let v = json!({ "changes": [change("2026-11-28", "walk", "sprint", None)] });
    assert_eq!(codes(&v, &l), ["bad_kind"]);
}

#[test]
fn rejects_intervals_unless_the_profile_allows_them() {
    let v = json!({ "changes": [change("2026-11-28", "walk", "run", Some("rw5x6_strides"))] });
    assert_eq!(
        codes(&v, &SafetyLimits::default()),
        ["intensity_not_allowed"]
    );
    let cleared = SafetyLimits::from_profile(&json!({ "allow_intensity": true }));
    assert!(codes(&v, &cleared).is_empty());
}

#[test]
fn rejects_past_far_unknown_and_stale_dates() {
    let l = SafetyLimits::default();
    let v = json!({ "changes": [change("2026-11-21", "run", "rest", None)] });
    assert_eq!(codes(&v, &l), ["past_date"]);
    let v = json!({ "changes": [change("2027-02-01", "rest", "walk", None)] });
    assert_eq!(codes(&v, &l), ["too_far", "not_in_plan"]);
    let v = json!({ "changes": [change("2026-11-28", "rest", "walk", None)] });
    assert_eq!(codes(&v, &l), ["stale_from_kind"]);
    let v = json!({ "changes": [change("2026-11-28", "walk", "rest", None), change("2026-11-28", "walk", "rest", None)] });
    assert_eq!(codes(&v, &l), ["duplicate_date"]);
    let v = json!({ "changes": [change("28/11/2026", "walk", "rest", None)] });
    assert_eq!(codes(&v, &l), ["bad_date"]);
    assert_eq!(codes(&json!({ "changes": [] }), &l), ["empty"]);
    assert_eq!(codes(&json!([1, 2]), &l), ["bad_shape"]);
}

#[test]
fn profile_hr_zones_set_the_cap() {
    let l = SafetyLimits::from_profile(&json!({
        "hr_zones": { "easy": [110, 125], "stop_alert": 145 }, "alert_high": 130
    }));
    assert_eq!(
        (l.easy_low, l.easy_high, l.stop, l.alert_high),
        (110, 125, 145, 130)
    );
    let mut c = change("2026-11-28", "walk", "run", Some("rw3x7"));
    c["reason"] = json!("HR 126 ยังโอเค");
    assert_eq!(codes(&json!({ "changes": [c] }), &l), ["hr_change"]);
}

#[test]
fn schema_is_strict() {
    let s = schema();
    let item = &s["properties"]["changes"]["items"];
    assert_eq!(item["additionalProperties"], json!(false));
    assert_eq!(s["additionalProperties"], json!(false));
    assert_eq!(item["required"].as_array().unwrap().len(), 5);
    assert!(item["properties"].get("hr").is_none());
}

fn store() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(plan_start()).save(&s).unwrap();
    s
}

#[test]
fn apply_saves_valid_changes_and_returns_the_diff() {
    let s = store();
    let v = json!({ "changes": [
        change("2026-11-28", "walk", "run", Some("rw3x7")),
        change("2026-11-29", "long", "walk", None),
    ] });
    let diff = apply(&s, &v, today()).unwrap();
    assert_eq!(diff.len(), 2);
    assert_eq!(diff[0].before.kind, PlanKind::Walk);
    assert_eq!(diff[0].after.kind, PlanKind::Run);
    assert_eq!(diff[0].after.workout_key.as_deref(), Some("rw3x7"));
    assert_eq!(diff[1].before.workout_key.as_deref(), Some("long8_3"));
    let day = s.plan_day("2026-11-28").unwrap().unwrap();
    assert_eq!(
        (day.kind, day.workout_key.as_deref()),
        (PlanKind::Run, Some("rw3x7"))
    );
    assert!(day.detail.contains("HR เฉลี่ย ≤ 128"));
    assert!(day.detail.contains("ฟื้นตัวดี"));
    let long = s.plan_day("2026-11-29").unwrap().unwrap();
    assert_eq!((long.kind, long.workout_key), (PlanKind::Walk, None));
    // Untouched days and the workout library stay as they were.
    let p = Plan::load(&s).unwrap();
    let by_key = |mut w: Vec<pulse_core::plan::WorkoutDef>| {
        w.sort_by(|a, b| a.key.cmp(&b.key));
        w
    };
    assert_eq!(
        by_key(p.workouts),
        by_key(Plan::af_base(plan_start()).workouts)
    );
    assert_eq!(p.days.len(), Plan::af_base(plan_start()).days.len());
}

#[test]
fn apply_rejects_invalid_proposals_without_saving() {
    let s = store();
    let before = Plan::load(&s).unwrap();
    let v = json!({ "changes": [change("2026-11-28", "walk", "run", Some("rw5x6_strides"))] });
    match apply(&s, &v, today()) {
        Err(Error::Rejected(v)) => assert_eq!(v[0].code, "intensity_not_allowed"),
        other => panic!("expected rejection, got {other:?}"),
    }
    assert_eq!(Plan::load(&s).unwrap(), before);

    // Clearing intensity in the profile allows it.
    s.set_setting(PROFILE_KEY, &json!({ "allow_intensity": true }))
        .unwrap();
    assert!(apply(&s, &v, today()).is_ok());
}

fn is_thai(s: &str) -> bool {
    s.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c))
}

#[test]
fn violation_messages_follow_the_language() {
    let v = json!({ "changes": [
        change("2026-11-01", "walk", "run", Some("rw3x7")),
        change("2026-11-28", "walk", "run", Some("nope")),
    ], "hr_cap": 140 });
    let l = SafetyLimits::default();
    let (_, th) = validate(&v, &Plan::af_base(plan_start()), today(), &l, Lang::Th);
    let (_, en) = validate(&v, &Plan::af_base(plan_start()), today(), &l, Lang::En);
    assert_eq!(
        th.iter().map(|x| x.code).collect::<Vec<_>>(),
        en.iter().map(|x| x.code).collect::<Vec<_>>()
    );
    assert!(th.len() >= 3, "{th:?}");
    assert!(th.iter().all(|x| is_thai(&x.message)), "{th:?}");
    assert!(en.iter().all(|x| !is_thai(&x.message)), "{en:?}");
}

#[test]
fn apply_words_built_in_titles_in_the_ui_language() {
    let s = store();
    s.set_setting(UI_LANGUAGE_KEY, &"en").unwrap();
    let v = json!({ "changes": [
        { "date": "2026-11-28", "from_kind": "walk", "to_kind": "rest", "workout_key": null, "reason": "tired" },
    ] });
    apply(&s, &v, today()).unwrap();
    let day = s.plan_day("2026-11-28").unwrap().unwrap();
    assert_eq!(day.title, "Rest");
    assert_eq!(day.detail, "Changed by AI coach: tired");
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}
