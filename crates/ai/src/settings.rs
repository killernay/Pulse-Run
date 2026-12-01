//! AI settings and caches, kept in the `settings` table. API keys are not here; they live
//! in their own mode-0600 files ([`crate::keyfile`]).

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::client::{BASE_URL, Provider, custom_base_url};
use crate::coach::WeeklyReview;
use crate::models::{DEFAULT_MODEL, ModelInfo};
use crate::{Error, Result};

pub const SETTINGS_KEY: &str = "ai_settings";
pub const WEEKLY_REVIEW_KEY: &str = "ai_weekly_review";
pub const MODELS_KEY: &str = "ai_models_cache";
/// How long the model list is reused before it is fetched again.
pub const MODELS_MAX_AGE: TimeDelta = TimeDelta::hours(24);
/// Longest custom model id accepted.
pub const CUSTOM_MODEL_MAX: usize = 200;

/// User choices for the coach. AI calls need the active provider's key **and** `consent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// The one provider in use; both providers' keys stay stored when switching.
    pub provider: Provider,
    /// OpenRouter model id.
    pub model: String,
    /// Custom endpoint root (normalized by [`custom_base_url`]); empty until set.
    pub custom_base_url: String,
    /// Custom endpoint model id; empty until set.
    pub custom_model: String,
    /// Last custom connection test: did the endpoint return a plan proposal that passed
    /// [`crate::proposal::validate`]? `None` = not tested since the URL or model changed.
    pub proposals_supported: Option<bool>,
    /// Send the generic condition flags (`af`, `beta_blocker`, `anticoagulant`).
    pub share_conditions: bool,
    /// The user accepted the first-use explanation of what is sent, and where.
    pub consent: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: Provider::OpenRouter,
            model: DEFAULT_MODEL.to_owned(),
            custom_base_url: String::new(),
            custom_model: String::new(),
            proposals_supported: None,
            share_conditions: false,
            consent: false,
        }
    }
}

/// A custom model id: empty (not chosen yet) or up to [`CUSTOM_MODEL_MAX`] printable ASCII
/// characters without spaces (e.g. `gpt-4.1-mini`, `models/gemini-2.5-flash`).
pub fn valid_custom_model(m: &str) -> bool {
    m.len() <= CUSTOM_MODEL_MAX && m.chars().all(|c| c.is_ascii_graphic())
}

impl AiSettings {
    /// Stored settings; missing or malformed → defaults.
    pub fn load(store: &Store) -> Result<Self> {
        Ok(match store.setting::<Self>(SETTINGS_KEY) {
            Ok(s) => s.unwrap_or_default(),
            Err(store::Error::Json(_)) => Self::default(),
            Err(e) => return Err(e.into()),
        })
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        Ok(store.set_setting(SETTINGS_KEY, self)?)
    }

    /// The model the active provider uses.
    pub fn active_model(&self) -> &str {
        match self.provider {
            Provider::OpenRouter => &self.model,
            Provider::Custom => &self.custom_model,
        }
    }

    /// The custom endpoint has a URL and a model (its key is checked separately).
    pub fn custom_ready(&self) -> bool {
        !self.custom_base_url.is_empty() && !self.custom_model.is_empty()
    }

    /// The host summary data goes to, `None` while the custom URL is not set.
    pub fn destination_host(&self) -> Option<String> {
        let base = match self.provider {
            Provider::OpenRouter => BASE_URL,
            Provider::Custom => &self.custom_base_url,
        };
        reqwest::Url::parse(base)
            .ok()?
            .host_str()
            .map(str::to_owned)
    }

    /// "Ask for a plan change" is available: always on OpenRouter; on a custom endpoint
    /// only after its connection test returned a valid proposal.
    pub fn proposals_enabled(&self) -> bool {
        match self.provider {
            Provider::OpenRouter => true,
            Provider::Custom => self.proposals_supported == Some(true),
        }
    }

    /// The settings after the user's edit `next` (whose `proposals_supported` is ignored).
    /// The custom URL is validated and normalized. A new custom URL or model clears the
    /// proposal test result, and a new destination host (provider switch or another custom
    /// host) clears consent, since consent names the host.
    pub fn edited(&self, mut next: AiSettings) -> Result<AiSettings> {
        next.custom_base_url = match next.custom_base_url.trim() {
            "" => String::new(),
            url => custom_base_url(url)?,
        };
        next.custom_model = next.custom_model.trim().to_owned();
        if !valid_custom_model(&next.custom_model) {
            return Err(Error::Invalid(format!(
                "custom model id: {:?}",
                next.custom_model
            )));
        }
        next.proposals_supported = if next.custom_base_url == self.custom_base_url
            && next.custom_model == self.custom_model
        {
            self.proposals_supported
        } else {
            None
        };
        if next.destination_host() != self.destination_host() {
            next.consent = false;
        }
        Ok(next)
    }

    /// Stores the result of a custom connection test made with `base_url` and `model`.
    /// Ignored (returns false) when the settings changed while the test ran.
    pub fn record_proposal_test(&mut self, base_url: &str, model: &str, supported: bool) -> bool {
        if self.custom_base_url != base_url || self.custom_model != model {
            return false;
        }
        self.proposals_supported = Some(supported);
        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedReview {
    date: String,
    #[serde(default)]
    provider: Provider,
    model: String,
    share_conditions: bool,
    #[serde(default)]
    lang: crate::Lang,
    review: WeeklyReview,
}

/// Today's review if one was generated with the same provider, model, sharing and language.
pub fn cached_review(
    store: &Store,
    today: NaiveDate,
    s: &AiSettings,
    lang: crate::Lang,
) -> Result<Option<WeeklyReview>> {
    let Ok(Some(c)) = store.setting::<CachedReview>(WEEKLY_REVIEW_KEY) else {
        return Ok(None);
    };
    let hit = c.date == today.format("%Y-%m-%d").to_string()
        && c.provider == s.provider
        && c.model == s.active_model()
        && c.share_conditions == s.share_conditions
        && c.lang == lang;
    Ok(hit.then_some(WeeklyReview {
        cached: true,
        ..c.review
    }))
}

pub fn store_review(
    store: &Store,
    today: NaiveDate,
    s: &AiSettings,
    lang: crate::Lang,
    review: &WeeklyReview,
) -> Result<()> {
    Ok(store.set_setting(
        WEEKLY_REVIEW_KEY,
        &CachedReview {
            date: today.format("%Y-%m-%d").to_string(),
            provider: s.provider,
            model: s.active_model().to_owned(),
            share_conditions: s.share_conditions,
            lang,
            review: review.clone(),
        },
    )?)
}

/// The cached model list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelsCache {
    pub fetched_at: DateTime<Utc>,
    pub models: Vec<ModelInfo>,
}

impl ModelsCache {
    pub fn load(store: &Store) -> Option<Self> {
        store.setting::<Self>(MODELS_KEY).ok().flatten()
    }

    pub fn is_fresh(&self, now: DateTime<Utc>) -> bool {
        now - self.fetched_at < MODELS_MAX_AGE
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        Ok(store.set_setting(MODELS_KEY, self)?)
    }
}

/// Drops every AI cache (used when the key is cleared).
pub fn clear_caches(store: &Store) -> Result<()> {
    store.delete_setting(WEEKLY_REVIEW_KEY)?;
    Ok(())
}
