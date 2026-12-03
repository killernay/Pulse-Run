//! The custom (OpenAI-compatible) provider against a local fake endpoint (wiremock). No
//! request leaves 127.0.0.1.

use ai::client::{
    AiClient, ChatRequest, JsonSchema, Message, TokenUsage, custom_base_url, http_client,
};
use ai::coach::{ask, propose, test_proposals, weekly_review};
use ai::context::build;
use ai::settings::AiSettings;
use ai::{Error, Lang, Provider};
use chrono::NaiveDate;
use pulse_core::plan::Plan;
use serde_json::{Value, json};
use store::Store;
use wiremock::matchers::{bearer_token, body_partial_json, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEY: &str = "custom-test-key";
const MODEL: &str = "gpt-4.1-mini";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 27).unwrap()
}

fn store() -> Store {
    let s = Store::open_in_memory().unwrap();
    Plan::af_base(NaiveDate::from_ymd_opt(2026, 11, 14).unwrap())
        .save(&s)
        .unwrap();
    s
}

/// An OpenAI-style answer; `usage` is omitted when `None`.
fn completion(content: &str, usage: Option<(u64, u64)>) -> ResponseTemplate {
    let mut body = json!({
        "id": "chatcmpl-1",
        "model": MODEL,
        "choices": [{ "index": 0, "finish_reason": "stop", "message": { "role": "assistant", "content": content } }],
    });
    if let Some((p, c)) = usage {
        // A `cost` field from an endpoint is not trusted as USD.
        body["usage"] = json!({ "prompt_tokens": p, "completion_tokens": c, "total_tokens": p + c, "cost": 0.5 });
    }
    ResponseTemplate::new(200).set_body_json(body)
}

/// A client whose base URL has a path, like `https://host/v1`.
async fn server() -> (MockServer, AiClient) {
    let server = MockServer::start().await;
    let client = AiClient::custom(http_client(), &format!("{}/v1", server.uri()), KEY);
    (server, client)
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    reqs.iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

fn valid_proposal() -> String {
    json!({ "changes": [{ "date": "2026-11-28", "from_kind": "walk", "to_kind": "rest", "workout_key": null, "reason": "Extra recovery" }] })
        .to_string()
}

#[tokio::test]
async fn custom_requests_use_its_base_and_key_and_never_send_provider() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(bearer_token(KEY))
        .respond_with(completion("Easy run today.", Some((900, 120))))
        .expect(1)
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    let a = ask(
        &client,
        MODEL,
        &ctx,
        "What should I run today?",
        &[],
        Lang::En,
    )
    .await
    .unwrap();
    assert_eq!(a.answer_markdown, "Easy run today.");
    assert_eq!(a.cost_usd, None);
    assert_eq!(
        a.tokens,
        Some(TokenUsage {
            prompt: Some(900),
            completion: Some(120)
        })
    );

    let b = &bodies(&server).await[0];
    assert!(b.get("provider").is_none(), "{b}");
    assert_eq!(b["model"], json!(MODEL));
    assert_eq!(b["max_tokens"], json!(ai::coach::ASK_MAX_TOKENS));
    assert!(b.get("response_format").is_none());
}

#[tokio::test]
async fn missing_usage_means_no_token_counts() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion("Easy run today.", None))
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    let a = ask(
        &client,
        MODEL,
        &ctx,
        "What should I run today?",
        &[],
        Lang::En,
    )
    .await
    .unwrap();
    assert_eq!(a.tokens, Some(TokenUsage::default()));
    assert_eq!(a.cost_usd, None);
}

