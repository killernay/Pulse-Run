//! Offline tests against a local fake Garmin (wiremock). No request leaves 127.0.0.1.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use chrono::NaiveDate;
use garmin::{Auth, AuthConfig, Client, ClientConfig, Error, Hosts, LoginOutcome, MfaChallenge, Tokens, Transports};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EMAIL: &str = "runner@example.invalid";
const PASSWORD: &str = "right-password";
const IOS_SERVICE: &str = "https://mobile.integration.garmin.com/gcm/ios";

/// An unsigned JWT with `exp` = now + `ttl` seconds.
fn jwt(ttl: i64, client_id: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let b64 = |v: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    format!("{}.{}.sig", b64(&json!({"alg": "none"})), b64(&json!({"exp": now + ttl, "client_id": client_id})))
}

fn auth(server: &MockServer) -> Auth {
    Auth::with_options(Hosts::local(&server.uri()), Transports::plain_only(), AuthConfig::no_delays())
}

fn fast_config() -> ClientConfig {
    ClientConfig {
        min_gap: Duration::ZERO,
        backoff_base: Duration::ZERO,
        max_retry_wait: Duration::from_millis(50),
        ..ClientConfig::default()
    }
}

type Saved = Arc<Mutex<Vec<Tokens>>>;

fn client(server: &MockServer, tokens: Tokens) -> (Client, Saved) {
    let saved: Saved = Arc::default();
    let sink = saved.clone();
    let c = Client::with_options(tokens, move |t| sink.lock().unwrap().push(t.clone()), auth(server), fast_config());
    (c, saved)
}

fn di_tokens(ttl: i64) -> Tokens {
    Tokens {
        di_token: Some(jwt(ttl, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2")),
        di_refresh_token: Some("refresh-old".into()),
        di_client_id: Some("GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2".into()),
        ..Tokens::default()
    }
}

fn sso_ok(ticket: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"responseStatus": {"type": "SUCCESSFUL"}, "serviceTicketId": ticket}))
}

/// DI token endpoint answering any client id for `ticket`.
async fn mount_di_exchange(server: &MockServer, ticket: &str, access: &str) {
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(body_string_contains(format!("service_ticket={ticket}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": access, "refresh_token": "refresh-1"})))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_mobile_blocked(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/mobile/api/login"))
        .respond_with(ResponseTemplate::new(403).set_body_string("<html><title>Attention Required! | Cloudflare</title></html>"))
        .expect(1)
        .mount(server)
        .await;
}

/// Widget embed + sign-in pages; the sign-in POST answers `post_page`.
async fn mount_widget(server: &MockServer, post_page: String) {
    Mock::given(method("GET"))
        .and(path("/sso/embed"))
        .and(query_param("id", "gauth-widget"))
        .respond_with(ResponseTemplate::new(200).insert_header("set-cookie", "GARMIN-SSO=1; Path=/").set_body_string("<html/>"))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/sso/signin"))
        .and(header("cookie", "GARMIN-SSO=1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"<form><input type="hidden" name="_csrf" value="csrf-1" /></form>"#))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/sso/signin"))
        .and(body_string_contains("_csrf=csrf-1"))
        .and(body_string_contains("embed=true"))
        .respond_with(ResponseTemplate::new(200).set_body_string(post_page))
        .expect(1)
        .mount(server)
        .await;
}

