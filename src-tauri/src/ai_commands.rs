//! Optional AI coach commands (OpenRouter). The app works fully without them: every AI
//! command rejects with `ai_not_configured` (no key) or `ai_no_consent` until the user has
//! stored a key and accepted the consent screen in Settings.
//!
//! Safety numbers stay in code: answers only explain, proposals are validated by
//! [`ai::proposal`] before the user can confirm them and again before saving, and applying
//! a proposal never pushes to Garmin (the UI offers `plan_push_garmin`).

use ai::client::{ChatRequest, KeyInfo, Message};
use ai::coach::{self, Answer, ProposalOutcome, WeeklyReview};
use ai::models::{DEFAULT_MODEL, ModelInfo, from_zdr_endpoints};
use ai::proposal::DayDiff;
use ai::settings::{self, AiSettings, ModelsCache};
use ai::{Lang, OpenRouter, context, keyfile};
use chrono::Utc;
use pulse_core::plan::Plan;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, State};

use crate::commands::{blocking, today};
use crate::error::{CmdError, CmdResult};
use crate::state::AppState;
use crate::sync_task;

/// Output cap of the settings-page connection test.
const TEST_MAX_TOKENS: u32 = 16;
const MODEL_ID_MAX: usize = 120;

#[derive(Debug, Serialize)]
pub struct AiSettingsView {
    /// An OpenRouter key is stored.
    configured: bool,
    model: String,
    share_conditions: bool,
    consent: bool,
}

/// The cached key (read once per session, on first use). The first read moves a key left in
/// the Keychain by older versions into the key file.
async fn stored_key(state: &AppState) -> CmdResult<Option<String>> {
    if let Some(k) = state.ai_key().clone() {
        return Ok(k);
    }
    let path = state.ai_key_path.clone();
    let k = tauri::async_runtime::spawn_blocking(move || keyfile::migrate_from_keychain(&path))
        .await
        .map_err(CmdError::internal)??;
    *state.ai_key() = Some(k.clone());
    Ok(k)
}

async fn client(state: &AppState) -> CmdResult<OpenRouter> {
    let key = stored_key(state)
        .await?
        .ok_or_else(|| CmdError::new("ai_not_configured", "no OpenRouter key stored"))?;
    Ok(OpenRouter::new(state.ai_http.clone(), key))
}

/// Settings and UI language, for any AI call that sends data.
async fn ready(state: &AppState) -> CmdResult<(OpenRouter, AiSettings, Lang)> {
    let (s, lang) = blocking(state, |st| Ok((AiSettings::load(st)?, Lang::load(st)))).await?;
    let client = client(state).await?;
    if !s.consent {
        return Err(CmdError::new("ai_no_consent", "AI coach consent not given"));
    }
    Ok((client, s, lang))
}

async fn view(state: &AppState) -> CmdResult<AiSettingsView> {
    let s = blocking(state, |st| Ok(AiSettings::load(st)?)).await?;
    Ok(AiSettingsView {
        configured: stored_key(state).await?.is_some(),
        model: s.model,
        share_conditions: s.share_conditions,
        consent: s.consent,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ai_settings_get(state: State<'_, AppState>) -> CmdResult<AiSettingsView> {
    view(state.inner()).await
}

fn valid_model_id(m: &str) -> bool {
    !m.is_empty()
        && m.len() <= MODEL_ID_MAX
        && m.contains('/')
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | ':'))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ai_settings_set(
    state: State<'_, AppState>,
    model: String,
    share_conditions: bool,
    consent: bool,
) -> CmdResult<AiSettingsView> {
    let model = model.trim().to_owned();
    if !valid_model_id(&model) {
        return Err(CmdError::invalid(format!("model id: {model:?}")));
    }
    blocking(state.inner(), move |st| {
        Ok(AiSettings {
            model,
            share_conditions,
            consent,
        }
        .save(st)?)
    })
    .await?;
    view(state.inner()).await
}

/// Checks the key with OpenRouter (`GET /key`), then stores it in the key file.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_set_key(state: State<'_, AppState>, key: String) -> CmdResult<KeyInfo> {
    let key = key.trim().to_owned();
    if key.len() < 20 || key.len() > 300 || !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(CmdError::invalid(
            "that does not look like an OpenRouter API key",
        ));
    }
    let info = OpenRouter::new(state.ai_http.clone(), key.clone())
        .key_info()
        .await?;
    let saved = key.clone();
    let path = state.ai_key_path.clone();
    tauri::async_runtime::spawn_blocking(move || keyfile::save(&path, &saved))
        .await
        .map_err(CmdError::internal)??;
    *state.ai_key() = Some(Some(key));
    Ok(info)
}

/// Deletes the key file and drops the cached weekly review.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_clear_key(state: State<'_, AppState>) -> CmdResult<Value> {
    let path = state.ai_key_path.clone();
    tauri::async_runtime::spawn_blocking(move || keyfile::delete(&path))
        .await
        .map_err(CmdError::internal)??;
    *state.ai_key() = Some(None);
    blocking(state.inner(), |st| Ok(settings::clear_caches(st)?)).await?;
    Ok(json!({}))
}

#[derive(Debug, Serialize)]
pub struct TestResult {
    key: KeyInfo,
    model: String,
    cost_usd: Option<f64>,
}

