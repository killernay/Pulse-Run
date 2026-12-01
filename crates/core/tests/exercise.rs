use chrono::NaiveDate;
use pulse_core::exercise::{
    FormZones, ZoneMinutes, dashboard, form_zones, lap, lap_kind, readiness_level, run_summary,
    who_minutes,
};
use pulse_core::plan::Plan;
use store::{Activity, ActivityKind, ActivityLap, Ecg, HrZone, MetricDaily, SleepNight, Store};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[test]
fn lap_kind_uses_intensity_then_cadence() {
    assert_eq!(lap_kind(Some("WARMUP"), Some(170.0)), "warmup");
    assert_eq!(lap_kind(Some("COOLDOWN"), None), "cooldown");
    assert_eq!(lap_kind(Some("ACTIVE"), Some(90.0)), "run");
    assert_eq!(lap_kind(Some("RECOVERY"), Some(170.0)), "walk");
    assert_eq!(lap_kind(Some("REST"), None), "walk");
    // Free-run laps (INTERVAL or none): cadence >= 140 is running.
    assert_eq!(lap_kind(Some("INTERVAL"), Some(140.0)), "run");
    assert_eq!(lap_kind(Some("INTERVAL"), Some(139.9)), "walk");
    assert_eq!(lap_kind(None, Some(97.6)), "walk");
    assert_eq!(lap_kind(None, Some(0.0)), "other");
    assert_eq!(lap_kind(None, None), "other");
}

fn raw_lap(intensity: &str, seconds: f64, meters: f64, hr: f64, cadence: f64) -> ActivityLap {
    ActivityLap {
        idx: 0,
        intensity: Some(intensity.into()),
        seconds: Some(seconds),
        meters: Some(meters),
        avg_hr: Some(hr),
        max_hr: Some(hr + 8.0),
        cadence: Some(cadence),
        stride_cm: Some(67.85),
        gct_ms: Some(296.3),
        vo_cm: Some(5.87),
        vr_pct: Some(8.61),
        balance_left: None,
        power_w: Some(202.0),
    }
}

#[test]
fn lap_display_rounding_matches_reference() {
    let l = lap(&raw_lap("ACTIVE", 841.134, 1000.0, 108.0, 97.578125), 0);
    assert_eq!(l.index, 1);
    assert_eq!(l.minutes, 14.02);
    assert_eq!(l.meters, 1000);
    assert_eq!(l.pace_sec_per_km, Some(841));
    assert_eq!(l.cadence, Some(98));
    assert_eq!(
        (l.stride_cm, l.gct_ms, l.vo_cm, l.vr_pct),
        (Some(68), Some(296), Some(5.9), Some(8.6))
    );
    assert_eq!((l.balance_left, l.power_w), (None, Some(202)));
    let zero = lap(
        &ActivityLap {
            idx: 3,
            ..Default::default()
        },
        2,
    );
    assert_eq!(
        (zero.index, zero.kind, zero.pace_sec_per_km),
        (3, "other", None)
    );
}

#[test]
fn run_summary_is_time_weighted_over_run_laps() {
    let laps = vec![
        lap(&raw_lap("WARMUP", 300.0, 348.0, 93.0, 101.0), 0),
        lap(&raw_lap("ACTIVE", 240.0, 452.0, 120.0, 168.0), 1),
        lap(&raw_lap("RECOVERY", 60.0, 80.0, 118.0, 100.0), 2),
        lap(&raw_lap("ACTIVE", 480.0, 900.0, 130.0, 171.0), 3),
        lap(&raw_lap("ACTIVE", 30.0, 60.0, 140.0, 180.0), 4), // < 1 min: ignored
    ];
    let s = run_summary(&laps, 128.0).unwrap();
    assert_eq!(s.run_laps, 2);
    assert_eq!(s.avg_pace_sec_per_km, Some(533)); // 720 s / 1.352 km
    assert_eq!(s.avg_hr, Some(127)); // (120*4 + 130*8) / 12 = 126.67
    assert_eq!(s.max_hr, Some(138.0));
    assert_eq!(s.laps_over_cap, 1);
    assert_eq!(s.form.cadence, Some(170.0)); // (168*4 + 171*8) / 12
    assert_eq!(s.form.balance_left, None);
    assert!(run_summary(&laps[..1], 128.0).is_none());
}

#[test]
fn who_minutes_count_vigorous_double_at_week_level() {
    let z = |zone, minutes| ZoneMinutes {
        zone,
        low_bpm: None,
        minutes,
    };
    let (m, v) = who_minutes(&[z(1, 30.0), z(2, 20.5), z(3, 5.0), z(4, 1.5), z(5, 0.0)]);
    assert_eq!((m, v), (20.5, 6.5));
}

