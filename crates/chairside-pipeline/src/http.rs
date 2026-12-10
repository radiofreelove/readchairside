//! SSRF-safe HTTPS client, custom `reqwest` DNS resolver, redirect policy, and FDA Akamai retry helpers.
//!
//! Enforces:
//! - `https://` scheme only (rejecting `http://`, `file://`, etc. on initial URL and every redirect hop).
//! - Pre-connect and redirect-hop blocking of private, loopback, link-local, carrier-grade NAT
//!   (`100.64.0.0/10`), multicast, broadcast, unspecified, unique-local (`fc00::/7`),
//!   IPv4-mapped/compatible/NAT64 IPv6 private ranges, and cloud metadata (`169.254.169.254`).
//! - `max_redirects = 3`, `15s` default request timeout, and polite Chairside `User-Agent`
//!   identifying `mailto=editorial@readchairside.com` for Crossref, Europe PMC, and NCBI polite pools.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use url::{Host, Url};

use crate::error::{PipelineError, UnsafeUrlError};

/// Polite Chairside `User-Agent` identifying `readchairside.com` and `mailto=editorial@readchairside.com`
/// for Crossref, Europe PMC, and NCBI E-utilities polite pools.
pub const CHAIRSIDE_USER_AGENT: &str =
    "ChairsideEditorial/1.0 (+https://readchairside.com; mailto=editorial@readchairside.com)";

/// Canonical polite-pool `mailto` contact parameter for Crossref and NCBI E-utilities.
pub const POLITE_POOL_MAILTO: &str = chairside_types::CANONICAL_EDITORIAL_EMAIL;

/// Browser-compatible `User-Agent` sent to `www.fda.gov` Akamai edge endpoints (`0273c97`).
pub const FDA_BROWSER_USER_AGENT: &str = "Mozilla/5.0 (compatible; ChairsideEditorial/1.0; +https://readchairside.com; mailto=editorial@readchairside.com)";

/// Default maximum redirect hops permitted per outbound HTTPS request.
pub const DEFAULT_MAX_REDIRECTS: usize = 3;

/// Default per-request timeout in milliseconds (`15s`).
pub const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 15_000;

/// Boxed async future alias for trait methods without external `async-trait` proc macros.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Injectable async sleep abstraction so retries, FDA detail spacing (`300 ms`), NCBI rate throttling
/// (`380 ms` / `125 ms`), and Gemini pacing (`4000 ms`) execute deterministically in unit tests.
pub trait Sleeper: Send + Sync {
    fn sleep_ms(&self, ms: u64) -> BoxFuture<'_, ()>;
}

/// Production [`Sleeper`] backed by `tokio::time::sleep`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioSleeper;

impl Sleeper for TokioSleeper {
    fn sleep_ms(&self, ms: u64) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if ms > 0 {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
        })
    }
}

/// Test/dry-run [`Sleeper`] that completes immediately without sleeping.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopSleeper;

