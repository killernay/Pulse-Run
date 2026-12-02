//! AI coach history: chat threads with their messages, and every generated weekly review.
//! Message and review bodies are JSON interpreted by the `ai` crate; the store keeps them
//! as given.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::json_col;
use crate::{AiMessageKind, Result, Store};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// One chat thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiThread {
    pub id: i64,
    /// The first question, shortened.
    pub title: String,
    /// ISO UTC timestamps.
    pub created_at: String,
    pub updated_at: String,
    pub message_count: i64,
}

/// One stored chat item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiMessage {
    pub id: i64,
    pub thread_id: i64,
    pub kind: AiMessageKind,
    pub body: Value,
    /// ISO UTC timestamp.
    pub created_at: String,
}

/// Messages appended to a thread in one transaction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiTurn {
    pub thread_id: i64,
    pub items: Vec<AiMessage>,
}

/// One generated weekly review with the settings it was generated with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiReview {
    pub id: i64,
    /// `YYYY-MM-DD` (local) it was generated for.
    pub day: String,
    pub provider: String,
    pub model: String,
    pub share_conditions: bool,
    pub lang: String,
    pub review: Value,
    /// ISO UTC timestamp.
    pub created_at: String,
}

/// A review to record; `id` and `created_at` are assigned on insert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewAiReview {
    pub day: String,
    pub provider: String,
    pub model: String,
    pub share_conditions: bool,
    pub lang: String,
    pub review: Value,
}

const THREAD_SELECT: &str = "SELECT t.id, t.title, t.created_at, t.updated_at,
        (SELECT COUNT(*) FROM ai_message m WHERE m.thread_id = t.id)
     FROM ai_thread t";
const MESSAGE_COLUMNS: &str = "id, thread_id, kind, body_json, created_at";
const REVIEW_COLUMNS: &str =
    "id, day, provider, model, share_conditions, lang, review_json, created_at";

fn thread_from_row(r: &Row<'_>) -> rusqlite::Result<AiThread> {
    Ok(AiThread {
        id: r.get(0)?,
        title: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
        message_count: r.get(4)?,
    })
}

fn message_from_row(r: &Row<'_>) -> rusqlite::Result<AiMessage> {
    Ok(AiMessage {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        kind: r.get(2)?,
        body: json_col(r, 3)?,
        created_at: r.get(4)?,
    })
}

fn review_from_row(r: &Row<'_>) -> rusqlite::Result<AiReview> {
    Ok(AiReview {
        id: r.get(0)?,
        day: r.get(1)?,
        provider: r.get(2)?,
        model: r.get(3)?,
        share_conditions: r.get(4)?,
        lang: r.get(5)?,
        review: json_col(r, 6)?,
        created_at: r.get(7)?,
    })
}

impl Store {
    /// Appends `items` to thread `thread_id`, or to a new thread titled `title` when
    /// `thread_id` is `None`, in one transaction. `None` when `thread_id` does not exist.
    pub fn append_ai_messages(
        &self,
        thread_id: Option<i64>,
        title: &str,
        items: &[(AiMessageKind, Value)],
    ) -> Result<Option<AiTurn>> {
        let tx = self.conn.unchecked_transaction()?;
        let thread_id = match thread_id {
            Some(id) => {
                let n = tx.execute(
                    &format!("UPDATE ai_thread SET updated_at = {NOW} WHERE id = ?1"),
                    params![id],
                )?;
                if n == 0 {
                    return Ok(None);
                }
                id
            }
            None => {
                tx.execute(
                    &format!(
                        "INSERT INTO ai_thread (title, created_at, updated_at)
                         VALUES (?1, {NOW}, {NOW})"
                    ),
                    params![title],
                )?;
                tx.last_insert_rowid()
            }
        };
        let mut ids = Vec::with_capacity(items.len());
        for (kind, body) in items {
            tx.execute(
                &format!(
                    "INSERT INTO ai_message (thread_id, kind, body_json, created_at)
                     VALUES (?1, ?2, ?3, {NOW})"
                ),
                params![thread_id, kind, serde_json::to_string(body)?],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        let items = ids
            .into_iter()
            .map(|id| self.ai_message(id))
            .filter_map(Result::transpose)
            .collect::<Result<_>>()?;
        Ok(Some(AiTurn { thread_id, items }))
    }

    /// Every thread, most recently active first.
    pub fn ai_threads(&self) -> Result<Vec<AiThread>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "{THREAD_SELECT} ORDER BY t.updated_at DESC, t.id DESC"
        ))?;
        let rows = stmt.query_map([], thread_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ai_thread(&self, id: i64) -> Result<Option<AiThread>> {
        Ok(self
            .conn
            .prepare_cached(&format!("{THREAD_SELECT} WHERE t.id = ?1"))?
            .query_row(params![id], thread_from_row)
            .optional()?)
    }

    /// The thread's messages, oldest first.
    pub fn ai_messages(&self, thread_id: i64) -> Result<Vec<AiMessage>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM ai_message WHERE thread_id = ?1 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![thread_id], message_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ai_message(&self, id: i64) -> Result<Option<AiMessage>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM ai_message WHERE id = ?1"
            ))?
            .query_row(params![id], message_from_row)
            .optional()?)
    }

    /// Replaces a message's body; answers the updated message (`None`: no such message).
    pub fn set_ai_message_body(&self, id: i64, body: &Value) -> Result<Option<AiMessage>> {
        let n = self.conn.execute(
            "UPDATE ai_message SET body_json = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(body)?],
        )?;
        if n == 0 {
            return Ok(None);
        }
        self.ai_message(id)
    }

    /// Deletes a thread and (by cascade) its messages.
    pub fn delete_ai_thread(&self, id: i64) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM ai_thread WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    /// Records a generated review and returns its id.
    pub fn insert_ai_review(&self, r: &NewAiReview) -> Result<i64> {
        self.conn
            .prepare_cached(&format!(
                "INSERT INTO ai_review (day, provider, model, share_conditions, lang,
                     review_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, {NOW})"
            ))?
            .execute(params![
                r.day,
                r.provider,
                r.model,
                r.share_conditions,
                r.lang,
                serde_json::to_string(&r.review)?
            ])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every review, newest first.
    pub fn ai_reviews(&self) -> Result<Vec<AiReview>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {REVIEW_COLUMNS} FROM ai_review ORDER BY id DESC"
        ))?;
        let rows = stmt.query_map([], review_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest review for `day` generated with exactly these settings.
    pub fn latest_ai_review(
        &self,
        day: &str,
        provider: &str,
        model: &str,
        share_conditions: bool,
        lang: &str,
    ) -> Result<Option<AiReview>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {REVIEW_COLUMNS} FROM ai_review
                 WHERE day = ?1 AND provider = ?2 AND model = ?3 AND share_conditions = ?4
                   AND lang = ?5
                 ORDER BY id DESC LIMIT 1"
            ))?
            .query_row(
                params![day, provider, model, share_conditions, lang],
                review_from_row,
            )
            .optional()?)
    }

    /// Deletes every thread, message and review.
    pub fn clear_ai_history(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM ai_message; DELETE FROM ai_thread; DELETE FROM ai_review;")?;
        tx.commit()?;
        Ok(())
    }
}