#[tokio::test]
async fn json_schema_rejected_retries_once_with_json_object() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_partial_json(
            json!({ "response_format": { "type": "json_schema", "json_schema": { "name": "plan_proposal", "strict": true } } }),
        ))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": { "message": "response_format json_schema is not supported", "type": "invalid_request_error" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_partial_json(
            json!({ "response_format": { "type": "json_object" } }),
        ))
        .respond_with(completion(&valid_proposal(), Some((1500, 60))))
        .expect(1)
        .mount(&server)
        .await;
    let s = store();
    let plan = Plan::load(&s).unwrap();
    let ctx = build(&s, today(), false).unwrap();
    let out = propose(
        &client,
        MODEL,
        &ctx,
        &plan,
        today(),
        "Rest on the 28th",
        Lang::En,
    )
    .await
    .unwrap();
    assert!(out.valid, "{:?}", out.violations);
    assert_eq!(out.proposal.changes[0].to_kind, "rest");

    let b = bodies(&server).await;
    assert_eq!(b.len(), 2);
    assert!(b[1].get("provider").is_none());
    assert_eq!(b[1]["response_format"], json!({ "type": "json_object" }));
    // JSON mode does not carry the schema, so the retry spells it out.
    let system = b[1]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("JSON schema") && system.contains("workout_key"));
}

#[tokio::test]
async fn json_object_retry_answer_is_still_validated() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_partial_json(
            json!({ "response_format": { "type": "json_schema" } }),
        ))
        .respond_with(ResponseTemplate::new(422).set_body_string("unprocessable"))
        .mount(&server)
        .await;
    let raise_cap = json!({ "changes": [{ "date": "2026-11-28", "from_kind": "walk", "to_kind": "run", "workout_key": "rw3x7", "reason": "fit", "hr_cap": 150 }] });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_partial_json(
            json!({ "response_format": { "type": "json_object" } }),
        ))
        .respond_with(completion(&raise_cap.to_string(), None))
        .mount(&server)
        .await;
    let s = store();
    let plan = Plan::load(&s).unwrap();
    let ctx = build(&s, today(), false).unwrap();
    let out = propose(&client, MODEL, &ctx, &plan, today(), "Run more", Lang::En)
        .await
        .unwrap();
    assert!(!out.valid);
    assert!(out.violations.iter().any(|v| v.code == "hr_change"));
}

#[tokio::test]
async fn auth_errors_and_schemaless_requests_are_not_retried() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "error": { "message": "bad key" } })),
        )
        .mount(&server)
        .await;
    let schema_req = ChatRequest {
        model: MODEL.into(),
        messages: vec![Message::user("hi")],
        max_tokens: 10,
        schema: Some(JsonSchema {
            name: "x",
            schema: json!({ "type": "object" }),
        }),
    };
    assert!(matches!(
        client.chat(&schema_req).await,
        Err(Error::Unauthorized)
    ));
    assert_eq!(bodies(&server).await.len(), 1);

    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({ "error": { "message": "bad request" } })),
        )
        .mount(&server)
        .await;
    let plain = ChatRequest {
        schema: None,
        ..schema_req
    };
    assert!(matches!(
        client.chat(&plain).await,
        Err(Error::Api { status: 400, .. })
    ));
    assert_eq!(bodies(&server).await.len(), 1);
}

#[tokio::test]
async fn openrouter_never_falls_back_to_json_object() {
    let server = MockServer::start().await;
    let client = AiClient::openrouter_at(http_client(), &server.uri(), KEY);
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({ "error": { "message": "bad request" } })),
        )
        .mount(&server)
        .await;
    let s = store();
    let plan = Plan::load(&s).unwrap();
    let ctx = build(&s, today(), false).unwrap();
    let r = propose(
        &client,
        MODEL,
        &ctx,
        &plan,
        today(),
        "Rest on the 28th",
        Lang::En,
    )
    .await;
    assert!(matches!(r, Err(Error::Api { status: 400, .. })));
    let b = bodies(&server).await;
    assert_eq!(b.len(), 1);
    assert_eq!(b[0]["provider"]["zdr"], json!(true));
}

#[tokio::test]
async fn fenced_json_review_is_parsed() {
    let (server, client) = server().await;
    let review =
        json!({ "text_markdown": "### Overview\nGood week", "highlights": ["HR under the cap"] });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(
            &format!("```json\n{review}\n```"),
            Some((2000, 300)),
        ))
        .mount(&server)
        .await;
    let ctx = build(&store(), today(), false).unwrap();
    let r = weekly_review(&client, MODEL, &ctx, Lang::En).await.unwrap();
    assert_eq!(r.text_markdown, "### Overview\nGood week");
    assert_eq!(r.highlights, ["HR under the cap"]);
    assert_eq!(r.cost_usd, None);
    assert_eq!(r.tokens.and_then(|t| t.completion), Some(300));
}

