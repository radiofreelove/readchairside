//! Pure target-independent `/api/admin/*` HTTP router, zero-trust auth/MFA/allowlist pipeline,
//! `chairside-validator` clinical grounding & deterministic scoring orchestrator, and atomic
//! RPC lifecycle transitions (`admin-stories/index.ts` `0273c97+` port).

use std::collections::BTreeMap;

use chairside_types::{
    ApprovalPathway, CANONICAL_PUBLIC_ORIGIN, CancerTag, DEFAULT_FIELD_LIMITS,
    DeterministicEvaluationInput, EditorialScores, EditorialSubscores, EvidenceStage,
    GroundingContext, Jurisdiction, ScienceEditorOutput, StoryDraftInput,
};
use chairside_validator::{
    MAX_PROMPT_RAW_TEXT_CHARS, clip_raw_text_for_prompt, evaluate_candidate_deterministically,
    is_valid_https_url, strip_prompt_truncation_marker, validate_correction_note, validate_draft,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

use crate::ADMIN_STORIES_PATH;
use crate::auth::{
    AdminAuthStatus, AuthUser, build_auth_status, decode_jwt_payload, evaluate_cors_and_csrf,
    extract_bearer_token, is_jwt_expired, mfa_aal2_required_error, verify_user_email_confirmed,
};
use crate::error::AdminApiError;
use crate::http::{
    AdminHttpRequest, AdminHttpResponse, HttpMethod, HttpTransport, MAX_ADMIN_REQUEST_BODY_BYTES,
};
use crate::models::{
    AdminAction, AdminActionBody, AdminStoryEdits, AuditLogRow, PatchField, RawCandidateRow,
    StoryRow, TransitionStoryParams, check_edition_capacity, normalize_optional_date,
    normalize_optional_timestamp, normalize_status_filter, parse_pagination,
    serialize_story_for_admin, timestamps_match,
};
use crate::supabase::{AdminBackend, SupabaseAdminConfig, SupabaseHttpsBackend};

/// Per-request runtime options passed from `worker::Env` on `wasm32` or test harnesses on `x86_64`.
#[derive(Debug, Clone)]
pub struct AdminRuntimeOptions {
    /// Comma-separated allowed origins (`ADMIN_ALLOWED_ORIGIN`). `None` means no cross-origin
    /// `Origin` header is permitted (`worker::Env` defaults unset to `https://readchairside.com`).
    pub allowed_origin: Option<String>,
    /// Enforces TOTP `aal2` on every write action even before first factor enrollment (`ADMIN_REQUIRE_MFA != "false"`).
    pub require_mfa: bool,
    /// Current wall-clock UTC timestamp (`js_sys::Date::now()` on Wasm, injectable in tests).
    pub now: DateTime<Utc>,
}

impl Default for AdminRuntimeOptions {
    fn default() -> Self {
        Self {
            allowed_origin: Some(String::from(CANONICAL_PUBLIC_ORIGIN)),
            require_mfa: true,
            now: DateTime::<Utc>::from_timestamp(1_796_731_200, 0).unwrap_or_default(),
        }
    }
}

fn is_stories_route(path: &str) -> bool {
    matches!(
        path,
        ADMIN_STORIES_PATH | "/api/admin/stories/" | "/admin-stories" | "/admin-stories/"
    )
}

/// Convenience entrypoint executing a full `/api/admin/*` request over any [`HttpTransport`]
/// using stateless GoTrue and PostgREST HTTPS calls.
pub async fn handle_request_with_transport(
    req: &AdminHttpRequest,
    config: Result<SupabaseAdminConfig, AdminApiError>,
    transport: &dyn HttpTransport,
    options: &AdminRuntimeOptions,
) -> AdminHttpResponse {
    let cors = evaluate_cors_and_csrf(req, options.allowed_origin.as_deref());
    if req.method == HttpMethod::Options {
        return AdminHttpResponse::no_content(&cors.headers);
    }
    if cors.csrf_blocked {
        let err =
            AdminApiError::forbidden("origin_not_allowed", "Forbidden: Origin is not allowed.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    let parsed_url = match req.parsed_url() {
        Ok(u) => u,
        Err(msg) => {
            let err = AdminApiError::bad_request("invalid_url", msg);
            return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
        }
    };
    if !is_stories_route(parsed_url.path()) {
        let err = AdminApiError::not_found("Not found.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    if !matches!(
        req.method,
        HttpMethod::Get | HttpMethod::Post | HttpMethod::Patch
    ) {
        let mut headers = cors.headers;
        headers.push((
            String::from("Allow"),
            String::from("GET, POST, PATCH, OPTIONS"),
        ));
        let err =
            AdminApiError::method_not_allowed("Method not allowed. GET, POST, or PATCH required.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &headers);
    }

    if req
        .body
        .as_ref()
        .is_some_and(|b| b.len() > MAX_ADMIN_REQUEST_BODY_BYTES)
    {
        let err = AdminApiError::new(
            413,
            "payload_too_large",
            "Request body exceeds maximum permitted size.",
        );
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    // Verify Bearer header presence before touching upstream config (matching admin-stories/index.ts).
    if extract_bearer_token(req.header("authorization")).is_none() {
        let err = AdminApiError::unauthorized(
            "missing_bearer_token",
            "Unauthorized: Bearer JWT required.",
        );
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    let valid_cfg = match config {
        Ok(cfg) => cfg,
        Err(cfg_err) => {
            return AdminHttpResponse::json(
                cfg_err.status,
                &cfg_err.to_json_value(),
                &cors.headers,
            );
        }
    };

    let backend = SupabaseHttpsBackend::new(valid_cfg, transport);
    handle_admin_http_request(req, &backend, options).await
}

/// Core target-independent HTTP handler parameterized over [`AdminBackend`].
pub async fn handle_admin_http_request(
    req: &AdminHttpRequest,
    backend: &dyn AdminBackend,
    options: &AdminRuntimeOptions,
) -> AdminHttpResponse {
    let cors = evaluate_cors_and_csrf(req, options.allowed_origin.as_deref());

    if req.method == HttpMethod::Options {
        return AdminHttpResponse::no_content(&cors.headers);
    }

    if cors.csrf_blocked {
        let err =
            AdminApiError::forbidden("origin_not_allowed", "Forbidden: Origin is not allowed.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    let parsed_url = match req.parsed_url() {
        Ok(u) => u,
        Err(msg) => {
            let err = AdminApiError::bad_request("invalid_url", msg);
            return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
        }
    };

    if !is_stories_route(parsed_url.path()) {
        let err = AdminApiError::not_found("Not found.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    if !matches!(
        req.method,
        HttpMethod::Get | HttpMethod::Post | HttpMethod::Patch
    ) {
        let mut headers = cors.headers;
        headers.push((
            String::from("Allow"),
            String::from("GET, POST, PATCH, OPTIONS"),
        ));
        let err =
            AdminApiError::method_not_allowed("Method not allowed. GET, POST, or PATCH required.");
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &headers);
    }

    if req
        .body
        .as_ref()
        .is_some_and(|b| b.len() > MAX_ADMIN_REQUEST_BODY_BYTES)
    {
        let err = AdminApiError::new(
            413,
            "payload_too_large",
            "Request body exceeds maximum permitted size.",
        );
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    let Some(jwt) = extract_bearer_token(req.header("authorization")) else {
        let err = AdminApiError::unauthorized(
            "missing_bearer_token",
            "Unauthorized: Bearer JWT required.",
        );
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    };

    if let Some(claims) = decode_jwt_payload(&jwt)
        && is_jwt_expired(&claims, options.now)
    {
        let err = AdminApiError::unauthorized(
            "token_expired",
            "Unauthorized: invalid or expired Supabase Auth token.",
        );
        return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
    }

    let user = match backend.verify_jwt_user(&jwt).await {
        Ok(u) => u,
        Err(err) => {
            return AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers);
        }
    };

    if let Err(email_err) = verify_user_email_confirmed(&user) {
        return AdminHttpResponse::json(
            email_err.status,
            &email_err.to_json_value(),
            &cors.headers,
        );
    }

    if let Err(allowlist_err) = backend.verify_allowlist(&user).await {
        return AdminHttpResponse::json(
            allowlist_err.status,
            &allowlist_err.to_json_value(),
            &cors.headers,
        );
    }

    let auth_status = build_auth_status(&user, &jwt, options.require_mfa);

    let (action, body) = match parse_method_action_and_body(req, &parsed_url, &auth_status) {
        Ok(pair) => pair,
        Err((err, include_allow_header)) => {
            let mut headers = cors.headers;
            if include_allow_header {
                headers.push((
                    String::from("Allow"),
                    String::from("GET, POST, PATCH, OPTIONS"),
                ));
            }
            return AdminHttpResponse::json(err.status, &err.to_json_value(), &headers);
        }
    };

    match handle_admin_action(
        action,
        &body,
        &user,
        Some(&auth_status),
        backend,
        options.now,
    )
    .await
    {
        Ok((status, payload)) => AdminHttpResponse::json(status, &payload, &cors.headers),
        Err(err) => AdminHttpResponse::json(err.status, &err.to_json_value(), &cors.headers),
    }
}

fn parse_method_action_and_body(
    req: &AdminHttpRequest,
    parsed_url: &url::Url,
    auth_status: &AdminAuthStatus,
) -> Result<(AdminAction, AdminActionBody), (AdminApiError, bool)> {
    if req.method == HttpMethod::Get {
        let mut query_map: BTreeMap<String, String> = BTreeMap::new();
        for (k, v) in parsed_url.query_pairs() {
            query_map.insert(k.into_owned(), v.into_owned());
        }
        let view = query_map.get("view").map(|s| s.trim()).unwrap_or("");
        if view == "auth_status" {
            return Ok((AdminAction::AuthStatus, AdminActionBody::default()));
        }
        if view == "sources_health" {
            return Ok((AdminAction::SourcesHealth, AdminActionBody::default()));
        }

        let edition_date = match query_map
            .get("editionDate")
            .or_else(|| query_map.get("edition_date"))
        {
            Some(ed) => PatchField::Value(Value::String(ed.clone())),
            None => PatchField::Absent,
        };

        let body = AdminActionBody {
            action: Some(String::from("list")),
            status: Some(
                query_map
                    .get("status")
                    .cloned()
                    .unwrap_or_else(|| String::from("pending_review")),
            ),
            edition_date,
            limit: query_map.get("limit").cloned().map(Value::String),
            offset: query_map.get("offset").cloned().map(Value::String),
            ..AdminActionBody::default()
        };
        return Ok((AdminAction::List, body));
    }

    let raw_text = req.body.as_deref().map(str::trim).unwrap_or("");
    let parsed_body = match AdminActionBody::parse_from_raw_json(raw_text) {
        Ok(b) if !raw_text.is_empty() && raw_text.starts_with('{') => b,
        _ => {
            if req.method == HttpMethod::Patch && !auth_status.can_write {
                return Err((mfa_aal2_required_error(auth_status), false));
            }
            return Err((
                AdminApiError::bad_request(
                    "invalid_json",
                    "Request body with valid JSON is required.",
                ),
                false,
            ));
        }
    };

    let raw_action_opt = parsed_body
        .action
        .as_deref()
        .or_else(|| {
            parsed_body
                .payload
                .as_ref()
                .and_then(|p| p.action.as_deref())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if req.method == HttpMethod::Patch {
        let patch_action_str = raw_action_opt.unwrap_or("edit");
        if matches!(patch_action_str, "list" | "auth_status" | "sources_health") {
            return Err((
                AdminApiError::method_not_allowed("PATCH cannot be used for read-only actions."),
                true,
            ));
        }
        if matches!(
            patch_action_str,
            "dismiss_all_quarantined" | "requeue_vet_failed"
        ) {
            return Err((
                AdminApiError::method_not_allowed(format!("POST required for {patch_action_str}.")),
                true,
            ));
        }
        if !auth_status.can_write {
            return Err((mfa_aal2_required_error(auth_status), false));
        }
        let Some(action) = AdminAction::parse(patch_action_str) else {
            return Err((
                AdminApiError::bad_request(
                    "unknown_action",
                    format!("Unknown admin action: {patch_action_str}"),
                ),
                false,
            ));
        };
        return Ok((action, parsed_body));
    }

    // POST
    let Some(post_action_str) = raw_action_opt else {
        return Err((
            AdminApiError::bad_request(
                "missing_action",
                "Request body with valid action is required.",
            ),
            false,
        ));
    };

    let is_read_only_name = matches!(post_action_str, "list" | "auth_status" | "sources_health");
    if !is_read_only_name && !auth_status.can_write {
        return Err((mfa_aal2_required_error(auth_status), false));
    }

    let Some(action) = AdminAction::parse(post_action_str) else {
        return Err((
            AdminApiError::bad_request(
                "unknown_action",
                format!("Unknown admin action: {post_action_str}"),
            ),
            false,
        ));
    };

    if !action.is_read_only() && !auth_status.can_write {
        return Err((mfa_aal2_required_error(auth_status), false));
    }

    Ok((action, parsed_body))
}

/// Executes a parsed [`AdminAction`] against [`AdminBackend`].
#[allow(clippy::too_many_lines)]
pub async fn handle_admin_action(
    action: AdminAction,
    body: &AdminActionBody,
    user: &AuthUser,
    auth_status: Option<&AdminAuthStatus>,
    backend: &dyn AdminBackend,
    now: DateTime<Utc>,
) -> Result<(u16, Value), AdminApiError> {
    let today_edition = now.format("%Y-%m-%d").to_string();
    let now_iso = now.to_rfc3339_opts(SecondsFormat::Millis, true);

    if action == AdminAction::AuthStatus {
        return Ok((
            200,
            json!({
                "auth_status": auth_status,
                "fieldLimits": DEFAULT_FIELD_LIMITS,
            }),
        ));
    }

    if action == AdminAction::SourcesHealth {
        let sources = backend.list_sources_health(now).await?;
        return Ok((
            200,
            json!({
                "sources": sources,
                "auth_status": auth_status,
            }),
        ));
    }

    if action == AdminAction::List {
        let raw_status = body.status.as_deref();
        let Some(status_filter) = normalize_status_filter(raw_status) else {
            return Err(AdminApiError::bad_request(
                "invalid_status",
                format!(
                    "Unsupported status filter: {}",
                    raw_status.unwrap_or("<empty>")
                ),
            ));
        };

        let (limit, offset) = parse_pagination(body.limit.as_ref(), body.offset.as_ref())
            .map_err(|msg| AdminApiError::bad_request("invalid_pagination", msg))?;

        let edition_date = match &body.edition_date {
            PatchField::Absent => today_edition.clone(),
            PatchField::Null => {
                return Err(AdminApiError::bad_request(
                    "invalid_edition_date",
                    "editionDate must be formatted YYYY-MM-DD.",
                ));
            }
            PatchField::Value(val) => match normalize_optional_date(Some(val)) {
                Ok(Some(date_str)) => date_str,
                Ok(None) => {
                    return Err(AdminApiError::bad_request(
                        "invalid_edition_date",
                        "editionDate must be formatted YYYY-MM-DD.",
                    ));
                }
                Err(msg) => return Err(AdminApiError::bad_request("invalid_edition_date", msg)),
            },
        };

        let list_result = backend
            .list_stories(status_filter.postgrest_filter, limit, offset)
            .await?;

        let story_ids: Vec<String> = list_result.stories.iter().map(|s| s.id.clone()).collect();
        let raw_candidate_ids: Vec<String> = list_result
            .stories
            .iter()
            .filter_map(|s| s.raw_candidate_id.clone())
            .filter(|id| !id.is_empty())
            .collect();

        let audits = backend
            .list_audit_logs(&story_ids, &raw_candidate_ids)
            .await?;

        let mut latest_ai_by_story_id: BTreeMap<String, AuditLogRow> = BTreeMap::new();
        let mut latest_ai_by_candidate_id: BTreeMap<String, AuditLogRow> = BTreeMap::new();
        let mut transitions_by_story_id: BTreeMap<String, Vec<AuditLogRow>> = BTreeMap::new();

        for log in audits {
            if log.event_type.as_deref() == Some("editorial_transition") {
                if let Some(ref sid) = log.story_id
                    && !sid.is_empty()
                {
                    transitions_by_story_id
                        .entry(sid.clone())
                        .or_default()
                        .push(log);
                }
                continue;
            }

            if let Some(ref sid) = log.story_id
                && !sid.is_empty()
                && !latest_ai_by_story_id.contains_key(sid)
            {
                latest_ai_by_story_id.insert(sid.clone(), log.clone());
            }
            if let Some(ref cid) = log.raw_candidate_id
                && !cid.is_empty()
                && !latest_ai_by_candidate_id.contains_key(cid)
            {
                latest_ai_by_candidate_id.insert(cid.clone(), log);
            }
        }

        let mut enriched: Vec<Value> = Vec::with_capacity(list_result.stories.len());
        for story in &list_result.stories {
            let raw_candidate = resolve_raw_candidate(backend, story).await?;
            let ai_audit = latest_ai_by_story_id.get(&story.id).or_else(|| {
                story
                    .raw_candidate_id
                    .as_ref()
                    .and_then(|cid| latest_ai_by_candidate_id.get(cid))
            });
            let story_transitions = transitions_by_story_id
                .get(&story.id)
                .map_or(&[][..], Vec::as_slice);

            enriched.push(serialize_story_for_admin(
                story,
                ai_audit,
                raw_candidate.as_ref(),
                story_transitions,
            ));
        }

        if status_filter.canonical == "pending_review" {
            enriched.sort_by(|a, b| {
                let score_a = a.get("composite_score").and_then(Value::as_i64);
                let score_b = b.get("composite_score").and_then(Value::as_i64);
                match (score_a, score_b) {
                    (Some(sa), Some(sb)) if sb != sa => return sb.cmp(&sa),
                    (Some(_), None) => return core::cmp::Ordering::Less,
                    (None, Some(_)) => return core::cmp::Ordering::Greater,
                    _ => {}
                }
                let created_a = a.get("created_at").and_then(Value::as_str).unwrap_or("");
                let created_b = b.get("created_at").and_then(Value::as_str).unwrap_or("");
                created_b.cmp(created_a)
            });
        }

        let published_today = backend.list_published_for_edition(&edition_date).await?;
        let supportive_in_review_count = backend.count_supportive_in_review(None).await?;
        let capacity = check_edition_capacity(
            &edition_date,
            "",
            false,
            &published_today,
            supportive_in_review_count,
        );

        return Ok((
            200,
            json!({
                "status": status_filter.canonical,
                "stories": enriched,
                "pagination": {
                    "limit": limit,
                    "offset": offset,
                    "returned": enriched.len(),
                    "hasMore": list_result.has_more,
                },
                "editionQuota": capacity.quota,
                "auth_status": auth_status,
                "fieldLimits": DEFAULT_FIELD_LIMITS,
            }),
        ));
    }

    // All remaining actions mutate state: re-verify MFA write gate even when called directly.
    if let Some(status) = auth_status
        && !status.can_write
    {
        return Err(mfa_aal2_required_error(status));
    }

    if action == AdminAction::DismissAllQuarantined {
        let audit_note = body.resolved_audit_note();
        let dismissed = backend.dismiss_all_quarantined(&user.id, &now_iso).await?;
        let single_story_id = if dismissed.story_ids.len() == 1 {
            dismissed.story_ids.first().cloned()
        } else {
            None
        };
        let effective_note = audit_note.clone().unwrap_or_else(|| {
            format!(
                "Bulk rejected {} auto-quarantined stories.",
                dismissed.dismissed_count
            )
        });
        backend
            .insert_audit_log(json!({
                "raw_candidate_id": Value::Null,
                "story_id": single_story_id,
                "evidence_stage_score": 0,
                "human_relevance_score": 0,
                "readability_score": 0,
                "constructive_hope_score": 0,
                "hard_fail_triggered": false,
                "hard_fail_reasons": [],
                "validator_warnings": [],
                "raw_llm_json": {
                    "action": "dismiss_all_quarantined",
                    "actor_user_id": user.id,
                    "dismissed_count": dismissed.dismissed_count,
                    "dismissed_story_ids": dismissed.story_ids,
                    "audit_note": audit_note,
                },
                "event_type": "editorial_transition",
                "editorial_action": "dismiss_all_quarantined",
                "actor_user_id": user.id,
                "audit_note": effective_note,
                "previous_status": "quarantined_auto",
                "new_status": "rejected_human",
            }))
            .await?;

        return Ok((200, json!({ "dismissedCount": dismissed.dismissed_count })));
    }

    if action == AdminAction::RequeueVetFailed {
        let max_age_days = body.resolved_max_age_days();
        let audit_note = body.resolved_audit_note();
        let requeued = backend.requeue_vet_failed(max_age_days, now).await?;
        let single_cand_id = if requeued.candidate_ids.len() == 1 {
            requeued.candidate_ids.first().cloned()
        } else {
            None
        };
        let effective_note = audit_note.clone().unwrap_or_else(|| {
            format!(
                "Requeued {} vet_failed candidate(s) within {max_age_days}d.",
                requeued.requeued_count
            )
        });
        backend
            .insert_audit_log(json!({
                "raw_candidate_id": single_cand_id,
                "story_id": Value::Null,
                "evidence_stage_score": 0,
                "human_relevance_score": 0,
                "readability_score": 0,
                "constructive_hope_score": 0,
                "hard_fail_triggered": false,
                "hard_fail_reasons": [],
                "validator_warnings": [],
                "raw_llm_json": {
                    "action": "requeue_vet_failed",
                    "actor_user_id": user.id,
                    "requeued_count": requeued.requeued_count,
                    "candidate_ids": requeued.candidate_ids,
                    "max_age_days": max_age_days,
                    "audit_note": audit_note,
                },
                "event_type": "editorial_transition",
                "editorial_action": "requeue_vet_failed",
                "actor_user_id": user.id,
                "audit_note": effective_note,
                "previous_status": "quarantined_auto",
                "new_status": "quarantined_auto",
            }))
            .await?;

        return Ok((
            200,
            json!({
                "ok": true,
                "requeuedCount": requeued.requeued_count,
                "candidateIds": requeued.candidate_ids,
            }),
        ));
    }

    let Some(story_id) = body
        .story_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err(AdminApiError::bad_request(
            "story_id_required",
            "storyId is required.",
        ));
    };

    let Some(story) = backend.get_story_by_id(story_id).await? else {
        return Err(AdminApiError::not_found("Story not found."));
    };

    let expected_updated_at = body.resolved_expected_updated_at();
    let require_concurrency_token = auth_status.is_some() || story.updated_at.is_some();
    if require_concurrency_token && expected_updated_at.is_none() {
        return Err(AdminApiError::bad_request(
            "expected_updated_at_required",
            "expected_updated_at is required for optimistic concurrency.",
        ));
    }

    if let Some(ref exp_ts) = expected_updated_at
        && !timestamps_match(exp_ts, story.updated_at.as_deref())
    {
        return Err(AdminApiError::conflict(
            "conflict",
            "Story was modified concurrently; refresh and retry.",
        )
        .with_detail("current_updated_at", json!(story.updated_at)));
    }

    let effective_updated_at = expected_updated_at
        .clone()
        .or_else(|| story.updated_at.clone())
        .unwrap_or_else(|| now_iso.clone());
    let audit_note = body.resolved_audit_note();
    let explicit_resolution = body.resolved_explicit_retraction_resolution();

    if let Some(ref edits) = body.edits {
        if let Some(ref edit_ret) = edits.retraction_status
            && (story.retraction_status == "flagged" || edit_ret != &story.retraction_status)
        {
            return Err(AdminApiError::conflict(
                "retraction_status_protected",
                "retraction_status cannot be reset via edits. Use confirm_retraction or clear_retraction_flag with an audit note.",
            ));
        }
        if let Some(ref edit_status) = edits.status
            && edit_status != &story.status
        {
            return Err(AdminApiError::conflict(
                "status_transition_protected",
                "Story status cannot be mutated directly via edits; use an explicit editorial transition action.",
            ));
        }
    }

    if matches!(
        action,
        AdminAction::Reject | AdminAction::Archive | AdminAction::RescueQuarantine
    ) {
        let mut current_updated_at = story
            .updated_at
            .clone()
            .unwrap_or_else(|| effective_updated_at.clone());
        let mut warnings: Vec<String> = Vec::new();

        if action == AdminAction::RescueQuarantine {
            if story.status != "quarantined_auto" {
                return Err(AdminApiError::conflict(
                    "invalid_transition",
                    format!(
                        "rescue_quarantine requires status 'quarantined_auto', got '{}'.",
                        story.status
                    ),
                ));
            }
            let prepared = validate_and_score_story_patch(backend, &story, body, false).await?;
            warnings = prepared.warnings.clone();
            if body
                .edits
                .as_ref()
                .is_some_and(AdminStoryEdits::has_any_field)
            {
                let mut patch = prepared.patch;
                if let Some(obj) = patch.as_object_mut() {
                    obj.insert(String::from("reviewed_by"), json!(user.id));
                    obj.insert(String::from("reviewed_at"), json!(now_iso));
                }
                let expected_ref = expected_updated_at
                    .as_deref()
                    .or(story.updated_at.as_deref());
                let saved = backend.update_story(&story.id, patch, expected_ref).await?;
                if let Some(ref refreshed_ts) = saved.updated_at {
                    current_updated_at = refreshed_ts.clone();
                }
                record_editorial_audit(
                    backend,
                    &story,
                    &saved,
                    prepared.ai_audit.as_ref(),
                    Some(&prepared.scores),
                    AuditTransitionMeta {
                        action: "edit",
                        actor_user_id: &user.id,
                        audit_note: Some(
                            audit_note
                                .as_deref()
                                .unwrap_or("Edited while rescuing from auto-quarantine"),
                        ),
                        warnings: &warnings,
                        expected_updated_at: story
                            .updated_at
                            .as_deref()
                            .unwrap_or(&effective_updated_at),
                    },
                )
                .await?;
            }
        }

        let updated = backend
            .transition_story(TransitionStoryParams {
                story_id: story.id.clone(),
                action: String::from(action.as_str()),
                actor_user_id: user.id.clone(),
                expected_updated_at: current_updated_at,
                edition_date: None,
                audit_note,
                explicit_retraction_resolution: false,
                correction_note: None,
                retraction_outcome: String::from("retracted"),
            })
            .await?;

        return Ok((
            200,
            json!({
                "story": updated,
                "warnings": warnings,
            }),
        ));
    }

    if action == AdminAction::ConfirmRetraction {
        let raw_outcome = body
            .retraction_outcome_camel
            .as_deref()
            .or(body.retraction_outcome.as_deref())
            .unwrap_or("retracted")
            .trim();
        if raw_outcome != "retracted" && raw_outcome != "withdrawn" {
            return Err(AdminApiError::new(
                422,
                "validation_error",
                "retractionOutcome must be 'retracted' or 'withdrawn'.",
            ));
        }

        let corr_opt = resolve_correction_note_field(body);
        let trimmed_corr = match corr_opt {
            PatchField::Value(val) => val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            PatchField::Absent | PatchField::Null => None,
        };

        let note_to_use = audit_note
            .clone()
            .or_else(|| trimmed_corr.clone())
            .unwrap_or_default();
        if note_to_use.is_empty() {
            return Err(AdminApiError::new(
                422,
                "validation_error",
                "confirm_retraction requires a non-empty auditNote or correctionNote.",
            ));
        }

        if let Some(ref corr_text) = trimmed_corr {
            let note_errors = validate_correction_note(corr_text);
            if !note_errors.is_empty() {
                return Err(AdminApiError::validation(
                    "validation_error",
                    "Correction note failed editorial validation.",
                    note_errors,
                    Vec::new(),
                ));
            }
        }

        let updated = backend
            .transition_story(TransitionStoryParams {
                story_id: story.id.clone(),
                action: String::from("confirm_retraction"),
                actor_user_id: user.id.clone(),
                expected_updated_at: story.updated_at.unwrap_or(effective_updated_at),
                edition_date: None,
                audit_note: Some(audit_note.unwrap_or_else(|| note_to_use.clone())),
                explicit_retraction_resolution: false,
                correction_note: Some(trimmed_corr.unwrap_or(note_to_use)),
                retraction_outcome: raw_outcome.to_owned(),
            })
            .await?;

        return Ok((200, json!({ "story": updated })));
    }

    if action == AdminAction::ClearRetractionFlag {
        if story.retraction_status != "flagged" {
            return Err(AdminApiError::conflict(
                "invalid_transition",
                format!(
                    "clear_retraction_flag requires retraction_status 'flagged', got '{}'.",
                    story.retraction_status
                ),
            ));
        }
        let Some(clean_audit_note) = audit_note else {
            return Err(AdminApiError::new(
                422,
                "validation_error",
                "clear_retraction_flag requires a non-empty auditNote.",
            ));
        };

        let corr_opt = resolve_correction_note_field(body);
        let trimmed_corr = match corr_opt {
            PatchField::Value(val) => val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            PatchField::Absent | PatchField::Null => None,
        };

        if let Some(ref corr_text) = trimmed_corr {
            let note_errors = validate_correction_note(corr_text);
            if !note_errors.is_empty() {
                return Err(AdminApiError::validation(
                    "validation_error",
                    "Correction note failed editorial validation.",
                    note_errors,
                    Vec::new(),
                ));
            }
        }

        let updated = backend
            .transition_story(TransitionStoryParams {
                story_id: story.id.clone(),
                action: String::from("clear_retraction_flag"),
                actor_user_id: user.id.clone(),
                expected_updated_at: story.updated_at.unwrap_or(effective_updated_at),
                edition_date: None,
                audit_note: Some(clean_audit_note),
                explicit_retraction_resolution: false,
                correction_note: trimmed_corr,
                retraction_outcome: String::from("retracted"),
            })
            .await?;

        return Ok((200, json!({ "story": updated })));
    }

    if matches!(
        action,
        AdminAction::Edit | AdminAction::SaveEdits | AdminAction::AddCorrection
    ) {
        let require_correction = action == AdminAction::AddCorrection;
        let prepared =
            validate_and_score_story_patch(backend, &story, body, require_correction).await?;
        let mut patch = prepared.patch;
        if let Some(obj) = patch.as_object_mut() {
            obj.insert(String::from("reviewed_by"), json!(user.id));
            obj.insert(String::from("reviewed_at"), json!(now_iso));
        }

        let expected_ref = expected_updated_at
            .as_deref()
            .or(story.updated_at.as_deref());
        let updated = backend.update_story(&story.id, patch, expected_ref).await?;

        let fallback_note = if action == AdminAction::AddCorrection {
            prepared.normalized_note.as_deref()
        } else {
            None
        };
        record_editorial_audit(
            backend,
            &story,
            &updated,
            prepared.ai_audit.as_ref(),
            Some(&prepared.scores),
            AuditTransitionMeta {
                action: if action == AdminAction::AddCorrection {
                    "add_correction"
                } else {
                    "edit"
                },
                actor_user_id: &user.id,
                audit_note: audit_note.as_deref().or(fallback_note),
                warnings: &prepared.warnings,
                expected_updated_at: story.updated_at.as_deref().unwrap_or(&effective_updated_at),
            },
        )
        .await?;

        return Ok((
            200,
            json!({
                "story": updated,
                "warnings": prepared.warnings,
                "scores": {
                    "evidence_stage": prepared.scores.evidence_stage_score,
                    "human_relevance": prepared.scores.human_relevance_score,
                    "readability": prepared.scores.readability_score,
                    "constructive_hope": prepared.scores.constructive_hope_score,
                },
                "composite_score": prepared.scores.composite_score,
                "code_scores": prepared.scores.code_scores,
                "model_self_scores": prepared.scores.model_self_scores,
                "deterministic_audit_note": prepared.scores.deterministic_audit_note,
                "reasoning": prepared.scores.formatted_rationale,
            }),
        ));
    }

    if matches!(action, AdminAction::Approve | AdminAction::EditAndApprove) {
        if story.status != "in_review" && story.status != "published" {
            return Err(AdminApiError::conflict(
                "invalid_transition",
                format!(
                    "Cannot approve story from status '{}'; auto-quarantined stories must be rescued to in_review first.",
                    story.status
                ),
            ));
        }

        if story.retraction_status == "retracted" || story.retraction_status == "withdrawn" {
            return Err(AdminApiError::conflict(
                "invalid_transition",
                format!(
                    "Cannot approve story with retraction_status '{}'.",
                    story.retraction_status
                ),
            ));
        }

        if story.retraction_status == "flagged" && (!explicit_resolution || audit_note.is_none()) {
            return Err(AdminApiError::conflict(
                "retraction_flagged",
                "Story has retraction_status 'flagged'. Explicit resolution (explicitRetractionResolution=true) and non-empty auditNote are required before approving.",
            ));
        }

        let edition_date = resolve_target_edition_date(body, &story, &today_edition)?;
        let prepared = validate_and_score_story_patch(backend, &story, body, false).await?;

        let published_today = backend.list_published_for_edition(&edition_date).await?;
        let supportive_in_review_count = backend
            .count_supportive_in_review(Some(story.id.as_str()))
            .await?;
        let is_supportive = prepared.is_supportive_care || prepared.cancer_tag == "Supportive Care";
        let capacity = check_edition_capacity(
            &edition_date,
            &story.id,
            is_supportive,
            &published_today,
            supportive_in_review_count,
        );

        if !capacity.allowed {
            let reason = capacity.reason.unwrap_or("edition_cap_reached");
            let msg = capacity
                .message
                .unwrap_or_else(|| String::from("Edition capacity check blocked approval."));
            return Err(AdminApiError::conflict(reason, msg)
                .with_detail("reason", json!(reason))
                .with_detail("editionQuota", json!(capacity.quota)));
        }

        let mut current_updated_at = story
            .updated_at
            .clone()
            .unwrap_or_else(|| effective_updated_at.clone());
        if body
            .edits
            .as_ref()
            .is_some_and(AdminStoryEdits::has_any_field)
        {
            let mut patch = prepared.patch;
            if let Some(obj) = patch.as_object_mut() {
                obj.insert(String::from("reviewed_by"), json!(user.id));
                obj.insert(String::from("reviewed_at"), json!(now_iso));
            }
            let expected_ref = expected_updated_at
                .as_deref()
                .or(story.updated_at.as_deref());
            let saved = backend.update_story(&story.id, patch, expected_ref).await?;
            if let Some(ref refreshed_ts) = saved.updated_at {
                current_updated_at = refreshed_ts.clone();
            }
            record_editorial_audit(
                backend,
                &story,
                &saved,
                prepared.ai_audit.as_ref(),
                Some(&prepared.scores),
                AuditTransitionMeta {
                    action: "edit",
                    actor_user_id: &user.id,
                    audit_note: Some(audit_note.as_deref().unwrap_or("Edited prior to approval")),
                    warnings: &prepared.warnings,
                    expected_updated_at: story
                        .updated_at
                        .as_deref()
                        .unwrap_or(&effective_updated_at),
                },
            )
            .await?;
        }

        let transitioned = backend
            .transition_story(TransitionStoryParams {
                story_id: story.id.clone(),
                action: String::from("approve"),
                actor_user_id: user.id.clone(),
                expected_updated_at: current_updated_at,
                edition_date: Some(edition_date),
                audit_note,
                explicit_retraction_resolution: explicit_resolution,
                correction_note: prepared.normalized_note,
                retraction_outcome: String::from("retracted"),
            })
            .await?;

        return Ok((
            200,
            json!({
                "story": transitioned,
                "warnings": prepared.warnings,
                "editionQuota": capacity.quota,
                "code_scores": prepared.scores.code_scores,
                "model_self_scores": prepared.scores.model_self_scores,
                "deterministic_audit_note": prepared.scores.deterministic_audit_note,
            }),
        ));
    }

    Err(AdminApiError::bad_request(
        "unknown_action",
        format!("Unknown admin action: {}", action.as_str()),
    ))
}

fn resolve_target_edition_date(
    body: &AdminActionBody,
    story: &StoryRow,
    today_edition: &str,
) -> Result<String, AdminApiError> {
    if let Some(ref edits) = body.edits
        && let PatchField::Value(ref v) = edits.edition_date
        && !v.is_null()
        && v.as_str().is_none_or(|s| !s.trim().is_empty())
    {
        return normalize_optional_date(Some(v))
            .map_err(|msg| AdminApiError::bad_request("invalid_edition_date", msg))?
            .ok_or_else(|| {
                AdminApiError::bad_request(
                    "invalid_edition_date",
                    "editionDate must be formatted YYYY-MM-DD.",
                )
            });
    }

    if let PatchField::Value(ref v) = body.edition_date
        && !v.is_null()
        && v.as_str().is_none_or(|s| !s.trim().is_empty())
    {
        return normalize_optional_date(Some(v))
            .map_err(|msg| AdminApiError::bad_request("invalid_edition_date", msg))?
            .ok_or_else(|| {
                AdminApiError::bad_request(
                    "invalid_edition_date",
                    "editionDate must be formatted YYYY-MM-DD.",
                )
            });
    }

    if let Some(ref existing) = story.edition_date
        && !existing.trim().is_empty()
    {
        let existing_val = Value::String(existing.clone());
        return normalize_optional_date(Some(&existing_val))
            .map_err(|msg| AdminApiError::bad_request("invalid_edition_date", msg))?
            .ok_or_else(|| {
                AdminApiError::bad_request(
                    "invalid_edition_date",
                    "editionDate must be formatted YYYY-MM-DD.",
                )
            });
    }

    Ok(today_edition.to_owned())
}

fn resolve_correction_note_field(body: &AdminActionBody) -> &PatchField<Value> {
    if body.correction_note.is_present() {
        return &body.correction_note;
    }
    if let Some(ref edits) = body.edits
        && edits.correction_note.is_present()
    {
        return &edits.correction_note;
    }
    &PatchField::Absent
}

async fn resolve_raw_candidate(
    backend: &dyn AdminBackend,
    story: &StoryRow,
) -> Result<Option<RawCandidateRow>, AdminApiError> {
    match &story.raw_candidates {
        PatchField::Value(joined) => Ok(joined.as_first().cloned()),
        PatchField::Null => Ok(None),
        PatchField::Absent => {
            if let Some(ref cid) = story.raw_candidate_id
                && !cid.is_empty()
            {
                backend.get_raw_candidate_by_id(cid).await
            } else {
                Ok(None)
            }
        }
    }
}

async fn resolve_story_candidate_and_audit(
    backend: &dyn AdminBackend,
    story: &StoryRow,
) -> Result<(Option<RawCandidateRow>, Option<AuditLogRow>), AdminApiError> {
    let raw_candidate = resolve_raw_candidate(backend, story).await?;
    let story_ids = vec![story.id.clone()];
    let cand_ids: Vec<String> = story
        .raw_candidate_id
        .iter()
        .filter(|id| !id.is_empty())
        .cloned()
        .collect();

    let audits = backend.list_audit_logs(&story_ids, &cand_ids).await?;
    let ai_audit = audits.into_iter().find(|log| {
        let is_ai_vet = log
            .event_type
            .as_deref()
            .is_none_or(|et| et.is_empty() || et == "ai_vet");
        let matches_story_or_cand = log.story_id.as_deref() == Some(story.id.as_str())
            || (story.raw_candidate_id.is_some() && log.raw_candidate_id == story.raw_candidate_id);
        is_ai_vet && matches_story_or_cand
    });

    Ok((raw_candidate, ai_audit))
}

struct PreparedStoryPatch {
    patch: Value,
    warnings: Vec<String>,
    normalized_note: Option<String>,
    is_supportive_care: bool,
    cancer_tag: String,
    ai_audit: Option<AuditLogRow>,
    scores: EditorialScores,
}

fn strip_prior_audit_suffixes(reasoning: &str) -> String {
    let mut base = reasoning.trim();
    if let Some(idx) = base.find("[Post-validator defects:") {
        base = base[..idx].trim();
    }
    if let Some(idx) = base.find("[Deterministic audit:") {
        base = base[..idx].trim();
    }
    base.to_owned()
}

#[allow(clippy::too_many_lines)]
async fn validate_and_score_story_patch(
    backend: &dyn AdminBackend,
    story: &StoryRow,
    body: &AdminActionBody,
    require_correction_note: bool,
) -> Result<PreparedStoryPatch, AdminApiError> {
    let (raw_candidate, ai_audit) = resolve_story_candidate_and_audit(backend, story).await?;
    let empty_edits = AdminStoryEdits::default();
    let edits = body.edits.as_ref().unwrap_or(&empty_edits);

    // Enforce verbatim HTTPS primary_source_url lock: reject any attempt to mutate or downgrade
    // `primary_source_url` away from `raw_candidates.external_url` / `story.primary_source_url`.
    let authoritative_url = raw_candidate
        .as_ref()
        .map(|rc| rc.external_url.trim())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| story.primary_source_url.trim());

    if let Some(ref submitted_url) = edits.primary_source_url {
        let trimmed_sub = submitted_url.trim();
        if !is_valid_https_url(trimmed_sub) {
            return Err(AdminApiError::validation(
                "primary_source_url_locked",
                "Editorial validation failed.",
                vec![String::from("primary_source_url:must_be_https")],
                Vec::new(),
            ));
        }
        if trimmed_sub != authoritative_url {
            return Err(AdminApiError::validation(
                "primary_source_url_locked",
                "Editorial validation failed.",
                vec![String::from("primary_source_url:locked_url_mismatch")],
                Vec::new(),
            ));
        }
    }

    let source_name = match &edits.source_name {
        PatchField::Absent => story.source_name.clone(),
        PatchField::Null => {
            return Err(AdminApiError::validation(
                "validation_error",
                "source_name cannot be empty.",
                vec![String::from("source_name:empty_required_field")],
                Vec::new(),
            ));
        }
        PatchField::Value(val) => {
            let text = val.as_str().map(str::trim).unwrap_or("").to_owned();
            if text.is_empty() {
                return Err(AdminApiError::validation(
                    "validation_error",
                    "source_name cannot be empty.",
                    vec![String::from("source_name:empty_required_field")],
                    Vec::new(),
                ));
            }
            text
        }
    };

    let source_published_at = match &edits.source_published_at {
        PatchField::Absent => story.source_published_at.clone(),
        PatchField::Null => None,
        PatchField::Value(val) => normalize_optional_timestamp(Some(val)).map_err(|msg| {
            AdminApiError::validation(
                "validation_error",
                msg,
                vec![String::from("source_published_at:invalid_timestamp")],
                Vec::new(),
            )
        })?,
    };

    let edition_date = match &edits.edition_date {
        PatchField::Absent => story.edition_date.clone(),
        PatchField::Null => None,
        PatchField::Value(val) => normalize_optional_date(Some(val)).map_err(|msg| {
            AdminApiError::validation(
                "validation_error",
                msg,
                vec![String::from("edition_date:invalid_format")],
                Vec::new(),
            )
        })?,
    };

    let editor_grounding_notes = match &edits.editor_grounding_notes {
        PatchField::Absent => story
            .editor_grounding_notes
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        PatchField::Null => None,
        PatchField::Value(val) => val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    };

    let draft_input = StoryDraftInput {
        badge: Some(edits.badge.clone().unwrap_or_else(|| story.badge.clone())),
        headline: Some(
            edits
                .headline
                .clone()
                .unwrap_or_else(|| story.headline.clone()),
        ),
        layer1: Some(
            edits
                .layer1
                .clone()
                .or_else(|| edits.why_it_matters.clone())
                .unwrap_or_else(|| story.why_it_matters.clone()),
        ),
        why_it_matters: None,
        layer2: Some(
            edits
                .layer2
                .clone()
                .or_else(|| edits.layer_two_body.clone())
                .unwrap_or_else(|| story.layer_two_body.clone()),
        ),
        layer_two_body: None,
        study_context: Some(
            edits
                .study_context
                .clone()
                .unwrap_or_else(|| story.study_context.clone()),
        ),
        primary_source_url: Some(story.primary_source_url.clone()),
        cancer_tag: Some(
            edits
                .cancer_tag
                .clone()
                .unwrap_or_else(|| story.cancer_tag.clone()),
        ),
        evidence_stage: Some(
            edits
                .evidence_stage
                .clone()
                .unwrap_or_else(|| story.evidence_stage.clone()),
        ),
        jurisdiction: Some(
            edits
                .jurisdiction
                .clone()
                .unwrap_or_else(|| story.jurisdiction.clone()),
        ),
        approval_pathway: Some(
            edits
                .approval_pathway
                .clone()
                .unwrap_or_else(|| story.approval_pathway.clone()),
        ),
        is_supportive_care: Some(edits.is_supportive_care.unwrap_or(story.is_supportive_care)),
    };

    let persisted_story_baseline = [
        story.badge.as_str(),
        story.headline.as_str(),
        story.why_it_matters.as_str(),
        story.layer_two_body.as_str(),
        story.study_context.as_str(),
    ]
    .into_iter()
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");

    let raw_llm_obj = ai_audit
        .as_ref()
        .and_then(|a| a.raw_llm_json.as_ref())
        .and_then(Value::as_object);

    let ct_gov_grounding_text = raw_llm_obj
        .and_then(|o| o.get("ct_gov_grounding_text"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let registered_primary_outcomes: Vec<String> = raw_llm_obj
        .and_then(|o| o.get("registered_primary_outcomes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let grounding_published_at = source_published_at
        .clone()
        .or_else(|| {
            raw_candidate
                .as_ref()
                .and_then(|rc| rc.source_published_at.clone())
        })
        .or_else(|| raw_candidate.as_ref().and_then(|rc| rc.fetched_at.clone()))
        .or_else(|| story.source_published_at.clone());

    let candidate_title = raw_candidate
        .as_ref()
        .map(|rc| rc.title.trim())
        .filter(|t| !t.is_empty())
        .map_or_else(|| story.headline.clone(), str::to_owned);

    let grounding = GroundingContext::for_admin_story(
        authoritative_url,
        Some(candidate_title.clone()),
        raw_candidate.is_some(),
        raw_candidate.as_ref().and_then(|rc| rc.raw_text.clone()),
        grounding_published_at,
        editor_grounding_notes.clone(),
        ct_gov_grounding_text.clone(),
        registered_primary_outcomes.clone(),
        Some(persisted_story_baseline.clone()),
    );

    let validation = validate_draft(&draft_input, &grounding);
    if !validation.valid {
        return Err(AdminApiError::validation(
            "validation_error",
            "Editorial validation failed.",
            validation.errors,
            validation.warnings,
        ));
    }

    let corr_field = resolve_correction_note_field(body);
    let mut normalized_note = story.correction_note.clone();
    match corr_field {
        PatchField::Absent => {
            if require_correction_note {
                let existing = story
                    .correction_note
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("");
                if existing.is_empty() {
                    return Err(AdminApiError::validation(
                        "validation_error",
                        "A non-empty correctionNote is required.",
                        vec![String::from("correction_note:empty_required_field")],
                        Vec::new(),
                    ));
                }
                let note_errors = validate_correction_note(existing);
                if !note_errors.is_empty() {
                    return Err(AdminApiError::validation(
                        "validation_error",
                        "Correction note failed editorial validation.",
                        note_errors,
                        Vec::new(),
                    ));
                }
                normalized_note = Some(existing.to_owned());
            }
        }
        PatchField::Null => {
            if require_correction_note {
                return Err(AdminApiError::validation(
                    "validation_error",
                    "A non-empty correctionNote is required.",
                    vec![String::from("correction_note:empty_required_field")],
                    Vec::new(),
                ));
            }
            normalized_note = None;
        }
        PatchField::Value(val) => {
            let raw_note = val.as_str().map(str::trim).unwrap_or("");
            if raw_note.is_empty() {
                if require_correction_note {
                    return Err(AdminApiError::validation(
                        "validation_error",
                        "A non-empty correctionNote is required.",
                        vec![String::from("correction_note:empty_required_field")],
                        Vec::new(),
                    ));
                }
                if val.is_string() {
                    normalized_note = story.correction_note.clone();
                }
            } else {
                let note_errors = validate_correction_note(raw_note);
                if !note_errors.is_empty() {
                    return Err(AdminApiError::validation(
                        "validation_error",
                        "Correction note failed editorial validation.",
                        note_errors,
                        Vec::new(),
                    ));
                }
                normalized_note = Some(raw_note.to_owned());
            }
        }
    }

    // Re-score the validated draft deterministically (`code_scores`, `model_self_scores`,
    // and `[Deterministic audit: ...]` rationale suffix).
    let parsed_cancer_tag = validation
        .draft
        .parsed_cancer_tag()
        .unwrap_or(CancerTag::OtherAndMultiCancer);
    let parsed_stage = validation
        .draft
        .parsed_evidence_stage()
        .unwrap_or(EvidenceStage::Phase3Trial);
    let parsed_jurisdiction = validation
        .draft
        .parsed_jurisdiction()
        .unwrap_or(Jurisdiction::GlobalTrial);
    let parsed_pathway = validation
        .draft
        .parsed_approval_pathway()
        .unwrap_or(ApprovalPathway::NotApplicable);
    let is_supportive_care = validation.draft.is_supportive_care.unwrap_or(false);

    let baseline_self_scores = raw_llm_obj
        .and_then(|o| o.get("model_self_scores"))
        .and_then(|v| serde_json::from_value::<EditorialSubscores>(v.clone()).ok())
        .or_else(|| {
            ai_audit.as_ref().map(|a| {
                EditorialSubscores::new(
                    u8::try_from(a.evidence_stage_score.clamp(0, 25)).unwrap_or(20),
                    u8::try_from(a.human_relevance_score.clamp(0, 25)).unwrap_or(20),
                    u8::try_from(a.readability_score.clamp(0, 25)).unwrap_or(20),
                    u8::try_from(a.constructive_hope_score.clamp(0, 25)).unwrap_or(20),
                )
            })
        })
        .unwrap_or_else(|| EditorialSubscores::new(25, 25, 25, 25));

    let base_reasoning = raw_llm_obj
        .and_then(|o| o.get("reasoning"))
        .and_then(Value::as_str)
        .map_or_else(String::new, strip_prior_audit_suffixes);

    let raw_cand_text = raw_candidate
        .as_ref()
        .and_then(|rc| rc.raw_text.as_deref())
        .unwrap_or("")
        .trim();
    let is_purged = raw_cand_text.is_empty()
        || raw_cand_text
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("[purged"));
    let mut scorer_source_text = if let Some(ref ct) = ct_gov_grounding_text {
        ct.clone()
    } else if is_purged {
        persisted_story_baseline
    } else {
        strip_prompt_truncation_marker(&clip_raw_text_for_prompt(
            raw_cand_text,
            MAX_PROMPT_RAW_TEXT_CHARS,
        ))
    };
    if let Some(ref notes) = editor_grounding_notes {
        scorer_source_text.push(' ');
        scorer_source_text.push_str(notes);
    }

    let synthetic_output = ScienceEditorOutput {
        headline: validation.draft.headline.clone(),
        badge: validation.draft.badge.clone(),
        layer1: validation.draft.layer1.clone(),
        layer2: validation.draft.layer2.clone(),
        study_context: validation.draft.study_context.clone(),
        primary_source_url: validation.draft.primary_source_url.clone(),
        cancer_tag: parsed_cancer_tag,
        evidence_stage: parsed_stage,
        jurisdiction: parsed_jurisdiction,
        approval_pathway: parsed_pathway,
        is_supportive_care,
        evidence_stage_score: baseline_self_scores.evidence_stage_score,
        human_relevance_score: baseline_self_scores.human_relevance_score,
        readability_score: baseline_self_scores.readability_score,
        constructive_hope_score: baseline_self_scores.constructive_hope_score,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: base_reasoning,
    };

    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: candidate_title,
        raw_text: scorer_source_text,
        external_url: validation.draft.primary_source_url.clone(),
        model_output: synthetic_output,
        evidence_stage_hint: Some(parsed_stage),
        registered_primary_outcomes,
    });

    let cancer_tag_wire = String::from(parsed_cancer_tag.as_str());
    let mut patch_map = Map::new();
    patch_map.insert(String::from("badge"), json!(validation.draft.badge));
    patch_map.insert(String::from("headline"), json!(validation.draft.headline));
    patch_map.insert(
        String::from("why_it_matters"),
        json!(validation.draft.layer1),
    );
    patch_map.insert(
        String::from("layer_two_body"),
        json!(validation.draft.layer2),
    );
    patch_map.insert(
        String::from("study_context"),
        json!(validation.draft.study_context),
    );
    patch_map.insert(String::from("cancer_tag"), json!(cancer_tag_wire));
    patch_map.insert(String::from("evidence_stage"), json!(parsed_stage.as_str()));
    patch_map.insert(
        String::from("jurisdiction"),
        json!(parsed_jurisdiction.as_str()),
    );
    patch_map.insert(
        String::from("approval_pathway"),
        json!(parsed_pathway.as_str()),
    );
    patch_map.insert(
        String::from("is_supportive_care"),
        json!(is_supportive_care),
    );
    patch_map.insert(String::from("correction_note"), json!(normalized_note));
    patch_map.insert(String::from("source_name"), json!(source_name));
    patch_map.insert(
        String::from("source_published_at"),
        json!(source_published_at),
    );
    patch_map.insert(String::from("edition_date"), json!(edition_date));
    patch_map.insert(
        String::from("editor_grounding_notes"),
        json!(editor_grounding_notes),
    );

    Ok(PreparedStoryPatch {
        patch: Value::Object(patch_map),
        warnings: validation.warnings,
        normalized_note,
        is_supportive_care,
        cancer_tag: cancer_tag_wire,
        ai_audit,
        scores,
    })
}

struct AuditTransitionMeta<'a> {
    action: &'a str,
    actor_user_id: &'a str,
    audit_note: Option<&'a str>,
    warnings: &'a [String],
    expected_updated_at: &'a str,
}

async fn record_editorial_audit(
    backend: &dyn AdminBackend,
    story: &StoryRow,
    updated: &StoryRow,
    ai_audit: Option<&AuditLogRow>,
    scores: Option<&EditorialScores>,
    meta: AuditTransitionMeta<'_>,
) -> Result<(), AdminApiError> {
    let ev_score = ai_audit.map_or(
        scores.map_or(0, |s| i32::from(s.evidence_stage_score)),
        |a| a.evidence_stage_score,
    );
    let rel_score = ai_audit.map_or(
        scores.map_or(0, |s| i32::from(s.human_relevance_score)),
        |a| a.human_relevance_score,
    );
    let read_score = ai_audit.map_or(scores.map_or(0, |s| i32::from(s.readability_score)), |a| {
        a.readability_score
    });
    let hope_score = ai_audit.map_or(
        scores.map_or(0, |s| i32::from(s.constructive_hope_score)),
        |a| a.constructive_hope_score,
    );

    let mut raw_llm = Map::new();
    raw_llm.insert(String::from("action"), json!(meta.action));
    raw_llm.insert(String::from("actor_user_id"), json!(meta.actor_user_id));
    raw_llm.insert(
        String::from("expected_updated_at"),
        json!(meta.expected_updated_at),
    );
    raw_llm.insert(String::from("edition_date"), json!(updated.edition_date));
    raw_llm.insert(String::from("previous_status"), json!(story.status));
    raw_llm.insert(String::from("new_status"), json!(updated.status));
    raw_llm.insert(
        String::from("previous_retraction_status"),
        json!(story.retraction_status),
    );
    raw_llm.insert(
        String::from("new_retraction_status"),
        json!(updated.retraction_status),
    );
    raw_llm.insert(String::from("audit_note"), json!(meta.audit_note));
    if let Some(sc) = scores {
        raw_llm.insert(String::from("code_scores"), json!(sc.code_scores));
        raw_llm.insert(
            String::from("model_self_scores"),
            json!(sc.model_self_scores),
        );
        if !sc.formatted_rationale.is_empty() {
            raw_llm.insert(String::from("reasoning"), json!(sc.formatted_rationale));
        }
    }

    backend
        .insert_audit_log(json!({
            "raw_candidate_id": story.raw_candidate_id,
            "story_id": updated.id,
            "evidence_stage_score": ev_score,
            "human_relevance_score": rel_score,
            "readability_score": read_score,
            "constructive_hope_score": hope_score,
            "hard_fail_triggered": false,
            "hard_fail_reasons": [],
            "validator_warnings": meta.warnings,
            "raw_llm_json": Value::Object(raw_llm),
            "event_type": "editorial_transition",
            "editorial_action": meta.action,
            "actor_user_id": meta.actor_user_id,
            "audit_note": meta.audit_note,
            "previous_status": story.status,
            "new_status": updated.status,
            "previous_retraction_status": story.retraction_status,
            "new_retraction_status": updated.retraction_status,
        }))
        .await
}
