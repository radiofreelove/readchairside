//! Target-independent HTTP primitives, security headers, and async [`HttpTransport`] abstraction.
//!
//! Keeps 100% of `chairside-admin-api` testable natively on `x86_64` without `workers-rs` or Wasm
//! runtime bindings, while compiling cleanly to single-threaded `wasm32-unknown-unknown` without
//! `unsafe` `Send`/`Sync` shims.

use core::fmt;
use std::future::Future;
use std::pin::Pin;

use chairside_types::CANONICAL_PUBLIC_ORIGIN;
use serde_json::Value;
use url::Url;

/// Maximum request body size (`256 KiB`) accepted on `/api/admin/*` endpoints.
pub const MAX_ADMIN_REQUEST_BODY_BYTES: usize = 256 * 1024;

/// Conditional `Send + Sync` bound (`Send + Sync` on native targets, unconstrained on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSendSync: Send + Sync {}

#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + Sync + ?Sized> MaybeSendSync for T {}

/// Conditional `Send + Sync` bound (`Send + Sync` on native targets, unconstrained on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub trait MaybeSendSync {}

#[cfg(target_arch = "wasm32")]
impl<T: ?Sized> MaybeSendSync for T {}

/// Target-adaptive boxed future (`Send` on native targets, local on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Target-adaptive boxed future (`Send` on native targets, local on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Inbound HTTP verb normalized for `/api/admin/*` routing and CSRF checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Patch,
    Options,
    Other(String),
}

impl HttpMethod {
    /// Parses an HTTP method token case-insensitively.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let upper = raw.trim().to_ascii_uppercase();
        match upper.as_str() {
            "GET" => Self::Get,
            "POST" => Self::Post,
            "PATCH" => Self::Patch,
            "OPTIONS" => Self::Options,
            _ => Self::Other(upper),
        }
    }

    /// Canonical uppercase method string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Patch => "PATCH",
            Self::Options => "OPTIONS",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Returns `true` for state-changing HTTP verbs (`POST`, `PATCH`, `PUT`, `DELETE`, etc.).
    #[must_use]
    pub fn is_state_changing(&self) -> bool {
        match self {
            Self::Get | Self::Options => false,
            Self::Post | Self::Patch => true,
            Self::Other(m) => m != "HEAD",
        }
    }
}

/// Target-independent inbound HTTP request handled by `chairside-admin-api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminHttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl AdminHttpRequest {
    /// Constructs a new [`AdminHttpRequest`].
    #[must_use]
    pub fn new(method: impl AsRef<str>, url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::parse(method.as_ref()),
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    /// Appends or replaces a request header (case-insensitive key match).
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let name_str = name.into();
        let val_str = value.into();
        if let Some((_, existing_val)) = self
            .headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name_str))
        {
            *existing_val = val_str;
        } else {
            self.headers.push((name_str, val_str));
        }
        self
    }

    /// Sets the raw UTF-8 request body.
    #[must_use]
    pub fn with_body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Sets a serialized JSON request body and `Content-Type: application/json`.
    #[must_use]
    pub fn with_json_body(self, value: &Value) -> Self {
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| String::from("{}"));
        self.with_header("Content-Type", "application/json")
            .with_body(encoded)
    }

    /// Case-insensitive header value lookup.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Parses `self.url` as an absolute [`Url`], resolving path-only URLs against
    /// [`CANONICAL_PUBLIC_ORIGIN`].
    pub fn parsed_url(&self) -> Result<Url, String> {
        let trimmed = self.url.trim();
        if trimmed.starts_with('/') && !trimmed.starts_with("//") {
            let full = format!("{CANONICAL_PUBLIC_ORIGIN}{trimmed}");
            return Url::parse(&full).map_err(|err| format!("invalid request URL: {err}"));
        }
        Url::parse(trimmed).map_err(|err| format!("invalid request URL: {err}"))
    }
}

/// Mandatory security headers attached to every `/api/admin/*` response.
pub const DEFAULT_ADMIN_SECURITY_HEADERS: &[(&str, &str)] = &[
    ("Cache-Control", "no-store"),
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Referrer-Policy", "no-referrer"),
    ("X-Robots-Tag", "noindex, nofollow, noarchive"),
];