#[tokio::test]
async fn lists_model_ids() {
    let (server, client) = server().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(bearer_token(KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [
                { "id": "models/gemini-2.5-flash", "object": "model" },
                { "id": "gpt-4.1-mini", "object": "model" },
                { "id": "gpt-4.1-mini", "object": "model" },
                { "object": "model" },
                { "id": "  ", "object": "model" },
            ]
        })))
        .mount(&server)
        .await;
    assert_eq!(
        client.model_ids().await.unwrap(),
        ["gpt-4.1-mini", "models/gemini-2.5-flash"]
    );

    server.reset().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(404).set_body_string("not found"))
        .mount(&server)
        .await;
    assert!(matches!(
        client.model_ids().await,
        Err(Error::Api { status: 404, .. })
    ));
}

#[test]
fn base_url_needs_https_except_on_this_machine() {
    assert_eq!(
        custom_base_url(" https://generativelanguage.googleapis.com/v1beta/openai/ ").unwrap(),
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );
    assert_eq!(
        custom_base_url("https://api.groq.com/openai/v1").unwrap(),
        "https://api.groq.com/openai/v1"
    );
    for local in [
        "http://localhost:20128/v1",
        "http://127.0.0.1:11434/v1",
        "http://[::1]:8080/v1",
    ] {
        assert_eq!(custom_base_url(local).unwrap(), local);
    }
    for bad in [
        "http://api.openai.com/v1",
        "http://192.168.1.10:8080/v1",
        "http://localhost.evil.com/v1",
        "ftp://example.com",
        "api.openai.com/v1",
        "",
        "https://user:pass@api.openai.com/v1",
        "https://api.openai.com/v1?key=1",
        "https://api.openai.com/v1#x",
    ] {
        assert!(
            matches!(custom_base_url(bad), Err(Error::Invalid(_))),
            "{bad} should be refused"
        );
    }
}

/// The custom settings the user entered for `base`.
fn custom_settings(base: &str) -> AiSettings {
    AiSettings::default()
        .edited(AiSettings {
            provider: Provider::Custom,
            custom_base_url: base.into(),
            custom_model: MODEL.into(),
            consent: true,
            ..AiSettings::default()
        })
        .unwrap()
}

/// The connection test as the settings page runs it: test, record, save, reload.
async fn run_connection_test(server: &MockServer, client: &AiClient) -> AiSettings {
    let db = Store::open_in_memory().unwrap();
    let mut s = custom_settings(&format!("{}/v1", server.uri()));
    s.save(&db).unwrap();
    assert_eq!(s.proposals_supported, None);
    assert!(!s.proposals_enabled());
    let t = test_proposals(client, MODEL).await.unwrap();
    let base = s.custom_base_url.clone();
    assert!(s.record_proposal_test(&base, MODEL, t.supported));
    s.save(&db).unwrap();
    AiSettings::load(&db).unwrap()
}

#[tokio::test]
async fn connection_test_enables_proposals_when_the_answer_validates() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(bearer_token(KEY))
        .and(body_partial_json(json!({ "response_format": { "type": "json_schema", "json_schema": { "name": "plan_proposal" } } })))
        .respond_with(completion(&valid_proposal(), Some((1400, 50))))
        .expect(1)
        .mount(&server)
        .await;
    let s = run_connection_test(&server, &client).await;
    assert_eq!(s.proposals_supported, Some(true));
    assert!(s.proposals_enabled());

    // Only made-up data: the AF Base plan of an empty store, no profile values.
    let b = &bodies(&server).await[0];
    assert!(b.get("provider").is_none());
    assert!(
        b["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("2026-11-28")
    );
}

#[tokio::test]
async fn connection_test_disables_proposals_when_schema_is_ignored() {
    // Like 9router with some models: response_format dropped, plain text back.
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(
            "Sure! I moved your walk to a rest day.",
            Some((1400, 12)),
        ))
        .mount(&server)
        .await;
    let s = run_connection_test(&server, &client).await;
    assert_eq!(s.proposals_supported, Some(false));
    assert!(!s.proposals_enabled());
}

