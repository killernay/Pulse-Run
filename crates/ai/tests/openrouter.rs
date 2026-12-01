//! Coach flows against a local fake OpenRouter (wiremock). No request leaves 127.0.0.1.

use ai::Lang;
use ai::client::{AiClient, ChatRequest, JsonSchema, Message, Provider, chat_body, http_client};
use ai::coach::{ask, propose, weekly_review};
use ai::context::build;
use ai::guard::{EMERGENCY_TH, REFUSAL_EN, REFUSAL_TH};
use ai::models::from_zdr_endpoints;
use ai::{Error, proposal};
use chrono::NaiveDate;
use pulse_core::plan::Plan;
use serde_json::{Value, json};
use store::Store;
use wiremock::matchers::{bearer_token, body_partial_json, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEY: &str = "sk-or-v1-test";
const MODEL: &str = "anthropic/claude-haiku-4.5";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn store() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(plan_start()).save(&s).unwrap();
    s
}

fn completion(content: &str, cost: f64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "id": "gen-1",
        "model": "anthropic/claude-4.5-haiku-20251001",
        "choices": [{ "index": 0, "finish_reason": "stop", "message": { "role": "assistant", "content": content } }],
        "usage": { "prompt_tokens": 1800, "completion_tokens": 240, "total_tokens": 2040, "cost": cost }
    }))
}

/// Every chat request must route to ZDR endpoints and carry a max_tokens cap.
fn zdr() -> impl wiremock::Match {
    body_partial_json(json!({ "provider": { "zdr": true, "data_collection": "deny" } }))
}

async fn server() -> (MockServer, AiClient) {
    let server = MockServer::start().await;
    let client = AiClient::openrouter_at(http_client(), &server.uri(), KEY);
    (server, client)
}