#[test]
fn form_zone_bands() {
    let z = form_zones();
    assert_eq!(FormZones::color(&z.cadence, 150.9), Some("red"));
    assert_eq!(FormZones::color(&z.cadence, 151.0), Some("orange"));
    assert_eq!(FormZones::color(&z.cadence, 178.3), Some("blue"));
    assert_eq!(FormZones::color(&z.cadence, 186.0), Some("purple"));
    assert_eq!(FormZones::color(&z.gct_ms, 261.1), Some("green"));
    assert_eq!(FormZones::color(&z.vo_cm, 5.7), Some("purple"));
    assert_eq!(FormZones::color(&z.vr_pct, 8.9), Some("orange"));
    assert_eq!(FormZones::color(&z.balance, 0.0), Some("green"));
    assert_eq!(FormZones::color(&z.balance, 2.25), Some("red"));
    let json = serde_json::to_value(&z).unwrap();
    assert_eq!(
        json["cadence"][0],
        serde_json::json!({"color": "red", "label": "<5%", "min": null, "max": 151.0})
    );
}

#[test]
fn readiness_bands() {
    assert_eq!(readiness_level(95.0), "PRIME");
    assert_eq!(readiness_level(75.0), "HIGH");
    assert_eq!(readiness_level(50.0), "MODERATE");
    assert_eq!(readiness_level(32.0), "LOW");
    assert_eq!(readiness_level(24.9), "POOR");
}

fn metric(source: &str, metric: &str, day: &str, value: f64) -> MetricDaily {
    MetricDaily {
        source: source.into(),
        metric: metric.into(),
        day: day.into(),
        value,
        unit: String::new(),
    }
}

fn activity(
    id: &str,
    source: &str,
    kind: ActivityKind,
    start: &str,
    minutes: f64,
    km: f64,
) -> Activity {
    Activity {
        id: id.into(),
        source: source.into(),
        name: format!("{id} name"),
        kind,
        sport_raw: kind.as_str().into(),
        start_local: start.into(),
        start_utc: format!("{start}Z"),
        duration_s: Some(minutes * 60.0),
        distance_m: Some(km * 1000.0),
        avg_hr: Some(120.0),
        max_hr: Some(131.0),
        avg_cadence: Some(156.36),
        calories: None,
        training_load: Some(40.04),
        aerobic_te: Some(2.26),
        detail_fetched_at: None,
    }
}

fn night(source: &str, night: &str, hours: f64, score: Option<f64>) -> SleepNight {
    SleepNight {
        source: source.into(),
        night: night.into(),
        start_utc: format!("{night}T15:00:00Z"),
        end_utc: format!("{night}T23:00:00Z"),
        total_s: hours * 3600.0,
        deep_s: None,
        light_s: None,
        rem_s: None,
        awake_s: None,
        score,
        avg_hr: None,
        avg_hrv: None,
    }
}

fn seeded() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(plan_start()).save(&s).unwrap();
    s.upsert_metrics(&[
        metric("garmin", "training_readiness", "2026-11-26", 32.0),
        metric("garmin", "recovery_hours", "2026-11-26", 27.166666),
        metric("garmin", "body_battery_high", "2026-11-26", 95.0),
        metric("garmin", "resting_hr", "2026-11-25", 63.0),
        metric("apple", "resting_hr", "2026-11-25", 60.0),
        metric("apple", "resting_hr", "2026-11-26", 61.0),
        metric("apple", "hrv", "2026-11-24", 41.26),
    ])
    .unwrap();
    // Garmin run with laps + zones, and the same session mirrored by Apple 2 min later.
    s.upsert_activity(&activity(
        "garmin:1",
        "garmin",
        ActivityKind::Running,
        "2026-11-26T16:24:22",
        55.0,
        6.2,
    ))
    .unwrap();
    s.upsert_activity(&activity(
        "apple:1",
        "apple",
        ActivityKind::Running,
        "2026-11-26T16:26:00",
        55.0,
        6.2,
    ))
    .unwrap();
    let laps: Vec<ActivityLap> = (0..4)
        .map(|i| ActivityLap {
            idx: i64::from(i) + 1,
            ..raw_lap("ACTIVE", 300.0, 560.0, 124.0 + f64::from(i), 170.0)
        })
        .collect();
    s.replace_laps("garmin:1", &laps).unwrap();
    let zone = |zone, seconds| HrZone {
        zone,
        low_bpm: Some(97.0),
        seconds: Some(seconds),
    };
    s.replace_hr_zones(
        "garmin:1",
        &[zone(1, 600.0), zone(2, 2400.0), zone(3, 300.0)],
    )
    .unwrap();
    // A walk in the previous week; an apple-only strength session; a run on a planned run day.
    s.upsert_activity(&activity(
        "garmin:2",
        "garmin",
        ActivityKind::Walking,
        "2026-11-19T07:00:00",
        30.0,
        2.5,
    ))
    .unwrap();
    s.replace_hr_zones(
        "garmin:2",
        &[zone(1, 1200.0), zone(2, 600.0), zone(4, 120.0)],
    )
    .unwrap();
    s.upsert_activity(&activity(
        "apple:2",
        "apple",
        ActivityKind::Strength,
        "2026-11-24T10:00:00",
        45.0,
        0.0,
    ))
    .unwrap();
    s.upsert_sleep_night(&night("garmin", "2026-11-25", 6.3, Some(66.0)), false)
        .unwrap();
    s.upsert_sleep_night(&night("apple", "2026-11-24", 7.1, None), false)
        .unwrap();
    s.upsert_sleep_night(&night("garmin", "2026-11-24", 6.0, Some(70.0)), false)
        .unwrap();
    s.upsert_ecg(&Ecg {
        recorded_local: "2026-11-18T15:31:31".into(),
        classification: "Sinus Rhythm".into(),
        avg_hr: None,
        source: "apple".into(),
        device: None,
    })
    .unwrap();
    s
}

