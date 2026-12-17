//! Sync engine and plan push against a local fake Garmin (wiremock). No request leaves
//! 127.0.0.1.

use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use chrono::NaiveDate;
use garmin::{Auth, AuthConfig, Client, ClientConfig, Hosts, Tokens, Transports};
use pulse_core::plan::Plan;
use serde_json::{Value, json};
use store::Store;
use sync::{LOG_SOURCE, Mode, SyncEngine, push_plan};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// An unsigned JWT valid for a day.
fn jwt() -> String {
    let now = chrono::Utc::now().timestamp();
    let b64 = |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.sig",
        b64(&json!({"alg": "none"})),
        b64(&json!({"exp": now + 86_400, "client_id": "TEST_DI"}))
    )
}

fn client(server: &MockServer, tokens: Tokens) -> Client {
    let auth = Auth::with_options(
        Hosts::local(&server.uri()),
        Transports::plain_only(),
        AuthConfig::no_delays(),
    );
    let config = ClientConfig {
        min_gap: Duration::ZERO,
        backoff_base: Duration::ZERO,
        max_retry_wait: Duration::from_millis(50),
        ..ClientConfig::default()
    };
    Client::with_options(tokens, |_| {}, auth, config)
}

fn login_tokens() -> Tokens {
    Tokens {
        di_token: Some(jwt()),
        di_refresh_token: Some("refresh".into()),
        di_client_id: Some("TEST_DI".into()),
        ..Tokens::default()
    }
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn get(server: &MockServer, p: &str, resp: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(resp)
        .mount(server)
        .await;
}

async fn get_re(server: &MockServer, re: &str, resp: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path_regex(re))
        .respond_with(resp)
        .mount(server)
        .await;
}

async fn mount_garmin(server: &MockServer) {
    mount_garmin_with(server, "activities.json").await;
}

/// The fake Garmin with `activities` as the activity list.
async fn mount_garmin_with(server: &MockServer, activities: &str) {
    get(
        server,
        "/userprofile-service/socialProfile",
        ok(fixture("social_profile.json")),
    )
    .await;
    get_re(
        server,
        r"^/usersummary-service/usersummary/daily/runner-0000$",
        ok(fixture("daily_stats.json")),
    )
    .await;
    get_re(
        server,
        r"^/hrv-service/hrv/\d{4}-\d{2}-\d{2}$",
        ok(fixture("hrv.json")),
    )
    .await;
    get_re(
        server,
        r"^/wellness-service/wellness/dailySleepData/runner-0000$",
        ok(fixture("sleep.json")),
    )
    .await;
    get_re(
        server,
        r"^/metrics-service/metrics/trainingreadiness/",
        ok(fixture("training_readiness.json")),
    )
    .await;
    get_re(
        server,
        r"^/metrics-service/metrics/maxmet/daily/",
        ok(fixture("max_metrics.json")),
    )
    .await;
    get(
        server,
        "/activitylist-service/activities/search/activities",
        ok(fixture(activities)),
    )
    .await;
    get(
        server,
        "/activity-service/activity/21000000001/splits",
        ok(fixture("splits.json")),
    )
    .await;
    get(
        server,
        "/activity-service/activity/21000000001/hrTimeInZones",
        ok(fixture("hr_zones.json")),
    )
    .await;
    // The strength session: laps are gone (404), HR zones fail (500) → retried next sync.
    get(
        server,
        "/activity-service/activity/21000000002/splits",
        ResponseTemplate::new(404),
    )
    .await;
    get(
        server,
        "/activity-service/activity/21000000002/hrTimeInZones",
        ResponseTemplate::new(500),
    )
    .await;
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 22).unwrap()
}

