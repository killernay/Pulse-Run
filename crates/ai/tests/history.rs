//! Chat threads, server-side chat history, stored proposals and the weekly-review history.

use ai::client::{Message, TokenUsage};
use ai::coach::{Answer, ProposalOutcome, WeeklyReview, guard_answer};
use ai::history::{
    apply_proposal, cached_review, cancel_proposal, model_history, record_ask, record_proposal,
    reviews, store_review, thread, thread_title,
};
use ai::settings::AiSettings;
use ai::{Lang, Provider};
use chrono::NaiveDate;
use pulse_core::plan::Plan;
use serde_json::json;
use store::{AiMessageKind, PlanKind, Store};

fn answer(text: &str) -> Answer {
    Answer {
        answer_markdown: text.into(),
        refused: false,
        emergency: false,
        model: Some("m".into()),
        cost_usd: Some(0.001),
        tokens: None,
    }
}

#[test]
fn titles_are_one_short_line() {
    assert_eq!(
        thread_title("  What should\nI run   today? "),
        "What should I run today?"
    );
    let long = "ก".repeat(100);
    let t = thread_title(&long);
    assert_eq!(t.chars().count(), 60);
    assert!(t.ends_with('…'));
}

#[test]
fn ask_turns_are_stored_and_history_skips_guarded_turns() {
    let s = Store::open_in_memory().unwrap();
    let first = record_ask(
        &s,
        None,
        " What should I run today? ",
        &answer("Easy 30 min"),
    )
    .unwrap();
    let id = first.thread_id;
    assert_eq!(first.items.len(), 2);
    assert_eq!(first.items[0].body, json!("What should I run today?"));

    // A medical question gets the fixed refusal; it is stored for display.
    let medical = "กินยาอะไรดี";
    let refusal = guard_answer(medical, Lang::Th).expect("guarded");
    record_ask(&s, Some(id), medical, &refusal).unwrap();
    // An emergency answer too.
    let chest = "I had chest pain on my run";
    let emergency = guard_answer(chest, Lang::En).expect("guarded");
    assert!(emergency.emergency);
    record_ask(&s, Some(id), chest, &emergency).unwrap();
    // A model refusal (the question passed the guard) is not reused either.
    record_ask(
        &s,
        Some(id),
        "Tell me about my ECG",
        &Answer {
            refused: true,
            ..answer("see a doctor")
        },
    )
    .unwrap();
    record_ask(&s, Some(id), "And tomorrow?", &answer("Rest")).unwrap();

    let view = thread(&s, id).unwrap();
    assert_eq!(view.title, "What should I run today?");
    assert_eq!(view.items.len(), 10);
    assert_eq!(view.items[3].body["refused"], json!(true));

    assert_eq!(
        model_history(&s, Some(id)).unwrap(),
        vec![
            Message::user("What should I run today?"),
            Message::assistant("Easy 30 min"),
            Message::user("And tomorrow?"),
            Message::assistant("Rest"),
        ]
    );
    assert!(model_history(&s, None).unwrap().is_empty());
    assert!(model_history(&s, Some(999)).is_err());
    assert!(record_ask(&s, Some(999), "x", &answer("y")).is_err());
}

#[test]
fn history_keeps_the_last_six_messages() {
    let s = Store::open_in_memory().unwrap();
    let id = record_ask(&s, None, "q0", &answer("a0")).unwrap().thread_id;
    for i in 1..5 {
        record_ask(&s, Some(id), &format!("q{i}"), &answer(&format!("a{i}"))).unwrap();
    }
    let h = model_history(&s, Some(id)).unwrap();
    assert_eq!(h.len(), 6);
    assert_eq!(h[0], Message::user("q2"));
    assert_eq!(h[5], Message::assistant("a4"));
}

// The AF Base plan: 2026-11-28 is a walk day.
fn plan_store() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(NaiveDate::from_ymd_opt(2026, 11, 14).unwrap())
        .save(&s)
        .unwrap();
    s
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn outcome(to_kind: &str) -> ProposalOutcome {
    ProposalOutcome {
        proposal: serde_json::from_value(json!({ "changes": [{
            "date": "2026-11-28", "from_kind": "walk", "to_kind": to_kind,
            "workout_key": null, "reason": "rest"
        }] }))
        .unwrap(),
        valid: true,
        violations: Vec::new(),
        refusal: None,
        emergency: false,
        model: Some("m".into()),
        cost_usd: None,
        tokens: Some(TokenUsage {
            prompt: Some(10),
            completion: Some(2),
        }),
    }
}

