//! Local SQLite persistence for Pulse Run.
//!
//! [`Store`] owns one SQLite connection. Opening runs the embedded schema
//! migrations (tracked in `schema_migrations`), so a freshly opened store is
//! always at the latest schema version. All date/time columns are ISO-8601
//! text, which keeps lexical and chronological order identical.

mod activity;
mod ai_history;
mod health;
mod metrics;
mod migrations;
mod plan;
mod screening;
mod settings;
mod sleep;
mod types;

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

pub use ai_history::{AiMessage, AiReview, AiThread, AiTurn, NewAiReview};
pub use screening::{Clearance, NewScreening, Screening};
pub use types::*;

/// Errors returned by the store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database schema version {found} is newer than this build supports ({supported})")]
    SchemaTooNew { found: i64, supported: i64 },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Handle to the local database.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens (creating if needed) the database at `path`, enables WAL,
    /// a busy timeout and foreign keys, then applies pending migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        // `journal_mode` returns the resulting mode as a row.
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    /// Opens a private in-memory database (for tests).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrations::run(&mut conn)?;
        Ok(Self { conn })
    }

    /// Current schema version (highest applied migration).
    pub fn schema_version(&self) -> Result<i64> {
        migrations::current_version(&self.conn)
    }
}

/// Upper bound for inclusive text-range queries: `to || '~'` sorts after any
/// ISO timestamp that has `to` as a prefix, so a bare `YYYY-MM-DD` bound
/// includes that whole day.
const PREFIX_END: &str = "~";