#[tokio::test]
async fn incremental_sync_writes_every_table() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());

    let counts = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();

    // 3 days × (4 daily + 1 hrv + 2 readiness + 1 vo2); the fake answers the same day every time.
    assert_eq!(counts.metrics, 24);
    assert_eq!(counts.activities, 2);
    assert_eq!((counts.details, counts.laps, counts.hr_zones), (1, 2, 5));
    assert_eq!((counts.sleep_nights, counts.sleep_stages), (3, 15));
    assert_eq!(counts.skipped.len(), 1, "{:?}", counts.skipped);
    assert!(
        counts.skipped[0].starts_with("hr zones 21000000002"),
        "{:?}",
        counts.skipped
    );

    let s = store.lock().unwrap();
    let rhr = s
        .metrics_range("resting_hr", Some("garmin"), "2026-11-01", "2026-11-30")
        .unwrap();
    assert_eq!(rhr.len(), 1);
    assert_eq!(
        s.metrics_range("training_readiness", None, "2026-11-21", "2026-11-21")
            .unwrap()[0]
            .value,
        38.0
    );
    assert_eq!(
        s.metrics_range("recovery_hours", None, "2026-11-21", "2026-11-21")
            .unwrap()[0]
            .value,
        20.8
    );
    assert_eq!(
        s.metrics_range("hrv", Some("garmin"), "2026-11-21", "2026-11-21")
            .unwrap()[0]
            .value,
        42.0
    );

    let run = s.activity("garmin:21000000001").unwrap().unwrap();
    assert!(run.detail_fetched_at.is_some());
    assert_eq!(s.laps_for(&run.id).unwrap().len(), 2);
    assert_eq!(s.hr_zones_for(&run.id).unwrap().len(), 5);
    let gym = s.activity("garmin:21000000002").unwrap().unwrap();
    assert!(
        gym.detail_fetched_at.is_none(),
        "detail stays missing after a 500"
    );

    let night = s.latest_sleep("2026-11-22").unwrap().unwrap();
    assert_eq!(
        (night.night.as_str(), night.score),
        ("2026-11-20", Some(71.0))
    );
    assert_eq!(s.sleep_stages_for("garmin", "2026-11-20").unwrap().len(), 5);

    let log = s.last_sync(LOG_SOURCE, false).unwrap().unwrap();
    assert!(log.ok);
    assert_eq!(log.counts["mode"], "incremental");
    assert_eq!(log.counts["activities"], 2);
}

#[tokio::test]
async fn second_run_only_fetches_missing_details() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let engine = SyncEngine::new(today());
    engine.run(&c, &store, Mode::Incremental).await.unwrap();
    let again = engine.run(&c, &store, Mode::Incremental).await.unwrap();
    assert_eq!(
        again.details, 0,
        "the run's detail is stored; the gym session still fails"
    );
    assert_eq!(again.skipped.len(), 1);
}

#[tokio::test]
async fn blocked_request_stops_the_run_and_logs_failure() {
    let server = MockServer::start().await;
    get(
        &server,
        "/userprofile-service/socialProfile",
        ResponseTemplate::new(403),
    )
    .await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());

    let err = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap_err();
    assert!(
        matches!(err, sync::Error::Garmin(garmin::Error::Blocked(_))),
        "{err:?}"
    );
    let s = store.lock().unwrap();
    let log = s.last_sync(LOG_SOURCE, false).unwrap().unwrap();
    assert!(!log.ok);
    assert!(s.last_sync(LOG_SOURCE, true).unwrap().is_none());
}

#[tokio::test]
async fn no_login_is_not_connected() {
    let server = MockServer::start().await;
    let c = client(&server, Tokens::default());
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let err = SyncEngine::new(today())
        .run(&c, &store, Mode::Backfill)
        .await
        .unwrap_err();
    assert!(matches!(err, sync::Error::NotConnected));
}

