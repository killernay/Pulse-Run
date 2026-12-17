//! The coach context carries computed summaries only (no PII).

use ai::context::{build, conditions};
use chrono::NaiveDate;
use pulse_core::doctor::PROFILE_KEY;
use pulse_core::plan::Plan;
use serde_json::{Value, json};
use store::{
    Activity, ActivityKind, ActivityLap, Ecg, LabResult, MetricDaily, NewSyncLog, SleepNight, Store,
};

const NAME: &str = "สมชาย ใจดี";
const BIRTH: &str = "1975-03-02";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn seeded() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(plan_start()).save(&s).unwrap();
    s.set_setting(
        PROFILE_KEY,
        &json!({
            "display_name": NAME,
            "birth_date": BIRTH,
            "conditions": ["AF", "Hypertension"],
            "medications": [
                { "name": "Pradaxa 110 mg", "class": "anticoagulant_doac" },
                { "name": "Amlodipine", "class": "ccb" }
            ],
            "hr_zones": { "easy": [115, 128], "talk_test_break": 135, "very_hard": 150, "stop_alert": 150 }
        }),
    )
    .unwrap();
    for (day, rhr) in [
        ("2026-11-25", 58.0),
        ("2026-11-26", 60.0),
        ("2026-11-27", 62.0),
    ] {
        for (metric, value) in [
            ("resting_hr", rhr),
            ("hrv", 41.0),
            ("training_readiness", 64.0),
        ] {
            s.upsert_metric(&MetricDaily {
                source: "garmin".into(),
                metric: metric.into(),
                day: day.into(),
                value,
                unit: String::new(),
            })
            .unwrap();
        }
    }
    s.upsert_sleep_night(
        &SleepNight {
            source: "garmin".into(),
            night: "2026-11-26".into(),
            start_utc: "2026-11-26T15:00:00Z".into(),
            end_utc: "2026-11-26T22:30:00Z".into(),
            total_s: 27_000.0,
            deep_s: None,
            light_s: None,
            rem_s: None,
            awake_s: None,
            score: Some(78.0),
            avg_hr: None,
            avg_hrv: None,
        },
        false,
    )
    .unwrap();
    s.upsert_activity(&Activity {
        id: "garmin:987654321".into(),
        source: "garmin".into(),
        name: "Bangkok - Lumphini Park Running".into(),
        kind: ActivityKind::Running,
        sport_raw: "running".into(),
        start_local: "2026-11-26T17:05:00".into(),
        start_utc: "2026-11-26T10:05:00Z".into(),
        duration_s: Some(2700.0),
        distance_m: Some(5200.0),
        avg_hr: Some(124.0),
        max_hr: Some(133.0),
        avg_cadence: Some(162.0),
        calories: Some(380.0),
        training_load: Some(55.0),
        aerobic_te: Some(2.4),
        detail_fetched_at: None,
    })
    .unwrap();
    let laps: Vec<ActivityLap> = (1..=4)
        .map(|i| ActivityLap {
            idx: i,
            intensity: Some("ACTIVE".into()),
            seconds: Some(300.0),
            meters: Some(600.0),
            avg_hr: Some(122.0 + i as f64),
            max_hr: Some(130.0),
            cadence: Some(164.0),
            stride_cm: Some(72.0),
            gct_ms: Some(280.0),
            vo_cm: Some(8.9),
            vr_pct: Some(9.1),
            balance_left: Some(50.9),
            power_w: Some(210.0),
        })
        .collect();
    s.replace_laps("garmin:987654321", &laps).unwrap();
    s.upsert_ecg(&Ecg {
        recorded_local: "2026-11-26 07:00:00".into(),
        classification: "Atrial Fibrillation".into(),
        raw_classification: None,
        avg_hr: Some(96.0),
        source: "apple".into(),
        device: Some("Apple Watch".into()),
    })
    .unwrap();
    s.upsert_lab_result(&LabResult {
        test_key: "hb".into(),
        collected_on: "2026-10-01".into(),
        name: "Hemoglobin".into(),
        value: 12.1,
        unit: "g/dL".into(),
        ref_low: Some(13.0),
        ref_high: Some(17.0),
        source: "lab".into(),
        ord: 1,
    })
    .unwrap();
    s.append_sync_log(&NewSyncLog {
        at: "2026-11-27T01:00:00Z".into(),
        source: "garmin".into(),
        ok: true,
        message: "ok".into(),
        counts: json!({}),
    })
    .unwrap();
    s
}

fn keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                out.push(k.clone());
                keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
        _ => {}
    }
}