/// Target-independent HTTP response emitted by `chairside-admin-api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl AdminHttpResponse {
    /// Builds a JSON response with mandatory security headers (`Cache-Control: no-store`,
    /// `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`,
    /// `X-Robots-Tag: noindex, nofollow, noarchive`) plus caller-supplied CORS / `Allow` headers.
    #[must_use]
    pub fn json(status: u16, payload: &Value, extra_headers: &[(String, String)]) -> Self {
        let serialized = serde_json::to_string(payload)
            .unwrap_or_else(|_| String::from("{\"error\":\"Internal serialization failure.\"}"));
        let mut resp = Self {
            status,
            headers: Vec::with_capacity(
                DEFAULT_ADMIN_SECURITY_HEADERS.len() + extra_headers.len() + 1,
            ),
            body: Some(serialized),
        };
        resp.set_header("Content-Type", "application/json; charset=utf-8");
        for (k, v) in DEFAULT_ADMIN_SECURITY_HEADERS {
            resp.set_header(*k, *v);
        }
        for (k, v) in extra_headers {
            resp.set_header(k.as_str(), v.as_str());
        }
        resp
    }

    /// Builds an empty `204 No Content` response with mandatory security headers plus CORS headers.
    #[must_use]
    pub fn no_content(extra_headers: &[(String, String)]) -> Self {
        let mut resp = Self {
            status: 204,
            headers: Vec::with_capacity(DEFAULT_ADMIN_SECURITY_HEADERS.len() + extra_headers.len()),
            body: None,
        };
        for (k, v) in DEFAULT_ADMIN_SECURITY_HEADERS {
            resp.set_header(*k, *v);
        }
        for (k, v) in extra_headers {
            resp.set_header(k.as_str(), v.as_str());
        }
        resp
    }

    /// Inserts or replaces a response header case-insensitively.
    pub fn set_header(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name_str = name.into();
        let val_str = value.into();
        if let Some((_, existing_val)) = self
            .headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name_str))
        {
            *existing_val = val_str;
        } else {
            self.headers.push((name_str, val_str));
        }
    }

    /// Builder-style header setter.
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set_header(name, value);
        self
    }

    /// Case-insensitive header lookup.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Parses the JSON response body into a [`serde_json::Value`] for assertions and callers.
    pub fn parse_json(&self) -> Result<Value, serde_json::Error> {
        let raw = self.body.as_deref().unwrap_or("");
        serde_json::from_str(raw)
    }
}

/// Stateless outbound HTTPS request issued to Supabase GoTrue or PostgREST.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

impl OutboundHttpRequest {
    /// Creates an outbound `GET` request.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: String::from("GET"),
            url: url.into(),
            headers: Vec::new(),
            body: None,
        }
    }

    /// Creates an outbound `POST` request with optional UTF-8 body.
    #[must_use]
    pub fn post(url: impl Into<String>, body: Option<String>) -> Self {
        Self {
            method: String::from("POST"),
            url: url.into(),
            headers: Vec::new(),
            body,
        }
    }

    /// Creates an outbound `PATCH` request with optional UTF-8 body.
    #[must_use]
    pub fn patch(url: impl Into<String>, body: Option<String>) -> Self {
        Self {
            method: String::from("PATCH"),
            url: url.into(),
            headers: Vec::new(),
            body,
        }
    }

    /// Appends or replaces an outbound header case-insensitively.
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let name_str = name.into();
        let val_str = value.into();
        if let Some((_, existing_val)) = self
            .headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name_str))
        {
            *existing_val = val_str;
        } else {
            self.headers.push((name_str, val_str));
        }
        self
    }

    /// Case-insensitive header lookup.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Stateless outbound HTTPS response returned by [`HttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl OutboundHttpResponse {
    /// Creates an outbound response with status and body.
    #[must_use]
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// Creates a `200 OK` JSON response.
    #[must_use]
    pub fn json_ok(value: &Value) -> Self {
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| String::from("null"));
        Self {
            status: 200,
            headers: vec![(
                String::from("Content-Type"),
                String::from("application/json"),
            )],
            body: encoded,
        }
    }

    /// Creates an arbitrary-status JSON response.
    #[must_use]
    pub fn json(status: u16, value: &Value) -> Self {
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| String::from("null"));
        Self {
            status,
            headers: vec![(
                String::from("Content-Type"),
                String::from("application/json"),
            )],
            body: encoded,
        }
    }

    /// Returns `true` for `2xx` HTTP status codes.
    #[must_use]
    pub const fn is_success(&self) -> bool {
        self.status >= 200 && self.status < 300
    }
}

/// Transport-level failure from an outbound HTTPS call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Network(String),
    Timeout(String),
    InvalidRequest(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::Timeout(msg) => write!(f, "request timeout: {msg}"),
            Self::InvalidRequest(msg) => write!(f, "invalid request: {msg}"),
        }
    }
}

impl std::error::Error for TransportError {}

/// Stateless async HTTPS transport implemented by `worker::Fetch` on `wasm32-unknown-unknown`
/// and by deterministic mock transports in `cargo test` on Linux `x86_64`.
pub trait HttpTransport: MaybeSendSync {
    fn send<'a>(
        &'a self,
        req: OutboundHttpRequest,
    ) -> BoxFuture<'a, Result<OutboundHttpResponse, TransportError>>;
}

/// Encodes a string identically to JavaScript's `encodeURIComponent` (escaping everything except
/// `A-Z`, `a-z`, `0-9`, `-`, `_`, `.`, `!`, `~`, `*`, `'`, `(`, `)`).
#[must_use]
pub fn encode_uri_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes().iter().copied() {
        let unescaped = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if unescaped {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
    out
}