impl Sleeper for NoopSleeper {
    fn sleep_ms(&self, _ms: u64) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// Returns `true` when `ip` falls inside any private, loopback, link-local, CGNAT (`100.64.0.0/10`),
/// cloud metadata (`169.254.169.254`), multicast, unspecified, protocol-reserved, benchmarking,
/// or broadcast IPv4 range.
#[must_use]
pub const fn is_private_or_reserved_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    // 0.0.0.0/8 ("this network" / unspecified)
    if a == 0 {
        return true;
    }
    // 10.0.0.0/8 (RFC 1918 private)
    if a == 10 {
        return true;
    }
    // 100.64.0.0/10 (RFC 6598 Carrier-Grade NAT)
    if a == 100 && b >= 64 && b <= 127 {
        return true;
    }
    // 127.0.0.0/8 (Loopback)
    if a == 127 {
        return true;
    }
    // 169.254.0.0/16 (Link-local & cloud instance metadata 169.254.169.254)
    if a == 169 && b == 254 {
        return true;
    }
    // 172.16.0.0/12 (RFC 1918 private)
    if a == 172 && b >= 16 && b <= 31 {
        return true;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if a == 192 && b == 0 && c == 0 {
        return true;
    }
    // 192.168.0.0/16 (RFC 1918 private)
    if a == 192 && b == 168 {
        return true;
    }
    // 198.18.0.0/15 (Benchmarking)
    if a == 198 && (b == 18 || b == 19) {
        return true;
    }
    // 224.0.0.0/4 & 240.0.0.0/4 (Multicast, reserved, broadcast 255.255.255.255)
    if a >= 224 {
        return true;
    }
    false
}

/// Returns `true` when `ip` falls inside any unspecified (`::`), loopback (`::1`), unique-local
/// (`fc00::/7`, including `fd00:ec2::254`), link-local (`fe80::/10`), multicast (`ff00::/8`),
/// documentation (`2001:db8::/32`), discard (`100::/64`), or IPv4-mapped / IPv4-compatible /
/// IPv4-translated / NAT64 private IPv6 range.
#[must_use]
pub const fn is_private_or_reserved_ipv6(ip: Ipv6Addr) -> bool {
    let h = ip.segments();

    // :: (unspecified) and ::1 (loopback)
    let first_five_zero = h[0] == 0 && h[1] == 0 && h[2] == 0 && h[3] == 0 && h[4] == 0;
    if first_five_zero && h[5] == 0 && h[6] == 0 && (h[7] == 0 || h[7] == 1) {
        return true;
    }

    // fc00::/7 (Unique local addresses fc00:: - fdff::)
    if (h[0] & 0xfe00) == 0xfc00 {
        return true;
    }

    // fe80::/10 (Link-local unicast)
    if (h[0] & 0xffc0) == 0xfe80 {
        return true;
    }

    // ff00::/8 (Multicast)
    if (h[0] & 0xff00) == 0xff00 {
        return true;
    }

    // 100::/64 (Discard-only)
    if h[0] == 0x0100 && h[1] == 0 && h[2] == 0 && h[3] == 0 {
        return true;
    }

    // 2001:db8::/32 (Documentation)
    if h[0] == 0x2001 && h[1] == 0x0db8 {
        return true;
    }

    // IPv4-mapped (::ffff:0:0/96), IPv4-compatible (::/96), IPv4-translated (::ffff:0:0:0/96),
    // or NAT64 (64:ff9b::/96)
    let is_ipv4_mapped = first_five_zero && h[5] == 0xffff;
    let is_ipv4_compatible = first_five_zero && h[5] == 0;
    let is_ipv4_translated =
        h[0] == 0 && h[1] == 0 && h[2] == 0 && h[3] == 0 && h[4] == 0xffff && h[5] == 0;
    let is_nat64 =
        h[0] == 0x0064 && h[1] == 0xff9b && h[2] == 0 && h[3] == 0 && h[4] == 0 && h[5] == 0;

    if is_ipv4_mapped || is_ipv4_compatible || is_ipv4_translated || is_nat64 {
        let a = ((h[6] >> 8) & 0xff) as u8;
        let b = (h[6] & 0xff) as u8;
        let c = ((h[7] >> 8) & 0xff) as u8;
        let d = (h[7] & 0xff) as u8;
        return is_private_or_reserved_ipv4(Ipv4Addr::new(a, b, c, d));
    }

    false
}

/// Returns `true` when `ip` is any non-public IPv4 or IPv6 address.
#[must_use]
pub const fn is_private_or_reserved_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_or_reserved_ipv4(v4),
        IpAddr::V6(v6) => is_private_or_reserved_ipv6(v6),
    }
}

