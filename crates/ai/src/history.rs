//! AI coach history in `store`: chat threads (questions, answers and plan-change proposals)
//! and every generated weekly review. Guarded turns are stored for display but never sent
//! back to the model ([`model_history`]).

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{Value, json};
use store::{AiMessage, AiMessageKind, AiThread, AiTurn, NewAiReview, Store};

use crate::client::Message;
use crate::coach::{self, Answer, ProposalOutcome, WeeklyReview};
use crate::proposal::{self, DayDiff};
use crate::settings::AiSettings;
use crate::{Error, Lang, Result};

/// Longest thread title (characters), taken from the first question.
pub const TITLE_MAX_CHARS: usize = 60;

/// The first question on one line, cut to [`TITLE_MAX_CHARS`] with an ellipsis.
pub fn thread_title(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= TITLE_MAX_CHARS {
        return flat;
    }
    let mut t: String = flat.chars().take(TITLE_MAX_CHARS - 1).collect();
    t.truncate(t.trim_end().len());
    t.push('…');
    t
}

/// A stored proposal's state: `"pending"`, `"cancelled"` or `{"applied": [DayDiff]}`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposalState<'a> {
    Pending,
    Cancelled,
    Applied(&'a [DayDiff]),
}

#[derive(Serialize)]
struct ProposalBody<'a> {
    outcome: &'a ProposalOutcome,
    state: ProposalState<'a>,
}

/// One thread with its items, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThreadView {
    pub id: i64,
    pub title: String,
    pub items: Vec<AiMessage>,
}

/// A generated review from the history.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SavedReview {
    pub id: i64,
    /// `YYYY-MM-DD` it was generated for.
    pub day: String,
    #[serde(flatten)]
    pub review: WeeklyReview,
}

fn thread_not_found() -> Error {
    Error::Invalid("conversation not found".into())
}

fn append(
    store: &Store,
    thread_id: Option<i64>,
    first_text: &str,
    items: &[(AiMessageKind, Value)],
) -> Result<AiTurn> {
    store
        .append_ai_messages(thread_id, &thread_title(first_text), items)?
        .ok_or_else(thread_not_found)
}

/// Stores a question and its answer (guarded refusals and emergency answers too) in
/// `thread_id`, or in a new thread titled after the question.
pub fn record_ask(
    store: &Store,
    thread_id: Option<i64>,
    question: &str,
    answer: &Answer,
) -> Result<AiTurn> {
    let q = question.trim();
    append(
        store,
        thread_id,
        q,
        &[
            (AiMessageKind::User, json!(q)),
            (AiMessageKind::Answer, serde_json::to_value(answer)?),
        ],
    )
}

/// Stores a plan-change request and its outcome as a pending proposal. A request the guard
/// stopped is stored as a refused answer (there is nothing to apply).
pub fn record_proposal(
    store: &Store,
    thread_id: Option<i64>,
    request: &str,
    outcome: &ProposalOutcome,
) -> Result<AiTurn> {
    let r = request.trim();
    let reply = match &outcome.refusal {
        Some(text) => (
            AiMessageKind::Answer,
            serde_json::to_value(Answer {
                answer_markdown: text.clone(),
                refused: true,
                emergency: outcome.emergency,
                model: outcome.model.clone(),
                cost_usd: outcome.cost_usd,
                tokens: outcome.tokens,
            })?,
        ),
        None => (
            AiMessageKind::Proposal,
            serde_json::to_value(ProposalBody {
                outcome,
                state: ProposalState::Pending,
            })?,
        ),
    };
    append(
        store,
        thread_id,
        r,
        &[(AiMessageKind::User, json!(r)), reply],
    )
}

