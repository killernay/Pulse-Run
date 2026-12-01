//! Tauri commands. Arguments are snake_case; every command answers JSON and rejects with a
//! `{"code", "message"}` JSON string (see [`crate::error`]).

use std::path::Path;

use chrono::{Local, NaiveDate, Utc};
use garmin::LoginOutcome;
use pulse_core::doctor::{PROFILE_KEY, Profile};
use pulse_core::plan::{ALERT_HIGH, EASY_HR};
use serde::Serialize;
use serde_json::{Value, json};
use store::{NewSyncLog, Store};
use tauri::{AppHandle, Emitter, State};

use crate::error::{CmdError, CmdResult};
use crate::state::{AppState, SyncStatus, utc_iso};
use crate::{recovery, sync_task, tray};

/// `sync_log.source` of lab imports.
pub(crate) const LABS_SOURCE: &str = "labs";

pub(crate) fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn days_arg(days: Option<u32>, default: u32) -> u32 {
    days.unwrap_or(default).clamp(1, 3650)
}

/// Runs `f` with the store on a blocking thread.
pub(crate) async fn blocking<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Store) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || f(&sync::lock(&store)))
        .await
        .map_err(CmdError::internal)?
}

fn status(s: &str) -> Value {
    json!({ "status": s })
}

// ------------------------------------------------------------------ onboarding