/// Validates a raw hostname or IP literal against private, local, internal, non-FQDN,
/// and cloud-metadata SSRF rules.
pub fn validate_public_hostname(raw_host: &str) -> Result<String, UnsafeUrlError> {
    let trimmed = raw_host.trim();
    if trimmed.is_empty() {
        return Err(UnsafeUrlError::new("URL hostname is empty"));
    }

    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);

    if unbracketed.contains('%') {
        return Err(UnsafeUrlError::new(format!(
            "Blocked IPv6 zone identifier in host: {trimmed}"
        )));
    }

    if unbracketed.contains(':') {
        let ipv6 = unbracketed
            .parse::<Ipv6Addr>()
            .map_err(|_| UnsafeUrlError::new(format!("Blocked malformed IPv6 host: {trimmed}")))?;
        if is_private_or_reserved_ipv6(ipv6) {
            return Err(UnsafeUrlError::new(format!(
                "Blocked private/reserved IPv6 host: {trimmed}"
            )));
        }
        return Ok(ipv6.to_string());
    }

    let host = unbracketed.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err(UnsafeUrlError::new("URL hostname is empty"));
    }

    if host == "localhost"
        || host.ends_with(".localhost")
        || host == "local"
        || host.ends_with(".local")
        || host == "internal"
        || host.ends_with(".internal")
    {
        return Err(UnsafeUrlError::new(format!(
            "Blocked private/local hostname: {host}"
        )));
    }

    if let Ok(ipv4) = host.parse::<Ipv4Addr>() {
        if is_private_or_reserved_ipv4(ipv4) {
            return Err(UnsafeUrlError::new(format!(
                "Blocked private/reserved IPv4 host: {host}"
            )));
        }
        return Ok(host);
    }

    if !host.contains('.')
        || host.bytes().all(|b| b.is_ascii_digit())
        || host.starts_with("0x")
        || host
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(UnsafeUrlError::new(format!(
            "Blocked non-public hostname: {host}"
        )));
    }

    Ok(host)
}

/// Parses and validates that `raw_url` is a public `https://` URL with no embedded credentials
/// and no private, loopback, link-local, CGNAT, ULA, IPv4-mapped, or cloud-metadata host.
pub fn validate_public_https_url(raw_url: &str) -> Result<Url, UnsafeUrlError> {
    let trimmed = raw_url.trim();
    let parsed =
        Url::parse(trimmed).map_err(|_| UnsafeUrlError::new(format!("Invalid URL: {raw_url}")))?;

    if parsed.scheme() != "https" {
        return Err(UnsafeUrlError::new(format!(
            "Only https:// URLs are permitted: {raw_url}"
        )));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(UnsafeUrlError::new(format!(
            "URL credentials are not permitted: {}",
            parsed.host_str().unwrap_or("")
        )));
    }

    match parsed.host() {
        None => Err(UnsafeUrlError::new(format!(
            "URL hostname is empty: {raw_url}"
        ))),
        Some(Host::Ipv4(v4)) => {
            if is_private_or_reserved_ipv4(v4) {
                Err(UnsafeUrlError::new(format!(
                    "Blocked private/reserved IPv4 host: {v4}"
                )))
            } else {
                Ok(parsed)
            }
        }
        Some(Host::Ipv6(v6)) => {
            if is_private_or_reserved_ipv6(v6) {
                Err(UnsafeUrlError::new(format!(
                    "Blocked private/reserved IPv6 host: [{v6}]"
                )))
            } else {
                Ok(parsed)
            }
        }
        Some(Host::Domain(domain)) => {
            validate_public_hostname(domain)?;
            Ok(parsed)
        }
    }
}

/// Convenience boolean wrapper around [`validate_public_https_url`].
#[must_use]
pub fn is_public_https_url(raw_url: &str) -> bool {
    validate_public_https_url(raw_url).is_ok()
}

/// Pluggable async DNS lookup trait backing [`SsrfSafeDnsResolver`].
pub trait DnsLookup: Send + Sync {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<SocketAddr>, String>>;
}

/// Production DNS lookup using `tokio::net::lookup_host`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioDnsLookup;

impl DnsLookup for TokioDnsLookup {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<SocketAddr>, String>> {
        let host_owned = host.to_owned();
        Box::pin(async move {
            let iter = tokio::net::lookup_host((host_owned.as_str(), 443))
                .await
                .map_err(|err| err.to_string())?;
            Ok(iter.collect())
        })
    }
}

/// Custom `reqwest` DNS resolver that validates both the lexical hostname and EVERY resolved
/// `SocketAddr` against [`is_private_or_reserved_ip`] BEFORE any TCP/TLS socket connection opens.
#[derive(Clone)]
pub struct SsrfSafeDnsResolver {
    lookup: Arc<dyn DnsLookup>,
}

