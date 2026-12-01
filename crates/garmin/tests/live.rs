//! Live READ-ONLY smoke test against the real Garmin Connect.
//!
//! ```sh
//! PULSE_LIVE=1 cargo test -p garmin --test live -- --ignored --nocapture
//! ```
//!
//! Tokens are read from `PULSE_GARMIN_TOKENS`, else `.secrets/garmin_tokens.json`, else the
//! Pulse Run app's `~/Library/Application Support/th.pulserun.desktop/garmin_tokens.json`.
//! Refreshed tokens are written ONLY to `.secrets/garmin_tokens.json` (gitignored).
//! Never logs in, never writes to Garmin; prints status and JSON shape only, no values.

use std::path::PathBuf;

use garmin::{Client, Error, Tokens};
use serde_json::Value;

fn shape(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Array(a) => format!("array[{}]", a.len()),
        Value::Object(o) => format!("object{{{} keys}}", o.len()),
        Value::String(_) => "string".into(),
        Value::Number(_) => "number".into(),
        Value::Bool(_) => "bool".into(),
    }
}

fn kind(e: &Error) -> String {
    match e {
        Error::BadCredentials(_) => "BadCredentials".into(),
        Error::MfaRequired => "MfaRequired".into(),
        Error::RateLimited { .. } => "RateLimited".into(),
        Error::Blocked(_) => "Blocked".into(),
        Error::SessionDead(_) => "SessionDead".into(),
        Error::Http { status, .. } => format!("Http {status}"),
        Error::Network(_) => "Network".into(),
        Error::Decode(_) => "Decode".into(),
        Error::Io(_) => "Io".into(),
        Error::InvalidInput(_) => "InvalidInput".into(),
        _ => "Other".into(),
    }
}

fn report(name: &str, r: &Result<Value, Error>) -> bool {
    match r {
        Ok(v) => println!("  {name:<28} OK    {}", shape(v)),
        Err(e) => println!("  {name:<28} FAIL  {}", kind(e)),
    }
    r.is_ok()
}

#[tokio::test]
#[ignore = "live Garmin; set PULSE_LIVE=1 and run with --ignored"]
async fn live_read_only_smoke() {
    if std::env::var("PULSE_LIVE").as_deref() != Ok("1") {
        eprintln!("PULSE_LIVE != 1, skipping");
        return;
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let copy = repo.join(".secrets/garmin_tokens.json");
    let source = std::env::var_os("PULSE_GARMIN_TOKENS").map(PathBuf::from).unwrap_or_else(|| {
        if copy.exists() {
            copy.clone()
        } else {
            PathBuf::from(std::env::var("HOME").expect("HOME"))
                .join("Library/Application Support/th.pulserun.desktop/garmin_tokens.json")
        }
    });
    let tokens = Tokens::load(&source).expect("load token file");
    let exp_in = tokens.session_expires_at().map(|e| e - chrono::Utc::now().timestamp());
    println!("tokens loaded; access token expires in {:?} h", exp_in.map(|s| s / 3600));

    let copy_for_cb = copy.clone();
    let client = Client::new(tokens, move |t| match t.save(&copy_for_cb) {
        Ok(()) => println!("  (tokens refreshed; saved to .secrets/garmin_tokens.json)"),
        Err(e) => println!("  (tokens refreshed; saving failed: {})", kind(&e)),
    });

    let today = chrono::Local::now().date_naive();
    let profile = client.social_profile().await;
    let profile_ok = report("social_profile", &profile);
    let display_name = profile.ok().and_then(|p| p.get("displayName").and_then(Value::as_str).map(str::to_owned));

    if let Some(dn) = &display_name {
        report("daily_stats(today)", &client.daily_stats(dn, today).await);
    }
    report("training_readiness(today)", &client.training_readiness(today).await);
    let acts = client.activities(0, 5).await;
    report("activities(0, 5)", &acts);

    // Newest running activity among the latest 20.
    let recent = client.activities(0, 20).await.unwrap_or(Value::Null);
    let run_id = recent.as_array().into_iter().flatten().find_map(|a| {
        let key = a.pointer("/activityType/typeKey").and_then(Value::as_str).unwrap_or("");
        key.contains("running").then(|| a.get("activityId").and_then(Value::as_i64)).flatten()
    });
    match run_id {
        Some(id) => {
            report("activity_splits(newest run)", &client.activity_splits(id).await);
            report("activity_hr_zones(newest run)", &client.activity_hr_zones(id).await);
        }
        None => println!("  no running activity among the latest 20"),
    }
    report("workouts(0, 20)", &client.workouts(0, 20).await);

    assert!(profile_ok, "the profile call must succeed with valid tokens");
}
