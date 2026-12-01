//! Optional AI coach commands (OpenRouter or a custom OpenAI-compatible endpoint). The app
//! works fully without them: every AI command rejects with `ai_not_configured` (no key, or
//! no custom URL/model) or `ai_no_consent` until the user has set up the chosen provider and
//! accepted the consent screen in Settings.
//!
//! Safety numbers stay in code: answers only explain, proposals are validated by
//! [`ai::proposal`] before the user can confirm them and again before saving, and applying
//! a proposal never pushes to Garmin (the UI offers `plan_push_garmin`).

use std::path::PathBuf;

use ai::client::{ChatRequest, KeyInfo, Message, TokenUsage};
use ai::coach::{self, Answer, ProposalOutcome, WeeklyReview};
use ai::models::{DEFAULT_MODEL, ModelInfo, from_zdr_endpoints};
use ai::proposal::DayDiff;
use ai::settings::{self, AiSettings, ModelsCache};
use ai::{AiClient, Lang, Provider, context, keyfile};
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
/// Longest custom API key accepted.
const CUSTOM_KEY_MAX: usize = 500;

#[derive(Debug, Serialize)]
pub struct AiSettingsView {
    /// The active provider has everything it needs: its key (and, for a custom endpoint,
    /// a URL and a model).
    configured: bool,
    provider: Provider,
    /// OpenRouter model.
    model: String,
    custom_base_url: String,
    custom_model: String,
    /// Result of the last custom connection test (`null` = not tested since URL/model
    /// changed); "ask for a plan change" needs `true` on a custom endpoint.
    proposals_supported: Option<bool>,
    /// An OpenRouter key is stored.
    openrouter_key: bool,
    /// A custom endpoint key is stored.
    custom_key: bool,
    share_conditions: bool,
    consent: bool,
}

/// The cached OpenRouter key (read once per session, on first use). The first read moves a
/// key left in the Keychain by older versions into the key file.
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

/// `custom_ai_key`, next to the OpenRouter key file.
fn custom_key_path(state: &AppState) -> PathBuf {
    state.ai_key_path.with_file_name(keyfile::CUSTOM_KEY_FILE)
}

async fn custom_key(state: &AppState) -> CmdResult<Option<String>> {
    let path = custom_key_path(state);
    Ok(
        tauri::async_runtime::spawn_blocking(move || keyfile::load(&path))
            .await
            .map_err(CmdError::internal)??,
    )
}

async fn openrouter_client(state: &AppState) -> CmdResult<AiClient> {
    let key = stored_key(state)
        .await?
        .ok_or_else(|| CmdError::new("ai_not_configured", "no OpenRouter key stored"))?;
    Ok(AiClient::openrouter(state.ai_http.clone(), key))
}

/// A client for the custom endpoint (needs its URL and key, not its model).
async fn custom_client(state: &AppState, s: &AiSettings) -> CmdResult<AiClient> {
    if s.custom_base_url.is_empty() {
        return Err(CmdError::new("ai_not_configured", "no custom AI URL set"));
    }
    let key = custom_key(state)
        .await?
        .ok_or_else(|| CmdError::new("ai_not_configured", "no custom AI key stored"))?;
    Ok(AiClient::custom(
        state.ai_http.clone(),
        &s.custom_base_url,
        key,
    ))
}

/// The active provider's client.
async fn client(state: &AppState, s: &AiSettings) -> CmdResult<AiClient> {
    match s.provider {
        Provider::OpenRouter => openrouter_client(state).await,
        Provider::Custom if s.custom_model.is_empty() => Err(CmdError::new(
            "ai_not_configured",
            "no custom AI model set",
        )),
        Provider::Custom => custom_client(state, s).await,
    }
}

/// Settings and UI language, for any AI call that sends data.
pub(crate) async fn ready(state: &AppState) -> CmdResult<(AiClient, AiSettings, Lang)> {
    let (s, lang) = blocking(state, |st| Ok((AiSettings::load(st)?, Lang::load(st)))).await?;
    let client = client(state, &s).await?;
    if !s.consent {
        return Err(CmdError::new("ai_no_consent", "AI coach consent not given"));
    }
    Ok((client, s, lang))
}

