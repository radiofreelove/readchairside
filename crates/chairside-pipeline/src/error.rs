//! Structured error domain for `chairside-pipeline` HTTP, SSRF, Supabase, LLM, and CLI operations.

use core::fmt;

/// Error returned when a URL or DNS target violates Chairside's public-HTTPS SSRF guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsafeUrlError(pub String);

impl UnsafeUrlError {
    /// Creates a new [`UnsafeUrlError`] with a descriptive diagnostic message.
    #[must_use]
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }

    /// Returns the error message slice.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UnsafeUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UnsafeUrlError {}

/// Unified error type across ingestion, vetting, retraction sweeps, and Supabase PostgREST calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    /// Target URL, redirect hop, or resolved DNS IP failed SSRF / HTTPS validation.
    UnsafeUrl(UnsafeUrlError),
    /// Upstream HTTP endpoint returned a non-2xx status code.
    HttpStatus {
        url: String,
        status: u16,
        body_snippet: String,
    },
    /// Upstream HTTP 200 payload matched a Cloudflare/Akamai HTML bot-wall challenge.
    BotWall { url: String, detail: String },
    /// Transport timeout, TLS error, or network connection failure.
    Network {
        url: String,
        message: String,
        is_timeout: bool,
    },
    /// JSON serialization or deserialization failure.
    Json(String),
    /// Supabase PostgREST or RPC error response.
    Supabase {
        status: u16,
        path: String,
        message: String,
    },
    /// Missing or invalid environment / runtime configuration.
    Config(String),
    /// CLI flag or subcommand usage error.
    CliUsage(String),
}

impl PipelineError {
    /// Returns `true` when this error is an [`Self::UnsafeUrl`] violation.
    #[must_use]
    pub const fn is_unsafe_url(&self) -> bool {
        matches!(self, Self::UnsafeUrl(_))
    }

    /// Returns the upstream HTTP status code when this is an [`Self::HttpStatus`] error.
    #[must_use]
    pub const fn http_status(&self) -> Option<u16> {
        match self {
            Self::HttpStatus { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Returns `true` for transient timeouts, connection errors, and HTTP 5xx responses
    /// (never `true` for [`Self::UnsafeUrl`]).
    #[must_use]
    pub fn is_retryable_timeout_or_5xx(&self) -> bool {
        match self {
            Self::UnsafeUrl(_) => false,
            Self::Network { .. } => true,
            Self::HttpStatus { status, .. } => (500..600).contains(status),
            _ => false,
        }
    }
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafeUrl(err) => write!(f, "UnsafeUrlError: {err}"),
            Self::HttpStatus {
                url,
                status,
                body_snippet,
            } => {
                if body_snippet.is_empty() {
                    write!(f, "HTTP {status} fetching {url}")
                } else {
                    write!(f, "HTTP {status} fetching {url}: {body_snippet}")
                }
            }
            Self::BotWall { url, detail } => {
                write!(f, "Bot-wall HTML detected for {url}: {detail}")
            }
            Self::Network {
                url,
                message,
                is_timeout,
            } => {
                if *is_timeout {
                    write!(f, "TimeoutError fetching {url}: {message}")
                } else {
                    write!(f, "Network error fetching {url}: {message}")
                }
            }
            Self::Json(msg) => write!(f, "JSON error: {msg}"),
            Self::Supabase {
                status,
                path,
                message,
            } => {
                write!(f, "Supabase request failed ({status} {path}): {message}")
            }
            Self::Config(msg) => write!(f, "Configuration error: {msg}"),
            Self::CliUsage(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<UnsafeUrlError> for PipelineError {
    fn from(value: UnsafeUrlError) -> Self {
        Self::UnsafeUrl(value)
    }
}

impl From<serde_json::Error> for PipelineError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value.to_string())
    }
}
