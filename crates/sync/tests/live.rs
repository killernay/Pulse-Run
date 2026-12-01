//! Live READ-ONLY incremental sync against the real Garmin Connect into a temporary store.
//!
//! ```sh
//! PULSE_LIVE=1 cargo test -p sync --test live -- --ignored --nocapture
//! ```
//!
//! Tokens come from `PULSE_GARMIN_TOKENS`, else `.secrets/garmin_tokens.json` (gitignored).
//! Refreshed tokens are written back only to `.secrets/garmin_tokens.json`. Only GET
//! endpoints are called; prints row counts per table, never values. `PULSE_LIVE_DB=<path>`
//! keeps the database instead of using a temporary one.

use std::path::PathBuf;
use std::sync::Mutex;

use garmin::{Client, Tokens};
use store::Store;
use sync::{LOG_SOURCE, Mode, SyncEngine, map::metric};

#[tokio::test]
#[ignore = "live Garmin; set PULSE_LIVE=1 and run with --ignored"]
async fn live_incremental_sync() {
    if std::env::var("PULSE_LIVE").as_deref() != Ok("1") {
        eprintln!("PULSE_LIVE != 1, skipping");
        return;
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let copy = repo.join(".secrets/garmin_tokens.json");
    let source = std::env::var_os("PULSE_GARMIN_TOKENS")
        .map(PathBuf::from)
        .unwrap_or_else(|| copy.clone());
    let tokens = Tokens::load(&source).expect("load token file");
    let client = Client::new(tokens, move |t| {
        let _ = t.save(&copy);
    });

    // `PULSE_LIVE_DB=<path>` keeps the database for inspection; default is a temporary one.
    let dir = tempfile::tempdir().unwrap();
    let db = std::env::var_os("PULSE_LIVE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.path().join("pulse.db"));
    let store = Mutex::new(Store::open(&db).unwrap());
    let today = chrono::Local::now().date_naive();
    let started = std::time::Instant::now();
    let counts = SyncEngine::new(today)
        .run(&client, &store, Mode::Incremental)
        .await
        .expect("sync");
    println!("sync took {:.1}s", started.elapsed().as_secs_f64());
    println!("counts: {}", serde_json::to_string(&counts).unwrap());

    let s = store.lock().unwrap();
    let (lo, hi) = ("0000-01-01", "9999-12-31");
    let mut metric_rows = 0;
    for (name, _) in [
        metric::RESTING_HR,
        metric::BODY_BATTERY_HIGH,
        metric::STRESS_AVG,
        metric::STEPS,
        metric::HRV,
        metric::TRAINING_READINESS,
        metric::RECOVERY_HOURS,
    ] {
        let n = s.metrics_range(name, Some("garmin"), lo, hi).unwrap().len();
        println!("  metric_daily[{name}] = {n}");
        metric_rows += n;
    }
    let acts = s.activities_range(lo, hi, None).unwrap();
    let laps: usize = acts.iter().map(|a| s.laps_for(&a.id).unwrap().len()).sum();
    let zones: usize = acts
        .iter()
        .map(|a| s.hr_zones_for(&a.id).unwrap().len())
        .sum();
    let with_detail = acts
        .iter()
        .filter(|a| a.detail_fetched_at.is_some())
        .count();
    let nights = s.sleep_nights_range(lo, hi).unwrap();
    let stages: usize = nights
        .iter()
        .map(|n| s.sleep_stages_for(&n.source, &n.night).unwrap().len())
        .sum();
    println!("table rows:");
    println!("  metric_daily     {metric_rows}");
    println!(
        "  activity         {} ({with_detail} with detail)",
        acts.len()
    );
    println!("  activity_lap     {laps}");
    println!("  activity_hr_zone {zones}");
    println!("  sleep_night      {}", nights.len());
    println!("  sleep_stage      {stages}");
    let log = s.last_sync(LOG_SOURCE, false).unwrap().unwrap();
    println!("  sync_log         ok={} message={:?}", log.ok, log.message);
    assert!(log.ok);
    assert!(metric_rows > 0 && !acts.is_empty());
}