#[tokio::test]
async fn push_plan_uploads_schedules_and_unschedules() {
    let server = MockServer::start().await;
    get(&server, "/workout-service/workouts", ok(json!([]))).await;
    get_re(
        &server,
        r"^/calendar-service/year/2026/month/(10|11)$",
        ok(fixture("calendar_month.json")),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/workout-service/workout"))
        .respond_with(ok(json!({"workoutId": 777})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/workout-service/schedule/777"))
        .respond_with(ok(json!({"workoutScheduleId": 1})))
        .mount(&server)
        .await;
    // Only the plan-owned scheduled workout on a non-workout plan day goes; the completed
    // activity (900002) and the foreign workout (900003) stay.
    Mock::given(method("DELETE"))
        .and(path("/workout-service/schedule/900001"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let store = Mutex::new(Store::open_in_memory().unwrap());
    let plan = Plan::af_base(plan_start());
    plan.save(&store.lock().unwrap()).unwrap();
    // A healthy Screening: strides stay in the pushed plan.
    pulse_core::screening::submit(
        &store.lock().unwrap(),
        &pulse_core::screening::Answers {
            active: true,
            ..Default::default()
        },
        chrono::Local::now().date_naive(),
        false,
    )
    .unwrap();
    let keys: std::collections::BTreeSet<&str> = plan
        .days
        .iter()
        .filter_map(|d| d.workout_key.as_deref())
        .collect();
    let workout_days = plan.days.iter().filter(|d| d.workout_key.is_some()).count();

    let c = client(&server, login_tokens());
    let counts = push_plan(&c, &store).await.unwrap();
    assert_eq!(counts.uploaded, keys.len());
    assert_eq!((counts.replaced, counts.reused), (0, 0));
    assert_eq!(counts.scheduled, workout_days);
    assert_eq!(counts.unscheduled, 1);
    assert_eq!(counts.already_scheduled, 0);

    let s = store.lock().unwrap();
    for key in keys {
        let t = s.workout_template(key).unwrap().unwrap();
        assert_eq!(t.garmin_workout_id, Some(777), "{key}");
        assert_eq!(
            t.garmin_description.as_deref(),
            Some(plan.workout(key).unwrap().garmin_description().as_str())
        );
    }
}

#[tokio::test]
async fn push_plan_needs_a_sign_in() {
    let server = MockServer::start().await;
    let tokens = Tokens::from_personal(garmin::PersonalApiToken {
        api_key: "key".into(),
        access_token: None,
        expires_at: None,
    });
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let err = push_plan(&client(&server, tokens), &store)
        .await
        .unwrap_err();
    assert!(matches!(err, sync::Error::NeedsLogin(_)), "{err:?}");
}

/// The app spawns these futures on a multi-threaded runtime.
#[test]
fn futures_are_send() {
    fn assert_send<T: Send>(_: T) {}
    let server_less = Client::new(Tokens::default(), |_| {});
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let engine = SyncEngine::new(today());
    assert_send(engine.run(&server_less, &store, Mode::Incremental));
    assert_send(push_plan(&server_less, &store));
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}

#[tokio::test]
async fn ride_sync_stores_laps_and_zones_for_the_lap_check() {
    let server = MockServer::start().await;
    mount_garmin_with(&server, "activities_ride.json").await;
    get(
        &server,
        "/activity-service/activity/21000000004/splits",
        ok(fixture("splits_ride.json")),
    )
    .await;
    get(
        &server,
        "/activity-service/activity/21000000004/hrTimeInZones",
        ok(fixture("hr_zones_ride.json")),
    )
    .await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());

    let counts = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();
    assert_eq!(counts.activities, 1);
    assert_eq!((counts.details, counts.laps, counts.hr_zones), (1, 4, 5));

    let s = store.lock().unwrap();
    let ride = s.activity("garmin:21000000004").unwrap().unwrap();
    assert_eq!(ride.kind, store::ActivityKind::Cycling);
    assert_eq!(s.laps_for(&ride.id).unwrap().len(), 4);
    assert_eq!(s.hr_zones_for(&ride.id).unwrap().len(), 5);

    // The lap check compares the ride laps with the ride HR cap from the profile.
    s.set_setting(
        pulse_core::doctor::PROFILE_KEY,
        &json!({ "ride_zones": {
            "easy": [110, 124], "alert_high": 130, "stop_alert": 140,
            "source": { "test": "talk_test", "date": "2026-11-01", "medication": "bisoprolol" }
        } }),
    )
    .unwrap();
    let dash = pulse_core::exercise::dashboard(&s, today(), 7).unwrap();
    assert_eq!(dash.ride_hr, Some([110, 124]));
    let w = &dash.workouts[0];
    assert_eq!((w.activity_type, w.hr_cap), ("cycling", Some(124)));
    assert!(w.run_summary.is_none());
    let kinds: Vec<&str> = w.laps.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, ["warmup", "ride", "ride", "cooldown"]);
    let r = w.ride_summary.as_ref().unwrap();
    assert_eq!((r.ride_laps, r.laps_over_cap), (2, 1));
    assert_eq!(r.avg_speed_kmh, Some(23.1));
    assert_eq!(r.avg_hr, Some(123));
    assert_eq!(w.zones.len(), 5);
}

/// The fake Garmin's ECG service: the list, one detail per recording and the account devices.
async fn mount_ecg(server: &MockServer) {
    get(server, "/ghs/ecg/v1/ecg/list", ok(fixture("ecg_list.json"))).await;
    get(
        server,
        "/ghs/ecg/v1/ecg/00000000-0000-4000-8000-000000000001",
        ok(fixture("ecg_detail.json")),
    )
    .await;
    let mut second = fixture("ecg_detail.json");
    second["summary"] = fixture("ecg_list.json")["content"][1].clone();
    second["reading"]["samples"] = json!([1.0, 2.0, 3.0]);
    get(
        server,
        "/ghs/ecg/v1/ecg/00000000-0000-4000-8000-000000000002",
        ok(second),
    )
    .await;
    get(
        server,
        "/device-service/deviceregistration/devices",
        ok(fixture("ecg_devices.json")),
    )
    .await;
}

async fn ecg_requests(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/ghs/ecg/v1/ecg/0"))
        .count()
}

#[tokio::test]
async fn ecg_sync_stores_waveforms_with_mapped_labels_and_is_idempotent() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    mount_ecg(&server).await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());

    let counts = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();
    assert_eq!((counts.ecgs, counts.ecg_waveforms), (2, 2));
    assert_eq!(
        counts.skipped.len(),
        1,
        "only the strength session: {:?}",
        counts.skipped
    );

    {
        let s = store.lock().unwrap();
        let list = s.ecg_list(10).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].recorded_local, "2026-12-17T13:15:03");
        assert_eq!(list[0].source, "garmin");
        assert_eq!(list[0].classification, "Sinus Rhythm");
        assert_eq!(list[0].device.as_deref(), Some("fenix 9 Pro - 51 mm"));
        assert!(list.iter().all(|e| e.has_waveform));
        let e = s.ecg("garmin", "2026-12-16T13:15:03").unwrap().unwrap();
        assert_eq!(
            (
                e.classification.as_str(),
                e.raw_classification.as_deref(),
                e.avg_hr
            ),
            ("Atrial Fibrillation", Some("AFIB"), Some(112.0))
        );
        let w = s
            .ecg_waveform("garmin", "2026-12-17T13:15:03")
            .unwrap()
            .unwrap();
        assert_eq!(w.samples.len(), 16);
        assert_eq!(
            (w.sample_rate_hz, w.lead.as_str(), w.unit.as_str()),
            (128.0, "Lead I", "mV")
        );
        assert_eq!(w.samples[9], 1.59);
    }
    assert_eq!(ecg_requests(&server).await, 2);

    // A second run asks for the list but not for recordings that already have samples.
    let again = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();
    assert_eq!((again.ecgs, again.ecg_waveforms), (0, 0));
    assert_eq!(ecg_requests(&server).await, 2);
    assert_eq!(store.lock().unwrap().ecg_list(10).unwrap().len(), 2);
}

