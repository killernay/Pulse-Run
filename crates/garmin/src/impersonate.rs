//! `wreq` browser emulation for the SSO login steps (cargo feature `impersonate`).
//!
//! This is the Rust counterpart of the `curl_cffi` impersonation profiles python-garminconnect
//! rotates through (`safari_ios`, `safari`, `chrome120`, `edge101`, `chrome`). wreq emulates
//! the TLS ClientHello and HTTP/2 settings of the named browser, so Cloudflare sees the same
//! fingerprint a real browser would send.

use wreq_util::Emulation;

use crate::http::{BoxFuture, Fingerprint, HttpRequest, HttpResponse, Method, Transport, TransportError};

/// One wreq client with a fixed browser emulation, no redirects and no cookie store.
pub struct WreqTransport {
    client: wreq::Client,
}

impl WreqTransport {
    /// `None` for [`Fingerprint::Plain`], which is served by reqwest.
    pub fn new(fp: Fingerprint) -> Option<Self> {
        let emulation = match fp {
            Fingerprint::Plain => return None,
            Fingerprint::SafariIos => Emulation::SafariIos26_2,
            Fingerprint::Safari => Emulation::Safari26_4,
            Fingerprint::Chrome => Emulation::Chrome147,
            Fingerprint::Edge => Emulation::Edge148,
        };
        let client = wreq::Client::builder()
            .emulation(emulation)
            .redirect(wreq::redirect::Policy::none())
            .build()
            .ok()?;
        Some(Self { client })
    }
}

impl Transport for WreqTransport {
    fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        Box::pin(async move {
            let method = match req.method {
                Method::Get => wreq::Method::GET,
                Method::Post => wreq::Method::POST,
                Method::Put => wreq::Method::PUT,
                Method::Delete => wreq::Method::DELETE,
            };
            let mut rb = self.client.request(method, req.url.as_str()).timeout(req.timeout);
            for (k, v) in &req.headers {
                rb = rb.header(k.as_str(), v.as_str());
            }
            if let Some(body) = req.body {
                rb = rb.body(body);
            }
            let resp = rb.send().await.map_err(|e| TransportError(describe(&e)))?;
            let status = resp.status().as_u16();
            let headers = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_ascii_lowercase(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                .collect();
            let url = req.url;
            let body = resp.bytes().await.map_err(|e| TransportError(describe(&e)))?.to_vec();
            Ok(HttpResponse { status, headers, body, url })
        })
    }
}

/// wreq errors can print the URL (which may hold a service ticket); keep only the kind.
fn describe(e: &wreq::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "connection failed".into()
    } else {
        "request failed".into()
    }
}
