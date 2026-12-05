//! Command errors. Every command rejects with a JSON string `{"code": …, "message": …}`.

use serde::{Serialize, Serializer};

#[derive(Debug)]
pub struct CmdError {
    /// Stable machine code the UI maps to localized text.
    pub code: &'static str,
    /// Detail for logs and the UI's "more" section (never contains secrets).
    pub message: String,
}

pub type CmdResult<T> = Result<T, CmdError>;

impl CmdError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn not_connected() -> Self {
        Self::new("not_connected", "Garmin is not connected")
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }

    pub fn internal(message: impl std::fmt::Display) -> Self {
        Self::new("internal", message.to_string())
    }
}

impl std::fmt::Display for CmdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl Serialize for CmdError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(
            &serde_json::json!({ "code": self.code, "message": self.message }).to_string(),
        )
    }
}

/// Code of a Garmin client error.
pub fn garmin_code(e: &garmin::Error) -> &'static str {
    match e {
        garmin::Error::BadCredentials(_) => "bad_credentials",
        garmin::Error::MfaRequired => "mfa_required",
        garmin::Error::RateLimited { .. } => "rate_limited",
        garmin::Error::Blocked(_) => "blocked",
        garmin::Error::SessionDead(_) => "session_dead",
        garmin::Error::Network(_) => "network",
        garmin::Error::Io(_) => "io",
        garmin::Error::InvalidInput(_) => "invalid",
        _ => "garmin",
    }
}

impl From<garmin::Error> for CmdError {
    fn from(e: garmin::Error) -> Self {
        Self::new(garmin_code(&e), e.to_string())
    }
}

impl From<store::Error> for CmdError {
    fn from(e: store::Error) -> Self {
        Self::new("store", e.to_string())
    }
}

impl From<pulse_core::Error> for CmdError {
    fn from(e: pulse_core::Error) -> Self {
        match e {
            pulse_core::Error::Store(e) => e.into(),
            pulse_core::Error::Io(e) => e.into(),
            pulse_core::Error::Invalid(m) => Self::invalid(m),
            e @ pulse_core::Error::NoRideZones => Self::new("no_ride_zones", e.to_string()),
            e @ (pulse_core::Error::Json(_)
            | pulse_core::Error::Xml(_)
            | pulse_core::Error::Zip(_)) => Self::invalid(e.to_string()),
        }
    }
}

impl From<sync::Error> for CmdError {
    fn from(e: sync::Error) -> Self {
        match e {
            sync::Error::Garmin(e) => e.into(),
            sync::Error::Store(e) => e.into(),
            sync::Error::Core(e) => e.into(),
            sync::Error::NotConnected => Self::not_connected(),
            e @ sync::Error::NeedsLogin(_) => Self::new("needs_login", e.to_string()),
        }
    }
}

impl From<ai::Error> for CmdError {
    fn from(e: ai::Error) -> Self {
        match e {
            ai::Error::Network(e) => Self::new("network", e.to_string()),
            ai::Error::Unauthorized => {
                Self::new("ai_unauthorized", "OpenRouter rejected the API key")
            }
            ai::Error::Credits => Self::new("ai_credits", "OpenRouter: insufficient credits"),
            ai::Error::RateLimited => Self::new("ai_rate_limited", "OpenRouter rate limit"),
            e @ ai::Error::Api { .. } => Self::new("ai_api", e.to_string()),
            e @ ai::Error::NoEndpoint(_) => Self::new("ai_no_endpoint", e.to_string()),
            e @ ai::Error::BadOutput(_) => Self::new("ai_bad_output", e.to_string()),
            ai::Error::Store(e) => e.into(),
            ai::Error::Core(e) => e.into(),
            ai::Error::KeyFile(m) => Self::new("key_file", m),
            ai::Error::Rejected(v) => Self::new(
                "ai_rejected",
                v.iter()
                    .map(|x| x.message.as_str())
                    .collect::<Vec<_>>()
                    .join(" · "),
            ),
            ai::Error::Invalid(m) => Self::invalid(m),
            e @ ai::Error::Json(_) => Self::internal(e),
        }
    }
}

impl From<labscan::Error> for CmdError {
    fn from(e: labscan::Error) -> Self {
        let code = match &e {
            labscan::Error::Unsupported(_) => "lab_unsupported",
            labscan::Error::Io(_) => "io",
            labscan::Error::Image(_) => "lab_image",
            labscan::Error::Pdf(_) => "lab_pdf",
            labscan::Error::Ocr(_) => "lab_ocr",
        };
        Self::new(code, e.to_string())
    }
}

impl From<std::io::Error> for CmdError {
    fn from(e: std::io::Error) -> Self {
        Self::new("io", e.to_string())
    }
}

impl From<tauri::Error> for CmdError {
    fn from(e: tauri::Error) -> Self {
        Self::internal(e)
    }
}
