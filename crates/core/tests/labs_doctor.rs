use chrono::NaiveDate;
use pulse_core::doctor::{PROFILE_KEY, report};
use pulse_core::labs::{self, flag, lab_summary};
use serde_json::json;
use store::{Activity, ActivityKind, Ecg, MetricDaily, SleepNight, Store};

const LABS: &str = include_str!("fixtures/labs.json");

fn with_labs() -> Store {
    let s = Store::open_in_memory().unwrap();
    let counts = labs::import(&s, &labs::parse(LABS).unwrap()).unwrap();
    assert_eq!((counts.panels, counts.results), (2, 8));
    s
}

#[test]
fn flags() {
    assert_eq!(flag(12.0, Some(13.4), Some(16.2)), Some("L"));
    assert_eq!(flag(16.3, Some(13.4), Some(16.2)), Some("H"));
    assert_eq!(flag(13.4, Some(13.4), Some(16.2)), None);
    assert_eq!(flag(200.0, None, None), None);
}

#[test]
fn summary_of_latest_panel() {
    let s = with_labs();
    let sum = lab_summary(&s).unwrap().unwrap();
    assert_eq!(sum.collected_on, "2026-11-16");
    assert_eq!(sum.source, "Example Hospital check-up");
    assert_eq!(sum.notes, json!(["ECG: Normal sinus rhythm"]));
    let keys: Vec<&str> = sum.results.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["hb", "mcv", "rbc", "creatinine", "tsh", "ldl"]); // report order
    let hb = &sum.results[0];
    assert_eq!((hb.value, hb.flag), (11.6, Some("L")));
    assert_eq!(
        hb.previous.as_ref().map(|p| (p.date.as_str(), p.value)),
        Some(("2026-04-15", 13.0))
    );
    assert_eq!(sum.results[2].value, 6.02); // numeric string accepted
    assert_eq!(sum.results[2].flag, Some("H"));
    assert!(sum.results[1].previous.is_none());
    assert_eq!(sum.history.keys().collect::<Vec<_>>(), ["hb", "tsh"]);
    assert_eq!(sum.history["tsh"].len(), 2);
    assert!(
        lab_summary(&Store::open_in_memory().unwrap())
            .unwrap()
            .is_none()
    );
}

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn act(
    id: &str,
    source: &str,
    kind: ActivityKind,
    start: &str,
    secs: f64,
    cadence: Option<f64>,
    max_hr: f64,
) -> Activity {
    Activity {
        id: id.into(),
        source: source.into(),
        name: id.into(),
        kind,
        sport_raw: String::new(),
        start_local: start.into(),
        start_utc: format!("{start}Z"),
        duration_s: Some(secs),
        distance_m: Some(3000.0),
        avg_hr: Some(118.0),
        max_hr: Some(max_hr),
        avg_cadence: cadence,
        calories: None,
        training_load: None,
        aerobic_te: None,
        detail_fetched_at: None,
    }
}

fn m(source: &str, metric: &str, day: &str, value: f64) -> MetricDaily {
    MetricDaily {
        source: source.into(),
        metric: metric.into(),
        day: day.into(),
        value,
        unit: String::new(),
    }
}

