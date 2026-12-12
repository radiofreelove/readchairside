//! Stateless HTTPS Supabase GoTrue + PostgREST + RPC client (`_shared/supabase_client.ts` &
//! `admin-stories/index.ts` `createSupabaseAdminRepository` port).
//!
//! Strictly uses stateless HTTPS JSON requests over [`HttpTransport`] with zero TCP sockets,
//! zero `sqlx`, and zero `experimental_tokio`.

use std::collections::BTreeMap;

use chairside_types::is_opaque_supabase_api_key;
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use crate::auth::AuthUser;
use crate::error::{AdminApiError, map_rpc_error};
use crate::http::{
    BoxFuture, HttpTransport, MaybeSendSync, OutboundHttpRequest, encode_uri_component,
};
use crate::models::{
    AuditLogRow, DismissQuarantinedResult, EditionPublishedRow, ListStoriesResult, RawCandidateRow,
    RequeueVetFailedResult, SourceHealthItem, StoryRow, TransitionStoryParams,
};

/// PostgREST embedded foreign-key join clause avoiding N+1 queries on `list` and `getStoryById`.
pub const RAW_CANDIDATE_JOIN: &str = "raw_candidates(id,title,raw_text,external_url,fetched_at,source_published_at,vet_attempts,last_vet_error,extracted_ids,license_tier)";

/// Validated Supabase project URL and keys read from `worker::Env` or test harnesses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupabaseAdminConfig {
    pub url: String,
    pub anon_key: Option<String>,
    pub service_role_key: String,
}

impl SupabaseAdminConfig {
    /// Validates and constructs a production HTTPS [`SupabaseAdminConfig`].
    pub fn new_https(
        raw_url: &str,
        raw_service_role_key: &str,
        raw_anon_key: Option<&str>,
    ) -> Result<Self, AdminApiError> {
        let trimmed_url = raw_url.trim().trim_end_matches('/');
        if trimmed_url.is_empty() {
            return Err(AdminApiError::internal(
                "missing_config",
                "Supabase configuration missing for admin-stories (SUPABASE_URL).",
            ));
        }
        let parsed = Url::parse(trimmed_url).map_err(|_| {
            AdminApiError::internal(
                "invalid_config",
                "SUPABASE_URL must be a valid https:// URL.",
            )
        })?;
        if parsed.scheme() != "https" || parsed.host_str().is_none_or(str::is_empty) {
            return Err(AdminApiError::internal(
                "invalid_config",
                "SUPABASE_URL must use https:// with a valid hostname.",
            ));
        }

        let service_role_key = raw_service_role_key.trim();
        if service_role_key.is_empty() {
            return Err(AdminApiError::internal(
                "missing_config",
                "Supabase configuration missing for admin-stories (SUPABASE_SERVICE_ROLE_KEY).",
            ));
        }

        let anon_key = raw_anon_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        Ok(Self {
            url: trimmed_url.to_owned(),
            anon_key,
            service_role_key: service_role_key.to_owned(),
        })
    }
}

/// Builds the exact `0273c97` PostgREST filter for requeueing `vet_failed` candidates with
/// NULL `source_published_at` fallback to `fetched_at`.
#[must_use]
pub fn build_requeue_vet_failed_filter(max_age_days: u32, now: DateTime<Utc>) -> String {
    let days = i64::from(max_age_days.clamp(1, 90));
    let cutoff = now - ChronoDuration::days(days);
    let cutoff_iso = cutoff.to_rfc3339_opts(SecondsFormat::Millis, true);
    let encoded_cutoff = encode_uri_component(&cutoff_iso);
    format!(
        "and=(or(status.eq.vet_failed,ingest_status.eq.vet_failed,and(ingest_status.eq.vetted_fail,vet_attempts.gte.3)),or(source_published_at.gte.{encoded_cutoff},and(source_published_at.is.null,fetched_at.gte.{encoded_cutoff})))"
    )
}