impl Default for SsrfSafeDnsResolver {
    fn default() -> Self {
        Self::new(Arc::new(TokioDnsLookup))
    }
}

impl SsrfSafeDnsResolver {
    /// Creates an [`SsrfSafeDnsResolver`] with a custom [`DnsLookup`] backend.
    #[must_use]
    pub fn new(lookup: Arc<dyn DnsLookup>) -> Self {
        Self { lookup }
    }

    /// Validates `host` and resolves strictly public socket addresses, failing closed if any
    /// returned IP address is private, loopback, link-local, CGNAT, ULA, IPv4-mapped private,
    /// multicast, unspecified, or cloud metadata (`169.254.169.254`).
    pub async fn resolve_public_addrs(
        &self,
        host: &str,
    ) -> Result<Vec<SocketAddr>, UnsafeUrlError> {
        let normalized_host = validate_public_hostname(host)?;
        if let Ok(ip) = normalized_host.parse::<IpAddr>() {
            if is_private_or_reserved_ip(ip) {
                return Err(UnsafeUrlError::new(format!(
                    "Blocked private/reserved IP literal: {ip}"
                )));
            }
            return Ok(vec![SocketAddr::new(ip, 0)]);
        }

        let addrs = self.lookup.lookup(&normalized_host).await.map_err(|err| {
            UnsafeUrlError::new(format!(
                "DNS resolution failed for {normalized_host}: {err}"
            ))
        })?;
        if addrs.is_empty() {
            return Err(UnsafeUrlError::new(format!(
                "DNS resolution returned zero addresses for {normalized_host}"
            )));
        }

        for addr in &addrs {
            if is_private_or_reserved_ip(addr.ip()) {
                return Err(UnsafeUrlError::new(format!(
                    "Blocked DNS resolution of {normalized_host} to non-public IP {}",
                    addr.ip()
                )));
            }
        }

        Ok(addrs)
    }
}

impl Resolve for SsrfSafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let resolver = self.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let verified = resolver
                .resolve_public_addrs(&host)
                .await
                .map_err(|err| -> Box<dyn std::error::Error + Send + Sync> { Box::new(err) })?;
            let iter: Addrs = Box::new(verified.into_iter());
            Ok(iter)
        })
    }
}

/// Builds a `reqwest::redirect::Policy` enforcing `https://` scheme only, public non-private
/// redirect targets, and `max_redirects` maximum hops (default `3`).
#[must_use]
pub fn build_ssrf_safe_redirect_policy(max_redirects: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.error(UnsafeUrlError::new(format!(
                "Exceeded maximum redirect hops ({max_redirects})"
            )));
        }
        match validate_public_https_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    })
}

/// HTTP methods used by `chairside-pipeline`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Head,
    Post,
    Patch,
}

impl HttpMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Patch => "PATCH",
        }
    }
}

/// Outbound HTTP request descriptor passed through [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u64,
}

impl HttpRequest {
    /// Constructs a `GET` request with default `15s` timeout.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }

    /// Constructs a `HEAD` request with default `15s` timeout.
    #[must_use]
    pub fn head(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Head,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }

    /// Constructs a `POST` request with optional JSON/text body and default `15s` timeout.
    #[must_use]
    pub fn post(url: impl Into<String>, body: Option<String>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            body,
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }

    /// Constructs a `PATCH` request with optional JSON/text body and default `15s` timeout.
    #[must_use]
    pub fn patch(url: impl Into<String>, body: Option<String>) -> Self {
        Self {
            method: HttpMethod::Patch,
            url: url.into(),
            headers: Vec::new(),
            body,
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }

    /// Appends an HTTP header to this request.
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Overrides the per-request timeout in milliseconds.
    #[must_use]
    pub const fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }
}

/// Single-hop or final HTTP response returned by [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub final_url: String,
}

impl HttpResponse {
    /// Returns `true` when `status` is in `200..300`.
    #[must_use]
    pub const fn is_success(&self) -> bool {
        self.status >= 200 && self.status < 300
    }

