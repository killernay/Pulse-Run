//! Optional AI coach for Pulse Run, served through OpenRouter or a user-chosen
//! OpenAI-compatible endpoint ("custom" provider).
//!
//! Deterministic code owns every safety number (HR caps, AF rules, readiness gating, plan
//! values). The model only explains, summarizes, answers wellness questions and *proposes*
//! plan changes; [`proposal::validate`] checks every proposal before the user can confirm it
//! and [`proposal::apply`] checks it again before saving.
//!
//! - [`client`]: chat completions. Every OpenRouter request body carries
//!   `provider.zdr = true`; every body carries a `max_tokens` cap ([`client::chat_body`]).
//! - [`context`]: the minimized [`context::CoachContext`] sent to the model (computed
//!   summaries only; no name, birth date, labs, GPS, activity names or ids).
//! - [`guard`]: code-side refusal and emergency checks that run before any model call.
//! - [`coach`]: weekly review, ask and propose flows, and the custom endpoint's proposal
//!   test.
//! - [`settings`]: AI settings and the model-list cache in `store`.
//! - [`history`]: chat threads, plan-change proposals and every weekly review in `store`;
//!   the chat history sent to the model is rebuilt from it ([`history::model_history`]).
//! - [`keyfile`]: each provider's key in its own mode-0600 file in the app data dir.
//! - [`lab_report`]: lab values from a check-up report's header-stripped text (structured
//!   output); the only flow that sends lab results, and only after the user sees the text.

pub mod client;
pub mod coach;
pub mod context;
pub mod guard;
pub mod history;
pub mod keyfile;
pub mod lab_report;
pub mod models;
pub mod prompts;
pub mod proposal;
pub mod settings;

pub use client::{AiClient, Provider};

/// Settings key holding the UI language (`"th"` or `"en"`).
pub const UI_LANGUAGE_KEY: &str = "ui_language";

/// Language of model replies and the fixed safety messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Th,
    En,
}

impl Lang {
    /// `"en"` → English; anything else (including unset or malformed) → Thai.
    pub fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("en") {
            Lang::En
        } else {
            Lang::Th
        }
    }

    /// Reads [`UI_LANGUAGE_KEY`] (default Thai).
    pub fn load(store: &store::Store) -> Self {
        match store.setting::<String>(UI_LANGUAGE_KEY) {
            Ok(Some(s)) => Self::parse(&s),
            _ => Lang::Th,
        }
    }

    /// The language of what the user typed: any Thai letter → Thai, otherwise any Latin
    /// letter → English, otherwise (numbers, emoji, empty) `fallback` (the UI language).
    /// Chat replies follow the user's language, not the UI setting.
    pub fn of_text(text: &str, fallback: Lang) -> Self {
        if text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)) {
            Lang::Th
        } else if text.chars().any(|c| c.is_ascii_alphabetic()) {
            Lang::En
        } else {
            fallback
        }
    }
}

#[cfg(test)]
mod lang_tests {
    use super::Lang;

    #[test]
    fn reply_language_follows_the_question() {
        assert_eq!(Lang::of_text("วันนี้ควรวิ่งอะไร", Lang::En), Lang::Th);
        assert_eq!(Lang::of_text("วันนี้ HR 128 ได้ไหม", Lang::En), Lang::Th);
        assert_eq!(
            Lang::of_text("What should I run today?", Lang::Th),
            Lang::En
        );
        assert_eq!(Lang::of_text("128?", Lang::Th), Lang::Th);
        assert_eq!(Lang::of_text("128?", Lang::En), Lang::En);
    }
}

/// Errors returned by the AI crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The request never got an HTTP answer (offline, DNS, TLS, timeout).
    #[error("network: {0}")]
    Network(#[from] reqwest::Error),
    /// The endpoint rejected the API key (HTTP 401).
    #[error("the API key was rejected")]
    Unauthorized,
    /// Not enough OpenRouter credits (HTTP 402).
    #[error("OpenRouter: insufficient credits")]
    Credits,
    /// HTTP 429.
    #[error("rate limit")]
    RateLimited,
    /// Any other error answer.
    #[error("AI API error {status}: {message}")]
    Api { status: u16, message: String },
    /// The model has no Zero Data Retention endpoint that supports this request.
    #[error("OpenRouter: no compatible endpoint: {0}")]
    NoEndpoint(String),
    /// The model answered something the app cannot use (no text, invalid JSON, cut off).
    #[error("unusable model output: {0}")]
    BadOutput(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store: {0}")]
    Store(#[from] store::Error),
    #[error("{0}")]
    Core(#[from] pulse_core::Error),
    #[error("key file: {0}")]
    KeyFile(String),
    /// A plan proposal failed validation; nothing was saved.
    #[error("proposal rejected: {}", .0.iter().map(|v| v.code).collect::<Vec<_>>().join(", "))]
    Rejected(Vec<proposal::Violation>),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