fn widget_success(ticket: &str) -> String {
    format!(r#"<html><head><title>Success</title></head><body><script>var u = "https://sso.garmin.com/sso/embed?ticket={ticket}";</script></body></html>"#)
}

fn done(outcome: LoginOutcome) -> Tokens {
    match outcome {
        LoginOutcome::Done(t) => t,
        LoginOutcome::MfaRequired(_) => panic!("unexpected MFA"),
    }
}

fn mfa(outcome: LoginOutcome) -> MfaChallenge {
    match outcome {
        LoginOutcome::MfaRequired(c) => c,
        LoginOutcome::Done(_) => panic!("expected MFA"),
    }
}

// ---------------------------------------------------------------------------- login

#[tokio::test]
async fn login_without_mfa_uses_mobile_flow_and_di_exchange() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mobile/api/login"))
        .and(query_param("clientId", "GCM_IOS_DARK"))
        .and(query_param("service", IOS_SERVICE))
        .and(header("origin", server.uri().as_str()))
        .and(body_partial_json(json!({"username": EMAIL, "password": PASSWORD, "rememberMe": true, "captchaToken": ""})))
        .respond_with(sso_ok("ST-MOBILE"))
        .expect(1)
        .mount(&server)
        .await;
    // The first DI client id is refused, the second one works.
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(body_string_contains("client_id=GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2&"))
        .respond_with(ResponseTemplate::new(400))
        .expect(1)
        .mount(&server)
        .await;
    let basic = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("GARMIN_CONNECT_MOBILE_ANDROID_DI_2024Q4:"));
    let access = jwt(3600, "CLIENT_ID_FROM_JWT");
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(header("authorization", basic.as_str()))
        .and(header("x-garmin-client-platform", "Android"))
        .and(body_string_contains("client_id=GARMIN_CONNECT_MOBILE_ANDROID_DI_2024Q4&"))
        .and(body_string_contains("service_ticket=ST-MOBILE"))
        .and(body_string_contains("service_url=https%3A%2F%2Fmobile.integration.garmin.com%2Fgcm%2Fios"))
        .and(body_string_contains("grant_type=https%3A%2F%2Fconnectapi.garmin.com%2Fdi-oauth2-service%2Foauth%2Fgrant%2Fservice_ticket"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": access, "refresh_token": "refresh-1"})))
        .expect(1)
        .mount(&server)
        .await;

    let tokens = done(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(tokens.di_token.as_deref(), Some(access.as_str()));
    assert_eq!(tokens.di_refresh_token.as_deref(), Some("refresh-1"));
    assert_eq!(tokens.di_client_id.as_deref(), Some("CLIENT_ID_FROM_JWT"));
    assert!(tokens.jwt_web.is_none());
}

#[tokio::test]
async fn login_with_mfa_mobile_challenge_then_code() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mobile/api/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("set-cookie", "SESSIONID=mfa-cookie; Path=/; HttpOnly")
                .set_body_json(json!({"responseStatus": {"type": "MFA_REQUIRED"}, "customerMfaInfo": {"mfaLastMethodUsed": "email"}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/mobile/api/mfa/verifyCode"))
        .and(query_param("clientId", "GCM_IOS_DARK"))
        .and(header("cookie", "SESSIONID=mfa-cookie"))
        .and(body_partial_json(json!({"mfaMethod": "email", "mfaVerificationCode": "123456", "rememberMyBrowser": true})))
        .respond_with(sso_ok("ST-MFA"))
        .expect(1)
        .mount(&server)
        .await;
    let access = jwt(3600, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    mount_di_exchange(&server, "ST-MFA", &access).await;

    let challenge = mfa(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(challenge.method(), "email");
    assert!(!format!("{challenge:?}").contains("mfa-cookie"), "Debug must not leak cookies");

    // The UI holds the challenge between two user actions, possibly serialized.
    let stored = serde_json::to_string(&challenge).unwrap();
    let restored: MfaChallenge = serde_json::from_str(&stored).unwrap();
    let tokens = auth(&server).complete_mfa(restored, " 123456 ").await.unwrap();
    assert_eq!(tokens.di_token.as_deref(), Some(access.as_str()));
}

#[tokio::test]
async fn mfa_wrong_code_is_bad_credentials() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mobile/api/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"responseStatus": {"type": "MFA_REQUIRED"}})))
        .mount(&server)
        .await;
    for p in ["/mobile/api/mfa/verifyCode", "/portal/api/mfa/verifyCode"] {
        Mock::given(method("POST"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"responseStatus": {"type": "INVALID_MFA_CODE"}})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let challenge = mfa(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(challenge.method(), "email", "defaults to email like Python");
    let err = auth(&server).complete_mfa(challenge, "000000").await.unwrap_err();
    assert!(matches!(err, Error::BadCredentials(_)), "{err:?}");
}

#[tokio::test]
async fn login_with_mfa_widget_flow() {
    let server = MockServer::start().await;
    mount_mobile_blocked(&server).await;
    mount_widget(
        &server,
        r#"<html><title>Enter MFA code for login</title><input name="_csrf" value="csrf-mfa"/></html>"#.into(),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/sso/verifyMFA/loginEnterMfaCode"))
        .and(header("cookie", "GARMIN-SSO=1"))
        .and(body_string_contains("mfa-code=654321"))
        .and(body_string_contains("_csrf=csrf-mfa"))
        .and(body_string_contains("fromPage=setupEnterMfaCode"))
        .respond_with(ResponseTemplate::new(200).set_body_string(widget_success("ST-WMFA")))
        .expect(1)
        .mount(&server)
        .await;
    let access = jwt(3600, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    mount_di_exchange(&server, "ST-WMFA", &access).await;

    let challenge = mfa(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    let tokens = auth(&server).complete_mfa(challenge, "654321").await.unwrap();
    assert_eq!(tokens.di_token.as_deref(), Some(access.as_str()));
}

#[tokio::test]
async fn widget_fallback_when_mobile_flow_is_blocked() {
    let server = MockServer::start().await;
    mount_mobile_blocked(&server).await;
    mount_widget(&server, widget_success("ST-WIDGET")).await;
    let embed = format!("{}/sso/embed", server.uri());
    let access = jwt(3600, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(body_string_contains("service_ticket=ST-WIDGET"))
        .and(body_string_contains(format!("service_url={}", url_encode(&embed))))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": access, "refresh_token": "refresh-1"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path("/portal/api/login")).respond_with(ResponseTemplate::new(500)).expect(0).mount(&server).await;

    let tokens = done(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(tokens.di_token.as_deref(), Some(access.as_str()));
}

#[tokio::test]
async fn portal_fallback_when_mobile_and_widget_fail() {
    let server = MockServer::start().await;
    mount_mobile_blocked(&server).await;
    Mock::given(method("GET")).and(path("/sso/embed")).respond_with(ResponseTemplate::new(403)).expect(1).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/portal/sso/en-US/sign-in"))
        .and(query_param("clientId", "GarminConnect"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html/>"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/portal/api/login"))
        .and(query_param("service", format!("{}/app", server.uri()).as_str()))
        .and(body_partial_json(json!({"username": EMAIL})))
        .respond_with(sso_ok("ST-PORTAL"))
        .expect(1)
        .mount(&server)
        .await;
    let access = jwt(3600, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    mount_di_exchange(&server, "ST-PORTAL", &access).await;

    let tokens = done(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(tokens.di_token.as_deref(), Some(access.as_str()));
}

#[tokio::test]
async fn jwt_web_fallback_when_di_exchange_fails() {
    let server = MockServer::start().await;
    mount_mobile_blocked(&server).await;
    mount_widget(&server, widget_success("ST-JWT")).await;
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(4)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/sso/embed"))
        .and(query_param("ticket", "ST-JWT"))
        .respond_with(ResponseTemplate::new(200).insert_header("set-cookie", "JWT_WEB=cookie-jwt; Path=/"))
        .expect(1)
        .mount(&server)
        .await;
    let tokens = done(auth(&server).login(EMAIL, PASSWORD).await.unwrap());
    assert_eq!(tokens.jwt_web.as_deref(), Some("cookie-jwt"));
    assert!(tokens.di_token.is_none());

    // connectapi calls then use the JWT_WEB cookie headers.
    Mock::given(method("GET"))
        .and(path("/userprofile-service/socialProfile"))
        .and(header("cookie", "JWT_WEB=cookie-jwt"))
        .and(header("nk", "NT"))
        .and(header("di-backend", "127.0.0.1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayName": "runner-1"})))
        .expect(1)
        .mount(&server)
        .await;
    let (c, _) = client(&server, tokens);
    assert_eq!(c.display_name().await.unwrap(), "runner-1");
}

#[tokio::test]
async fn bad_password_stops_the_chain() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mobile/api/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"responseStatus": {"type": "INVALID_USERNAME_PASSWORD"}})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET")).and(path("/sso/embed")).respond_with(ResponseTemplate::new(200)).expect(0).mount(&server).await;

    let err = auth(&server).login(EMAIL, "wrong").await.unwrap_err();
    assert!(matches!(err, Error::BadCredentials(_)), "{err:?}");
    assert!(!err.to_string().contains("wrong"), "the password must not appear in errors");
}

#[tokio::test]
async fn widget_bad_password_title_is_bad_credentials() {
    let server = MockServer::start().await;
    mount_mobile_blocked(&server).await;
    mount_widget(&server, "<html><title>Invalid sign in</title></html>".into()).await;
    let err = auth(&server).login(EMAIL, "wrong").await.unwrap_err();
    assert!(matches!(err, Error::BadCredentials(_)), "{err:?}");
}

#[tokio::test]
async fn login_rate_limited_on_every_strategy() {
    let server = MockServer::start().await;
    let rl = || ResponseTemplate::new(429).insert_header("retry-after", "900");
    Mock::given(method("POST")).and(path("/mobile/api/login")).respond_with(rl()).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/sso/embed")).respond_with(rl()).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/portal/sso/en-US/sign-in")).respond_with(rl()).expect(1).mount(&server).await;

    let err = auth(&server).login(EMAIL, PASSWORD).await.unwrap_err();
    match err {
        Error::RateLimited { retry_after } => assert_eq!(retry_after, Some(Duration::from_secs(900))),
        e => panic!("expected RateLimited, got {e:?}"),
    }
}

// ---------------------------------------------------------------------------- client

#[tokio::test]
async fn client_honors_retry_after_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/hrv-service/hrv/2026-11-01"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hrv-service/hrv/2026-11-01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"hrvSummary": {"weeklyAvg": 52}})))
        .mount(&server)
        .await;
    let (c, _) = client(&server, di_tokens(3600));
    let v = c.hrv(day("2026-11-01")).await.unwrap();
    assert_eq!(v["hrvSummary"]["weeklyAvg"], 52);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn client_gives_up_after_bounded_429_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics-service/metrics/trainingreadiness/2026-11-01"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
        .expect(3)
        .mount(&server)
        .await;
    let (c, _) = client(&server, di_tokens(3600));
    let err = c.training_readiness(day("2026-11-01")).await.unwrap_err();
    assert!(matches!(err, Error::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(30)), "{err:?}");
}

#[tokio::test]
async fn client_waits_min_gap_between_requests() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/device-service/deviceservice/mylastused")).respond_with(ResponseTemplate::new(204)).mount(&server).await;
    let config = ClientConfig { min_gap: Duration::from_millis(150), ..fast_config() };
    let c = Client::with_options(di_tokens(3600), |_| {}, auth(&server), config);
    let start = std::time::Instant::now();
    for _ in 0..3 {
        assert_eq!(c.device_last_used().await.unwrap(), Value::Null);
    }
    assert!(start.elapsed() >= Duration::from_millis(300), "two gaps of 150 ms");
}

#[tokio::test]
async fn refresh_before_expiry() {
    let server = MockServer::start().await;
    let new_access = jwt(3600, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    let basic = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2:"));
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(header("authorization", basic.as_str()))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=refresh-old"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": new_access, "refresh_token": "refresh-new"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/userprofile-service/socialProfile"))
        .and(header("authorization", format!("Bearer {new_access}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayName": "runner-1"})))
        .expect(2)
        .mount(&server)
        .await;

    // Expires in 5 minutes, inside the 15-minute margin.
    let (c, saved) = client(&server, di_tokens(300));
    assert_eq!(c.display_name().await.unwrap(), "runner-1");
    assert_eq!(c.display_name().await.unwrap(), "runner-1");
    let saved = saved.lock().unwrap();
    assert_eq!(saved.len(), 1, "one refresh, one callback");
    assert_eq!(saved[0].di_refresh_token.as_deref(), Some("refresh-new"));
    assert_eq!(saved[0].di_token.as_deref(), Some(new_access.as_str()));
}

#[tokio::test]
async fn refresh_once_on_401() {
    let server = MockServer::start().await;
    let old = di_tokens(3600);
    let old_bearer = format!("Bearer {}", old.di_token.as_deref().unwrap());
    let new_access = jwt(7200, "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2");
    Mock::given(method("GET"))
        .and(path("/workout-service/workouts"))
        .and(header("authorization", old_bearer.as_str()))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": new_access})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/workout-service/workouts"))
        .and(query_param("start", "0"))
        .and(query_param("limit", "100"))
        .and(header("authorization", format!("Bearer {new_access}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"workoutId": 1}])))
        .expect(1)
        .mount(&server)
        .await;

    let (c, saved) = client(&server, old);
    assert_eq!(c.workouts(0, 100).await.unwrap(), json!([{"workoutId": 1}]));
    let saved = saved.lock().unwrap();
    assert_eq!(saved.len(), 1);
    // Garmin sent no new refresh token: the old one is kept.
    assert_eq!(saved[0].di_refresh_token.as_deref(), Some("refresh-old"));
}

#[tokio::test]
async fn session_dead_when_refresh_is_refused() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/userprofile-service/socialProfile")).respond_with(ResponseTemplate::new(401)).expect(1).mount(&server).await;
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})))
        .expect(1)
        .mount(&server)
        .await;
    let (c, saved) = client(&server, di_tokens(3600));
    let err = c.social_profile().await.unwrap_err();
    assert!(matches!(err, Error::SessionDead(_)), "{err:?}");
    assert!(saved.lock().unwrap().is_empty(), "nothing to save");
}

