//! AI settings and caches, kept in the `settings` table. The API key is not here; it lives
//! in its own mode-0600 file ([`crate::keyfile`]).

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use store::Store;

use crate::Result;
use crate::coach::WeeklyReview;
use crate::models::{DEFAULT_MODEL, ModelInfo};

pub const SETTINGS_KEY: &str = "ai_settings";
pub const WEEKLY_REVIEW_KEY: &str = "ai_weekly_review";
pub const MODELS_KEY: &str = "ai_models_cache";
/// How long the model list is reused before it is fetched again.
pub const MODELS_MAX_AGE: TimeDelta = TimeDelta::hours(24);

/// User choices for the coach. AI calls need a stored key **and** `consent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub model: String,
    /// Send the generic condition flags (`af`, `beta_blocker`, `anticoagulant`).
    pub share_conditions: bool,
    /// The user accepted the first-use explanation of what is sent.
    pub consent: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_owned(),
            share_conditions: false,
            consent: false,
        }
    }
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedReview {
    date: String,
    model: String,
    share_conditions: bool,
    #[serde(default)]
    lang: crate::Lang,
    review: WeeklyReview,
}

/// Today's review if one was generated with the same model, sharing and language.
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
        && c.model == s.model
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
            model: s.model.clone(),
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