/// Target-independent async backend interface unifying GoTrue identity verification,
/// fail-closed `editor_allowlist` enforcement, and PostgREST/RPC data operations.
pub trait AdminBackend: MaybeSendSync {
    /// Verifies live caller identity via GoTrue `GET /auth/v1/user`.
    fn verify_jwt_user<'a>(
        &'a self,
        jwt: &'a str,
    ) -> BoxFuture<'a, Result<AuthUser, AdminApiError>>;

    /// Verifies caller UUID and email exist and are active in `public.editor_allowlist` (fails closed).
    fn verify_allowlist<'a>(
        &'a self,
        user: &'a AuthUser,
    ) -> BoxFuture<'a, Result<(), AdminApiError>>;

    /// Lists stories with embedded `raw_candidates` join (`limit + 1` pagination probe).
    fn list_stories<'a>(
        &'a self,
        postgrest_filter: &'a str,
        limit: usize,
        offset: usize,
    ) -> BoxFuture<'a, Result<ListStoriesResult, AdminApiError>>;

    /// Fetches a single story by ID with embedded `raw_candidates` join.
    fn get_story_by_id<'a>(
        &'a self,
        story_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<StoryRow>, AdminApiError>>;

    /// Fetches a single `raw_candidates` row by ID when not already embedded.
    fn get_raw_candidate_by_id<'a>(
        &'a self,
        candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<RawCandidateRow>, AdminApiError>>;

    /// Lists `curation_audit_logs` rows matching `story_ids` or `raw_candidate_ids`, newest first.
    fn list_audit_logs<'a>(
        &'a self,
        story_ids: &'a [String],
        raw_candidate_ids: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<AuditLogRow>, AdminApiError>>;

    /// Lists clear published stories for `edition_date` for capacity & supportive-care checks.
    fn list_published_for_edition<'a>(
        &'a self,
        edition_date: &'a str,
    ) -> BoxFuture<'a, Result<Vec<EditionPublishedRow>, AdminApiError>>;

    /// Counts clear `in_review` supportive-care drafts (excluding `exclude_story_id` when given).
    fn count_supportive_in_review<'a>(
        &'a self,
        exclude_story_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<usize, AdminApiError>>;

    /// Updates a `public.stories` row with optional `expected_updated_at` optimistic concurrency predicate.
    fn update_story<'a>(
        &'a self,
        story_id: &'a str,
        patch: Value,
        expected_updated_at: Option<&'a str>,
    ) -> BoxFuture<'a, Result<StoryRow, AdminApiError>>;

    /// Invokes atomic `public.admin_transition_story` PostgreSQL RPC.
    fn transition_story<'a>(
        &'a self,
        params: TransitionStoryParams,
    ) -> BoxFuture<'a, Result<StoryRow, AdminApiError>>;

    /// Bulk-transitions `quarantined_auto` stories to `rejected_human`.
    fn dismiss_all_quarantined<'a>(
        &'a self,
        actor_user_id: &'a str,
        reviewed_at: &'a str,
    ) -> BoxFuture<'a, Result<DismissQuarantinedResult, AdminApiError>>;

    /// Requeues recent `vet_failed` candidates via `rpc/requeue_vet_failed_candidates`
    /// (falling back to the `0273c97` NULL `source_published_at` PostgREST update if `404`).
    fn requeue_vet_failed<'a>(
        &'a self,
        max_age_days: u32,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<RequeueVetFailedResult, AdminApiError>>;

    /// Appends an `editorial_transition` row to `public.curation_audit_logs`.
    fn insert_audit_log<'a>(&'a self, entry: Value) -> BoxFuture<'a, Result<(), AdminApiError>>;

    /// Aggregates `public.sources` fetch health telemetry (`0008`) and 30-day `raw_candidates` outcomes.
    fn list_sources_health<'a>(
        &'a self,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<SourceHealthItem>, AdminApiError>>;
}

#[derive(Debug, Deserialize)]
struct AllowlistRow {
    user_id: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    is_active: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct IdOnlyRow {
    #[serde(default)]
    id: Option<String>,
}

/// Stateless HTTPS implementation of [`AdminBackend`] backed by [`HttpTransport`].
pub struct SupabaseHttpsBackend<'t> {
    pub config: SupabaseAdminConfig,
    pub transport: &'t dyn HttpTransport,
}

impl<'t> SupabaseHttpsBackend<'t> {
    /// Creates a new [`SupabaseHttpsBackend`].
    #[must_use]
    pub fn new(config: SupabaseAdminConfig, transport: &'t dyn HttpTransport) -> Self {
        Self { config, transport }
    }

    fn base_url(&self) -> &str {
        self.config.url.trim_end_matches('/')
    }

    /// Attaches service-role PostgREST / RPC credentials: `apikey` always, plus
    /// `Authorization: Bearer <service_role_key>` only for legacy JWT keys. Opaque `sb_secret_...`
    /// keys are rejected by hosted PostgREST with `HTTP 401` when sent as Bearer tokens.
    fn attach_service_headers(&self, req: OutboundHttpRequest) -> OutboundHttpRequest {
        let mut decorated = req.with_header("apikey", self.config.service_role_key.clone());
        if !is_opaque_supabase_api_key(&self.config.service_role_key) {
            decorated = decorated.with_header(
                "Authorization",
                format!("Bearer {}", self.config.service_role_key),
            );
        }
        decorated
            .with_header("Content-Type", "application/json")
            .with_header("Accept", "application/json")
    }