    /// Looks up a response header case-insensitively.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let key = name.to_ascii_lowercase();
        self.headers.get(&key).map(String::as_str)
    }
}

/// Abstract single-hop HTTPS transport enabling deterministic mock testing alongside
/// production [`ReqwestSsrfTransport`].
pub trait HttpTransport: Send + Sync {
    /// Executes a single HTTP request WITHOUT automatic redirect following (`redirect = manual`)
    /// so [`safe_fetch`] and [`fetch_trusted_fda_response`] validate every hop uniformly.
    fn send_single_hop<'a>(
        &'a self,
        req: HttpRequest,
    ) -> BoxFuture<'a, Result<HttpResponse, PipelineError>>;
}

/// Production `reqwest` (`rustls-tls`) HTTPS transport wired with [`SsrfSafeDnsResolver`],
/// `https_only(true)`, `15s` default timeout, and [`CHAIRSIDE_USER_AGENT`].
#[derive(Clone)]
pub struct ReqwestSsrfTransport {
    single_hop_client: reqwest::Client,
    policy_client: reqwest::Client,
}

impl ReqwestSsrfTransport {
    /// Builds a new [`ReqwestSsrfTransport`] using `tokio` DNS resolution.
    pub fn new() -> Result<Self, PipelineError> {
        Self::with_dns_resolver(SsrfSafeDnsResolver::default())
    }

    /// Builds a new [`ReqwestSsrfTransport`] with a custom [`SsrfSafeDnsResolver`] (e.g. for
    /// deterministic DNS-rebinding SSRF tests).
    pub fn with_dns_resolver(resolver: SsrfSafeDnsResolver) -> Result<Self, PipelineError> {
        let shared_resolver = Arc::new(resolver);
        let single_hop_client = reqwest::Client::builder()
            .https_only(true)
            .dns_resolver(Arc::clone(&shared_resolver))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(DEFAULT_REQUEST_TIMEOUT_MS))
            .user_agent(CHAIRSIDE_USER_AGENT)
            .build()
            .map_err(|err| {
                PipelineError::Config(format!("failed to build reqwest client: {err}"))
            })?;

        let policy_client = reqwest::Client::builder()
            .https_only(true)
            .dns_resolver(shared_resolver)
            .redirect(build_ssrf_safe_redirect_policy(DEFAULT_MAX_REDIRECTS))
            .timeout(Duration::from_millis(DEFAULT_REQUEST_TIMEOUT_MS))
            .user_agent(CHAIRSIDE_USER_AGENT)
            .build()
            .map_err(|err| {
                PipelineError::Config(format!("failed to build redirect-policy client: {err}"))
            })?;

        Ok(Self {
            single_hop_client,
            policy_client,
        })
    }

    /// Accessor for the `reqwest::Client` configured with [`build_ssrf_safe_redirect_policy`].
    #[must_use]
    pub const fn policy_client(&self) -> &reqwest::Client {
        &self.policy_client
    }
}

