//! Stateless Supabase service-role PostgREST + RPC client over HTTPS (`_shared/supabase_client.ts` port).
//!
//! Enforces:
//! - Public `https://` `SUPABASE_URL` validation.
//! - Service-role `apikey` authentication, plus `Authorization: Bearer <service_role_key>` only for
//!   legacy JWT keys (opaque `sb_secret_...` keys are rejected by hosted PostgREST as Bearer tokens).
//! - Hard `--dry-run` no-write guarantee at the client boundary: when `dry_run` is `true`,
//!   `GET` (`select`) queries execute normally while `insert`, `upsert`, `update`, and `rpc`
//!   short-circuit in memory with zero mutating HTTP requests ever transmitted.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use chairside_types::is_opaque_supabase_api_key;

use crate::error::PipelineError;
use crate::http::{
    BoxFuture, DEFAULT_REQUEST_TIMEOUT_MS, HttpRequest, HttpTransport, SafeFetchOptions,
    safe_fetch, validate_public_https_url,
};

/// Environment-backed Supabase PostgREST service-role configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupabaseConfig {
    pub url: String,
    pub service_role_key: String,
    pub anon_key: Option<String>,
}

impl SupabaseConfig {
    /// Reads and validates `SUPABASE_URL` (`https://` public URL) and `SUPABASE_SERVICE_ROLE_KEY`
    /// from process environment variables.
    pub fn from_env() -> Result<Self, PipelineError> {
        let raw_url = std::env::var("SUPABASE_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_owned())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                PipelineError::Config(String::from("SUPABASE_URL environment variable is missing"))
            })?;

        validate_public_https_url(&raw_url).map_err(|err| {
            PipelineError::Config(format!(
                "SUPABASE_URL must be a valid public https:// URL: {err}"
            ))
        })?;

        let service_role_key = std::env::var("SUPABASE_SERVICE_ROLE_KEY")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                PipelineError::Config(String::from(
                    "SUPABASE_SERVICE_ROLE_KEY environment variable is missing",
                ))
            })?;

        let anon_key = std::env::var("SUPABASE_ANON_KEY")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());

        Ok(Self {
            url: raw_url,
            service_role_key,
            anon_key,
        })
    }
}

/// Options controlling PostgREST `INSERT` `Prefer` headers and `on_conflict` behavior.
#[derive(Debug, Clone, Default)]
pub struct InsertOptions {
    pub returning: bool,
    pub on_conflict: Option<String>,
    pub ignore_duplicates: bool,
}

/// Object-safe async PostgREST + RPC store trait supporting both live [`SupabaseRestClient`]
/// and deterministic in-memory test mocks.
pub trait SupabaseStore: Send + Sync {
    /// Returns `true` when this store is operating in `--dry-run` read-only mode.
    fn is_dry_run(&self) -> bool;

    /// Executes `GET /rest/v1/{table}?{query}` and returns raw JSON rows.
    fn select_raw<'a>(
        &'a self,
        table: &'a str,
        query: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>>;

    /// Executes `POST /rest/v1/{table}` (short-circuited in `--dry-run` mode).
    fn insert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        options: InsertOptions,
    ) -> BoxFuture<'a, Result<Value, PipelineError>>;

    /// Executes `POST /rest/v1/{table}?on_conflict={col}` with `resolution=merge-duplicates`
    /// (short-circuited in `--dry-run` mode).
    fn upsert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        on_conflict: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>>;

    /// Executes `PATCH /rest/v1/{table}?{query}` (short-circuited in `--dry-run` mode).
    fn update_raw<'a>(
        &'a self,
        table: &'a str,
        query: &'a str,
        patch: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>>;

    /// Executes `POST /rest/v1/rpc/{fn_name}` (short-circuited in `--dry-run` mode).
    fn rpc_raw<'a>(
        &'a self,
        fn_name: &'a str,
        args: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>>;
}

/// Typed convenience wrappers over any [`SupabaseStore`].
pub async fn supabase_select<T: DeserializeOwned>(
    store: &dyn SupabaseStore,
    table: &str,
    query: &str,
) -> Result<Vec<T>, PipelineError> {
    let raw = store.select_raw(table, query).await?;
    if raw.is_null() {
        return Ok(Vec::new());
    }
    serde_json::from_value(raw).map_err(PipelineError::from)
}