#[test]
fn dashboard_payload_from_store() {
    let s = seeded();
    let p = dashboard(&s, d("2026-11-26"), 14).unwrap();
    let j = serde_json::to_value(&p).unwrap();
    for key in [
        "generated_at",
        "easy_hr",
        "who_targets",
        "today",
        "daily",
        "weekly",
        "workouts",
        "efficiency",
        "plan",
        "form_trend",
        "form_zones",
    ] {
        assert!(j.get(key).is_some(), "{key}");
    }
    assert_eq!(j["easy_hr"], serde_json::json!([115, 128]));
    assert_eq!(
        j["who_targets"],
        serde_json::json!({"good": 150, "best": 300, "too_much": 600})
    );

    let t = &p.today;
    let r = t.readiness.as_ref().unwrap();
    assert_eq!(
        (r.score, r.level, r.recovery_hours),
        (32.0, "LOW", Some(27.2))
    );
    assert_eq!(t.body_battery_high, Some(95.0));
    assert_eq!(t.rhr, Some(61.0)); // apple today; garmin wins only on days it has
    assert_eq!(
        p.daily.iter().find(|x| x.date == "2026-11-25").unwrap().rhr,
        Some(63.0)
    );
    assert_eq!(t.hrv, Some(41.3));
    assert_eq!(
        t.latest_ecg.as_ref().unwrap().recorded_at,
        "2026-11-18T15:31:31"
    );
    let last = t.last_sleep.as_ref().unwrap();
    assert_eq!(
        (last.date.as_str(), last.night.hours, last.night.score),
        ("2026-11-25", Some(6.3), Some(66.0))
    );
    assert_eq!(j["today"]["last_sleep"]["source"], "garmin");
    assert_eq!(
        t.planned.as_ref().unwrap().workout_key.as_deref(),
        Some("rw4x9")
    );

    // Apple wins sleep duration, Garmin supplies the score; night 24 shows on the 25th.
    let d25 = p.daily.iter().find(|x| x.date == "2026-11-25").unwrap();
    assert_eq!((d25.sleep_hours, d25.sleep_score), (Some(7.1), Some(70.0)));
    let d26 = p.daily.iter().find(|x| x.date == "2026-11-26").unwrap();
    assert_eq!(d26.load, Some(40.0));

    // Apple duplicate of the Garmin run is dropped; apple-only strength stays.
    let ids: Vec<&str> = p.workouts.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["garmin:1", "apple:2", "garmin:2"]);
    let w = &p.workouts[0];
    assert_eq!(
        (
            w.start_time.as_str(),
            w.duration_min,
            w.distance_km,
            w.avg_cadence
        ),
        ("2026-11-26T16:24", 55.0, Some(6.2), Some(156))
    );
    assert_eq!(w.run_summary.as_ref().unwrap().run_laps, 4);

    // Weeks: Mon 2026-11-16 and Mon 2026-11-23 (start = 2026-11-13 falls in week of 11-09).
    let weeks: Vec<&str> = p.weekly.iter().map(|w| w.week_start.as_str()).collect();
    assert_eq!(weeks, ["2026-11-09", "2026-11-16", "2026-11-23"]);
    let w16 = &p.weekly[1];
    assert_eq!(
        (w16.moderate_min, w16.vigorous_min, w16.who_min, w16.runs),
        (10.0, 2.0, 14.0, 0)
    );
    let w23 = &p.weekly[2];
    assert_eq!(
        (w23.moderate_min, w23.vigorous_min, w23.who_min),
        (40.0, 5.0, 50.0)
    );
    assert_eq!(
        (w23.runs, w23.run_km, w23.minutes, w23.load),
        (1, 6.2, 100.0, 80.0)
    );

    assert_eq!(p.efficiency.len(), 1);
    assert_eq!(p.form_trend.len(), 1);
    assert_eq!(p.form_trend[0].form.cadence, Some(170.0));
    assert!(!p.form_trend[0].chest_strap);
    assert_eq!(j["form_trend"][0]["cadence"], 170.0);

    let plan = |date: &str| p.plan.iter().find(|x| x.date == date).unwrap();
    assert_eq!(plan("2026-11-26").done, Some(true));
    assert_eq!(plan("2026-11-26").activity_ids, ["garmin:1"]);
    assert_eq!(plan("2026-11-24").done, Some(false)); // test day, only strength logged
    assert_eq!(plan("2026-11-19").done, Some(true)); // walk day with a walk
    assert_eq!(plan("2026-11-23").done, None); // rest day
    assert_eq!(plan("2026-11-29").done, None); // future
    assert_eq!(p.plan.last().unwrap().date, "2026-12-03"); // horizon = today + 7
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}