/// The chat history sent with a new question in `thread_id`: question/answer pairs
/// (proposals and refused answers left out), then [`coach::sanitize_history`] drops guarded
/// turns and keeps the last [`coach::HISTORY_MESSAGES`].
pub fn model_history(store: &Store, thread_id: Option<i64>) -> Result<Vec<Message>> {
    let Some(id) = thread_id else {
        return Ok(Vec::new());
    };
    if store.ai_thread(id)?.is_none() {
        return Err(thread_not_found());
    }
    let items = store.ai_messages(id)?;
    let mut out = Vec::new();
    for pair in items.windows(2) {
        let [q, a] = pair else { continue };
        if q.kind != AiMessageKind::User
            || a.kind != AiMessageKind::Answer
            || a.body["refused"] == json!(true)
        {
            continue;
        }
        if let (Some(q), Some(a)) = (q.body.as_str(), a.body["answer_markdown"].as_str()) {
            out.push(Message::user(q));
            out.push(Message::assistant(a));
        }
    }
    Ok(coach::sanitize_history(&out))
}

pub fn threads(store: &Store) -> Result<Vec<AiThread>> {
    Ok(store.ai_threads()?)
}

pub fn thread(store: &Store, id: i64) -> Result<ThreadView> {
    let t = store.ai_thread(id)?.ok_or_else(thread_not_found)?;
    Ok(ThreadView {
        id: t.id,
        title: t.title,
        items: store.ai_messages(id)?,
    })
}

/// Stored proposal `id`, if it is still pending.
fn pending_proposal(store: &Store, id: i64) -> Result<AiMessage> {
    let m = store
        .ai_message(id)?
        .filter(|m| m.kind == AiMessageKind::Proposal)
        .ok_or_else(|| Error::Invalid("proposal not found".into()))?;
    if m.body["state"] != json!("pending") {
        return Err(Error::Invalid(
            "this proposal was already applied or cancelled".into(),
        ));
    }
    Ok(m)
}

fn set_state(store: &Store, mut m: AiMessage, state: ProposalState<'_>) -> Result<AiMessage> {
    m.body["state"] = serde_json::to_value(state)?;
    store
        .set_ai_message_body(m.id, &m.body)?
        .ok_or_else(|| Error::Invalid("proposal not found".into()))
}

/// Applies the stored pending proposal `id` through [`proposal::apply`] (validated again)
/// and records the per-day diff; answers the updated item.
pub fn apply_proposal(store: &Store, id: i64, today: NaiveDate) -> Result<AiMessage> {
    let m = pending_proposal(store, id)?;
    let diff = proposal::apply(store, &m.body["outcome"]["proposal"], today)?;
    set_state(store, m, ProposalState::Applied(&diff))
}

/// Marks the stored pending proposal `id` as cancelled; answers the updated item.
pub fn cancel_proposal(store: &Store, id: i64) -> Result<AiMessage> {
    let m = pending_proposal(store, id)?;
    set_state(store, m, ProposalState::Cancelled)
}

/// `"openrouter"`, `"th"`, …: the serde name of a unit enum value.
fn tag<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn day(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The newest review generated for `today` with the same provider, model, sharing and
/// language (marked `cached`; no new cost).
pub fn cached_review(
    store: &Store,
    today: NaiveDate,
    s: &AiSettings,
    lang: Lang,
) -> Result<Option<WeeklyReview>> {
    let hit = store.latest_ai_review(
        &day(today),
        &tag(&s.provider),
        s.active_model(),
        s.share_conditions,
        &tag(&lang),
    )?;
    Ok(hit
        .and_then(|r| serde_json::from_value::<WeeklyReview>(r.review).ok())
        .map(|r| WeeklyReview { cached: true, ..r }))
}

/// Adds a generated review to the history (a regenerated day keeps the earlier one too).
pub fn store_review(
    store: &Store,
    today: NaiveDate,
    s: &AiSettings,
    lang: Lang,
    review: &WeeklyReview,
) -> Result<()> {
    store.insert_ai_review(&NewAiReview {
        day: day(today),
        provider: tag(&s.provider),
        model: s.active_model().to_owned(),
        share_conditions: s.share_conditions,
        lang: tag(&lang),
        review: serde_json::to_value(WeeklyReview {
            cached: false,
            ..review.clone()
        })?,
    })?;
    Ok(())
}

/// Every stored review, newest first.
pub fn reviews(store: &Store) -> Result<Vec<SavedReview>> {
    Ok(store
        .ai_reviews()?
        .into_iter()
        .filter_map(|r| {
            Some(SavedReview {
                id: r.id,
                day: r.day,
                review: serde_json::from_value(r.review).ok()?,
            })
        })
        .collect())
}