#[test]
fn doctor_report_matches_reference_rules() {
    let s = with_labs();
    s.set_setting(
        PROFILE_KEY,
        &json!({
            "display_name": "K", "birth_date": "1980-01-01", "conditions": ["AF"],
            "medications": [{"name": "Cordarone", "class": "antiarrhythmic_amiodarone", "dose": "200 mg"},
                            {"name": "Pradaxa", "class": "anticoagulant_doac"}],
            "hr_zones": {"easy": [115, 128], "talk_test_break": 135, "very_hard": 150, "stop_alert": 150}
        }),
    )
    .unwrap();
    // Garmin run (walking cadence → walk), its Apple mirror 1 min later (dropped), a real run with a spike.
    s.upsert_activity(&act(
        "garmin:1",
        "garmin",
        ActivityKind::Running,
        "2026-11-20T07:00:00",
        1800.0,
        Some(110.0),
        140.0,
    ))
    .unwrap();
    s.upsert_activity(&act(
        "apple:1",
        "apple",
        ActivityKind::Running,
        "2026-11-20T07:01:00",
        1830.0,
        None,
        140.0,
    ))
    .unwrap();
    s.upsert_activity(&act(
        "garmin:2",
        "garmin",
        ActivityKind::Running,
        "2026-11-24T17:55:01",
        2158.0,
        Some(150.0),
        162.0,
    ))
    .unwrap();
    s.upsert_activity(&act(
        "garmin:3",
        "garmin",
        ActivityKind::Strength,
        "2026-11-25T10:00:00",
        2700.0,
        None,
        120.0,
    ))
    .unwrap();
    s.upsert_activity(&act(
        "garmin:old",
        "garmin",
        ActivityKind::Running,
        "2026-10-01T07:00:00",
        1800.0,
        None,
        120.0,
    ))
    .unwrap();
    s.upsert_metrics(&[
        m("garmin", "steps", "2026-11-24", 8000.0),
        m("apple", "steps", "2026-11-24", 9000.0),
        m("apple", "resting_hr", "2026-11-24", 62.0),
        m("garmin", "resting_hr", "2026-11-24", 64.0),
        m("apple", "resting_hr", "2026-10-01", 66.0),
        m("apple", "afib_burden", "2026-11-03", 0.02),
        m("apple", "spo2", "2026-11-22", 0.94),
        m("apple", "weight", "2026-10-20", 70.0),
        m("apple", "weight", "2026-11-22", 69.0),
    ])
    .unwrap();
    for (night, total) in [("2026-11-23", 6.0), ("2026-11-24", 7.0)] {
        for (src, extra) in [("garmin", 0.0), ("apple", 0.2)] {
            s.upsert_sleep_night(
                &SleepNight {
                    source: src.into(),
                    night: night.into(),
                    start_utc: String::new(),
                    end_utc: String::new(),
                    total_s: (total + extra) * 3600.0,
                    deep_s: None,
                    light_s: None,
                    rem_s: None,
                    awake_s: None,
                    score: None,
                    avg_hr: None,
                    avg_hrv: None,
                },
                false,
            )
            .unwrap();
        }
    }
    for (at, class) in [
        ("2026-11-19T08:00:00", "Atrial Fibrillation"),
        ("2026-11-10T06:00:00", "Sinus Rhythm"),
        ("2026-08-01T06:00:00", "Sinus Rhythm"),
    ] {
        s.upsert_ecg(&Ecg {
            recorded_local: at.into(),
            classification: class.into(),
            raw_classification: None,
            avg_hr: None,
            source: "apple".into(),
            device: None,
        })
        .unwrap();
    }

    let r = report(&s, d("2026-11-26"), 14).unwrap();
    assert_eq!(
        (r.period.start.as_str(), r.period.end.as_str()),
        ("2026-11-13", "2026-11-26")
    );
    let kinds: Vec<(&str, &str, i64)> = r
        .sessions
        .iter()
        .map(|x| (x.date.as_str(), x.kind.as_str(), x.minutes))
        .collect();
    assert_eq!(
        kinds,
        [
            ("2026-11-20", "walk", 30),
            ("2026-11-24", "run", 36),
            ("2026-11-25", "strength", 45)
        ]
    );
    assert_eq!(r.sessions[0].source, "garmin");
    assert_eq!(
        (
            r.totals.total_min,
            r.totals.run_min,
            r.totals.walk_min,
            r.totals.other_min
        ),
        (111, 36, 30, 45)
    );
    assert_eq!((r.totals.weekly_avg_min, r.totals.km), (56, 9.0));
    assert_eq!(r.weeks.len(), 3);
    assert_eq!(r.weeks[0].week, "2026-11-13 → 2026-11-15");
    assert_eq!(r.weeks[2].steps_per_day, Some(8500));
    assert_eq!(r.weeks[2].avg_hr, Some(118));

    assert_eq!(r.rhythm.ecg_counts_6mo.get("Sinus Rhythm"), Some(&2));
    assert_eq!(r.rhythm.ecgs_in_period.len(), 1);
    assert_eq!(r.rhythm.af_burden_6mo[0].pct, 2);
    assert_eq!(r.vitals.resting_hr.period, Some(63.0));
    assert_eq!(r.vitals.resting_hr.prior_90d, Some(66.0));
    assert_eq!(r.vitals.weight_kg.first, Some(("2026-10-20".into(), 70.0)));
    assert_eq!(r.vitals.spo2_min_pct, Some(94));
    assert_eq!(r.vitals.sleep_avg_h, Some(6.7)); // longest source per night

    let texts: Vec<&str> = r.findings.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(
        texts[0],
        "Recorded exercise ≈ 56 min/week (WHO target 150–300 min/week moderate). Run 36 min, walk 30 min over 14 days."
    );
    assert_eq!(
        texts[1],
        "1 sessions logged as 'running' are walking pace (cadence ~110 spm)."
    );
    assert_eq!(
        texts[2],
        "Max HR above 150 bpm during low-intensity sessions on β-blocker: 2026-11-24 (162 bpm, avg 118). Possible AF with rapid ventricular response vs. optical artefact."
    );
    assert_eq!(
        texts[3],
        "ECG classified AF on 1 of 1 recordings this period; latest 2026-11-19 08:00 = Atrial Fibrillation."
    );
    assert_eq!(
        texts[4],
        "Apple AFib History burden (last 6 months, weekly): 11-03 2%."
    );
    assert_eq!(texts[6], "Average sleep 6.7 h/night (2 nights).");
    // Reference text from the Python implementation for the same lab panel.
    assert_eq!(
        texts[7],
        "Hb 11.6 g/dL (ref 13.4–16.2), MCV 70.4 fL: microcytic anaemia (Mentzer 11.7; thalassaemia trait vs iron deficiency). On dabigatran: exclude occult blood loss — 2026-11-16."
    );
    assert_eq!(
        texts[8],
        "Other out-of-range labs 2026-11-16: RBC 6.02 10^6/uL (H), TSH 5.4 mIU/L (H)."
    );
    assert_eq!(r.findings[7].level, "action");

    assert_eq!(
        r.adjustments[1],
        "Introduce run-walk at talk-test HR 115–128 bpm, 3×/week; no intervals."
    );
    assert_eq!(
        r.questions[0],
        "Confirm upper HR / effort limit (patient talk-test break ≈ 135 bpm, stop alert 150 bpm)."
    );
    assert_eq!(
        r.questions.last().unwrap(),
        "Anaemia work-up: ferritin / iron studies, Hb typing, occult GI blood loss on dabigatran?"
    );

    let lasts: Vec<(&str, Option<&str>)> = r
        .labs_to_discuss
        .iter()
        .map(|l| (l.test, l.last.as_deref()))
        .collect();
    assert_eq!(
        lasts[0],
        ("TSH, free T4", Some("TSH 5.4 mIU/L (H) · 2026-11-16"))
    );
    assert_eq!(lasts[1], ("AST/ALT", None));
    assert_eq!(lasts[4].1, Some("Creatinine 1.1 mg/dL · 2026-11-16"));
    assert_eq!(
        lasts[5].1,
        Some("Hemoglobin 11.6 g/dL (L), MCV 70.4 fL (L) · 2026-11-16")
    );
    assert_eq!(lasts[6].0, "Review dabigatran dose");

    let j = serde_json::to_value(&r).unwrap();
    assert_eq!(j["patient"]["medications"][0]["dose"], "200 mg");
    assert_eq!(j["patient"]["hr_zones"]["easy"], json!([115, 128]));
    assert_eq!(
        j["vitals"]["weight_kg"]["last"],
        json!(["2026-11-22", 69.0])
    );
    assert!(j["sessions"][0].get("start").is_none());
}