#[tokio::test]
async fn connection_test_disables_proposals_when_the_proposal_is_invalid() {
    let (server, client) = server().await;
    let bad = json!({ "changes": [{ "date": "2026-11-28", "from_kind": "walk", "to_kind": "run", "workout_key": "no_such_workout", "reason": "x" }] });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(completion(&bad.to_string(), None))
        .mount(&server)
        .await;
    let s = run_connection_test(&server, &client).await;
    assert_eq!(s.proposals_supported, Some(false));
}

#[tokio::test]
async fn connection_test_reports_transport_errors() {
    let (server, client) = server().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    assert!(matches!(
        test_proposals(&client, MODEL).await,
        Err(Error::Unauthorized)
    ));
}

#[test]
fn editing_url_or_model_clears_the_test_and_a_new_host_clears_consent() {
    let mut s = custom_settings("https://api.openai.com/v1");
    assert_eq!(s.destination_host().as_deref(), Some("api.openai.com"));
    assert!(s.record_proposal_test("https://api.openai.com/v1", MODEL, true));
    s.consent = true;

    // Other edits keep the test result and consent.
    let same = s
        .edited(AiSettings {
            share_conditions: true,
            proposals_supported: None,
            ..s.clone()
        })
        .unwrap();
    assert_eq!(same.proposals_supported, Some(true));
    assert!(same.consent && same.share_conditions);

    // Another model on the same host: re-test, consent stays.
    let model = s
        .edited(AiSettings {
            custom_model: "gpt-4.1".into(),
            ..s.clone()
        })
        .unwrap();
    assert_eq!(model.proposals_supported, None);
    assert!(model.consent);

    // Another host: re-test and ask for consent again.
    let host = s
        .edited(AiSettings {
            custom_base_url: "https://api.groq.com/openai/v1".into(),
            ..s.clone()
        })
        .unwrap();
    assert_eq!(host.proposals_supported, None);
    assert!(!host.consent);

    // Switching provider keeps both configurations; OpenRouter was never consented to.
    let or = s
        .edited(AiSettings {
            provider: Provider::OpenRouter,
            ..s.clone()
        })
        .unwrap();
    assert_eq!(or.custom_base_url, "https://api.openai.com/v1");
    assert_eq!(or.active_model(), ai::models::DEFAULT_MODEL);
    assert!(or.proposals_enabled() && !or.consent);

    // Consent is remembered per host: consent to OpenRouter, switch away and back.
    let or_ok = or
        .edited(AiSettings {
            consent: true,
            ..or.clone()
        })
        .unwrap();
    assert!(or_ok.consent);
    let back_to_custom = or_ok
        .edited(AiSettings {
            provider: Provider::Custom,
            ..or_ok.clone()
        })
        .unwrap();
    assert!(
        back_to_custom.consent,
        "api.openai.com was consented before"
    );
    let back_to_or = back_to_custom
        .edited(AiSettings {
            provider: Provider::OpenRouter,
            ..back_to_custom.clone()
        })
        .unwrap();
    assert!(back_to_or.consent, "openrouter.ai was consented before");

    // Withdrawing consent on a host forgets it, so switching back asks again.
    let withdrawn = back_to_or
        .edited(AiSettings {
            consent: false,
            ..back_to_or.clone()
        })
        .unwrap();
    assert!(!withdrawn.consent);
    let away = withdrawn
        .edited(AiSettings {
            provider: Provider::Custom,
            ..withdrawn.clone()
        })
        .unwrap();
    let returned = away
        .edited(AiSettings {
            provider: Provider::OpenRouter,
            ..away.clone()
        })
        .unwrap();
    assert!(away.consent && !returned.consent);

    // A test result for settings that changed meanwhile is dropped.
    let mut stale = model.clone();
    assert!(!stale.record_proposal_test("https://api.openai.com/v1", MODEL, true));
    assert_eq!(stale.proposals_supported, None);

    assert!(matches!(
        s.edited(AiSettings {
            custom_base_url: "http://api.openai.com/v1".into(),
            ..s.clone()
        }),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.edited(AiSettings {
            custom_model: "gpt 4".into(),
            ..s.clone()
        }),
        Err(Error::Invalid(_))
    ));
}