/// Typed PostgREST `INSERT` wrapper.
pub async fn supabase_insert<B: Serialize, R: DeserializeOwned>(
    store: &dyn SupabaseStore,
    table: &str,
    rows: &B,
    options: InsertOptions,
) -> Result<Vec<R>, PipelineError> {
    let payload = serde_json::to_value(rows)?;
    let raw = store.insert_raw(table, payload, options).await?;
    if raw.is_null() || (raw.is_array() && raw.as_array().is_some_and(Vec::is_empty)) {
        return Ok(Vec::new());
    }
    serde_json::from_value(raw).map_err(PipelineError::from)
}

/// Typed PostgREST `UPSERT` wrapper.
pub async fn supabase_upsert<B: Serialize, R: DeserializeOwned>(
    store: &dyn SupabaseStore,
    table: &str,
    rows: &B,
    on_conflict: &str,
) -> Result<Vec<R>, PipelineError> {
    let payload = serde_json::to_value(rows)?;
    let raw = store.upsert_raw(table, payload, on_conflict).await?;
    if raw.is_null() || (raw.is_array() && raw.as_array().is_some_and(Vec::is_empty)) {
        return Ok(Vec::new());
    }
    serde_json::from_value(raw).map_err(PipelineError::from)
}

/// Typed PostgREST `PATCH` (`update`) wrapper.
pub async fn supabase_update<P: Serialize, R: DeserializeOwned>(
    store: &dyn SupabaseStore,
    table: &str,
    query: &str,
    patch: &P,
) -> Result<Vec<R>, PipelineError> {
    let payload = serde_json::to_value(patch)?;
    let raw = store.update_raw(table, query, payload).await?;
    if raw.is_null() || (raw.is_array() && raw.as_array().is_some_and(Vec::is_empty)) {
        return Ok(Vec::new());
    }
    serde_json::from_value(raw).map_err(PipelineError::from)
}

/// Typed PostgREST `RPC` wrapper.
pub async fn supabase_rpc<A: Serialize, R: DeserializeOwned>(
    store: &dyn SupabaseStore,
    fn_name: &str,
    args: &A,
) -> Result<Option<R>, PipelineError> {
    let payload = serde_json::to_value(args)?;
    let raw = store.rpc_raw(fn_name, payload).await?;
    if raw.is_null() {
        return Ok(None);
    }
    let decoded = serde_json::from_value(raw)?;
    Ok(Some(decoded))
}

/// Stateless HTTPS PostgREST + RPC client mirroring `_shared/supabase_client.ts`.
pub struct SupabaseRestClient {
    base_url: String,
    service_role_key: String,
    transport: Arc<dyn HttpTransport>,
    dry_run: bool,
    skipped_dry_run_writes: AtomicUsize,
}

impl SupabaseRestClient {
    /// Creates a new [`SupabaseRestClient`] over `transport`.
    pub fn new(
        config: SupabaseConfig,
        transport: Arc<dyn HttpTransport>,
        dry_run: bool,
    ) -> Result<Self, PipelineError> {
        let base = config.url.trim_end_matches('/').to_owned();
        validate_public_https_url(&base)?;
        Ok(Self {
            base_url: base,
            service_role_key: config.service_role_key,
            transport,
            dry_run,
            skipped_dry_run_writes: AtomicUsize::new(0),
        })
    }

    /// Number of mutating calls (`insert`, `upsert`, `update`, `rpc`) intercepted and suppressed
    /// by the client-level `--dry-run` barrier.
    #[must_use]
    pub fn skipped_dry_run_writes(&self) -> usize {
        self.skipped_dry_run_writes.load(Ordering::Relaxed)
    }

    fn decorate_service_headers(&self, req: HttpRequest, prefer: Option<&str>) -> HttpRequest {
        let mut decorated = req
            .with_timeout_ms(DEFAULT_REQUEST_TIMEOUT_MS)
            .with_header("apikey", &self.service_role_key);
        if !is_opaque_supabase_api_key(&self.service_role_key) {
            decorated =
                decorated.with_header("Authorization", format!("Bearer {}", self.service_role_key));
        }
        decorated = decorated.with_header("Content-Type", "application/json");
        if let Some(p) = prefer
            && !p.is_empty()
        {
            decorated = decorated.with_header("Prefer", p);
        }
        decorated
    }

    async fn execute_json(&self, path: &str, req: HttpRequest) -> Result<Value, PipelineError> {
        let res = safe_fetch(
            self.transport.as_ref(),
            req,
            SafeFetchOptions {
                max_redirects: 0,
                timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
            },
        )
        .await?;

        if !res.is_success() {
            let snippet: String = res.body.chars().take(300).collect();
            return Err(PipelineError::Supabase {
                status: res.status,
                path: path.to_owned(),
                message: snippet,
            });
        }

        let trimmed = res.body.trim();
        if trimmed.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        serde_json::from_str(trimmed).map_err(PipelineError::from)
    }
}

