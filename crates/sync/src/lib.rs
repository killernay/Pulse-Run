//! Garmin Connect → local store sync for Pulse Run.
//!
//! * [`map`] turns raw Garmin JSON into store rows (pure, unit-tested against recorded
//!   shapes in `tests/fixtures`).
//! * [`SyncEngine`] runs an incremental or backfill sync with a [`garmin::Client`] into a
//!   [`store::Store`] behind a `Mutex`, and records the attempt in `sync_log`.
//! * [`push_plan`] makes the Garmin workout calendar match the stored training plan by
//!   executing [`pulse_core::plan::plan_sync_diff`].
//!
//! Nothing here depends on Tauri; the app crate only schedules these calls.

mod engine;
pub mod map;
mod plan_push;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use engine::{LOG_SOURCE, Mode, SyncConfig, SyncCounts, SyncEngine};
pub use plan_push::{PushCounts, push_plan};

/// Errors that stop a sync or a plan push.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Garmin(#[from] garmin::Error),
    #[error("store: {0}")]
    Store(#[from] store::Error),
    #[error(transparent)]
    Core(#[from] pulse_core::Error),
    /// The tokens hold neither a sign-in nor a Personal API key.
    #[error("Garmin is not connected")]
    NotConnected,
    /// The operation needs a Garmin sign-in; a Personal API key is read-only.
    #[error("{0} needs a Garmin sign-in (a Personal API key is read-only)")]
    NeedsLogin(&'static str),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Locks the store, recovering from a poisoned lock (the store has no invariants a panic
/// elsewhere could break: every multi-row write is one SQLite transaction).
pub fn lock(store: &Mutex<store::Store>) -> MutexGuard<'_, store::Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}