    async fn select_json<T: DeserializeOwned>(
        &self,
        table: &str,
        query: &str,
    ) -> Result<Vec<T>, AdminApiError> {
        let qs = if query.is_empty() {
            String::new()
        } else if query.starts_with('?') {
            query.to_owned()
        } else {
            format!("?{query}")
        };
        let url = format!("{}/rest/v1/{table}{qs}", self.base_url());
        let req = self.attach_service_headers(OutboundHttpRequest::get(url));
        let res = self.transport.send(req).await.map_err(|err| {
            AdminApiError::service_unavailable(
                "upstream_unavailable",
                format!("Supabase PostgREST request failed ({table}): {err}"),
            )
        })?;
        if !res.is_success() {
            let snippet: String = res.body.chars().take(300).collect();
            let status = if res.status >= 500 { 503 } else { 500 };
            return Err(AdminApiError::new(
                status,
                "postgrest_error",
                format!("Supabase select failed ({} {table}): {snippet}", res.status),
            ));
        }
        if res.body.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str::<Vec<T>>(&res.body).map_err(|err| {
            AdminApiError::internal(
                "postgrest_decode_error",
                format!("Failed to decode PostgREST response for {table}: {err}"),
            )
        })
    }

    async fn patch_json<T: DeserializeOwned>(
        &self,
        table: &str,
        query: &str,
        patch: &Value,
    ) -> Result<Vec<T>, AdminApiError> {
        let qs = if query.starts_with('?') {
            query.to_owned()
        } else {
            format!("?{query}")
        };
        let url = format!("{}/rest/v1/{table}{qs}", self.base_url());
        let body = serde_json::to_string(patch).map_err(|err| {
            AdminApiError::internal(
                "serialize_error",
                format!("Failed to encode PATCH payload for {table}: {err}"),
            )
        })?;
        let req = self
            .attach_service_headers(OutboundHttpRequest::patch(url, Some(body)))
            .with_header("Prefer", "return=representation");
        let res = self.transport.send(req).await.map_err(|err| {
            AdminApiError::service_unavailable(
                "upstream_unavailable",
                format!("Supabase PostgREST PATCH failed ({table}): {err}"),
            )
        })?;
        if !res.is_success() {
            let msg = extract_postgrest_error_message(&res.body, res.status);
            return Err(map_rpc_error(&msg, res.status));
        }
        if res.body.trim().is_empty() {
            return Ok(Vec::new());
        }
        serde_json::from_str::<Vec<T>>(&res.body).map_err(|err| {
            AdminApiError::internal(
                "postgrest_decode_error",
                format!("Failed to decode PostgREST PATCH response for {table}: {err}"),
            )
        })
    }
}

fn extract_postgrest_error_message(raw_body: &str, status: u16) -> String {
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw_body)
        && let Some(msg) = obj.get("message").and_then(Value::as_str)
        && !msg.trim().is_empty()
    {
        return msg.to_owned();
    }
    let trimmed = raw_body.trim();
    if trimmed.is_empty() {
        format!("RPC HTTP {status}")
    } else {
        trimmed.chars().take(400).collect()
    }
}

#[derive(Default)]
struct SourceCandidateBucket {
    count_7d: usize,
    count_30d: usize,
    pending_vet: usize,
    vetted_pass: usize,
    vetted_fail: usize,
    vet_failed: usize,
    error_count: usize,
    last_fetched_at: Option<String>,
    last_vet_error: Option<String>,
}