impl HttpTransport for ReqwestSsrfTransport {
    fn send_single_hop<'a>(
        &'a self,
        req: HttpRequest,
    ) -> BoxFuture<'a, Result<HttpResponse, PipelineError>> {
        Box::pin(async move {
            let validated = validate_public_https_url(&req.url)?;
            let method = match req.method {
                HttpMethod::Get => reqwest::Method::GET,
                HttpMethod::Head => reqwest::Method::HEAD,
                HttpMethod::Post => reqwest::Method::POST,
                HttpMethod::Patch => reqwest::Method::PATCH,
            };

            let mut header_map = HeaderMap::new();
            let mut has_user_agent = false;
            for (k, v) in &req.headers {
                if k.eq_ignore_ascii_case("user-agent") {
                    has_user_agent = true;
                }
                if let (Ok(name), Ok(val)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    header_map.insert(name, val);
                }
            }
            if !has_user_agent && let Ok(ua) = HeaderValue::from_str(CHAIRSIDE_USER_AGENT) {
                header_map.insert(reqwest::header::USER_AGENT, ua);
            }

            let mut builder = self
                .single_hop_client
                .request(method, validated.clone())
                .headers(header_map)
                .timeout(Duration::from_millis(req.timeout_ms));

            if let Some(body) = req.body {
                builder = builder.body(body);
            }

            let res = builder.send().await.map_err(|err| {
                // Propagate nested UnsafeUrlError from SsrfSafeDnsResolver when present.
                let mut source_opt: Option<&(dyn std::error::Error + 'static)> =
                    std::error::Error::source(&err);
                while let Some(src) = source_opt {
                    if let Some(unsafe_err) = src.downcast_ref::<UnsafeUrlError>() {
                        return PipelineError::UnsafeUrl(unsafe_err.clone());
                    }
                    source_opt = src.source();
                }
                let msg = err.to_string();
                if msg.contains("Blocked ") || msg.contains("Only https://") {
                    return PipelineError::UnsafeUrl(UnsafeUrlError::new(msg));
                }
                PipelineError::Network {
                    url: validated.to_string(),
                    is_timeout: err.is_timeout(),
                    message: msg,
                }
            })?;

            let status = res.status().as_u16();
            let final_url = res.url().to_string();
            let mut headers = BTreeMap::new();
            for (name, value) in res.headers() {
                if let Ok(v) = value.to_str() {
                    headers.insert(name.as_str().to_ascii_lowercase(), v.to_owned());
                }
            }

            let body = if matches!(status, 301 | 302 | 303 | 307 | 308) {
                String::new()
            } else {
                res.text().await.map_err(|err| PipelineError::Network {
                    url: final_url.clone(),
                    is_timeout: err.is_timeout(),
                    message: err.to_string(),
                })?
            };

            Ok(HttpResponse {
                status,
                headers,
                body,
                final_url,
            })
        })
    }
}

/// Options controlling [`safe_fetch`] redirect and timeout behavior.
#[derive(Debug, Clone, Copy)]
pub struct SafeFetchOptions {
    pub max_redirects: usize,
    pub timeout_ms: u64,
}

impl Default for SafeFetchOptions {
    fn default() -> Self {
        Self {
            max_redirects: DEFAULT_MAX_REDIRECTS,
            timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }
}

/// Executes an outbound HTTPS request through [`HttpTransport`], validating the initial URL and
/// every redirect hop (`301`, `302`, `303`, `307`, `308`) up to `options.max_redirects` (default `3`).
pub async fn safe_fetch(
    transport: &dyn HttpTransport,
    mut req: HttpRequest,
    options: SafeFetchOptions,
) -> Result<HttpResponse, PipelineError> {
    req.timeout_ms = options.timeout_ms;

    for hop in 0..=options.max_redirects {
        let validated = validate_public_https_url(&req.url)?;
        req.url = validated.to_string();

        let mut res = transport.send_single_hop(req.clone()).await?;
        if res.final_url.is_empty() {
            res.final_url = validated.to_string();
        }

        if !matches!(res.status, 301 | 302 | 303 | 307 | 308) {
            return Ok(res);
        }

        let Some(location) = res.header("location").map(str::to_owned) else {
            return Ok(res);
        };

        if hop >= options.max_redirects {
            return Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                "Exceeded maximum redirect hops ({}) for {}",
                options.max_redirects, validated
            ))));
        }

        let next_url = validated.join(location.trim()).map_err(|_| {
            PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                "Invalid redirect Location header: {location}"
            )))
        })?;
        let next_validated = validate_public_https_url(next_url.as_str())?;
        req.url = next_validated.to_string();

        if res.status == 303
            || ((res.status == 301 || res.status == 302) && req.method == HttpMethod::Post)
        {
            req.method = HttpMethod::Get;
            req.body = None;
        }
    }

    Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
        "Exceeded maximum redirect hops ({})",
        options.max_redirects
    ))))
}

/// Returns `true` when `hostname` is `fda.gov` or a subdomain of `.fda.gov` (e.g. `www.fda.gov`).
#[must_use]
pub fn is_trusted_fda_host(hostname: &str) -> bool {
    let lower = hostname.trim_end_matches('.').to_ascii_lowercase();
    lower == "fda.gov" || lower.ends_with(".fda.gov")
}