#[test]
fn doctor_report_without_profile_or_data() {
    let s = Store::open_in_memory().unwrap();
    let r = report(&s, d("2026-11-26"), 30).unwrap();
    assert_eq!(r.totals.sessions, 0);
    assert!(r.labs_to_discuss.is_empty() && r.lab_results.is_none());
    assert_eq!(
        r.questions[0],
        "Confirm upper HR / effort limit (patient talk-test break ≈ — bpm, stop alert 150 bpm)."
    );
    assert_eq!(r.findings[0].level, "watch");
}

#[test]
fn doctor_report_counts_ride_minutes_and_checks_rides_against_the_ride_cap() {
    let s = Store::open_in_memory().unwrap();
    s.set_setting(
        PROFILE_KEY,
        &json!({
            "hr_zones": {"easy": [115, 128], "stop_alert": 150},
            "ride_zones": {"easy": [110, 122], "alert_high": 127, "stop_alert": 140,
                           "source": {"test": "talk_test", "date": "2026-10-01"}}
        }),
    )
    .unwrap();
    for a in [
        // Garmin ride over the ride stop (140) but under the running one (150).
        act(
            "garmin:10",
            "garmin",
            ActivityKind::Cycling,
            "2026-11-20T07:00:00",
            2700.0,
            None,
            145.0,
        ),
        // Apple Health ride: counted in minutes, under the ride stop.
        act(
            "apple:11",
            "apple",
            ActivityKind::Cycling,
            "2026-11-22T17:00:00",
            1800.0,
            None,
            132.0,
        ),
        // Run at 145: under the running stop, not flagged.
        act(
            "garmin:12",
            "garmin",
            ActivityKind::Running,
            "2026-11-24T06:00:00",
            2160.0,
            Some(160.0),
            145.0,
        ),
    ] {
        s.upsert_activity(&a).unwrap();
    }
    let r = report(&s, d("2026-11-26"), 14).unwrap();
    let kinds: Vec<&str> = r.sessions.iter().map(|x| x.kind.as_str()).collect();
    assert_eq!(kinds, ["ride", "ride", "run"]);
    assert_eq!(
        (
            r.totals.run_min,
            r.totals.walk_min,
            r.totals.ride_min,
            r.totals.other_min
        ),
        (36, 0, 75, 0)
    );
    assert_eq!(r.weeks.iter().map(|w| w.ride_min).sum::<i64>(), 75);
    let texts: Vec<&str> = r.findings.iter().map(|f| f.text.as_str()).collect();
    assert!(
        texts[0].contains("Run 36 min, walk 0 min, ride 75 min over 14 days."),
        "{}",
        texts[0]
    );
    assert!(
        texts.iter().all(|t| !t.starts_with("Max HR above 150")),
        "{texts:?}"
    );
    assert!(texts.contains(
        &"Max HR above the ride stop alert 140 bpm during rides: 2026-11-20 (145 bpm, avg 118). \
          Possible AF with rapid ventricular response vs. optical artefact."
    ), "{texts:?}");
    assert_eq!(r.patient.ride_zones.as_ref().unwrap()["stop_alert"], 140);
}