#[tokio::test]
async fn session_dead_on_second_401() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/userprofile-service/socialProfile")).respond_with(ResponseTemplate::new(401)).expect(2).mount(&server).await;
    Mock::given(method("POST"))
        .and(path("/di-oauth2-service/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token": jwt(3600, "X")})))
        .expect(1)
        .mount(&server)
        .await;
    let (c, _) = client(&server, di_tokens(3600));
    let err = c.social_profile().await.unwrap_err();
    assert!(matches!(err, Error::SessionDead(_)), "{err:?}");
}

#[tokio::test]
async fn refresh_network_problem_keeps_valid_token() {
    let server = MockServer::start().await;
    // Inside the margin but not expired; the refresh host fails with 503.
    Mock::given(method("POST")).and(path("/di-oauth2-service/oauth/token")).respond_with(ResponseTemplate::new(503)).expect(1).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/userprofile-service/socialProfile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayName": "runner-1"})))
        .expect(1)
        .mount(&server)
        .await;
    let (c, saved) = client(&server, di_tokens(300));
    assert_eq!(c.display_name().await.unwrap(), "runner-1");
    assert!(saved.lock().unwrap().is_empty());
}

#[tokio::test]
async fn forbidden_is_blocked_and_other_errors_are_http() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/activity-service/activity/1/splits")).respond_with(ResponseTemplate::new(403)).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/activity-service/activity/2/splits"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Activity not found"})))
        .mount(&server)
        .await;
    let (c, _) = client(&server, di_tokens(3600));
    assert!(matches!(c.activity_splits(1).await.unwrap_err(), Error::Blocked(_)));
    match c.activity_splits(2).await.unwrap_err() {
        Error::Http { status: 404, body } => assert_eq!(body, "Activity not found"),
        e => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn workout_upload_schedule_unschedule_delete() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/workout-service/workout"))
        .and(body_partial_json(json!({"workoutName": "AF Base", "sportType": {"sportTypeKey": "running"}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"workoutId": 42, "workoutName": "AF Base"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/workout-service/schedule/42"))
        .and(body_partial_json(json!({"date": "2026-12-01"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"workoutScheduleId": 7})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/calendar-service/year/2026/month/11"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"calendarItems": []})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE")).and(path("/workout-service/schedule/7")).respond_with(ResponseTemplate::new(204)).expect(1).mount(&server).await;
    Mock::given(method("DELETE")).and(path("/workout-service/workout/42")).respond_with(ResponseTemplate::new(204)).expect(1).mount(&server).await;

    let (c, _) = client(&server, di_tokens(3600));
    use garmin::workout::{Workout, cooldown, interval, recovery, repeat, warmup};
    let w = Workout::running(
        "AF Base",
        2400,
        vec![warmup(300.0, 1, None), repeat(10, vec![interval(180.0, 3, None), recovery(60.0, 4, None)], 2), cooldown(300.0, 5, None)],
    );
    let up = c.upload_workout(&w).await.unwrap();
    assert_eq!(up.workout_id, 42);
    let sched = c.schedule_workout(42, day("2026-12-01")).await.unwrap();
    assert_eq!(sched["workoutScheduleId"], 7);
    assert_eq!(c.scheduled_workouts(2026, 12).await.unwrap()["calendarItems"], json!([]));
    c.unschedule_workout(7).await.unwrap();
    c.delete_workout(42).await.unwrap();
}

#[tokio::test]
async fn daily_endpoints_paths_and_params() {
    let server = MockServer::start().await;
    let ok = |v: Value| ResponseTemplate::new(200).set_body_json(v);
    Mock::given(method("GET"))
        .and(path("/usersummary-service/usersummary/daily/runner%201"))
        .and(query_param("calendarDate", "2026-11-01"))
        .respond_with(ok(json!({"totalSteps": 1})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/userstats-service/wellness/daily/runner%201"))
        .and(query_param("metricId", "60"))
        .and(query_param("fromDate", "2026-11-01"))
        .respond_with(ok(json!({"allMetrics": {}})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/wellness-service/wellness/dailySleepData/runner%201"))
        .and(query_param("nonSleepBufferMinutes", "60"))
        .respond_with(ok(json!({"dailySleepDTO": {}})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics-service/metrics/maxmet/daily/2026-11-01/2026-11-01"))
        .respond_with(ok(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    // 30 days → two steps requests (28 + 2).
    Mock::given(method("GET"))
        .and(path("/usersummary-service/stats/steps/daily/2026-10-01/2026-10-28"))
        .respond_with(ok(json!([{"calendarDate": "2026-10-01"}])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/usersummary-service/stats/steps/daily/2026-10-29/2026-10-30"))
        .respond_with(ok(json!([{"calendarDate": "2026-10-29"}])))
        .expect(1)
        .mount(&server)
        .await;
    // activities_by_date pages until an empty page.
    Mock::given(method("GET"))
        .and(path("/activitylist-service/activities/search/activities"))
        .and(query_param("startDate", "2026-10-01"))
        .and(query_param("start", "0"))
        .respond_with(ok(json!(vec![json!({"activityId": 1}); 20])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/activitylist-service/activities/search/activities"))
        .and(query_param("startDate", "2026-10-01"))
        .and(query_param("start", "20"))
        .respond_with(ok(json!([])))
        .expect(1)
        .mount(&server)
        .await;

    let (c, _) = client(&server, di_tokens(3600));
    let d = day("2026-11-01");
    c.daily_stats("runner 1", d).await.unwrap();
    c.resting_hr("runner 1", d).await.unwrap();
    c.sleep("runner 1", d).await.unwrap();
    c.max_metrics(d).await.unwrap();
    assert_eq!(c.daily_steps(day("2026-10-01"), day("2026-10-30")).await.unwrap().as_array().unwrap().len(), 2);
    assert_eq!(c.activities_by_date(day("2026-10-01"), Some(day("2026-10-31")), None).await.unwrap().len(), 20);
    assert!(matches!(c.activities(0, 0).await.unwrap_err(), Error::InvalidInput(_)));
}

#[tokio::test]
async fn personal_api_key_exchange_and_reads() {
    let server = MockServer::start().await;
    let access = jwt(24 * 3600, "PERSONAL");
    Mock::given(method("POST"))
        .and(path("/personalapitoken-service/personal-api/personal-api-key/token"))
        .and(header("authorization", "ApiKey key-1"))
        .and(header("accept", "*/*"))
        .respond_with(ResponseTemplate::new(200).set_body_string(access.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hrv-service/hrv/daily/2026-11-01/2026-11-02"))
        .and(header("authorization", format!("Bearer {access}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"hrvSummaries": [{"calendarDate": "2026-11-01"}]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/usersummary-service/v2/dailysummaries"))
        .and(query_param("startDate", "2026-11-01"))
        .and(query_param("endDate", "2026-11-02"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": []})))
        .expect(1)
        .mount(&server)
        .await;

    let personal = auth(&server).exchange_api_key("key-1").await.unwrap();
    assert!(personal.expires_at.is_some());
    let (c, _) = client(&server, Tokens::from_personal(personal));
    let hrv = c.personal_hrv(day("2026-11-01"), day("2026-11-02")).await.unwrap();
    assert_eq!(hrv["hrvSummaries"].as_array().unwrap().len(), 1);
    c.personal_daily_summaries(day("2026-11-01"), day("2026-11-02")).await.unwrap();
    // No connectapi login in these tokens.
    assert!(matches!(c.social_profile().await.unwrap_err(), Error::SessionDead(_)));
}

#[tokio::test]
async fn personal_api_key_refused_is_session_dead() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/personalapitoken-service/personal-api/personal-api-key/token"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    assert!(matches!(auth(&server).exchange_api_key("expired").await.unwrap_err(), Error::SessionDead(_)));
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
