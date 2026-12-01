//! Shared app state.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Utc};
use garmin::{Auth, Client, MfaChallenge, Tokens};
use serde::Serialize;
use store::Store;
use tauri::Wry;
use tauri::menu::MenuItem;

/// Garmin sign-in state. Never held across a network call.
#[derive(Default)]
pub struct Garmin {
    pub client: Option<Arc<Client>>,
    /// Between `garmin_login` answering `mfa_required` and a successful `garmin_complete_mfa`.
    pub pending_mfa: Option<MfaChallenge>,
}

/// The last sync attempt as a code plus parameters; the UI words it in its own language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SyncMessage {
    Running,
    Ok {
        metrics: usize,
        activities: usize,
        sleep_nights: usize,
        skipped: usize,
    },
    SessionDead,
    RateLimited,
    Blocked,
    Network,
    NotConnected,
    /// Any other failure; `detail` is the (English) error text.
    Failed {
        detail: String,
    },
}

/// Payload of `sync_status` and the `sync://status` event.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncStatus {
    pub running: bool,
    /// UTC ISO time of the last successful sync.
    pub last_ok: Option<String>,
    /// UTC ISO time the last attempt finished.
    pub last_run: Option<String>,
    /// What the last attempt did (or is doing).
    pub message: Option<SyncMessage>,
    /// UTC ISO time of the next scheduled sync.
    pub next_run: Option<String>,
}

pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    /// `garmin_tokens.json` in the app data dir (mode 0600).
    pub tokens_path: PathBuf,
    pub auth: Auth,
    pub garmin: tokio::sync::Mutex<Garmin>,
    pub sync: Mutex<SyncStatus>,
    /// When the scheduler runs next (see [`crate::sync_task`]).
    pub next_sync: Mutex<DateTime<Utc>>,
    /// The tray's readiness line, updated after each sync.
    pub tray_readiness: Mutex<Option<MenuItem<Wry>>>,
    /// OpenRouter key from `ai_key_path`: `None` until first needed, then `Some(None)`
    /// (no key) or `Some(Some(key))`.
    pub ai_key: Mutex<Option<Option<String>>>,
    /// `openrouter_key` in the app data dir (mode 0600).
    pub ai_key_path: PathBuf,
    pub ai_http: ai::client::HttpClient,
}

impl AppState {
    pub fn store(&self) -> MutexGuard<'_, Store> {
        sync::lock(&self.store)
    }

    pub fn sync_status(&self) -> MutexGuard<'_, SyncStatus> {
        self.sync.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ai_key(&self) -> MutexGuard<'_, Option<Option<String>>> {
        self.ai_key.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn client(&self) -> Option<Arc<Client>> {
        self.garmin.lock().await.client.clone()
    }

    /// Current tokens (empty when disconnected).
    pub async fn tokens(&self) -> Tokens {
        match self.client().await {
            Some(c) => c.tokens().await,
            None => Tokens::default(),
        }
    }

    /// Saves `tokens` and replaces the client with one using them.
    pub async fn connect(&self, tokens: Tokens) -> garmin::Result<()> {
        tokens.save(&self.tokens_path)?;
        let client = client_for(tokens, &self.tokens_path);
        let mut g = self.garmin.lock().await;
        g.client = Some(client);
        g.pending_mfa = None;
        Ok(())
    }
}

/// A client that persists refreshed tokens to `path`.
pub fn client_for(tokens: Tokens, path: &Path) -> Arc<Client> {
    let path = path.to_path_buf();
    Arc::new(Client::new(tokens, move |t| {
        if let Err(e) = t.save(&path) {
            eprintln!("pulse-run: saving refreshed Garmin tokens failed: {e}");
        }
    }))
}

/// `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc_iso(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
