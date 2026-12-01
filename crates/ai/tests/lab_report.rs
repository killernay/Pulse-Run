//! Lab-report extraction against a local fake endpoint (wiremock). Synthetic report text
//! only; no request leaves 127.0.0.1.

use ai::client::{AiClient, http_client};
use ai::lab_report::{LAB_MAX_TOKENS, SCHEMA_NAME, extract};
use ai::{Error, Lang};
use serde_json::{Value, json};
use wiremock::matchers::{bearer_token, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const KEY: &str = "sk-or-test-key";
const MODEL: &str = "anthropic/claude-sonnet-5.5";

/// What the device sends: the results table after header stripping (fictional values).
const TEXT: &str = "วันที่ตรวจ: 15/11/2569\n\
น้ำตาลในเลือด (FBS)\t1l8\tmg/dL\t70-100\n\
แอลดีแอล (LDL-C)\t131\tmg/dL\t๔130\n\
ฮีโมโกลบิน (Hemoglobin)\t14.2\tg/dL\t13.0-17.0\n\
ฮีโมโกลบินเอวันซี (HbA1c)\t5.6\t4.0-6.0";

fn completion(content: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "id": "gen-1",
        "model": MODEL,
        "choices": [{ "index": 0, "finish_reason": "stop", "message": { "role": "assistant", "content": content } }],
        "usage": { "prompt_tokens": 700, "completion_tokens": 400, "cost": 0.004 },
    }))
}

fn model_rows() -> String {
    json!({
        "collected_on": "2569-11-15",
        "rows": [
            { "key": "fbs", "name": "FBS", "value": 118, "unit": "mg/dL", "ref_low": 70, "ref_high": 100,
              "uncertain": true, "reason": "OCR read \"1l8\"" },
            { "key": "ldl_c", "name": "LDL-C", "value": 131, "unit": "mg/dL", "ref_low": null, "ref_high": 130,
              "uncertain": true, "reason": "\"<\" was read as \"๔\"" },
            { "key": "hb", "name": "Hemoglobin", "value": 14.2, "unit": "g/dL", "ref_low": 13.0, "ref_high": 17.0,
              "uncertain": false, "reason": "" },
            { "key": "hba1c", "name": "HbA1c", "value": 5.6, "unit": "", "ref_low": 4.0, "ref_high": 6.0,
              "uncertain": false, "reason": "" }
        ]
    })
    .to_string()
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    reqs.iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[tokio::test]
async fn request_carries_the_schema_and_only_the_given_text() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(bearer_token(KEY))
        .respond_with(completion(&model_rows()))
        .expect(1)
        .mount(&server)
        .await;
    let client = AiClient::openrouter_at(http_client(), &server.uri(), KEY);
    let x = extract(&client, MODEL, TEXT, Lang::En).await.unwrap();
    assert_eq!(x.model, MODEL);
    assert_eq!(x.cost_usd, Some(0.004));

    let b = &bodies(&server).await[0];
    assert_eq!(b["max_tokens"], json!(LAB_MAX_TOKENS));
    assert_eq!(b["provider"]["zdr"], json!(true));
    let rf = &b["response_format"];
    assert_eq!(rf["type"], json!("json_schema"));
    assert_eq!(rf["json_schema"]["name"], json!(SCHEMA_NAME));
    assert_eq!(rf["json_schema"]["strict"], json!(true));
    let item = &rf["json_schema"]["schema"]["properties"]["rows"]["items"];
    assert_eq!(
        item["required"],
        json!(["key", "name", "value", "unit", "ref_low", "ref_high", "uncertain", "reason"])
    );
    assert_eq!(item["properties"]["uncertain"]["type"], json!("boolean"));
    let messages = b["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], json!("system"));
    assert!(messages[0]["content"].as_str().unwrap().contains("๔"));
    assert_eq!(messages[1], json!({ "role": "user", "content": TEXT }));
}

#[tokio::test]
async fn rows_are_parsed_with_their_uncertain_flags() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(completion(&format!("```json\n{}\n```", model_rows())))
        .mount(&server)
        .await;
    let client = AiClient::custom(http_client(), &server.uri(), KEY);
    let x = extract(&client, MODEL, TEXT, Lang::En).await.unwrap();
    // Buddhist-era year converted; keys mapped to the app's keys.
    assert_eq!(x.collected_on.as_deref(), Some("2026-11-15"));
    let got: Vec<(&str, Option<f64>, bool, &str)> = x
        .rows
        .iter()
        .map(|r| (r.key.as_str(), r.value, r.uncertain, r.reason.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("fbs", Some(118.0), true, "OCR read \"1l8\""),
            ("ldl", Some(131.0), true, "\"<\" was read as \"๔\""),
            ("hb", Some(14.2), false, ""),
            // No unit: code marks it even though the model did not.
            ("hba1c", Some(5.6), true, "No unit found"),
        ]
    );
    assert_eq!((x.rows[1].ref_low, x.rows[1].ref_high), (None, Some(130.0)));
    assert!(x.tokens.is_some());
}

#[tokio::test]
async fn unusable_answers_and_empty_text_are_errors() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(completion("I could not read the report."))
        .mount(&server)
        .await;
    let client = AiClient::openrouter_at(http_client(), &server.uri(), KEY);
    assert!(matches!(
        extract(&client, MODEL, TEXT, Lang::Th).await,
        Err(Error::BadOutput(_))
    ));
    assert!(matches!(
        extract(&client, MODEL, "  \n", Lang::Th).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(bodies(&server).await.len(), 1);
}