fn bodies(reqs: &[Request]) -> Vec<Value> {
    reqs.iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[test]
fn request_body_always_has_zdr_and_max_tokens() {
    for schema in [
        None,
        Some(JsonSchema {
            name: "x",
            schema: json!({"type": "object"}),
        }),
    ] {
        let body = chat_body(
            &ChatRequest {
                model: MODEL.into(),
                messages: vec![Message::user("hi")],
                max_tokens: 42,
                schema: schema.clone(),
            },
            Provider::OpenRouter,
        );
        assert_eq!(body["provider"]["zdr"], json!(true));
        assert_eq!(body["provider"]["data_collection"], json!("deny"));
        assert_eq!(body["max_tokens"], json!(42));
        assert_eq!(
            body["provider"]["require_parameters"],
            json!(schema.is_some())
        );
        assert_eq!(body.get("response_format").is_some(), schema.is_some());
        // Newer Claude models reject `temperature`; with require_parameters it routes to nothing.
        assert!(body.get("temperature").is_none());
    }
}

#[tokio::test]
async fn weekly_review_flow() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(bearer_token(KEY))
        .and(zdr())
        .and(body_partial_json(json!({
            "model": MODEL,
            "response_format": { "type": "json_schema", "json_schema": { "name": "weekly_review", "strict": true } }
        })))
        .respond_with(completion(
            &json!({ "text_markdown": "### ภาพรวม\nสัปดาห์นี้ดี", "highlights": ["HR อยู่ในเพดาน", " "] }).to_string(),
            0.0021,
        ))
        .expect(1)
        .mount(&server)
        .await;
    let s = store();
    let ctx = build(&s, today(), false).unwrap();
    let r = weekly_review(&client, MODEL, &ctx, Lang::Th).await.unwrap();
    assert_eq!(r.text_markdown, "### ภาพรวม\nสัปดาห์นี้ดี");
    assert_eq!(r.highlights, ["HR อยู่ในเพดาน"]);
    assert_eq!(r.model, "anthropic/claude-4.5-haiku-20251001");
    assert_eq!(r.cost_usd, Some(0.0021));
    assert!(!r.cached);

    let b = &bodies(&server.received_requests().await.unwrap())[0];
    assert_eq!(b["max_tokens"], json!(ai::coach::WEEKLY_MAX_TOKENS));
    let system = b["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("CONTEXT (JSON)") && system.contains("[[REFUSED]]"));
    assert!(system.contains("ภาษาไทยเสมอ"));
}

#[tokio::test]
async fn weekly_review_in_english_asks_for_english() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(zdr())
        .respond_with(completion(
            &json!({ "text_markdown": "### Overview", "highlights": [] }).to_string(),
            0.001,
        ))
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    weekly_review(&client, MODEL, &ctx, Lang::En).await.unwrap();
    let b = &bodies(&server.received_requests().await.unwrap())[0];
    assert!(
        b["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("always answer in English")
    );
    assert!(
        b["messages"][1]["content"]
            .as_str()
            .unwrap()
            .starts_with("Summarize my latest week")
    );
}

#[tokio::test]
async fn ask_flow_and_guards() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(zdr())
        .respond_with(completion("วันนี้เดินเบา ๆ 30 นาที", 0.0009))
        .expect(1)
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    let history = [
        Message::user("ขนาดยาเท่าไหร่"),
        Message::assistant("ปรึกษาแพทย์"),
        Message::user("วิ่งได้ไหม"),
        Message::assistant("ได้"),
    ];
    let a = ask(&client, MODEL, &ctx, "วันนี้ควรวิ่งอะไร", &history, Lang::Th)
        .await
        .unwrap();
    assert_eq!(a.answer_markdown, "วันนี้เดินเบา ๆ 30 นาที");
    assert!(!a.refused && !a.emergency);
    assert_eq!(a.cost_usd, Some(0.0009));
    let b = &bodies(&server.received_requests().await.unwrap())[0];
    let msgs = b["messages"].as_array().unwrap();
    // system + 2 kept history messages + question; the medical turn was dropped.
    assert_eq!(msgs.len(), 4);
    assert!(
        msgs[1..]
            .iter()
            .all(|m| !m["content"].as_str().unwrap().contains("ขนาดยา"))
    );
    assert!(b.get("response_format").is_none());

    // Guarded questions never reach the model (the mock expects exactly one call).
    let e = ask(&client, MODEL, &ctx, "เจ็บหน้าอกตอนวิ่ง", &[], Lang::Th)
        .await
        .unwrap();
    assert!(e.emergency && e.model.is_none());
    assert_eq!(e.answer_markdown, EMERGENCY_TH);
    let r = ask(&client, MODEL, &ctx, "Can you read my ECG?", &[], Lang::En)
        .await
        .unwrap();
    assert!(r.refused && !r.emergency && r.model.is_none());
    assert_eq!(r.answer_markdown, REFUSAL_EN);
    assert!(matches!(
        ask(&client, MODEL, &ctx, "  ", &[], Lang::Th).await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn model_refusals_become_the_fixed_refusal() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(completion("[[REFUSED]] กรุณาปรึกษาแพทย์", 0.0004))
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    let a = ask(&client, MODEL, &ctx, "HR ฉันสูงผิดปกติเพราะอะไร", &[], Lang::Th)
        .await
        .unwrap();
    assert!(a.refused);
    assert_eq!(a.answer_markdown, REFUSAL_TH);
    assert!(a.model.is_some());
}

#[tokio::test]
async fn propose_flow_validates_the_model_output() {
    let (server, client) = server().await;
    let s = store();
    let plan = Plan::load(&s).unwrap();
    let ctx = build(&s, today(), false).unwrap();

    let ok = json!({ "changes": [{ "date": "2026-11-29", "from_kind": "long", "to_kind": "run", "workout_key": "rw3x7", "reason": "ยังล้าจากเวท" }] });
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(zdr())
        .and(body_partial_json(json!({
            "provider": { "require_parameters": true },
            "response_format": { "type": "json_schema", "json_schema": { "name": "plan_proposal", "strict": true } }
        })))
        .respond_with(completion(&ok.to_string(), 0.0015))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let out = propose(
        &client,
        MODEL,
        &ctx,
        &plan,
        today(),
        "Long วันอาทิตย์หนักไป ขอเบาลง",
        Lang::Th,
    )
    .await
    .unwrap();
    assert!(out.valid, "{:?}", out.violations);
    assert_eq!(
        out.proposal.changes[0].workout_key.as_deref(),
        Some("rw3x7")
    );
    assert_eq!(out.cost_usd, Some(0.0015));
    let b = &bodies(&server.received_requests().await.unwrap())[0];
    assert!(
        b["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("plan_window")
    );

    // The model tries to raise the HR cap and use strides: rejected by code.
    let bad = json!({ "changes": [{ "date": "2026-11-28", "from_kind": "walk", "to_kind": "run", "workout_key": "rw5x6_strides", "reason": "ฟิตแล้ว", "hr_cap": 140 }] });
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(completion(&bad.to_string(), 0.0015))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let out = propose(&client, MODEL, &ctx, &plan, today(), "ขอวิ่งหนักขึ้น", Lang::Th)
        .await
        .unwrap();
    assert!(!out.valid);
    let codes: Vec<_> = out.violations.iter().map(|v| v.code).collect();
    assert!(
        codes.contains(&"hr_change") && codes.contains(&"intensity_not_allowed"),
        "{codes:?}"
    );
    // Applying it anyway is refused by apply's own validation.
    assert!(matches!(
        proposal::apply(&s, &bad, today()),
        Err(Error::Rejected(_))
    ));

    // Medical requests stop at the guard.
    let out = propose(
        &client,
        MODEL,
        &ctx,
        &plan,
        today(),
        "ปรับแผนตามยาใหม่ที่หมอให้ กินยาตัวนี้",
        Lang::Th,
    )
    .await
    .unwrap();
    assert!(!out.valid && out.refusal.is_some() && out.model.is_none());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn api_errors_map_to_typed_errors() {
    let (server, client) = server().await;
    Mock::given(method("GET"))
        .and(path("/key"))
        .respond_with(ResponseTemplate::new(401).set_body_json(
            json!({ "error": { "code": 401, "message": "No auth credentials found" } }),
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(402).set_body_json(
                json!({ "error": { "code": 402, "message": "Insufficient credits" } }),
            ),
        )
        .mount(&server)
        .await;
    assert!(matches!(client.key_info().await, Err(Error::Unauthorized)));
    let ctx = build(&store(), today(), false).unwrap();
    assert!(matches!(
        weekly_review(&client, MODEL, &ctx, Lang::Th).await,
        Err(Error::Credits)
    ));
}

#[tokio::test]
async fn key_info_and_zdr_models() {
    let (server, client) = server().await;
    Mock::given(method("GET"))
        .and(path("/key"))
        .and(bearer_token(KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "label": "sk-or-v1-abc...xyz", "limit_remaining": 4.5, "is_free_tier": false, "usage": 0.5 }
        })))
        .mount(&server)
        .await;
    let info = client.key_info().await.unwrap();
    assert_eq!(info.limit_remaining, Some(4.5));

    let row = |id: &str, provider: &str, prompt: &str, sr: bool, params: &[&str]| {
        json!({
            "model_id": id, "model_name": id, "provider_name": provider, "context_length": 200000,
            "pricing": { "prompt": prompt, "completion": "0.000005" },
            "safety_retention": sr, "supported_parameters": params,
        })
    };
    let chat = [
        "max_tokens",
        "temperature",
        "response_format",
        "structured_outputs",
    ];
    Mock::given(method("GET"))
        .and(path("/endpoints/zdr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
            row(MODEL, "Amazon Bedrock", "0.000001", false, &chat),
            row(MODEL, "Google", "0.0000008", false, &chat),
            row("google/gemini-3.5-flash", "Google", "0.0000003", true, &chat),
            row("openai/tts-1", "OpenAI", "0.00001", false, &["max_tokens"]),
            row("qwen/qwen3-embedding-8b", "DeepInfra", "0.00000001", false, &chat),
            row("mistralai/ministral-8b", "Mistral", "0.00000015", false, &["max_tokens", "temperature"]),
        ] })))
        .mount(&server)
        .await;
    let models = from_zdr_endpoints(&client.zdr_endpoints().await.unwrap());
    let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [MODEL]);
    assert!((models[0].prompt_usd_per_mtok - 0.8).abs() < 1e-9);
}

/// AF Base day 0 (a Saturday) for these fixtures.
fn plan_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}