/// Returns `true` when `raw_url` targets `fda.gov` or `*.fda.gov` (excluding `api.fda.gov` JSON API).
#[must_use]
pub fn is_www_fda_gov_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    (lower == "fda.gov" || lower.ends_with(".fda.gov")) && lower != "api.fda.gov"
}

/// Executes an SSRF-safe GET against a `fda.gov` HTML/XML endpoint with `0273c97` browser-compatible
/// headers (`Accept-Language`, `Cache-Control`, `FDA_BROWSER_USER_AGENT`), same-host `fda.gov`
/// `http://` -> `https://` redirect upgrading (max `3` hops), and 1 automatic retry (`1500 ms`
/// delay via `sleeper`) on Akamai transient HTTP `401`, `403`, `429`, or `5xx` responses.
pub async fn fetch_fda_with_akamai_retry(
    transport: &dyn HttpTransport,
    sleeper: &dyn Sleeper,
    initial_url: &str,
    accept_header: &str,
    timeout_ms: u64,
    retry_delay_ms: u64,
) -> Result<HttpResponse, PipelineError> {
    for attempt in 0..2usize {
        let mut current_url = initial_url.to_owned();
        let mut hop_res: Option<HttpResponse> = None;

        for hop in 0..=DEFAULT_MAX_REDIRECTS {
            let validated = validate_public_https_url(&current_url)?;
            let host = validated.host_str().unwrap_or("");
            if !is_trusted_fda_host(host) {
                return Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                    "FDA fetch left fda.gov host: {host}"
                ))));
            }

            let req = HttpRequest::get(validated.to_string())
                .with_timeout_ms(timeout_ms)
                .with_header("Accept", accept_header)
                .with_header("Accept-Language", "en-US,en;q=0.9")
                .with_header("Cache-Control", "no-cache")
                .with_header("User-Agent", FDA_BROWSER_USER_AGENT);

            let res = transport.send_single_hop(req).await?;
            if (300..400).contains(&res.status) {
                let Some(location) = res.header("location").map(str::to_owned) else {
                    return Err(PipelineError::Network {
                        url: validated.to_string(),
                        is_timeout: false,
                        message: format!("Redirect ({}) missing Location header", res.status),
                    });
                };
                if hop >= DEFAULT_MAX_REDIRECTS {
                    return Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                        "Exceeded maximum redirect hops ({DEFAULT_MAX_REDIRECTS}) fetching {initial_url}"
                    ))));
                }
                let mut next_url = validated.join(location.trim()).map_err(|_| {
                    PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                        "Invalid redirect Location header: {location}"
                    )))
                })?;
                if next_url.scheme() == "http"
                    && next_url.host_str().is_some_and(is_trusted_fda_host)
                {
                    let _ = next_url.set_scheme("https");
                }
                let next_validated = validate_public_https_url(next_url.as_str())?;
                if !next_validated.host_str().is_some_and(is_trusted_fda_host) {
                    return Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                        "FDA fetch left fda.gov host: {}",
                        next_validated.host_str().unwrap_or("")
                    ))));
                }
                current_url = next_validated.to_string();
                continue;
            }

            hop_res = Some(res);
            break;
        }

        let Some(res) = hop_res else {
            return Err(PipelineError::UnsafeUrl(UnsafeUrlError::new(format!(
                "Exceeded maximum redirect hops ({DEFAULT_MAX_REDIRECTS}) fetching {initial_url}"
            ))));
        };

        let retryable_status =
            res.status == 401 || res.status == 403 || res.status == 429 || res.status >= 500;
        if !res.is_success() && attempt == 0 && retryable_status {
            if retry_delay_ms > 0 {
                sleeper.sleep_ms(retry_delay_ms).await;
            }
            continue;
        }

        return Ok(res);
    }

    Err(PipelineError::Network {
        url: initial_url.to_owned(),
        is_timeout: false,
        message: String::from("exhausted FDA Akamai retries"),
    })
}