/// Settings "test" button: validates the key and sends one tiny ZDR request (no health
/// data) to the selected model.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_test(state: State<'_, AppState>) -> CmdResult<TestResult> {
    let client = client(state.inner()).await?;
    let s = blocking(state.inner(), |st| Ok(AiSettings::load(st)?)).await?;
    let key = client.key_info().await?;
    let out = client
        .chat(&ChatRequest {
            model: s.model,
            messages: vec![Message::user("Reply with the single word OK.")],
            max_tokens: TEST_MAX_TOKENS,
            schema: None,
        })
        .await?;
    Ok(TestResult {
        key,
        model: out.model,
        cost_usd: out.cost_usd,
    })
}

#[derive(Debug, Serialize)]
pub struct ModelList {
    models: Vec<ModelInfo>,
    default_model: &'static str,
    fetched_at: String,
    /// The list could not be refreshed; this is an older copy.
    stale: bool,
}

fn model_list(c: ModelsCache, stale: bool) -> ModelList {
    ModelList {
        models: c.models,
        default_model: DEFAULT_MODEL,
        fetched_at: c.fetched_at.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        stale,
    }
}

/// ZDR-compatible chat models (cached 24 h). The list is public, so no key is needed.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_models(state: State<'_, AppState>, force: Option<bool>) -> CmdResult<ModelList> {
    let cached = blocking(state.inner(), |st| Ok(ModelsCache::load(st))).await?;
    if let Some(c) = &cached
        && !force.unwrap_or(false)
        && c.is_fresh(Utc::now())
    {
        return Ok(model_list(c.clone(), false));
    }
    let fetched = ai::client::zdr_endpoints(&state.ai_http, ai::client::BASE_URL, None).await;
    match (fetched, cached) {
        (Ok(v), _) => {
            let fresh = ModelsCache {
                fetched_at: Utc::now(),
                models: from_zdr_endpoints(&v),
            };
            let saved = fresh.clone();
            blocking(state.inner(), move |st| Ok(saved.save(st)?)).await?;
            Ok(model_list(fresh, false))
        }
        (Err(_), Some(old)) => Ok(model_list(old, true)),
        (Err(e), None) => Err(e.into()),
    }
}

/// This week's review; cached per day (same model, sharing and language) unless `force`.
/// With `cached_only` it answers today's cached review or `null` and never calls the model,
/// so the Today page can show an existing review at no cost.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_weekly_review(
    state: State<'_, AppState>,
    force: Option<bool>,
    cached_only: Option<bool>,
) -> CmdResult<Option<WeeklyReview>> {
    let (client, s, lang) = ready(state.inner()).await?;
    let day = today();
    let share = s.share_conditions;
    let cached_only = cached_only.unwrap_or(false);
    let s2 = s.clone();
    let (cached, ctx) = blocking(state.inner(), move |st| {
        let cached = if force.unwrap_or(false) && !cached_only {
            None
        } else {
            settings::cached_review(st, day, &s2, lang)?
        };
        let ctx = match cached {
            None if !cached_only => Some(context::build(st, day, share)?),
            _ => None,
        };
        Ok((cached, ctx))
    })
    .await?;
    if cached.is_some() || cached_only {
        return Ok(cached);
    }
    let ctx = ctx.ok_or_else(|| CmdError::internal("missing context"))?;
    let review = coach::weekly_review(&client, &s.model, &ctx, lang).await?;
    let saved = review.clone();
    blocking(state.inner(), move |st| {
        Ok(settings::store_review(st, day, &s, lang, &saved)?)
    })
    .await?;
    Ok(Some(review))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ai_ask(
    state: State<'_, AppState>,
    question: String,
    history: Option<Vec<Message>>,
) -> CmdResult<Answer> {
    // Emergency and medical questions get the fixed answer even before setup checks.
    // Replies follow the language the user typed in; the UI language is only the fallback.
    let ui_lang = blocking(state.inner(), |st| Ok(Lang::load(st))).await?;
    let lang = Lang::of_text(&question, ui_lang);
    if let Some(a) = coach::guard_answer(&question, lang) {
        return Ok(a);
    }
    let (client, s, _) = ready(state.inner()).await?;
    let day = today();
    let share = s.share_conditions;
    let ctx = blocking(state.inner(), move |st| Ok(context::build(st, day, share)?)).await?;
    Ok(coach::ask(
        &client,
        &s.model,
        &ctx,
        &question,
        &history.unwrap_or_default(),
        lang,
    )
    .await?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ai_propose_plan_change(
    state: State<'_, AppState>,
    request_text: String,
) -> CmdResult<ProposalOutcome> {
    let (client, s, ui_lang) = ready(state.inner()).await?;
    let lang = Lang::of_text(&request_text, ui_lang);
    let day = today();
    let share = s.share_conditions;
    let (ctx, plan) = blocking(state.inner(), move |st| {
        Ok((context::build(st, day, share)?, Plan::load(st)?))
    })
    .await?;
    Ok(coach::propose(&client, &s.model, &ctx, &plan, day, &request_text, lang).await?)
}

/// Re-validates and saves a confirmed proposal; answers the per-day diff. Does not push to
/// Garmin.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_apply_proposal(
    app: AppHandle,
    state: State<'_, AppState>,
    proposal: Value,
) -> CmdResult<Vec<DayDiff>> {
    let diff = blocking(state.inner(), move |st| {
        Ok(ai::proposal::apply(st, &proposal, today())?)
    })
    .await?;
    sync_task::data_changed(&app, "plan");
    Ok(diff)
}