#[test]
fn context_has_no_pii_fields_or_values() {
    let s = seeded();
    for share in [false, true] {
        let ctx = serde_json::to_value(build(&s, today(), share).unwrap()).unwrap();
        let text = ctx.to_string();
        for banned in [
            NAME,
            BIRTH,
            "1975",
            "Pradaxa",
            "Amlodipine",
            "anticoagulant_doac",
            "Hypertension",
            "Lumphini",
            "Bangkok",
            "987654321",
            "garmin:",
            "Atrial Fibrillation",
            "Hemoglobin",
            "Apple Watch",
            "12.1",
        ] {
            assert!(
                !text.contains(banned),
                "context leaks {banned:?} (share={share}): {text}"
            );
        }
        let mut k = Vec::new();
        keys(&ctx, &mut k);
        for banned in [
            "name",
            "display_name",
            "birth_date",
            "medications",
            "id",
            "activity_id",
            "latest_ecg",
            "lab_results",
            "lat",
            "lon",
            "latitude",
            "longitude",
            "gps",
            "title",
            "detail",
        ] {
            assert!(!k.iter().any(|x| x == banned), "context has key {banned:?}");
        }
    }
}

#[test]
fn context_carries_the_computed_summaries() {
    let s = seeded();
    let ctx = build(&s, today(), false).unwrap();
    assert_eq!(ctx.date, "2026-11-27");
    assert_eq!(ctx.today.rhr, Some(62.0));
    assert_eq!(ctx.averages_7d.rhr, Some(60.0));
    assert_eq!(ctx.recent_runs.len(), 1);
    let run = &ctx.recent_runs[0];
    assert_eq!(run.date, "2026-11-26");
    assert_eq!(run.run_summary.run_laps, 4);
    assert!(
        run.form_review
            .iter()
            .any(|f| f.metric == "cadence_spm" && f.band == Some("green"))
    );
    assert_eq!(ctx.primary_sport, pulse_core::sport::Sport::Run);
    let z = ctx.hr_zones.unwrap();
    assert_eq!((z.easy_high, z.stop), (128, 150));
    assert!(!z.allow_intensity);
    assert_eq!(
        ctx.plan_next_7_days.first().map(|d| d.date.as_str()),
        Some("2026-11-27")
    );
    assert_eq!(ctx.plan_next_7_days.len(), 7);
    assert!(
        ctx.workout_library
            .iter()
            .any(|w| w.key == "rw5x6_strides" && w.intense)
    );
    assert!(
        ctx.workout_library
            .iter()
            .any(|w| w.key == "rw3x10" && !w.intense)
    );
    assert!(ctx.conditions.is_none());
    let v = serde_json::to_value(&ctx).unwrap();
    assert!(v.get("conditions").is_none());
}

#[test]
fn conditions_are_generic_flags_only_when_shared() {
    let s = seeded();
    let ctx = build(&s, today(), true).unwrap();
    let c = ctx.conditions.unwrap();
    assert!(c.af && c.anticoagulant && !c.beta_blocker);
    let v = serde_json::to_value(c).unwrap();
    assert_eq!(
        v,
        json!({ "af": true, "beta_blocker": false, "anticoagulant": true })
    );

    let c = conditions(&json!({
        "conditions": "paroxysmal atrial fibrillation",
        "medications": [{ "name": "Concor 2.5" }]
    }));
    assert!(c.af && c.beta_blocker && !c.anticoagulant);
    // "AF" only as a word, not inside other words.
    assert!(!conditions(&json!({ "conditions": ["Leaf allergy"] })).af);
}

#[test]
fn context_carries_the_primary_sport_and_its_zones() {
    use pulse_core::sport::{PRIMARY_SPORT_KEY, Sport};
    let s = seeded();
    s.set_setting(PRIMARY_SPORT_KEY, &Sport::Ride).unwrap();
    // No ride zones yet: the model gets none (and no running zones in their place).
    let ctx = build(&s, today(), false).unwrap();
    assert_eq!(ctx.primary_sport, Sport::Ride);
    assert!(ctx.hr_zones.is_none());
    let v = serde_json::to_value(&ctx).unwrap();
    assert_eq!(v["primary_sport"], "ride");
    assert!(v.get("limits").is_none(), "validation limits stay local");

    s.set_setting(
        PROFILE_KEY,
        &json!({
            "hr_zones": { "easy": [115, 128], "stop_alert": 150 },
            "ride_zones": { "easy": [110, 122], "alert_high": 127, "stop_alert": 140,
                            "source": { "test": "talk_test", "date": "2026-10-01", "medication": "Concor" } }
        }),
    )
    .unwrap();
    let ctx = build(&s, today(), false).unwrap();
    let z = ctx.hr_zones.unwrap();
    assert_eq!(
        (z.sport, z.easy_low, z.easy_high, z.alert_high, z.stop),
        (Sport::Ride, 110, 122, 127, 140)
    );
    let text = serde_json::to_string(&ctx).unwrap();
    assert!(!text.contains("Concor"), "zone sources stay local");
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}
