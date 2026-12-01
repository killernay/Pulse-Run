//! Garmin SSO login, MFA, DI token exchange/refresh and Personal API key exchange.
//!
//! Port of the auth engine in python-garminconnect 0.3.2 (`garminconnect/client.py`, MIT,
//! see NOTICE). Strategy chain, in order; only bad credentials and an MFA prompt stop it:
//!
//! 1. mobile iOS JSON login, once per impersonated fingerprint (`impersonate` feature) then plain
//! 2. SSO embed widget HTML login (Chrome fingerprint when available, else plain)
//! 3. portal web JSON login, once per impersonated fingerprint then plain
//!
//! Every successful SSO login yields a CAS service ticket that is exchanged for DI OAuth2
//! tokens at `diauth.garmin.com`, falling back to the `JWT_WEB` cookie when that fails.

use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine as _;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::error::{Error, Result, redact_preview};
use crate::hosts::Hosts;
use crate::http::{Fingerprint, HttpRequest, HttpResponse, Method, TransportError, Transports};
use crate::session::{CookieJar, Session};
use crate::tokens::{PersonalApiToken, Tokens, jwt_client_id, jwt_exp, now_unix};

// -- iOS mobile app constants --
pub(crate) const IOS_SSO_CLIENT_ID: &str = "GCM_IOS_DARK";
pub(crate) const IOS_SERVICE_URL: &str = "https://mobile.integration.garmin.com/gcm/ios";
const IOS_LOGIN_UA: &str =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";

// -- Portal (fallback) constants --
pub(crate) const PORTAL_SSO_CLIENT_ID: &str = "GarminConnect";
const DESKTOP_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

// -- Native (DI) API constants --
const NATIVE_API_USER_AGENT: &str = "GCM-Android-5.23";
const NATIVE_X_GARMIN_USER_AGENT: &str =
    "com.garmin.android.apps.connectmobile/5.23; ; Google/sdk_gphone64_arm64/google; Android/33; Dalvik/2.1.0";
pub(crate) const DI_GRANT_TYPE: &str = "https://connectapi.garmin.com/di-oauth2-service/oauth/grant/service_ticket";
pub(crate) const DI_CLIENT_IDS: [&str; 4] = [
    "GARMIN_CONNECT_MOBILE_ANDROID_DI_2025Q2",
    "GARMIN_CONNECT_MOBILE_ANDROID_DI_2024Q4",
    "GARMIN_CONNECT_MOBILE_ANDROID_DI",
    "GARMIN_CONNECT_MOBILE_IOS_DI",
];

/// Personal API: trade a key for a 24 h access token.
pub(crate) const PERSONAL_TOKEN_PATH: &str = "/personalapitoken-service/personal-api/personal-api-key/token";
const PERSONAL_TTL_SECS: i64 = 24 * 60 * 60;

static CSRF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"name="_csrf"\s+value="(.+?)""#).expect("regex"));
static TITLE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<title>(.+?)</title>").expect("regex"));
static TICKET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"embed\?ticket=([^"]+)""#).expect("regex"));

/// Headers the Garmin Connect Android app sends to connectapi and diauth.
pub(crate) fn native_headers() -> [(&'static str, &'static str); 8] {
    [
        ("User-Agent", NATIVE_API_USER_AGENT),
        ("X-Garmin-User-Agent", NATIVE_X_GARMIN_USER_AGENT),
        ("X-Garmin-Paired-App-Version", "10861"),
        ("X-Garmin-Client-Platform", "Android"),
        ("X-App-Ver", "10861"),
        ("X-Lang", "en"),
        ("X-GCExperience", "GC5"),
        ("Accept-Language", "en-US,en;q=0.9"),
    ]
}

fn basic_auth(client_id: &str) -> String {
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{client_id}:")))
}

/// Login tuning. The anti-WAF delays mimic a person reading the page before typing; Python
/// uses 3–8 s for the widget and 10–20 s for the portal flow.
#[derive(Clone, Debug)]
pub struct AuthConfig {
    pub widget_delay: (Duration, Duration),
    pub portal_delay: (Duration, Duration),
    /// Per-request timeout.
    pub timeout: Duration,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            widget_delay: (Duration::from_secs(3), Duration::from_secs(8)),
            portal_delay: (Duration::from_secs(10), Duration::from_secs(20)),
            timeout: Duration::from_secs(30),
        }
    }
}

