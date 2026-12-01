//! Garmin Connect client for Pulse Run.
//!
//! * [`Auth`] signs in (with or without MFA), refreshes DI tokens and exchanges Personal API keys.
//! * [`Tokens`] persists a login in the same JSON shape as python-garminconnect.
//! * [`Client`] calls the endpoints with pacing, `Retry-After` handling and auto-refresh.
//!
//! The login flow is a port of python-garminconnect 0.3.2 (MIT, see NOTICE). See README.md.

mod auth;
mod client;
mod endpoints;
mod error;
mod hosts;
mod http;
#[cfg(feature = "impersonate")]
mod impersonate;
mod session;
mod tokens;
pub mod workout;

pub use auth::{Auth, AuthConfig, LoginOutcome, MfaChallenge};
pub use client::{Client, ClientConfig};
pub use endpoints::{MAX_ACTIVITY_LIMIT, UploadedWorkout, months_between};
pub use error::{Error, Result};
pub use hosts::{DI_TOKEN_URL, Hosts};
pub use http::{
    BoxFuture, Fingerprint, HttpRequest, HttpResponse, Method, ReqwestTransport, Transport, TransportError, Transports,
};
#[cfg(feature = "impersonate")]
pub use impersonate::WreqTransport;
pub use tokens::{PersonalApiToken, Tokens};
