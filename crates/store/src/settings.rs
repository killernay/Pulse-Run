//! Typed key/value settings and the sync log.

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::types::json_col;
use crate::{NewSyncLog, Result, Store, SyncLog};

fn sync_from_row(r: &Row<'_>) -> rusqlite::Result<SyncLog> {
    Ok(SyncLog {
        id: r.get(0)?,
        at: r.get(1)?,
        source: r.get(2)?,
        ok: r.get(3)?,
        message: r.get(4)?,
        counts: json_col(r, 5)?,
    })
}

impl Store {
    /// Reads setting `key` deserialized as `T`; `None` if unset.
    pub fn setting<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let raw: Option<String> = self
            .conn
            .prepare_cached("SELECT value_json FROM settings WHERE key = ?1")?
            .query_row(params![key], |r| r.get(0))
            .optional()?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    /// Stores `value` as JSON under `key`, overwriting any previous value.
    pub fn set_setting<T: Serialize + ?Sized>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        self.conn
            .prepare_cached(
                "INSERT INTO settings (key, value_json) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json",
            )?
            .execute(params![key, json])?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(n > 0)
    }

    /// Appends a sync attempt and returns its id.
    pub fn append_sync_log(&self, e: &NewSyncLog) -> Result<i64> {
        let counts = serde_json::to_string(&e.counts)?;
        self.conn
            .prepare_cached(
                "INSERT INTO sync_log (at, source, ok, message, counts_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![e.at, e.source, e.ok, e.message, counts])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Latest sync attempt for `source` (by `at`, then insertion order).
    /// With `ok_only`, failed attempts are skipped.
    pub fn last_sync(&self, source: &str, ok_only: bool) -> Result<Option<SyncLog>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id, at, source, ok, message, counts_json FROM sync_log
                 WHERE source = ?1 AND (NOT ?2 OR ok)
                 ORDER BY at DESC, id DESC LIMIT 1",
            )?
            .query_row(params![source, ok_only], sync_from_row)
            .optional()?)
    }
}