impl AuthConfig {
    /// No anti-WAF delays; for fake servers only.
    pub fn no_delays() -> Self {
        Self { widget_delay: (Duration::ZERO, Duration::ZERO), portal_delay: (Duration::ZERO, Duration::ZERO), ..Self::default() }
    }
}

/// Result of [`Auth::login`].
#[derive(Debug)]
pub enum LoginOutcome {
    Done(Tokens),
    /// Garmin sent a code (see [`MfaChallenge::method`]); call [`Auth::complete_mfa`].
    MfaRequired(MfaChallenge),
}

impl LoginOutcome {
    /// The tokens, or [`Error::MfaRequired`] for callers that cannot prompt for a code.
    pub fn into_tokens(self) -> Result<Tokens> {
        match self {
            LoginOutcome::Done(t) => Ok(t),
            LoginOutcome::MfaRequired(_) => Err(Error::MfaRequired),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum MfaFlow {
    Ios,
    Portal,
    Widget,
}

/// Everything needed to finish an MFA login later, possibly in another process: the SSO
/// cookies, the login parameters and the client fingerprint that started it.
///
/// It holds session cookies, so treat it like a password: keep it in memory or private
/// storage, and drop it after [`Auth::complete_mfa`]. `Debug` redacts it.
#[derive(Clone, Serialize, Deserialize)]
pub struct MfaChallenge {
    flow: MfaFlow,
    method: String,
    login_params: Vec<(String, String)>,
    post_headers: Vec<(String, String)>,
    service_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    widget_csrf: Option<String>,
    fingerprint: Fingerprint,
    cookies: CookieJar,
    created_at: i64,
}

impl MfaChallenge {
    /// How Garmin sent the code (`"email"`, `"sms"`, …) as reported by the SSO.
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Unix seconds when the challenge was issued.
    pub fn created_at(&self) -> i64 {
        self.created_at
    }
}

impl std::fmt::Debug for MfaChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfaChallenge")
            .field("flow", &self.flow)
            .field("method", &self.method)
            .field("fingerprint", &self.fingerprint)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

/// How one login step failed.
enum Step {
    /// Stop the chain (bad credentials, or a login that succeeded but could not be turned
    /// into tokens).
    Fatal(Error),
    RateLimited(Option<Duration>),
    /// Try the next strategy.
    Soft(Error),
}

impl From<TransportError> for Step {
    fn from(e: TransportError) -> Self {
        Step::Soft(Error::Network(e.0))
    }
}

impl From<Step> for Error {
    fn from(s: Step) -> Self {
        match s {
            Step::Fatal(e) | Step::Soft(e) => e,
            Step::RateLimited(retry_after) => Error::RateLimited { retry_after },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Mobile,
    Widget,
    Portal,
}

/// The parsed answer of the mobile/portal JSON login and MFA endpoints.
enum SsoJson {
    Ticket(String),
    Mfa(String),
}

/// Garmin authentication. Cheap to clone.
#[derive(Clone, Debug, Default)]
pub struct Auth {
    hosts: Hosts,
    transports: Transports,
    config: AuthConfig,
}

impl Auth {
    /// Real Garmin hosts, platform transports, default delays.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_options(hosts: Hosts, transports: Transports, config: AuthConfig) -> Self {
        Self { hosts, transports, config }
    }

    pub fn hosts(&self) -> &Hosts {
        &self.hosts
    }

    pub(crate) fn transports(&self) -> &Transports {
        &self.transports
    }

    /// Signs in with email and password.
    ///
    /// Returns [`LoginOutcome::MfaRequired`] when the account uses two-step verification;
    /// pass the challenge and the code the user received to [`Auth::complete_mfa`].
    /// Errors: [`Error::BadCredentials`] (stops at once), [`Error::RateLimited`] (every
    /// strategy got 429), [`Error::Network`] (every strategy failed to connect), otherwise
    /// [`Error::Blocked`]. Never call this in a loop: Garmin locks the account's sign-in
    /// after a few attempts.
    pub async fn login(&self, email: &str, password: &str) -> Result<LoginOutcome> {
        let mut attempted = 0usize;
        let mut rate_limited = 0usize;
        let mut retry_after = None;
        let mut only_network = true;
        let mut last_err: Option<Error> = None;

        for (flow, fp) in self.plan() {
            let Some(transport) = self.transports.get(fp) else { continue };
            attempted += 1;
            let mut session = Session::new(transport, fp);
            let result = match flow {
                Flow::Mobile => self.mobile_login(&mut session, email, password).await,
                Flow::Widget => self.widget_login(&mut session, email, password).await,
                Flow::Portal => self.portal_login(&mut session, email, password).await,
            };
            match result {
                Ok(outcome) => return Ok(outcome),
                Err(Step::Fatal(e)) => return Err(e),
                Err(Step::RateLimited(ra)) => {
                    rate_limited += 1;
                    only_network = false;
                    retry_after = ra.or(retry_after);
                }
                Err(Step::Soft(e)) => {
                    only_network &= matches!(e, Error::Network(_));
                    last_err = Some(e);
                }
            }
        }

        if attempted > 0 && rate_limited == attempted {
            return Err(Error::RateLimited { retry_after });
        }
        match last_err {
            Some(Error::Network(m)) if only_network => Err(Error::Network(m)),
            Some(e) => Err(Error::Blocked(format!("all {attempted} login strategies failed; last: {e}"))),
            None => Err(Error::Blocked(format!("all {attempted} login strategies were rate limited or refused"))),
        }
    }

    /// The strategy chain for this build: each impersonated fingerprint first, then plain.
    fn plan(&self) -> Vec<(Flow, Fingerprint)> {
        let mut plan = Vec::new();
        for fp in [Fingerprint::SafariIos, Fingerprint::Safari, Fingerprint::Chrome, Fingerprint::Plain] {
            plan.push((Flow::Mobile, fp));
        }
        // Python runs the widget only with curl_cffi (chrome); without impersonation we
        // still try it over plain HTTPS rather than skipping it.
        let widget_fp = if self.transports.get(Fingerprint::Chrome).is_some() { Fingerprint::Chrome } else { Fingerprint::Plain };
        plan.push((Flow::Widget, widget_fp));
        for fp in [Fingerprint::Safari, Fingerprint::SafariIos, Fingerprint::Chrome, Fingerprint::Edge, Fingerprint::Plain] {
            plan.push((Flow::Portal, fp));
        }
        plan
    }

    fn sso_url(&self, path: &str) -> Url {
        Url::parse(&format!("{}{}", self.hosts.sso, path)).expect("valid SSO URL")
    }

    fn portal_service_url(&self) -> String {
        format!("{}/app", self.hosts.connect)
    }

    // ------------------------------------------------------------------ mobile

    async fn mobile_login(&self, s: &mut Session, email: &str, password: &str) -> Result<LoginOutcome, Step> {
        let params = vec![
            ("clientId".to_string(), IOS_SSO_CLIENT_ID.to_string()),
            ("locale".to_string(), "en-US".to_string()),
            ("service".to_string(), IOS_SERVICE_URL.to_string()),
        ];
        let headers = vec![
            ("User-Agent".to_string(), IOS_LOGIN_UA.to_string()),
            ("Accept".to_string(), "application/json, text/plain, */*".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Origin".to_string(), self.hosts.sso.clone()),
        ];
        let req = HttpRequest::new(Method::Post, self.sso_url("/mobile/api/login"))
            .query(params.iter().map(|(k, v)| (k, v)))
            .headers(headers.clone())
            .json(&login_body(email, password))
            .timeout(self.config.timeout);
        let resp = s.send(req).await?;
        match classify_sso_json(&resp, "mobile login")? {
            SsoJson::Ticket(ticket) => self.establish(s, &ticket, IOS_SERVICE_URL).await.map(LoginOutcome::Done),
            SsoJson::Mfa(method) => Ok(self.challenge(s, MfaFlow::Ios, method, params, headers, IOS_SERVICE_URL.into(), None)),
        }
    }

    // ------------------------------------------------------------------ portal

    async fn portal_login(&self, s: &mut Session, email: &str, password: &str) -> Result<LoginOutcome, Step> {
        let service = self.portal_service_url();
        let signin = format!("{}/portal/sso/en-US/sign-in", self.hosts.sso);
        let get = HttpRequest::new(Method::Get, Url::parse(&signin).expect("valid URL"))
            .query([("clientId", PORTAL_SSO_CLIENT_ID), ("service", service.as_str())])
            .headers([
                ("User-Agent", DESKTOP_USER_AGENT),
                ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
                ("Accept-Language", "en-US,en;q=0.9"),
            ])
            .timeout(self.config.timeout);
        let r = s.send(get).await?;
        if r.status == 429 {
            return Err(Step::RateLimited(crate::client::retry_after(&r)));
        }

        jitter_sleep(self.config.portal_delay).await;

        let params = vec![
            ("clientId".to_string(), PORTAL_SSO_CLIENT_ID.to_string()),
            ("locale".to_string(), "en-US".to_string()),
            ("service".to_string(), service.clone()),
        ];
        let headers = vec![
            ("User-Agent".to_string(), DESKTOP_USER_AGENT.to_string()),
            ("Accept".to_string(), "application/json, text/plain, */*".to_string()),
            ("Accept-Language".to_string(), "en-US,en;q=0.9".to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
            ("Origin".to_string(), self.hosts.sso.clone()),
            ("Referer".to_string(), format!("{signin}?clientId={PORTAL_SSO_CLIENT_ID}&service={service}")),
        ];
        let req = HttpRequest::new(Method::Post, self.sso_url("/portal/api/login"))
            .query(params.iter().map(|(k, v)| (k, v)))
            .headers(headers.clone())
            .json(&login_body(email, password))
            .timeout(self.config.timeout);
        let resp = s.send(req).await?;
        match classify_sso_json(&resp, "portal login")? {
            SsoJson::Ticket(ticket) => self.establish(s, &ticket, &service).await.map(LoginOutcome::Done),
            SsoJson::Mfa(method) => Ok(self.challenge(s, MfaFlow::Portal, method, params, headers, service, None)),
        }
    }

    // ------------------------------------------------------------------ widget

    async fn widget_login(&self, s: &mut Session, email: &str, password: &str) -> Result<LoginOutcome, Step> {
        let sso_base = format!("{}/sso", self.hosts.sso);
        let embed = format!("{sso_base}/embed");
        let signin_params = widget_signin_params(&embed);

        // 1. embed page for the session cookies
        let r = s
            .send(
                HttpRequest::new(Method::Get, Url::parse(&embed).expect("valid URL"))
                    .query([("id", "gauth-widget"), ("embedWidget", "true"), ("gauthHost", sso_base.as_str())])
                    .timeout(self.config.timeout),
            )
            .await?;
        if r.status == 429 {
            return Err(Step::RateLimited(crate::client::retry_after(&r)));
        }
        if !r.is_success() {
            return Err(Step::Soft(status_error(r.status, "widget embed page")));
        }

        // 2. sign-in page for the CSRF token
        let r = s
            .send(
                HttpRequest::new(Method::Get, Url::parse(&format!("{sso_base}/signin")).expect("valid URL"))
                    .query(signin_params.iter().map(|(k, v)| (k, v)))
                    .header("Referer", embed.as_str())
                    .timeout(self.config.timeout),
            )
            .await?;
        if r.status == 429 {
            return Err(Step::RateLimited(crate::client::retry_after(&r)));
        }
        let text = r.text();
        let Some(csrf) = CSRF_RE.captures(&text).map(|c| c[1].to_string()) else {
            return Err(Step::Soft(Error::Blocked(format!("widget sign-in page (HTTP {}) has no CSRF token", r.status))));
        };

        jitter_sleep(self.config.widget_delay).await;

        // 3. post the credentials
        let r = s
            .send(
                HttpRequest::new(Method::Post, Url::parse(&format!("{sso_base}/signin")).expect("valid URL"))
                    .query(signin_params.iter().map(|(k, v)| (k, v)))
                    .header("Referer", r.url.as_str())
                    .form([("username", email), ("password", password), ("embed", "true"), ("_csrf", csrf.as_str())])
                    .timeout(self.config.timeout),
            )
            .await?;
        if r.status == 429 {
            return Err(Step::RateLimited(crate::client::retry_after(&r)));
        }
        let text = r.text();
        let title = TITLE_RE.captures(&text).map(|c| c[1].to_string()).unwrap_or_default();
        let lower = title.to_lowercase();
        if ["bad gateway", "service unavailable", "cloudflare", "502", "503"].iter().any(|h| lower.contains(h)) {
            return Err(Step::Soft(Error::Blocked(format!("widget login: server error page '{title}'"))));
        }
        if ["locked", "invalid", "incorrect", "account error"].iter().any(|h| lower.contains(h)) {
            return Err(Step::Fatal(Error::BadCredentials(format!("widget login: '{title}'"))));
        }
        if title.contains("MFA") {
            let Some(mfa_csrf) = CSRF_RE.captures(&text).map(|c| c[1].to_string()) else {
                return Err(Step::Fatal(Error::Blocked("widget MFA page has no CSRF token".into())));
            };
            let headers = vec![("Referer".to_string(), r.url.to_string())];
            return Ok(self.challenge(s, MfaFlow::Widget, "email".into(), signin_params, headers, embed, Some(mfa_csrf)));
        }
        if title != "Success" {
            return Err(Step::Soft(Error::Blocked(format!(
                "widget login: unexpected page title '{}' (HTTP {})",
                redact_preview(&title),
                r.status
            ))));
        }
        let Some(ticket) = TICKET_RE.captures(&text).map(|c| c[1].to_string()) else {
            return Err(Step::Soft(Error::Decode("widget login: success page has no service ticket".into())));
        };
        self.establish(s, &ticket, &embed).await.map(LoginOutcome::Done)
    }

    #[allow(clippy::too_many_arguments)]
    fn challenge(
        &self,
        s: &Session,
        flow: MfaFlow,
        method: String,
        login_params: Vec<(String, String)>,
        post_headers: Vec<(String, String)>,
        service_url: String,
        widget_csrf: Option<String>,
    ) -> LoginOutcome {
        LoginOutcome::MfaRequired(MfaChallenge {
            flow,
            method,
            login_params,
            post_headers,
            service_url,
            widget_csrf,
            fingerprint: s.fingerprint,
            cookies: s.jar.clone(),
            created_at: now_unix(),
        })
    }

    // ------------------------------------------------------------------ MFA

    /// Finishes an MFA login with the code the user received.
    ///
    /// iOS/portal challenges try the matching `/{mobile|portal}/api/mfa/verifyCode` endpoint
    /// first and the other one second (they sit in different rate-limit buckets).
    /// A rejected code is [`Error::BadCredentials`].
    pub async fn complete_mfa(&self, challenge: MfaChallenge, code: &str) -> Result<Tokens> {
        let code = code.trim();
        let (fp, transport) = self
            .transports
            .get_or_plain(challenge.fingerprint)
            .ok_or_else(|| Error::InvalidInput("no HTTP transport available".into()))?;
        let mut s = Session::with_jar(transport, fp, challenge.cookies.clone());
        let result = match challenge.flow {
            MfaFlow::Widget => self.complete_mfa_widget(&mut s, &challenge, code).await,
            MfaFlow::Ios | MfaFlow::Portal => self.complete_mfa_json(&mut s, &challenge, code).await,
        };
        result.map_err(Error::from)
    }

    async fn complete_mfa_widget(&self, s: &mut Session, c: &MfaChallenge, code: &str) -> Result<Tokens, Step> {
        let csrf = c.widget_csrf.as_deref().ok_or_else(|| Step::Fatal(Error::BadCredentials("widget MFA: missing CSRF token".into())))?;
        let r = s
            .send(
                HttpRequest::new(Method::Post, self.sso_url("/sso/verifyMFA/loginEnterMfaCode"))
                    .query(c.login_params.iter().map(|(k, v)| (k, v)))
                    .headers(c.post_headers.clone())
                    .form([("mfa-code", code), ("embed", "true"), ("_csrf", csrf), ("fromPage", "setupEnterMfaCode")])
                    .timeout(self.config.timeout),
            )
            .await
            .map_err(|e| Step::Fatal(Error::Network(e.0)))?;
        if r.status == 429 {
            return Err(Step::RateLimited(crate::client::retry_after(&r)));
        }
        let text = r.text();
        let title = TITLE_RE.captures(&text).map(|c| c[1].to_string()).unwrap_or_default();
        if title != "Success" {
            return Err(Step::Fatal(Error::BadCredentials(format!("widget MFA failed: '{}'", redact_preview(&title)))));
        }
        let ticket = TICKET_RE
            .captures(&text)
            .map(|c| c[1].to_string())
            .ok_or_else(|| Step::Fatal(Error::Decode("widget MFA: success page has no service ticket".into())))?;
        let embed = format!("{}/sso/embed", self.hosts.sso);
        self.establish(s, &ticket, &embed).await
    }

    async fn complete_mfa_json(&self, s: &mut Session, c: &MfaChallenge, code: &str) -> Result<Tokens, Step> {
        let body = json!({
            "mfaMethod": c.method,
            "mfaVerificationCode": code,
            "rememberMyBrowser": true,
            "reconsentList": [],
            "mfaSetup": false,
        });
        let (primary, alt, alt_params) = if c.flow == MfaFlow::Ios {
            (
                "/mobile/api/mfa/verifyCode",
                "/portal/api/mfa/verifyCode",
                vec![
                    ("clientId".to_string(), PORTAL_SSO_CLIENT_ID.to_string()),
                    ("locale".to_string(), "en-US".to_string()),
                    ("service".to_string(), self.portal_service_url()),
                ],
            )
        } else {
            (
                "/portal/api/mfa/verifyCode",
                "/mobile/api/mfa/verifyCode",
                vec![
                    ("clientId".to_string(), IOS_SSO_CLIENT_ID.to_string()),
                    ("locale".to_string(), "en-US".to_string()),
                    ("service".to_string(), IOS_SERVICE_URL.to_string()),
                ],
            )
        };
        let endpoints = [(primary, c.login_params.clone()), (alt, alt_params)];

        let mut failures = Vec::new();
        let mut rate_limited = 0;
        let mut retry_after = None;
        for (path, params) in &endpoints {
            let req = HttpRequest::new(Method::Post, self.sso_url(path))
                .query(params.iter().map(|(k, v)| (k, v)))
                .headers(c.post_headers.clone())
                .json(&body)
                .timeout(self.config.timeout);
            let r = match s.send(req).await {
                Ok(r) => r,
                Err(e) => {
                    failures.push(format!("{path}: {e}"));
                    continue;
                }
            };
            if r.status == 429 {
                rate_limited += 1;
                retry_after = crate::client::retry_after(&r).or(retry_after);
                failures.push(format!("{path}: HTTP 429"));
                continue;
            }
            let Ok(res) = serde_json::from_slice::<Value>(&r.body) else {
                failures.push(format!("{path}: HTTP {} without JSON", r.status));
                continue;
            };
            if json_429(&res) {
                rate_limited += 1;
                failures.push(format!("{path}: 429 in JSON body"));
                continue;
            }
            if response_type(&res) == Some("SUCCESSFUL") {
                let Some(ticket) = res.get("serviceTicketId").and_then(Value::as_str) else {
                    return Err(Step::Fatal(Error::Decode("MFA success answer has no serviceTicketId".into())));
                };
                let svc = if c.flow == MfaFlow::Ios { IOS_SERVICE_URL.to_string() } else { c.service_url.clone() };
                return self.establish(s, ticket, &svc).await;
            }
            failures.push(format!("{path}: {}", response_type(&res).unwrap_or("unknown answer")));
        }
        if rate_limited == endpoints.len() {
            return Err(Step::RateLimited(retry_after));
        }
        Err(Step::Fatal(Error::BadCredentials(format!("MFA verification failed: {}", failures.join("; ")))))
    }

    // ------------------------------------------------------------------ tickets & tokens

    /// Python `_establish_session`: DI token exchange first, `JWT_WEB` cookie fallback.
    async fn establish(&self, s: &mut Session, ticket: &str, service_url: &str) -> Result<Tokens, Step> {
        let di_err = match self.exchange_service_ticket(ticket, service_url).await {
            Ok(tokens) => return Ok(tokens),
            Err(e) => e,
        };
        if let Ok(mut url) = Url::parse(service_url) {
            url.query_pairs_mut().append_pair("ticket", ticket);
            let req = HttpRequest::new(Method::Get, url).timeout(self.config.timeout);
            if s.send(req).await.is_ok()
                && let Some(jwt) = s.jar.get("JWT_WEB")
            {
                return Ok(Tokens { jwt_web: Some(jwt.to_string()), ..Tokens::default() });
            }
        }
        Err(Step::Fatal(match di_err {
            e @ Error::RateLimited { .. } => e,
            e => Error::Blocked(format!("signed in, but the service ticket could not be exchanged ({e}) and no JWT_WEB cookie was set")),
        }))
    }

    /// Python `_exchange_service_ticket`: tries each DI client id in turn.
    async fn exchange_service_ticket(&self, ticket: &str, service_url: &str) -> Result<Tokens> {
        let (_, transport) = self
            .transports
            .get_or_plain(Fingerprint::Chrome)
            .ok_or_else(|| Error::InvalidInput("no HTTP transport available".into()))?;
        let url = Url::parse(&self.hosts.di_token_url).map_err(|e| Error::InvalidInput(format!("DI token URL: {e}")))?;
        for client_id in DI_CLIENT_IDS {
            let req = HttpRequest::new(Method::Post, url.clone())
                .headers(native_headers())
                .headers([
                    ("Authorization", basic_auth(client_id).as_str()),
                    ("Accept", "application/json,text/html;q=0.9,*/*;q=0.8"),
                    ("Content-Type", "application/x-www-form-urlencoded"),
                    ("Cache-Control", "no-cache"),
                ])
                .form([
                    ("client_id", client_id),
                    ("service_ticket", ticket),
                    ("grant_type", DI_GRANT_TYPE),
                    ("service_url", service_url),
                ])
                .timeout(self.config.timeout);
            let r = transport.send(req).await.map_err(|e| Error::Network(e.0))?;
            if r.status == 429 {
                return Err(Error::RateLimited { retry_after: crate::client::retry_after(&r) });
            }
            if !r.is_success() {
                continue;
            }
            let Ok(data) = serde_json::from_slice::<Value>(&r.body) else { continue };
            let Some(access) = data.get("access_token").and_then(Value::as_str) else { continue };
            return Ok(Tokens {
                di_token: Some(access.to_string()),
                di_refresh_token: data.get("refresh_token").and_then(Value::as_str).map(str::to_owned),
                di_client_id: Some(jwt_client_id(access).unwrap_or_else(|| client_id.to_string())),
                ..Tokens::default()
            });
        }
        Err(Error::Blocked("DI token exchange failed for all client IDs".into()))
    }

    /// Refreshes the connectapi login (Python `_refresh_di_token`). The Personal API part
    /// of `tokens` is carried over unchanged.
    ///
    /// [`Error::SessionDead`] only when Garmin proves the login dead (400/401, no refresh
    /// token, or a JWT_WEB-only login, which cannot be refreshed). Network errors, 403, 429
    /// and 5xx leave the saved login valid.
    pub async fn refresh(&self, tokens: &Tokens) -> Result<Tokens> {
        let (Some(refresh), Some(client_id)) = (tokens.di_refresh_token.as_deref(), tokens.di_client_id.as_deref()) else {
            return Err(Error::SessionDead(if tokens.jwt_web.is_some() && tokens.di_token.is_none() {
                "a JWT_WEB browser-cookie login cannot be refreshed".into()
            } else {
                "no DI refresh token".into()
            }));
        };
        let (_, transport) = self
            .transports
            .get_or_plain(Fingerprint::Chrome)
            .ok_or_else(|| Error::InvalidInput("no HTTP transport available".into()))?;
        let url = Url::parse(&self.hosts.di_token_url).map_err(|e| Error::InvalidInput(format!("DI token URL: {e}")))?;
        let req = HttpRequest::new(Method::Post, url)
            .headers(native_headers())
            .headers([
                ("Authorization", basic_auth(client_id).as_str()),
                ("Accept", "application/json"),
                ("Content-Type", "application/x-www-form-urlencoded"),
                ("Cache-Control", "no-cache"),
            ])
            .form([("grant_type", "refresh_token"), ("client_id", client_id), ("refresh_token", refresh)])
            .timeout(self.config.timeout);
        let r = transport.send(req).await.map_err(|e| Error::Network(e.0))?;
        match r.status {
            400 | 401 => return Err(Error::SessionDead(format!("DI token refresh answered HTTP {}", r.status))),
            429 => return Err(Error::RateLimited { retry_after: crate::client::retry_after(&r) }),
            s if !(200..300).contains(&s) => return Err(Error::Http { status: s, body: redact_preview(&r.text()) }),
            _ => {}
        }
        let data: Value = serde_json::from_slice(&r.body).map_err(|_| Error::Decode("DI refresh answer is not JSON".into()))?;
        let access = data
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Decode("DI refresh answer has no access_token".into()))?;
        Ok(Tokens {
            di_token: Some(access.to_string()),
            di_refresh_token: Some(data.get("refresh_token").and_then(Value::as_str).unwrap_or(refresh).to_string()),
            di_client_id: Some(jwt_client_id(access).unwrap_or_else(|| client_id.to_string())),
            jwt_web: tokens.jwt_web.clone(),
            personal: tokens.personal.clone(),
        })
    }

    /// Trades a Garmin Personal API key for a 24 h access token (one POST, no password, no MFA).
    /// 400/401 mean the key is wrong, expired or deleted: [`Error::SessionDead`].
    pub async fn exchange_api_key(&self, api_key: &str) -> Result<PersonalApiToken> {
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return Err(Error::InvalidInput("the Personal API key is empty".into()));
        }
        let transport =
            self.transports.get(Fingerprint::Plain).ok_or_else(|| Error::InvalidInput("no HTTP transport available".into()))?;
        let url = Url::parse(&format!("{}{PERSONAL_TOKEN_PATH}", self.hosts.personal_api))
            .map_err(|e| Error::InvalidInput(format!("Personal API URL: {e}")))?;
        // The answer is text; `Accept: application/json` gets HTTP 406.
        let req = HttpRequest::new(Method::Post, url)
            .header("Authorization", format!("ApiKey {api_key}"))
            .header("Accept", "*/*")
            .timeout(self.config.timeout);
        let r = transport.send(req).await.map_err(|e| Error::Network(e.0))?;
        match r.status {
            400 | 401 => return Err(Error::SessionDead(format!("Personal API key refused (HTTP {})", r.status))),
            429 => return Err(Error::RateLimited { retry_after: crate::client::retry_after(&r) }),
            200 => {}
            s => return Err(Error::Http { status: s, body: redact_preview(&r.text()) }),
        }
        let mut access = r.text().trim().to_string();
        if access.starts_with('"') {
            access = serde_json::from_str::<String>(&access).unwrap_or_default();
        }
        if access.is_empty() || access.contains(|c: char| c.is_whitespace() || "{}<".contains(c)) {
            return Err(Error::Decode("the Personal API token answer is not a token".into()));
        }
        let expires_at = jwt_exp(&access).unwrap_or_else(|| now_unix() + PERSONAL_TTL_SECS);
        Ok(PersonalApiToken { api_key: api_key.to_string(), access_token: Some(access), expires_at: Some(expires_at) })
    }
}

fn login_body(email: &str, password: &str) -> Value {
    json!({ "username": email, "password": password, "rememberMe": true, "captchaToken": "" })
}

/// Sign-in page parameters: the embed params with `gauthHost` switched to the embed URL.
fn widget_signin_params(embed: &str) -> Vec<(String, String)> {
    [
        ("id", "gauth-widget"),
        ("embedWidget", "true"),
        ("gauthHost", embed),
        ("service", embed),
        ("source", embed),
        ("redirectAfterAccountLoginUrl", embed),
        ("redirectAfterAccountCreationUrl", embed),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn response_type(res: &Value) -> Option<&str> {
    res.get("responseStatus")?.get("type")?.as_str()
}

fn json_429(res: &Value) -> bool {
    match res.get("error").and_then(|e| e.get("status-code")) {
        Some(Value::String(s)) => s == "429",
        Some(Value::Number(n)) => n.as_u64() == Some(429),
        _ => false,
    }
}

fn status_error(status: u16, what: &str) -> Error {
    if status == 403 { Error::Blocked(format!("{what} answered HTTP 403")) } else { Error::Http { status, body: format!("{what} failed") } }
}

/// Shared answer handling of `/mobile/api/login` and `/portal/api/login`.
fn classify_sso_json(r: &HttpResponse, what: &str) -> Result<SsoJson, Step> {
    if r.status == 429 {
        return Err(Step::RateLimited(crate::client::retry_after(r)));
    }
    let Ok(res) = serde_json::from_slice::<Value>(&r.body) else {
        // Almost always a Cloudflare challenge page.
        return Err(Step::Soft(Error::Blocked(format!("{what} answered HTTP {} without JSON", r.status))));
    };
    match response_type(&res) {
        Some("MFA_REQUIRED") => {
            let method = res
                .get("customerMfaInfo")
                .and_then(|m| m.get("mfaLastMethodUsed"))
                .and_then(Value::as_str)
                .unwrap_or("email")
                .to_string();
            Ok(SsoJson::Mfa(method))
        }
        Some("SUCCESSFUL") => res
            .get("serviceTicketId")
            .and_then(Value::as_str)
            .map(|t| SsoJson::Ticket(t.to_string()))
            .ok_or_else(|| Step::Soft(Error::Decode(format!("{what}: success answer has no serviceTicketId")))),
        Some("INVALID_USERNAME_PASSWORD") => Err(Step::Fatal(Error::BadCredentials("invalid username or password".into()))),
        _ if json_429(&res) => Err(Step::RateLimited(None)),
        other => Err(Step::Soft(Error::Blocked(format!(
            "{what} answered HTTP {} with status {}",
            r.status,
            other.unwrap_or("(none)")
        )))),
    }
}

async fn jitter_sleep((lo, hi): (Duration, Duration)) {
    if hi.is_zero() {
        return;
    }
    let span = hi.saturating_sub(lo).as_secs_f64();
    tokio::time::sleep(lo + Duration::from_secs_f64(span * fastrand::f64())).await;
}