fn row(
    key: &str,
    name: &str,
    value: f64,
    unit: &str,
    lo: Option<f64>,
    hi: Option<f64>,
) -> labs::ReviewedRow {
    labs::ReviewedRow {
        key: key.into(),
        name: name.into(),
        value,
        unit: unit.into(),
        ref_low: lo,
        ref_high: hi,
    }
}

#[test]
fn keys_follow_known_tests() {
    assert_eq!(labs::key_for("", "ฮีโมโกลบิน (Hemoglobin)"), "hb");
    assert_eq!(labs::key_for("", "HemOglobin"), "hb");
    assert_eq!(labs::key_for("ldl_c", "LDL-C"), "ldl");
    assert_eq!(labs::key_for("", "Potassium (K+)"), "k");
    assert_eq!(labs::key_for("", "Free T3"), "free_t3");
    assert_eq!(labs::key_for("vit_d", "Vitamin D"), "vit_d");
    assert_eq!(labs::key_for("", "  "), "test");
}

/// A reviewed upload (AI rows or the manual form) lands in the same tables as the JSON
/// import: the lab summary and the doctor report read it.
#[test]
fn reviewed_rows_reach_the_doctor_report() {
    let s = Store::open_in_memory().unwrap();
    let rows = [
        row("hb", "Hemoglobin", 11.6, "g/dL", Some(13.4), Some(16.2)),
        row("", "MCV", 70.4, "fL", Some(80.0), Some(100.0)),
        row("", "Creatinine", 0.92, "mg/dL", Some(0.67), Some(1.17)),
        row("", "TSH", 5.4, "µIU/mL", Some(0.27), Some(4.2)),
        // The same test twice keeps both rows.
        row("tsh", "TSH (repeat)", 5.1, "µIU/mL", Some(0.27), Some(4.2)),
    ];
    let counts = labs::import_reviewed(&s, "2026-11-16", "Check-up report", &rows).unwrap();
    assert_eq!((counts.panels, counts.results), (1, 5));

    let sum = lab_summary(&s).unwrap().unwrap();
    assert_eq!(
        (sum.collected_on.as_str(), sum.source.as_str()),
        ("2026-11-16", "Check-up report")
    );
    let keys: Vec<&str> = sum.results.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["hb", "mcv", "creatinine", "tsh", "tsh_2"]);

    let r = report(&s, d("2026-11-26"), 14).unwrap();
    let labs = r.lab_results.as_ref().unwrap();
    assert_eq!(labs.results.len(), 5);
    let texts: Vec<&str> = r.findings.iter().map(|f| f.text.as_str()).collect();
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Hb 11.6 g/dL (ref 13.4–16.2), MCV 70.4 fL")),
        "{texts:?}"
    );
}

#[test]
fn reviewed_rows_are_validated() {
    let s = Store::open_in_memory().unwrap();
    let ok = [row("", "Hemoglobin", 14.2, "g/dL", None, None)];
    for (date, source, rows) in [
        ("16/11/2026", "x", &ok[..]),
        ("2026-11-16", " ", &ok[..]),
        ("2026-11-16", "x", &[][..]),
        ("2026-11-16", "x", &[row("", "", 1.0, "", None, None)][..]),
        (
            "2026-11-16",
            "x",
            &[row("", "Hb", f64::NAN, "", None, None)][..],
        ),
    ] {
        assert!(
            labs::import_reviewed(&s, date, source, rows).is_err(),
            "{date} {source:?}"
        );
    }
    assert!(lab_summary(&s).unwrap().is_none());
}