#[tokio::test]
async fn ecg_sync_keeps_an_apple_recording_made_in_the_same_second() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    mount_ecg(&server).await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());
    store
        .lock()
        .unwrap()
        .upsert_ecg(&store::Ecg {
            recorded_local: "2026-12-17T13:15:03".into(),
            classification: "Atrial Fibrillation".into(),
            raw_classification: None,
            avg_hr: None,
            source: "apple".into(),
            device: Some("Watch".into()),
        })
        .unwrap();

    SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();

    let s = store.lock().unwrap();
    let apple = s.ecg("apple", "2026-12-17T13:15:03").unwrap().unwrap();
    assert_eq!(apple.classification, "Atrial Fibrillation");
    assert_eq!(apple.device.as_deref(), Some("Watch"));
    assert!(!s.has_ecg_waveform("apple", "2026-12-17T13:15:03").unwrap());
    assert!(s.has_ecg_waveform("garmin", "2026-12-17T13:15:03").unwrap());
    assert_eq!(s.ecg_list(10).unwrap().len(), 3);
}

#[tokio::test]
async fn ecg_without_two_step_verification_is_skipped_not_fatal() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    get(
        &server,
        "/ghs/ecg/v1/ecg/list",
        ResponseTemplate::new(400).set_body_json(json!({
            "errorType": "mfa_required",
            "errorMessage": "Requested failed with GhsJwtVerificationException"
        })),
    )
    .await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());

    let counts = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();
    assert_eq!(counts.ecgs, 0);
    assert_eq!(counts.activities, 2, "the rest of the sync still ran");
    assert!(
        counts
            .skipped
            .iter()
            .any(|s| s.starts_with("ecg list: Garmin wants two-step")),
        "{:?}",
        counts.skipped
    );
}