/// Percent-encodes a single URI query component (RFC 3986 unreserved characters preserved).
#[must_use]
pub fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            _ => {
                let hi = char::from_digit(u32::from(b >> 4), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase();
                let lo = char::from_digit(u32::from(b & 0x0f), 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase();
                out.push('%');
                out.push(hi);
                out.push(lo);
            }
        }
    }
    out
}

/// Builds a PostgREST `in.("v1","v2",...)` filter expression (`ingest-feeds/index.ts` `buildPostgrestInFilter`).
#[must_use]
pub fn build_postgrest_in_filter<S: AsRef<str>>(values: &[S]) -> String {
    let quoted: Vec<String> = values
        .iter()
        .map(|v| {
            let escaped = v.as_ref().replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{escaped}\"")
        })
        .collect();
    format!("in.({})", quoted.join(","))
}

impl SupabaseStore for SupabaseRestClient {
    fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    fn select_raw<'a>(
        &'a self,
        table: &'a str,
        query: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            let qs = if query.is_empty() {
                String::new()
            } else if query.starts_with('?') {
                query.to_owned()
            } else {
                format!("?{query}")
            };
            let path = format!("/rest/v1/{table}{qs}");
            let url = format!("{}{path}", self.base_url);
            let req = self.decorate_service_headers(HttpRequest::get(url), None);
            self.execute_json(&path, req).await
        })
    }

    fn insert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        options: InsertOptions,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            if self.dry_run {
                self.skipped_dry_run_writes.fetch_add(1, Ordering::Relaxed);
                return Ok(Value::Array(Vec::new()));
            }
            let on_conflict_qs = match &options.on_conflict {
                Some(col) if !col.is_empty() => {
                    format!("?on_conflict={}", encode_uri_component(col))
                }
                _ => String::new(),
            };
            let mut prefer_parts = Vec::new();
            if options.ignore_duplicates {
                prefer_parts.push("resolution=ignore-duplicates");
            }
            if options.returning {
                prefer_parts.push("return=representation");
            } else {
                prefer_parts.push("return=minimal");
            }
            let prefer = prefer_parts.join(",");

            let path = format!("/rest/v1/{table}{on_conflict_qs}");
            let url = format!("{}{path}", self.base_url);
            let body = serde_json::to_string(&rows)?;
            let req =
                self.decorate_service_headers(HttpRequest::post(url, Some(body)), Some(&prefer));
            self.execute_json(&path, req).await
        })
    }

    fn upsert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        on_conflict: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            if self.dry_run {
                self.skipped_dry_run_writes.fetch_add(1, Ordering::Relaxed);
                return Ok(Value::Array(Vec::new()));
            }
            let path = format!(
                "/rest/v1/{table}?on_conflict={}",
                encode_uri_component(on_conflict)
            );
            let url = format!("{}{path}", self.base_url);
            let body = serde_json::to_string(&rows)?;
            let req = self.decorate_service_headers(
                HttpRequest::post(url, Some(body)),
                Some("resolution=merge-duplicates,return=representation"),
            );
            self.execute_json(&path, req).await
        })
    }

    fn update_raw<'a>(
        &'a self,
        table: &'a str,
        query: &'a str,
        patch: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            if self.dry_run {
                self.skipped_dry_run_writes.fetch_add(1, Ordering::Relaxed);
                return Ok(Value::Array(Vec::new()));
            }
            let qs = if query.starts_with('?') {
                query.to_owned()
            } else {
                format!("?{query}")
            };
            let path = format!("/rest/v1/{table}{qs}");
            let url = format!("{}{path}", self.base_url);
            let body = serde_json::to_string(&patch)?;
            let req = self.decorate_service_headers(
                HttpRequest::patch(url, Some(body)),
                Some("return=representation"),
            );
            self.execute_json(&path, req).await
        })
    }

    fn rpc_raw<'a>(
        &'a self,
        fn_name: &'a str,
        args: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        Box::pin(async move {
            if self.dry_run {
                self.skipped_dry_run_writes.fetch_add(1, Ordering::Relaxed);
                return Ok(Value::Null);
            }
            let path = format!("/rest/v1/rpc/{}", encode_uri_component(fn_name));
            let url = format!("{}{path}", self.base_url);
            let body = serde_json::to_string(&args)?;
            let req = self.decorate_service_headers(HttpRequest::post(url, Some(body)), None);
            self.execute_json(&path, req).await
        })
    }
}