async fn view(state: &AppState) -> CmdResult<AiSettingsView> {
    let s = blocking(state, |st| Ok(AiSettings::load(st)?)).await?;
    let openrouter_key = stored_key(state).await?.is_some();
    let custom_key = custom_key(state).await?.is_some();
    Ok(AiSettingsView {
        configured: match s.provider {
            Provider::OpenRouter => openrouter_key,
            Provider::Custom => custom_key && s.custom_ready(),
        },
        provider: s.provider,
        model: s.model,
        custom_base_url: s.custom_base_url,
        custom_model: s.custom_model,
        proposals_supported: s.proposals_supported,
        openrouter_key,
        custom_key,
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

/// Saves the user's choices. A new custom URL or model clears the proposal test result;
/// a new destination host clears consent (see [`AiSettings::edited`]).
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_settings_set(
    state: State<'_, AppState>,
    provider: Provider,
    model: String,
    custom_base_url: String,
    custom_model: String,
    share_conditions: bool,
    consent: bool,
) -> CmdResult<AiSettingsView> {
    let model = model.trim().to_owned();
    if !valid_model_id(&model) {
        return Err(CmdError::invalid(format!("model id: {model:?}")));
    }
    blocking(state.inner(), move |st| {
        let next = AiSettings::load(st)?.edited(AiSettings {
            provider,
            model,
            custom_base_url,
            custom_model,
            proposals_supported: None,
            share_conditions,
            consent,
        })?;
        Ok(next.save(st)?)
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
    let info = AiClient::openrouter(state.ai_http.clone(), key.clone())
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

/// Deletes the OpenRouter key file and drops the cached weekly review.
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
    /// OpenRouter key details (`None` for a custom endpoint).
    key: Option<KeyInfo>,
    model: String,
    cost_usd: Option<f64>,
    /// Token counts of the test (custom endpoint only).
    tokens: Option<TokenUsage>,
    /// Custom endpoint: the test's plan proposal passed validation (`None` for OpenRouter).
    proposals_supported: Option<bool>,
}

/// Stores a custom connection test result, unless the URL or model changed meanwhile.
async fn record_proposal_test(
    state: &AppState,
    base: String,
    model: String,
    supported: bool,
) -> CmdResult<()> {
    blocking(state, move |st| {
        let mut s = AiSettings::load(st)?;
        if s.record_proposal_test(&base, &model, supported) {
            s.save(st)?;
        }
        Ok(())
    })
    .await
}

/// Settings "test" button. OpenRouter: validates the key and sends one tiny ZDR request
/// (no health data) to the selected model. Custom endpoint: one plan-proposal request with
/// made-up data; whether its answer passes validation decides if "ask for a plan change"
/// is available (stored as `proposals_supported`).
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_test(state: State<'_, AppState>) -> CmdResult<TestResult> {
    let s = blocking(state.inner(), |st| Ok(AiSettings::load(st)?)).await?;
    let client = client(state.inner(), &s).await?;
    if s.provider == Provider::Custom {
        let base = s.custom_base_url.clone();
        let model = s.custom_model.clone();
        return match coach::test_proposals(&client, &model).await {
            Ok(t) => {
                record_proposal_test(state.inner(), base, model, t.supported).await?;
                Ok(TestResult {
                    key: None,
                    model: t.model,
                    cost_usd: None,
                    tokens: t.tokens,
                    proposals_supported: Some(t.supported),
                })
            }
            // The endpoint answered but refused the request (e.g. both JSON modes).
            Err(e @ (ai::Error::Api { .. } | ai::Error::NoEndpoint(_))) => {
                record_proposal_test(state.inner(), base, model, false).await?;
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        };
    }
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
        key: Some(key),
        model: out.model,
        cost_usd: out.cost_usd,
        tokens: None,
        proposals_supported: None,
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

/// ZDR-compatible OpenRouter chat models (cached 24 h). The list is public, so no key is
/// needed.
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

/// This week's review; cached per day (same provider, model, sharing and language) unless
/// `force`. With `cached_only` it answers today's cached review or `null` and never calls
/// the model, so the Today page can show an existing review at no cost.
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
    let review = coach::weekly_review(&client, s.active_model(), &ctx, lang).await?;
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
        s.active_model(),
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
    if !s.proposals_enabled() {
        return Err(CmdError::new(
            "ai_proposals_unsupported",
            "this AI endpoint did not pass the plan-proposal test",
        ));
    }
    let lang = Lang::of_text(&request_text, ui_lang);
    let day = today();
    let share = s.share_conditions;
    let (ctx, plan) = blocking(state.inner(), move |st| {
        Ok((context::build(st, day, share)?, Plan::load(st)?))
    })
    .await?;
    Ok(coach::propose(
        &client,
        s.active_model(),
        &ctx,
        &plan,
        day,
        &request_text,
        lang,
    )
    .await?)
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

/// Checks the custom endpoint key's shape and stores it in `custom_ai_key` (mode 0600).
/// It is checked against the endpoint by the connection test.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_set_custom_key(
    state: State<'_, AppState>,
    key: String,
) -> CmdResult<AiSettingsView> {
    let key = key.trim().to_owned();
    if key.is_empty() || key.len() > CUSTOM_KEY_MAX || !key.chars().all(|c| c.is_ascii_graphic())
    {
        return Err(CmdError::invalid("that does not look like an API key"));
    }
    let path = custom_key_path(state.inner());
    tauri::async_runtime::spawn_blocking(move || keyfile::save(&path, &key))
        .await
        .map_err(CmdError::internal)??;
    view(state.inner()).await
}

/// Deletes the custom endpoint key file and drops the cached weekly review.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_clear_custom_key(state: State<'_, AppState>) -> CmdResult<AiSettingsView> {
    let path = custom_key_path(state.inner());
    tauri::async_runtime::spawn_blocking(move || keyfile::delete(&path))
        .await
        .map_err(CmdError::internal)??;
    blocking(state.inner(), |st| Ok(settings::clear_caches(st)?)).await?;
    view(state.inner()).await
}

/// The custom endpoint's model ids (`GET {base}/models`), for the model picker. When this
/// fails the UI lets the user type a model id.
#[tauri::command(rename_all = "snake_case")]
pub async fn ai_custom_models(state: State<'_, AppState>) -> CmdResult<Vec<String>> {
    let s = blocking(state.inner(), |st| Ok(AiSettings::load(st)?)).await?;
    Ok(custom_client(state.inner(), &s).await?.model_ids().await?)
}