#[test]
fn stored_proposals_apply_once_and_cancel_once() {
    let s = plan_store();
    let turn = record_proposal(&s, None, "Make Saturday a rest day", &outcome("rest")).unwrap();
    let p = &turn.items[1];
    assert_eq!(p.kind, AiMessageKind::Proposal);
    assert_eq!(p.body["state"], json!("pending"));
    assert_eq!(p.body["outcome"]["tokens"]["prompt"], json!(10));

    let applied = apply_proposal(&s, p.id, today()).unwrap();
    assert_eq!(
        applied.body["state"]["applied"][0]["after"]["kind"],
        json!("rest")
    );
    assert_eq!(
        s.plan_day("2026-11-28").unwrap().unwrap().kind,
        PlanKind::Rest
    );
    // Already applied: neither again nor cancel.
    assert!(apply_proposal(&s, p.id, today()).is_err());
    assert!(cancel_proposal(&s, p.id).is_err());

    let other =
        record_proposal(&s, Some(turn.thread_id), "walk instead", &outcome("walk")).unwrap();
    let cancelled = cancel_proposal(&s, other.items[1].id).unwrap();
    assert_eq!(cancelled.body["state"], json!("cancelled"));
    assert!(apply_proposal(&s, other.items[1].id, today()).is_err());
    // Not a proposal.
    assert!(cancel_proposal(&s, turn.items[0].id).is_err());
    // Proposal turns are not chat history.
    assert!(model_history(&s, Some(turn.thread_id)).unwrap().is_empty());
}

#[test]
fn invalid_stored_proposals_are_rejected_without_saving() {
    let s = plan_store();
    let bad = record_proposal(&s, None, "x", &outcome("intervals")).unwrap();
    assert!(apply_proposal(&s, bad.items[1].id, today()).is_err());
    assert_eq!(
        s.plan_day("2026-11-28").unwrap().unwrap().kind,
        PlanKind::Walk
    );
    assert_eq!(
        s.ai_message(bad.items[1].id).unwrap().unwrap().body["state"],
        json!("pending")
    );
}

#[test]
fn guarded_proposal_requests_are_stored_as_refused_answers() {
    let s = plan_store();
    let o = ProposalOutcome {
        refusal: Some("see a doctor".into()),
        emergency: true,
        model: None,
        tokens: None,
        valid: false,
        ..outcome("rest")
    };
    let turn = record_proposal(&s, None, "chest pain, change my plan", &o).unwrap();
    let a = &turn.items[1];
    assert_eq!(a.kind, AiMessageKind::Answer);
    assert_eq!(
        (a.body["refused"].clone(), a.body["emergency"].clone()),
        (json!(true), json!(true))
    );
}

fn review(text: &str) -> WeeklyReview {
    WeeklyReview {
        text_markdown: text.into(),
        highlights: vec!["h".into()],
        model: "m".into(),
        cost_usd: Some(0.002),
        tokens: None,
        generated_at: "2026-12-02T01:00:00Z".into(),
        cached: false,
    }
}

#[test]
fn review_cache_hits_only_with_the_same_day_and_settings() {
    let s = Store::open_in_memory().unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    let set = AiSettings {
        model: "m".into(),
        ..AiSettings::default()
    };
    assert!(cached_review(&s, day, &set, Lang::Th).unwrap().is_none());
    store_review(&s, day, &set, Lang::Th, &review("one")).unwrap();

    let hit = cached_review(&s, day, &set, Lang::Th).unwrap().unwrap();
    assert!(hit.cached);
    assert_eq!(hit.text_markdown, "one");

    let next = day.succ_opt().unwrap();
    assert!(cached_review(&s, next, &set, Lang::Th).unwrap().is_none());
    assert!(cached_review(&s, day, &set, Lang::En).unwrap().is_none());
    let shared = AiSettings {
        share_conditions: true,
        ..set.clone()
    };
    assert!(cached_review(&s, day, &shared, Lang::Th).unwrap().is_none());
    let other_model = AiSettings {
        model: "m2".into(),
        ..set.clone()
    };
    assert!(
        cached_review(&s, day, &other_model, Lang::Th)
            .unwrap()
            .is_none()
    );
    let custom = AiSettings {
        provider: Provider::Custom,
        custom_model: "m".into(),
        ..set.clone()
    };
    assert!(cached_review(&s, day, &custom, Lang::Th).unwrap().is_none());

    // Regenerating keeps both; the cache serves the newest.
    store_review(&s, day, &set, Lang::Th, &review("two")).unwrap();
    assert_eq!(
        cached_review(&s, day, &set, Lang::Th)
            .unwrap()
            .unwrap()
            .text_markdown,
        "two"
    );
    let all = reviews(&s).unwrap();
    assert_eq!(
        all.iter()
            .map(|r| r.review.text_markdown.as_str())
            .collect::<Vec<_>>(),
        ["two", "one"]
    );
    assert_eq!(all[0].day, "2026-12-02");
    assert!(!all[0].review.cached);
}