#[derive(Debug, Serialize)]
pub struct OnboardingStatus {
    /// `none`, `api_key`, `login` or `both`.
    garmin: &'static str,
    profile_set: bool,
    plan_set: bool,
    first_sync_done: bool,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn onboarding_status(state: State<'_, AppState>) -> CmdResult<OnboardingStatus> {
    let t = state.tokens().await;
    let garmin = match (t.has_session(), t.has_personal()) {
        (true, true) => "both",
        (true, false) => "login",
        (false, true) => "api_key",
        (false, false) => "none",
    };
    blocking(state.inner(), move |s| {
        Ok(OnboardingStatus {
            garmin,
            profile_set: s.setting::<Value>(PROFILE_KEY)?.is_some(),
            plan_set: !s.plan_range("0000-01-01", "9999-12-31")?.is_empty(),
            first_sync_done: s.last_sync(sync::LOG_SOURCE, true)?.is_some(),
        })
    })
    .await
}

// ------------------------------------------------------------------ Garmin connection

/// Stores a fresh sign-in (keeping a Personal API key already saved), then syncs.
async fn finish_login(
    app: &AppHandle,
    state: &AppState,
    mut tokens: garmin::Tokens,
) -> CmdResult<Value> {
    tokens.personal = state.tokens().await.personal;
    state.connect(tokens).await?;
    sync_task::data_changed(app, "garmin");
    sync_task::start(app.clone()).await;
    Ok(status("done"))
}

/// Signs in with email and password. Answers `{status: "done"}` or
/// `{status: "mfa_required", method}`; the MFA challenge stays in the app.
#[tauri::command(rename_all = "snake_case")]
pub async fn garmin_login(
    app: AppHandle,
    state: State<'_, AppState>,
    email: String,
    password: String,
) -> CmdResult<Value> {
    let email = email.trim();
    if email.is_empty() || password.is_empty() {
        return Err(CmdError::invalid("email and password are required"));
    }
    match state.auth.login(email, &password).await? {
        LoginOutcome::Done(tokens) => finish_login(&app, &state, tokens).await,
        LoginOutcome::MfaRequired(challenge) => {
            let method = challenge.method().to_owned();
            state.garmin.lock().await.pending_mfa = Some(challenge);
            Ok(json!({ "status": "mfa_required", "method": method }))
        }
    }
}

/// Completes a sign-in with the code Garmin sent. A wrong code keeps the challenge so the
/// user can try again.
#[tauri::command(rename_all = "snake_case")]
pub async fn garmin_complete_mfa(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
) -> CmdResult<Value> {
    let code = code.trim();
    if code.is_empty() {
        return Err(CmdError::invalid("the code is empty"));
    }
    let challenge = state
        .garmin
        .lock()
        .await
        .pending_mfa
        .clone()
        .ok_or_else(|| CmdError::new("no_mfa_pending", "no sign-in is waiting for a code"))?;
    let tokens = state.auth.complete_mfa(challenge, code).await?;
    finish_login(&app, &state, tokens).await
}

/// Connects a Garmin Personal API key (kept alongside any sign-in).
#[tauri::command(rename_all = "snake_case")]
pub async fn garmin_set_api_key(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
) -> CmdResult<Value> {
    let key = key.trim();
    if key.is_empty() {
        return Err(CmdError::invalid("the API key is empty"));
    }
    let personal = state.auth.exchange_api_key(key).await?;
    let mut tokens = state.tokens().await;
    tokens.personal = Some(personal);
    state.connect(tokens).await?;
    sync_task::data_changed(&app, "garmin");
    sync_task::start(app.clone()).await;
    Ok(status("done"))
}

/// Forgets the sign-in and API key and deletes the token file. Synced data stays.
#[tauri::command(rename_all = "snake_case")]
pub async fn garmin_disconnect(app: AppHandle, state: State<'_, AppState>) -> CmdResult<Value> {
    {
        let mut g = state.garmin.lock().await;
        g.client = None;
        g.pending_mfa = None;
    }
    match std::fs::remove_file(&state.tokens_path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    sync_task::data_changed(&app, "garmin");
    Ok(json!({}))
}

// ------------------------------------------------------------------ profile

/// The stored profile, or a pre-filled default (AF Base HR zones) when none is set.
fn default_profile() -> Value {
    json!({
        "display_name": "",
        "birth_date": null,
        "conditions": [],
        "medications": [],
        "hr_zones": {
            "easy": [EASY_HR.0, EASY_HR.1],
            "talk_test_break": 135,
            "very_hard": 150,
            "stop_alert": 150
        },
        "alert_high": ALERT_HIGH
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn profile_get(state: State<'_, AppState>) -> CmdResult<Value> {
    blocking(state.inner(), |s| {
        Ok(s.setting::<Value>(PROFILE_KEY)?
            .unwrap_or_else(default_profile))
    })
    .await
}

/// Saves the profile as given (extra fields such as `alert_high` are kept). With
/// `ride_zones.same_as_run` the four running values are copied into `ride_zones`; other
/// ride zones must be complete and consistent (or `null`). Stored Ride workouts follow the
/// new ride zones, and a first plan is created when it was only waiting for them.
#[tauri::command(rename_all = "snake_case")]
pub async fn profile_set(
    app: AppHandle,
    state: State<'_, AppState>,
    mut profile: Value,
) -> CmdResult<Value> {
    if !profile.is_object() {
        return Err(CmdError::invalid("the profile must be a JSON object"));
    }
    serde_json::from_value::<Profile>(profile.clone())
        .map_err(|e| CmdError::invalid(format!("profile: {e}")))?;
    pulse_core::sport::copy_run_zones_if_confirmed(&mut profile);
    if profile.get("ride_zones").is_some_and(|r| !r.is_null())
        && pulse_core::sport::ride_zones(&profile).is_none()
    {
        return Err(CmdError::invalid(
            "ride zones need all four values in order (easy low < easy high ≤ alert ≤ stop), \
             the test and its date, or the doctor's confirmation that the running values apply",
        ));
    }
    blocking(state.inner(), move |s| {
        s.set_setting(PROFILE_KEY, &profile)?;
        pulse_core::plan::refresh_ride_workouts(s, &profile)?;
        pulse_core::screening::seed_plan_if_allowed(s, today())?;
        Ok(())
    })
    .await?;
    sync_task::data_changed(&app, "profile");
    Ok(json!({}))
}

// ------------------------------------------------------------------ sport

/// The primary Sport and each Sport's zones.
#[tauri::command(rename_all = "snake_case")]
pub async fn sport_get(state: State<'_, AppState>) -> CmdResult<pulse_core::sport::SportStatus> {
    blocking(state.inner(), |s| Ok(pulse_core::sport::status(s)?)).await
}

/// Sets the primary Sport (`run` or `ride`). With `replace_plan`, plan days after today
/// become the new Sport's base plan (past days stay); a Ride plan without ride zones is
/// refused with `no_ride_zones`.
#[tauri::command(rename_all = "snake_case")]
pub async fn sport_set(
    app: AppHandle,
    state: State<'_, AppState>,
    sport: String,
    replace_plan: Option<bool>,
) -> CmdResult<pulse_core::sport::SportChanged> {
    let sport = store::Sport::parse(&sport)
        .ok_or_else(|| CmdError::invalid(format!("unknown sport {sport:?}")))?;
    let changed = blocking(state.inner(), move |s| {
        Ok(pulse_core::sport::set_primary(
            s,
            sport,
            replace_plan.unwrap_or(false),
            today(),
        )?)
    })
    .await?;
    sync_task::data_changed(&app, "plan");
    Ok(changed)
}

// ------------------------------------------------------------------ UI language

/// The saved UI language (`"th"` or `"en"`), or `null` when none was chosen yet.
#[tauri::command(rename_all = "snake_case")]
pub async fn ui_language_get(state: State<'_, AppState>) -> CmdResult<Option<ai::Lang>> {
    blocking(state.inner(), |s| {
        Ok(match s.setting::<ai::Lang>(ai::UI_LANGUAGE_KEY) {
            Ok(lang) => lang,
            // An unknown stored value counts as "not chosen".
            Err(store::Error::Json(_)) => None,
            Err(e) => return Err(e.into()),
        })
    })
    .await
}

/// Saves the UI language (used by AI replies, the tray and notifications) and relabels the
/// tray through [`tray::EVENT_LANGUAGE`].
#[tauri::command(rename_all = "snake_case")]
pub async fn ui_language_set(
    app: AppHandle,
    state: State<'_, AppState>,
    lang: String,
) -> CmdResult<ai::Lang> {
    let lang = match lang.as_str() {
        "th" => ai::Lang::Th,
        "en" => ai::Lang::En,
        other => return Err(CmdError::invalid(format!("unknown language {other:?}"))),
    };
    blocking(state.inner(), move |s| {
        Ok(s.set_setting(ai::UI_LANGUAGE_KEY, &lang)?)
    })
    .await?;
    app.emit(tray::EVENT_LANGUAGE, lang)?;
    Ok(lang)
}

// ------------------------------------------------------------------ sync

#[tauri::command(rename_all = "snake_case")]
pub async fn sync_now(app: AppHandle) -> CmdResult<Value> {
    Ok(status(sync_task::start(app).await))
}

#[tauri::command(rename_all = "snake_case")]
pub fn sync_status(state: State<'_, AppState>) -> SyncStatus {
    state.sync_status().clone()
}

// ------------------------------------------------------------------ dashboards

#[tauri::command(rename_all = "snake_case")]
pub async fn exercise_dashboard(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> CmdResult<pulse_core::exercise::ExerciseDashboard> {
    let days = days_arg(days, 90);
    blocking(state.inner(), move |s| {
        Ok(pulse_core::exercise::dashboard(s, today(), days)?)
    })
    .await
}

/// Opens the macOS print panel for the window (its PDF menu has "Save as PDF"). WKWebView
/// ignores the page's `window.print()`, so printing has to go through the native webview.
#[tauri::command]
pub fn print_window(window: tauri::WebviewWindow) -> CmdResult<()> {
    window.print().map_err(CmdError::internal)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn doctor_report(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> CmdResult<pulse_core::doctor::DoctorReport> {
    let days = days_arg(days, 90);
    blocking(state.inner(), move |s| {
        Ok(pulse_core::doctor::report(s, today(), days)?)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn recovery(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> CmdResult<recovery::Recovery> {
    let days = days_arg(days, 30);
    blocking(state.inner(), move |s| {
        Ok(recovery::recovery(s, today(), days)?)
    })
    .await
}

// ------------------------------------------------------------------ plan

/// The stored plan as trained today (no strides unless the Screening allows them), with
/// the primary Sport and its zones (the plan page explains a missing Ride plan).
#[tauri::command(rename_all = "snake_case")]
pub async fn plan_get(state: State<'_, AppState>) -> CmdResult<Value> {
    blocking(state.inner(), |s| {
        let plan = pulse_core::screening::training_plan(s, today())?;
        Ok(json!({
            "days": plan.day_views(),
            "workouts": plan.workouts,
            "sport": pulse_core::sport::status(s)?,
        }))
    })
    .await
}

/// Uploads the plan's workouts and puts them on the Garmin calendar. Refused while the
/// latest Screening forbids training.
#[tauri::command(rename_all = "snake_case")]
pub async fn plan_push_garmin(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<sync::PushCounts> {
    let allowed = blocking(state.inner(), |s| {
        Ok(pulse_core::screening::status(s, today())?
            .decision
            .push_allowed)
    })
    .await?;
    if !allowed {
        return Err(CmdError::new(
            "screening_blocks",
            "the latest screening asks to see a doctor before training",
        ));
    }
    let client = state.client().await.ok_or_else(CmdError::not_connected)?;
    let counts = sync::push_plan(&client, &state.store).await?;
    sync_task::data_changed(&app, "plan");
    Ok(counts)
}

// ------------------------------------------------------------------ imports

pub(crate) fn log_import(s: &Store, source: &str, result: &CmdResult<Value>) -> store::Result<()> {
    let (ok, message, counts) = match result {
        Ok(c) => (true, "import ok".to_owned(), c.clone()),
        Err(e) => (false, e.message.clone(), Value::Null),
    };
    s.append_sync_log(&NewSyncLog {
        at: utc_iso(Utc::now()),
        source: source.into(),
        ok,
        message,
        counts,
    })?;
    Ok(())
}

/// Imports an Apple Health `export.zip`, export folder or `export.xml`.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_apple_export(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<Value> {
    let counts = blocking(state.inner(), move |s| {
        let r = pulse_core::apple::export::import(s, Path::new(&path))
            .map_err(CmdError::from)
            .and_then(|c| serde_json::to_value(c).map_err(CmdError::internal));
        log_import(s, pulse_core::source::APPLE, &r)?;
        r
    })
    .await?;
    sync_task::data_changed(&app, "apple");
    Ok(counts)
}

/// Imports a lab-results JSON document.
#[tauri::command(rename_all = "snake_case")]
pub async fn import_labs(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<Value> {
    let counts = blocking(state.inner(), move |s| {
        let r = std::fs::read_to_string(&path)
            .map_err(CmdError::from)
            .and_then(|text| Ok(pulse_core::labs::parse(&text)?))
            .and_then(|doc| Ok(pulse_core::labs::import(s, &doc)?))
            .and_then(|c| serde_json::to_value(c).map_err(CmdError::internal));
        log_import(s, LABS_SOURCE, &r)?;
        r
    })
    .await?;
    sync_task::data_changed(&app, "labs");
    Ok(counts)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn lab_summary(
    state: State<'_, AppState>,
) -> CmdResult<Option<pulse_core::labs::LabSummary>> {
    blocking(state.inner(), |s| Ok(pulse_core::labs::lab_summary(s)?)).await
}

/// Sets (`strength: true/false`) or clears (`null`) the manual "strength the same day" tag
/// of one run in the pace-at-reference-HR card.
#[tauri::command(rename_all = "snake_case")]
pub async fn efficiency_tag_set(
    state: State<'_, AppState>,
    activity_id: String,
    strength: Option<bool>,
) -> CmdResult<()> {
    blocking(state.inner(), move |s| {
        Ok(pulse_core::exercise::set_strength_override(
            s,
            &activity_id,
            strength,
        )?)
    })
    .await
}

// ------------------------------------------------------------------ screening

#[tauri::command(rename_all = "snake_case")]
pub async fn screening_status(
    state: State<'_, AppState>,
) -> CmdResult<pulse_core::screening::Status> {
    blocking(state.inner(), |s| {
        Ok(pulse_core::screening::status(s, today())?)
    })
    .await
}

/// Records submitted Screening answers (`new_symptom` when reached through "report a new
/// symptom"); creates the plan when this is the first Screening that allows one.
#[tauri::command(rename_all = "snake_case")]
pub async fn screening_submit(
    app: AppHandle,
    state: State<'_, AppState>,
    answers: pulse_core::screening::Answers,
    new_symptom: Option<bool>,
) -> CmdResult<pulse_core::screening::Updated> {
    let updated = blocking(state.inner(), move |s| {
        Ok(pulse_core::screening::submit(
            s,
            &answers,
            today(),
            new_symptom.unwrap_or(false),
        )?)
    })
    .await?;
    sync_task::data_changed(&app, "screening");
    Ok(updated)
}

/// Records a doctor's Clearance dated `day` (`YYYY-MM-DD`, not in the future).
#[tauri::command(rename_all = "snake_case")]
pub async fn screening_record_clearance(
    app: AppHandle,
    state: State<'_, AppState>,
    day: String,
) -> CmdResult<pulse_core::screening::Updated> {
    let day = NaiveDate::parse_from_str(&day, "%Y-%m-%d")
        .map_err(|e| CmdError::invalid(format!("clearance date {day:?}: {e}")))?;
    let updated = blocking(state.inner(), move |s| {
        Ok(pulse_core::screening::record_clearance(s, day, today())?)
    })
    .await?;
    sync_task::data_changed(&app, "screening");
    Ok(updated)
}
