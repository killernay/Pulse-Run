//! Pure domain logic for Pulse Run.
//!
//! Every module reads rows from [`store::Store`] (or parses device payloads
//! into store rows) and returns serde payloads the UI renders. Nothing here
//! talks to the network; Garmin calls are planned by [`plan::plan_sync_diff`]
//! and executed by the caller.

pub mod apple;
pub mod doctor;
pub mod exercise;
pub mod labs;
pub mod num;
pub mod plan;
pub mod screening;
pub mod sport;

/// `source` values used in store rows.
pub mod source {
    pub const GARMIN: &str = "garmin";
    pub const APPLE: &str = "apple";
}

/// Errors returned by `core`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("store: {0}")]
    Store(#[from] store::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("xml: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
    /// A Ride plan was asked for but the profile has no ride HR zones.
    #[error("no ride HR zones in the profile: a Ride plan needs them")]
    NoRideZones,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