impl AdminBackend for SupabaseHttpsBackend<'_> {
    fn verify_jwt_user<'a>(
        &'a self,
        jwt: &'a str,
    ) -> BoxFuture<'a, Result<AuthUser, AdminApiError>> {
        Box::pin(async move {
            let trimmed = jwt.trim();
            if trimmed.is_empty() {
                return Err(AdminApiError::unauthorized(
                    "missing_bearer_token",
                    "Unauthorized: Bearer JWT required.",
                ));
            }
            let api_key = self
                .config
                .anon_key
                .as_deref()
                .unwrap_or(self.config.service_role_key.as_str());
            let url = format!("{}/auth/v1/user", self.base_url());
            let req = OutboundHttpRequest::get(url)
                .with_header("apikey", api_key)
                .with_header("Authorization", format!("Bearer {trimmed}"))
                .with_header("Accept", "application/json");

            let res = self.transport.send(req).await.map_err(|err| {
                AdminApiError::service_unavailable(
                    "auth_upstream_unavailable",
                    format!("Service unavailable: GoTrue verification failed: {err}"),
                )
            })?;

            if res.status >= 500 {
                return Err(AdminApiError::service_unavailable(
                    "auth_upstream_unavailable",
                    format!("Service unavailable: GoTrue returned HTTP {}.", res.status),
                ));
            }

            if !res.is_success() {
                return Err(AdminApiError::unauthorized(
                    "invalid_token",
                    "Unauthorized: invalid or expired Supabase Auth token.",
                ));
            }

            let user: AuthUser = serde_json::from_str(&res.body).map_err(|_| {
                AdminApiError::unauthorized(
                    "invalid_token",
                    "Unauthorized: invalid or expired Supabase Auth token.",
                )
            })?;

            if user.id.trim().is_empty() {
                return Err(AdminApiError::unauthorized(
                    "invalid_token",
                    "Unauthorized: invalid or expired Supabase Auth token.",
                ));
            }

            Ok(user)
        })
    }

    fn verify_allowlist<'a>(
        &'a self,
        user: &'a AuthUser,
    ) -> BoxFuture<'a, Result<(), AdminApiError>> {
        Box::pin(async move {
            let encoded_id = encode_uri_component(&user.id);
            let url = format!(
                "{}/rest/v1/editor_allowlist?select=*&user_id=eq.{encoded_id}&limit=1",
                self.base_url()
            );
            let req = self.attach_service_headers(OutboundHttpRequest::get(url));
            let res = self.transport.send(req).await.map_err(|err| {
                AdminApiError::service_unavailable(
                    "allowlist_unavailable",
                    format!("Service unavailable: editor_allowlist check failed: {err}"),
                )
            })?;

            // Fail closed on ANY non-2xx upstream response or malformed JSON payload.
            if !res.is_success() {
                return Err(AdminApiError::service_unavailable(
                    "allowlist_unavailable",
                    format!(
                        "Service unavailable: editor_allowlist lookup failed (HTTP {}).",
                        res.status
                    ),
                ));
            }

            let rows: Vec<AllowlistRow> = serde_json::from_str(&res.body).map_err(|_| {
                AdminApiError::service_unavailable(
                    "allowlist_unavailable",
                    "Service unavailable: invalid editor_allowlist response payload.",
                )
            })?;

            let Some(row) = rows.first() else {
                return Err(AdminApiError::forbidden(
                    "not_allowlisted",
                    "Forbidden: caller is not in public.editor_allowlist.",
                ));
            };

            if row.user_id != user.id {
                return Err(AdminApiError::forbidden(
                    "not_allowlisted",
                    "Forbidden: caller is not in public.editor_allowlist.",
                ));
            }

            if row.active == Some(false) || row.is_active == Some(false) {
                return Err(AdminApiError::forbidden(
                    "not_allowlisted",
                    "Forbidden: caller is inactive in public.editor_allowlist.",
                ));
            }

            if let (Some(allowlist_email), Some(user_email)) = (
                row.email
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                user.email
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) && !allowlist_email.eq_ignore_ascii_case(user_email)
            {
                return Err(AdminApiError::forbidden(
                    "not_allowlisted",
                    "Forbidden: caller email does not match public.editor_allowlist.",
                ));
            }

            Ok(())
        })
    }

    fn list_stories<'a>(
        &'a self,
        postgrest_filter: &'a str,
        limit: usize,
        offset: usize,
    ) -> BoxFuture<'a, Result<ListStoriesResult, AdminApiError>> {
        Box::pin(async move {
            let clamped_limit = limit.clamp(1, crate::MAX_LIST_LIMIT);
            let probe_limit = clamped_limit + 1;
            let query = format!(
                "select=*,{RAW_CANDIDATE_JOIN}&{postgrest_filter}&order=created_at.desc&limit={probe_limit}&offset={offset}"
            );
            let mut rows: Vec<StoryRow> = self.select_json("stories", &query).await?;
            let has_more = rows.len() > clamped_limit;
            if has_more {
                rows.truncate(clamped_limit);
            }
            Ok(ListStoriesResult {
                stories: rows,
                has_more,
            })
        })
    }

    fn get_story_by_id<'a>(
        &'a self,
        story_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<StoryRow>, AdminApiError>> {
        Box::pin(async move {
            let encoded = encode_uri_component(story_id);
            let query = format!("select=*,{RAW_CANDIDATE_JOIN}&id=eq.{encoded}&limit=1");
            let rows: Vec<StoryRow> = self.select_json("stories", &query).await?;
            Ok(rows.into_iter().next())
        })
    }

    fn get_raw_candidate_by_id<'a>(
        &'a self,
        candidate_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<RawCandidateRow>, AdminApiError>> {
        Box::pin(async move {
            let encoded = encode_uri_component(candidate_id);
            let query = format!(
                "select=id,title,raw_text,external_url,fetched_at,source_published_at,vet_attempts,last_vet_error,extracted_ids,license_tier&id=eq.{encoded}&limit=1"
            );
            let rows: Vec<RawCandidateRow> = self.select_json("raw_candidates", &query).await?;
            Ok(rows.into_iter().next())
        })
    }

    fn list_audit_logs<'a>(
        &'a self,
        story_ids: &'a [String],
        raw_candidate_ids: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<AuditLogRow>, AdminApiError>> {
        Box::pin(async move {
            let mut clean_story_ids: Vec<String> = Vec::new();
            for id in story_ids {
                if !id.is_empty() && !clean_story_ids.contains(id) {
                    clean_story_ids.push(id.clone());
                }
            }
            let mut clean_cand_ids: Vec<String> = Vec::new();
            for id in raw_candidate_ids {
                if !id.is_empty() && !clean_cand_ids.contains(id) {
                    clean_cand_ids.push(id.clone());
                }
            }
            if clean_story_ids.is_empty() && clean_cand_ids.is_empty() {
                return Ok(Vec::new());
            }

            let s_in = clean_story_ids
                .iter()
                .map(|id| encode_uri_component(id))
                .collect::<Vec<_>>()
                .join(",");
            let c_in = clean_cand_ids
                .iter()
                .map(|id| encode_uri_component(id))
                .collect::<Vec<_>>()
                .join(",");

            let filter = match (!clean_story_ids.is_empty(), !clean_cand_ids.is_empty()) {
                (true, true) => format!("or=(story_id.in.({s_in}),raw_candidate_id.in.({c_in}))"),
                (true, false) => format!("story_id=in.({s_in})"),
                (false, _) => format!("raw_candidate_id=in.({c_in})"),
            };

            let query = format!("{filter}&order=created_at.desc");
            self.select_json("curation_audit_logs", &query).await
        })
    }

    fn list_published_for_edition<'a>(
        &'a self,
        edition_date: &'a str,
    ) -> BoxFuture<'a, Result<Vec<EditionPublishedRow>, AdminApiError>> {
        Box::pin(async move {
            let encoded = encode_uri_component(edition_date);
            let query = format!(
                "select=id,is_supportive_care,cancer_tag,retraction_status&status=eq.published&retraction_status=eq.clear&edition_date=eq.{encoded}"
            );
            self.select_json("stories", &query).await
        })
    }

    fn count_supportive_in_review<'a>(
        &'a self,
        exclude_story_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<usize, AdminApiError>> {
        Box::pin(async move {
            let query = "select=id&status=eq.in_review&retraction_status=eq.clear&or=(is_supportive_care.eq.true,cancer_tag.eq.Supportive%20Care)";
            let rows: Vec<IdOnlyRow> = self.select_json("stories", query).await?;
            let count = rows
                .iter()
                .filter(|r| {
                    let row_id = r.id.as_deref().unwrap_or("");
                    !row_id.is_empty() && Some(row_id) != exclude_story_id
                })
                .count();
            Ok(count)
        })
    }

    fn update_story<'a>(
        &'a self,
        story_id: &'a str,
        patch: Value,
        expected_updated_at: Option<&'a str>,
    ) -> BoxFuture<'a, Result<StoryRow, AdminApiError>> {
        Box::pin(async move {
            let encoded_id = encode_uri_component(story_id);
            let filter = match expected_updated_at {
                Some(ts) if !ts.is_empty() => {
                    let encoded_ts = encode_uri_component(ts);
                    format!("id=eq.{encoded_id}&updated_at=eq.{encoded_ts}")
                }
                _ => format!("id=eq.{encoded_id}"),
            };
            let rows: Vec<StoryRow> = self.patch_json("stories", &filter, &patch).await?;
            if let Some(first) = rows.into_iter().next() {
                Ok(first)
            } else if expected_updated_at.is_some() {
                Err(AdminApiError::conflict(
                    "conflict",
                    "Story was modified concurrently; refresh and retry.",
                ))
            } else {
                Err(AdminApiError::not_found(format!(
                    "Story {story_id} update returned no row."
                )))
            }
        })
    }

    fn transition_story<'a>(
        &'a self,
        params: TransitionStoryParams,
    ) -> BoxFuture<'a, Result<StoryRow, AdminApiError>> {
        Box::pin(async move {
            let rpc_body = json!({
                "p_story_id": params.story_id,
                "p_action": params.action,
                "p_actor_user_id": params.actor_user_id,
                "p_expected_updated_at": params.expected_updated_at,
                "p_edition_date": params.edition_date,
                "p_audit_note": params.audit_note,
                "p_explicit_retraction_resolution": params.explicit_retraction_resolution,
                "p_correction_note": params.correction_note,
                "p_retraction_outcome": params.retraction_outcome,
            });
            let serialized = serde_json::to_string(&rpc_body).map_err(|err| {
                AdminApiError::internal(
                    "serialize_error",
                    format!("Failed to serialize admin_transition_story payload: {err}"),
                )
            })?;

            let url = format!("{}/rest/v1/rpc/admin_transition_story", self.base_url());
            let req = self.attach_service_headers(OutboundHttpRequest::post(url, Some(serialized)));
            let res = self.transport.send(req).await.map_err(|err| {
                AdminApiError::service_unavailable(
                    "upstream_unavailable",
                    format!("admin_transition_story RPC network failure: {err}"),
                )
            })?;

            if !res.is_success() {
                let msg = extract_postgrest_error_message(&res.body, res.status);
                return Err(map_rpc_error(&msg, res.status));
            }

            let parsed: Value = serde_json::from_str(&res.body).map_err(|err| {
                AdminApiError::internal(
                    "rpc_decode_error",
                    format!("Failed to decode admin_transition_story RPC response: {err}"),
                )
            })?;

            let row_val = match parsed {
                Value::Array(mut arr) => {
                    if arr.is_empty() {
                        Value::Null
                    } else {
                        arr.swap_remove(0)
                    }
                }
                other => other,
            };

            if !row_val.is_object() {
                return Err(AdminApiError::internal(
                    "rpc_empty",
                    "admin_transition_story returned empty row.",
                ));
            }

            serde_json::from_value::<StoryRow>(row_val).map_err(|err| {
                AdminApiError::internal(
                    "rpc_decode_error",
                    format!("Invalid StoryRow returned by admin_transition_story: {err}"),
                )
            })
        })
    }

    fn dismiss_all_quarantined<'a>(
        &'a self,
        actor_user_id: &'a str,
        reviewed_at: &'a str,
    ) -> BoxFuture<'a, Result<DismissQuarantinedResult, AdminApiError>> {
        Box::pin(async move {
            let patch = json!({
                "status": "rejected_human",
                "reviewed_by": actor_user_id,
                "reviewed_at": reviewed_at,
            });
            let rows: Vec<IdOnlyRow> = self
                .patch_json("stories", "status=eq.quarantined_auto", &patch)
                .await?;
            let dismissed_count = rows.len();
            let story_ids = rows
                .into_iter()
                .filter_map(|r| r.id)
                .filter(|id| !id.is_empty())
                .collect();
            Ok(DismissQuarantinedResult {
                dismissed_count,
                story_ids,
            })
        })
    }

    fn requeue_vet_failed<'a>(
        &'a self,
        max_age_days: u32,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<RequeueVetFailedResult, AdminApiError>> {
        Box::pin(async move {
            let days = max_age_days.clamp(1, 90);
            let rpc_url = format!(
                "{}/rest/v1/rpc/requeue_vet_failed_candidates",
                self.base_url()
            );
            let rpc_body =
                serde_json::to_string(&json!({ "p_max_age_days": days })).map_err(|err| {
                    AdminApiError::internal(
                        "serialize_error",
                        format!("Failed to serialize requeue_vet_failed_candidates payload: {err}"),
                    )
                })?;

            let rpc_req =
                self.attach_service_headers(OutboundHttpRequest::post(rpc_url, Some(rpc_body)));
            let rpc_res = self.transport.send(rpc_req).await.map_err(|err| {
                AdminApiError::service_unavailable(
                    "upstream_unavailable",
                    format!("requeue_vet_failed_candidates RPC network failure: {err}"),
                )
            })?;

            if rpc_res.is_success() {
                let parsed: Value = serde_json::from_str(&rpc_res.body).unwrap_or(Value::Null);
                if let Some(count_u64) = parsed
                    .as_u64()
                    .or_else(|| parsed.as_i64().and_then(|i| u64::try_from(i.max(0)).ok()))
                {
                    return Ok(RequeueVetFailedResult {
                        requeued_count: usize::try_from(count_u64).unwrap_or(0),
                        candidate_ids: Vec::new(),
                    });
                }
                if let Some(arr) = parsed.as_array() {
                    let ids: Vec<String> = arr
                        .iter()
                        .filter_map(|item| item.get("id").and_then(Value::as_str))
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    return Ok(RequeueVetFailedResult {
                        requeued_count: arr.len(),
                        candidate_ids: ids,
                    });
                }
                if let Some(obj) = parsed.as_object() {
                    let count = obj
                        .get("requeuedCount")
                        .or_else(|| obj.get("requeued_count"))
                        .and_then(Value::as_u64)
                        .and_then(|u| usize::try_from(u).ok())
                        .unwrap_or(0);
                    let ids: Vec<String> = obj
                        .get("candidateIds")
                        .or_else(|| obj.get("candidate_ids"))
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    return Ok(RequeueVetFailedResult {
                        requeued_count: count,
                        candidate_ids: ids,
                    });
                }
                return Ok(RequeueVetFailedResult {
                    requeued_count: 0,
                    candidate_ids: Vec::new(),
                });
            }

            // Fallback when rpc/requeue_vet_failed_candidates returns 404 (e.g., pre-0008 or
            // direct PostgREST mock): execute the exact `0273c97` NULL `source_published_at`
            // fallback `PATCH /rest/v1/raw_candidates` update.
            if rpc_res.status != 404 {
                let msg = extract_postgrest_error_message(&rpc_res.body, rpc_res.status);
                return Err(map_rpc_error(&msg, rpc_res.status));
            }

            let filter = build_requeue_vet_failed_filter(days, now);
            let patch = json!({
                "ingest_status": "pending_vet",
                "status": "quarantined_auto",
                "vet_attempts": 0,
                "last_vet_error": Value::Null,
            });
            let rows: Vec<IdOnlyRow> = self.patch_json("raw_candidates", &filter, &patch).await?;
            let requeued_count = rows.len();
            let candidate_ids = rows
                .into_iter()
                .filter_map(|r| r.id)
                .filter(|id| !id.is_empty())
                .collect();
            Ok(RequeueVetFailedResult {
                requeued_count,
                candidate_ids,
            })
        })
    }

    fn insert_audit_log<'a>(&'a self, entry: Value) -> BoxFuture<'a, Result<(), AdminApiError>> {
        Box::pin(async move {
            let url = format!("{}/rest/v1/curation_audit_logs", self.base_url());
            let body = serde_json::to_string(&entry).map_err(|err| {
                AdminApiError::internal(
                    "serialize_error",
                    format!("Failed to serialize curation_audit_logs entry: {err}"),
                )
            })?;
            let req = self
                .attach_service_headers(OutboundHttpRequest::post(url, Some(body)))
                .with_header("Prefer", "return=minimal");
            let res = self.transport.send(req).await.map_err(|err| {
                AdminApiError::service_unavailable(
                    "upstream_unavailable",
                    format!("Failed to insert curation_audit_logs entry: {err}"),
                )
            })?;
            if !res.is_success() {
                let msg = extract_postgrest_error_message(&res.body, res.status);
                return Err(map_rpc_error(&msg, res.status));
            }
            Ok(())
        })
    }

    fn list_sources_health<'a>(
        &'a self,
        now: DateTime<Utc>,
    ) -> BoxFuture<'a, Result<Vec<SourceHealthItem>, AdminApiError>> {
        Box::pin(async move {
            let since_30d =
                (now - ChronoDuration::days(30)).to_rfc3339_opts(SecondsFormat::Millis, true);
            let since_7d_ms = (now - ChronoDuration::days(7)).timestamp_millis();

            let sources: Vec<Value> = self
                .select_json("sources", "select=*&order=name.asc")
                .await?;
            let cand_query = format!(
                "select=source_id,ingest_status,status,fetched_at,vet_attempts,last_vet_error&fetched_at=gte.{}&order=fetched_at.desc&limit=1000",
                encode_uri_component(&since_30d)
            );
            let candidates: Vec<Value> = self.select_json("raw_candidates", &cand_query).await?;

            let mut buckets: BTreeMap<String, SourceCandidateBucket> = BTreeMap::new();
            for cand in &candidates {
                let Some(obj) = cand.as_object() else {
                    continue;
                };
                let Some(sid) = obj
                    .get("source_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let bucket = buckets.entry(sid.to_owned()).or_default();
                bucket.count_30d += 1;

                if let Some(fetched_str) = obj
                    .get("fetched_at")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    if let Ok(dt) = DateTime::parse_from_rfc3339(fetched_str)
                        && dt.timestamp_millis() >= since_7d_ms
                    {
                        bucket.count_7d += 1;
                    }
                    if bucket
                        .last_fetched_at
                        .as_deref()
                        .is_none_or(|prev| fetched_str > prev)
                    {
                        bucket.last_fetched_at = Some(fetched_str.to_owned());
                    }
                }

                let ingest_status = obj
                    .get("ingest_status")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let editorial_status = obj.get("status").and_then(Value::as_str).unwrap_or("");
                let vet_attempts = obj.get("vet_attempts").and_then(Value::as_i64).unwrap_or(0);
                let is_vet_failed = ingest_status == "vet_failed"
                    || editorial_status == "vet_failed"
                    || (ingest_status == "vetted_fail" && vet_attempts >= 3);

                if ingest_status == "pending_vet" {
                    bucket.pending_vet += 1;
                } else if ingest_status == "vetted_pass" || ingest_status == "vetted" {
                    bucket.vetted_pass += 1;
                } else if is_vet_failed {
                    bucket.vet_failed += 1;
                } else if ingest_status == "vetted_fail" {
                    bucket.vetted_fail += 1;
                }

                let clean_err = obj
                    .get("last_vet_error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if clean_err.is_some() || is_vet_failed {
                    bucket.error_count += 1;
                }
                if let Some(err_text) = clean_err
                    && bucket.last_vet_error.is_none()
                {
                    bucket.last_vet_error = Some(err_text.to_owned());
                }
            }

            let mut items: Vec<SourceHealthItem> = Vec::with_capacity(sources.len());
            for src in &sources {
                let Some(obj) = src.as_object() else {
                    continue;
                };
                let id = obj
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let bucket = buckets.get(&id);

                let source_last_fetched = obj
                    .get("last_fetched_at")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let cand_last_fetched = bucket.and_then(|b| b.last_fetched_at.as_deref());
                let best_fetched = match (cand_last_fetched, source_last_fetched) {
                    (Some(a), Some(b)) => Some(if a > b { a } else { b }.to_owned()),
                    (Some(a), None) => Some(a.to_owned()),
                    (None, Some(b)) => Some(b.to_owned()),
                    (None, None) => None,
                };

                let is_active = obj
                    .get("active")
                    .and_then(Value::as_bool)
                    .or_else(|| obj.get("is_active").and_then(Value::as_bool))
                    .unwrap_or(true);

                let url = obj
                    .get("feed_url")
                    .and_then(Value::as_str)
                    .or_else(|| obj.get("url").and_then(Value::as_str))
                    .map(str::to_owned);

                let last_attempted_at = obj
                    .get("last_attempted_at")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let last_fetch_status = obj
                    .get("last_fetch_status")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let last_fetch_error = obj
                    .get("last_fetch_error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let consecutive_failures = obj
                    .get("consecutive_failures")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .max(0);

                items.push(SourceHealthItem {
                    id,
                    name: obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Unnamed source")
                        .to_owned(),
                    source_kind: obj
                        .get("source_kind")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                        .to_owned(),
                    jurisdiction: obj
                        .get("jurisdiction")
                        .and_then(Value::as_str)
                        .unwrap_or("GLOBAL_TRIAL")
                        .to_owned(),
                    requires_primary_doi: obj
                        .get("requires_primary_doi")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    is_active,
                    url,
                    recent_candidates_7d: bucket.map_or(0, |b| b.count_7d),
                    recent_candidates_30d: bucket.map_or(0, |b| b.count_30d),
                    pending_vet_count: bucket.map_or(0, |b| b.pending_vet),
                    vetted_pass_count: bucket.map_or(0, |b| b.vetted_pass),
                    vetted_fail_count: bucket.map_or(0, |b| b.vetted_fail),
                    vet_failed_count: bucket.map_or(0, |b| b.vet_failed),
                    error_count: bucket.map_or(0, |b| b.error_count),
                    last_fetched_at: best_fetched,
                    last_attempted_at,
                    last_fetch_status,
                    last_fetch_error,
                    consecutive_failures,
                    last_vet_error: bucket.and_then(|b| b.last_vet_error.clone()),
                });
            }

            items.sort_by(|a, b| {
                let a_failing = a.is_active
                    && (a.consecutive_failures > 0
                        || a.last_fetch_status.as_deref() == Some("error"));
                let b_failing = b.is_active
                    && (b.consecutive_failures > 0
                        || b.last_fetch_status.as_deref() == Some("error"));
                if a_failing != b_failing {
                    return if a_failing {
                        core::cmp::Ordering::Less
                    } else {
                        core::cmp::Ordering::Greater
                    };
                }
                if a_failing && b_failing && a.consecutive_failures != b.consecutive_failures {
                    return b.consecutive_failures.cmp(&a.consecutive_failures);
                }
                if a.is_active != b.is_active {
                    return if a.is_active {
                        core::cmp::Ordering::Less
                    } else {
                        core::cmp::Ordering::Greater
                    };
                }
                a.name.cmp(&b.name)
            });

            Ok(items)
        })
    }
}
