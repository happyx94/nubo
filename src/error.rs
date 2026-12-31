//! Error types.

use std::fmt;
use std::time::Duration;

use reqwest::StatusCode;
use serde::{Deserialize, Deserializer};

/// Result alias used across the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong when calling the API.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The API answered with a non-2xx status or with `"success": false`.
    ///
    /// `errors` holds the entries from the response's `errors[]` array.
    #[error("API error (HTTP {status}): {}", DisplayErrors(.errors))]
    Api {
        /// HTTP status of the response.
        status: StatusCode,
        /// Entries from the response's `errors[]` array. May be empty if the
        /// body was not a JSON API envelope.
        errors: Vec<ApiError>,
        /// Entries from the response's `messages[]` array.
        messages: Vec<ApiMessage>,
    },

    /// HTTP 429 that was not retried, or still 429 after all retries.
    #[error("rate limited (HTTP 429){}", match .retry_after { Some(d) => format!(", retry after {}s", d.as_secs()), None => String::new() })]
    RateLimited {
        /// Parsed `Retry-After` header, if the server sent one. A delay too
        /// large to represent is `Duration::MAX`, so use `checked_add` before
        /// adding it to an `Instant` or `SystemTime`.
        retry_after: Option<Duration>,
        /// Entries from the response's `errors[]` array, if any.
        errors: Vec<ApiError>,
    },

    /// Transport error from reqwest (connect, TLS, timeout, body read).
    #[error("HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),

    /// The response body could not be decoded into the expected type.
    #[error("failed to decode response (HTTP {status}): {source}")]
    Decode {
        /// HTTP status of the response.
        status: StatusCode,
        /// The underlying serde error.
        #[source]
        source: serde_json::Error,
    },

    /// The response was a success envelope but `result` was missing or null.
    #[error("response had no result (HTTP {status})")]
    MissingResult {
        /// HTTP status of the response.
        status: StatusCode,
    },

    /// A value expected to be text was not valid UTF-8.
    #[error("value is not valid UTF-8: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),

    /// Invalid client configuration, for example a token with characters
    /// that are not allowed in an HTTP header.
    #[error("invalid configuration: {0}")]
    Config(String),
}

impl Error {
    /// HTTP status, when the error came from an HTTP response.
    pub fn status(&self) -> Option<StatusCode> {
        match self {
            Error::Api { status, .. }
            | Error::Decode { status, .. }
            | Error::MissingResult { status } => Some(*status),
            Error::RateLimited { .. } => Some(StatusCode::TOO_MANY_REQUESTS),
            Error::Http(e) => e.status(),
            Error::Config(_) | Error::InvalidUtf8(_) => None,
        }
    }

    /// The API's `errors[]` entries. Empty for non-API errors.
    pub fn api_errors(&self) -> &[ApiError] {
        match self {
            Error::Api { errors, .. } | Error::RateLimited { errors, .. } => errors,
            _ => &[],
        }
    }

    /// True if any `errors[]` entry has this numeric code.
    pub fn has_code(&self, code: u32) -> bool {
        self.api_errors().iter().any(|e| e.code == code)
    }

    /// True for HTTP 404 responses.
    pub fn is_not_found(&self) -> bool {
        self.status() == Some(StatusCode::NOT_FOUND)
    }
}

struct DisplayErrors<'a>(&'a [ApiError]);

impl fmt::Display for DisplayErrors<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("no error details");
        }
        for (i, e) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{e}")?;
        }
        Ok(())
    }
}

/// One entry of the `errors[]` array in an API response.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ApiError {
    /// Numeric error code, for example `81057` (record already exists).
    #[serde(default, deserialize_with = "de_code")]
    pub code: u32,
    /// Human readable message.
    #[serde(default)]
    pub message: String,
    /// Link to documentation about this error, when provided.
    #[serde(default)]
    pub documentation_url: Option<String>,
    /// JSON pointer to the request field that caused the error, when provided.
    #[serde(default, rename = "source", deserialize_with = "de_pointer")]
    pub pointer: Option<String>,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// One entry of the `messages[]` array in an API response.
///
/// Most endpoints send objects with a code and message; a few send plain
/// strings, which end up in `message` with `code` set to 0.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ApiMessage {
    /// Numeric code, or 0 if none was sent.
    pub code: u32,
    /// Message text.
    pub message: String,
}

impl<'de> Deserialize<'de> for ApiMessage {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Text(String),
            Obj {
                #[serde(default, deserialize_with = "de_code")]
                code: u32,
                #[serde(default)]
                message: String,
            },
            Other(serde::de::IgnoredAny),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Text(message) => ApiMessage { code: 0, message },
            Raw::Obj { code, message } => ApiMessage { code, message },
            Raw::Other(_) => ApiMessage {
                code: 0,
                message: String::new(),
            },
        })
    }
}

/// Codes are documented as integers, but accept numeric strings and null too.
fn de_code<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<u32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Num(u64),
        Text(String),
    }
    Ok(match Option::<Raw>::deserialize(d)? {
        Some(Raw::Num(n)) => u32::try_from(n).unwrap_or(u32::MAX),
        Some(Raw::Text(s)) => s.trim().parse().unwrap_or(0),
        None => 0,
    })
}

fn de_pointer<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Source {
        #[serde(default)]
        pointer: Option<String>,
    }
    Ok(Option::<Source>::deserialize(d)?.and_then(|s| s.pointer))
}