#[tokio::test]
async fn account_without_the_ecg_feature_syncs_without_noise() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    // No ECG routes: the fake answers 404 like Garmin does for accounts without the feature.
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let counts = SyncEngine::new(today())
        .run(&c, &store, Mode::Incremental)
        .await
        .unwrap();
    assert_eq!(counts.ecgs, 0);
    assert!(
        counts.skipped.iter().all(|s| !s.contains("ecg")),
        "{:?}",
        counts.skipped
    );
}

#[tokio::test]
async fn full_ecg_page_continues_from_the_oldest_day() {
    let server = MockServer::start().await;
    mount_garmin(&server).await;
    // 20 recordings on 2026-12-01..20 fill a page; the next request must end on the oldest day.
    let page: Vec<Value> = (1..=20)
        .map(|d| {
            let mut e = fixture("ecg_list.json")["content"][0].clone();
            e["detailId"] = json!(format!("00000000-0000-4000-8000-0000000001{d:02}"));
            e["startTimeLocal"] = json!(format!("2026-11-{d:02}T08:00:00.0"));
            e
        })
        .collect();
    let first_page = json!({"content": page, "transformErrors": []});
    Mock::given(method("GET"))
        .and(path("/ghs/ecg/v1/ecg/list"))
        .and(wiremock::matchers::query_param("lastDay", "2026-11-22"))
        .respond_with(ok(first_page))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/ghs/ecg/v1/ecg/list"))
        .and(wiremock::matchers::query_param("lastDay", "2026-11-01"))
        .respond_with(ok(json!({"content": [], "transformErrors": []})))
        .mount(&server)
        .await;
    get_re(
        &server,
        r"^/ghs/ecg/v1/ecg/0",
        ok(fixture("ecg_detail.json")),
    )
    .await;
    let c = client(&server, login_tokens());
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let counts = SyncEngine::with_config(
        today(),
        sync::SyncConfig {
            incremental_ecg_days: 60,
            ..sync::SyncConfig::default()
        },
    )
    .run(&c, &store, Mode::Incremental)
    .await
    .unwrap();
    // The detail fake answers the same recording for every id, so the header it carries
    // (2026-12-17) wins: 20 requests, one stored row. The point here is the paging.
    let lists = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/ghs/ecg/v1/ecg/list")
        .count();
    assert_eq!(lists, 2);
    assert!(counts.ecgs >= 1);
}
