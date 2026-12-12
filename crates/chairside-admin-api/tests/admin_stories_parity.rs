#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};

use chairside_admin_api::ADMIN_STORIES_PATH;
use chairside_admin_api::error::map_rpc_error;
use chairside_admin_api::handler::{AdminRuntimeOptions, handle_request_with_transport};
use chairside_admin_api::http::{
    AdminHttpRequest, BoxFuture, HttpTransport, OutboundHttpRequest, OutboundHttpResponse,
    TransportError,
};
use chairside_admin_api::models::{EditionPublishedRow, check_edition_capacity};
use chairside_admin_api::supabase::SupabaseAdminConfig;
use chairside_types::FREE_TIER_CT_GOV_GROUNDING_NOTE;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

type MockHandler =
    dyn Fn(&OutboundHttpRequest) -> Result<OutboundHttpResponse, TransportError> + Send + Sync;

struct MockHttpTransport {
    recorded: Mutex<Vec<OutboundHttpRequest>>,
    handler: Box<MockHandler>,
}

impl MockHttpTransport {
    fn new<F>(handler: F) -> Arc<Self>
    where
        F: Fn(&OutboundHttpRequest) -> Result<OutboundHttpResponse, TransportError>
            + Send
            + Sync
            + 'static,
    {
        Arc::new(Self {
            recorded: Mutex::new(Vec::new()),
            handler: Box::new(handler),
        })
    }

    fn requests(&self) -> Vec<OutboundHttpRequest> {
        self.recorded
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl HttpTransport for MockHttpTransport {
    fn send<'a>(
        &'a self,
        req: OutboundHttpRequest,
    ) -> BoxFuture<'a, Result<OutboundHttpResponse, TransportError>> {
        if let Ok(mut guard) = self.recorded.lock() {
            guard.push(req.clone());
        }
        let result = (self.handler)(&req);
        Box::pin(async move { result })
    }
}

fn base64url_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut idx = 0usize;
    while idx < bytes.len() {
        let b0 = bytes[idx];
        let b1 = bytes.get(idx + 1).copied().unwrap_or(0);
        let b2 = bytes.get(idx + 2).copied().unwrap_or(0);

        out.push(char::from(TABLE[usize::from(b0 >> 2)]));
        out.push(char::from(
            TABLE[usize::from(((b0 & 0x03) << 4) | (b1 >> 4))],
        ));
        if idx + 1 < bytes.len() {
            out.push(char::from(
                TABLE[usize::from(((b1 & 0x0F) << 2) | (b2 >> 6))],
            ));
        }
        if idx + 2 < bytes.len() {
            out.push(char::from(TABLE[usize::from(b2 & 0x3F)]));
        }
        idx += 3;
    }
    out
}

fn make_jwt(claims: &Value) -> String {
    let header = base64url_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload_str = serde_json::to_string(claims).unwrap_or_else(|_| String::from("{}"));
    let payload = base64url_encode(payload_str.as_bytes());
    format!("{header}.{payload}.sig")
}

fn test_config() -> Result<SupabaseAdminConfig, chairside_admin_api::error::AdminApiError> {
    SupabaseAdminConfig::new_https(
        "https://chairsideprod.supabase.co",
        "sb_secret_service_role_test",
        Some("sb_publishable_anon_test"),
    )
}

fn fixed_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-08T14:00:00.000Z")
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_default()
}

fn default_user_json() -> Value {
    json!({
        "id": "editor-1",
        "email": "editor@readchairside.com",
        "email_confirmed_at": "2026-12-01T00:00:00.000Z",
        "factors": [
            {
                "id": "factor-1",
                "factor_type": "totp",
                "status": "verified"
            }
        ]
    })
}

fn base_candidate_json() -> Value {
    json!({
        "id": "cand-1",
        "title": "Phase III oral therapy in advanced breast cancer",
        "raw_text": "Phase III trial enrolled 320 patients. Median progression-free survival 8.4 months vs 5.2 months, HR 0.70 (30% reduction in progression risk).",
        "external_url": "https://pubmed.ncbi.nlm.nih.gov/39990001/",
        "fetched_at": "2026-12-08T07:00:00.000Z",
        "source_published_at": "2026-12-06T00:00:00.000Z",
        "vet_attempts": 1,
        "last_vet_error": null,
        "extracted_ids": { "pmid": "39990001", "doi": "10.1056/NEJMoa2400001" },
        "license_tier": "open_access"
    })
}

fn base_story_json() -> Value {
    json!({
        "id": "story-1",
        "raw_candidate_id": "cand-1",
        "badge": "Phase III Trial \u{00B7} Breast Cancer",
        "cancer_tag": "Breast",
        "headline": "Oral therapy slows progression in advanced breast cancer trial",
        "why_it_matters": "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 8.4 months compared with 5.2 months.",
        "layer_two_body": "Patients took one tablet daily with routine blood count checks. Fatigue and mild nausea were the most common side effects.",
        "study_context": "Study context and limits: Phase III randomized trial of 320 patients (8.4 months vs 5.2 months, HR 0.70).",
        "primary_source_label": "PubMed record",
        "primary_source_url": "https://pubmed.ncbi.nlm.nih.gov/39990001/",
        "evidence_stage": "phase_3_trial",
        "status": "in_review",
        "published_at": null,
        "source_name": "PubMed Clinical Oncology",
        "edition_date": "2026-12-08",
        "source_published_at": "2026-12-06T00:00:00.000Z",
        "jurisdiction": "GLOBAL_TRIAL",
        "approval_pathway": "not_applicable",
        "is_supportive_care": false,
        "reviewed_by": null,
        "reviewed_at": null,
        "archived_at": null,
        "retraction_status": "clear",
        "correction_note": null,
        "editor_grounding_notes": null,
        "created_at": "2026-12-08T08:00:00.000Z",
        "updated_at": "2026-12-08T09:00:00.000Z",
        "raw_candidates": base_candidate_json()
    })
}

fn assert_security_headers(resp: &chairside_admin_api::http::AdminHttpResponse) {
    assert_eq!(resp.header("Cache-Control"), Some("no-store"));
    assert_eq!(resp.header("X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(resp.header("X-Frame-Options"), Some("DENY"));
    assert_eq!(resp.header("Referrer-Policy"), Some("no-referrer"));
    assert_eq!(
        resp.header("X-Robots-Tag"),
        Some("noindex, nofollow, noarchive")
    );
}

#[tokio::test]
async fn strict_cors_origin_sec_fetch_site_csrf_and_security_headers() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // 1. Unset ADMIN_ALLOWED_ORIGIN: OPTIONS returns 204 without ACAO; POST/GET with Origin returns 403
    let opt_unset = handle_request_with_transport(
        &AdminHttpRequest::new("OPTIONS", "https://readchairside.com/api/admin/stories")
            .with_header("Origin", "https://evil.example"),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(opt_unset.status, 204);
    assert_eq!(opt_unset.header("Access-Control-Allow-Origin"), None);
    assert_security_headers(&opt_unset);

    let post_unset = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Origin", "https://evil.example")
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: Some(String::new()),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(post_unset.status, 403);
    assert_eq!(post_unset.header("Access-Control-Allow-Origin"), None);
    assert_security_headers(&post_unset);
    let post_unset_json = post_unset.parse_json().unwrap_or(Value::Null);
    assert_eq!(post_unset_json["code"], "origin_not_allowed");

    // 2. Wildcard "*" is ignored and never reflected
    let patch_wildcard = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Origin", "https://readchairside.com")
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "edit", "storyId": "story-1" })),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: Some(String::from("*")),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(patch_wildcard.status, 403);
    assert_eq!(patch_wildcard.header("Access-Control-Allow-Origin"), None);

    // 3. Comma-separated allowlist matches exact entries and rejects near-miss subdomains or cleartext HTTP
    let allowlist = Some(String::from(
        "https://readchairside.com, http://localhost:8788, http://evil.example",
    ));
    let allowed_prod = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Origin", "https://readchairside.com")
            .with_header("Sec-Fetch-Site", "same-origin")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: allowlist.clone(),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(allowed_prod.status, 200);
    assert_eq!(
        allowed_prod.header("Access-Control-Allow-Origin"),
        Some("https://readchairside.com")
    );
    assert_eq!(allowed_prod.header("Vary"), Some("Origin"));
    assert_security_headers(&allowed_prod);

    let allowed_local = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Origin", "http://localhost:8788")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: allowlist.clone(),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(allowed_local.status, 200);
    assert_eq!(
        allowed_local.header("Access-Control-Allow-Origin"),
        Some("http://localhost:8788")
    );

    let rejected_cleartext_non_local = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Origin", "http://evil.example")
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: allowlist.clone(),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(rejected_cleartext_non_local.status, 403);

    let rejected_subdomain = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Origin", "https://readchairside.com.attacker.test")
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: allowlist.clone(),
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(rejected_subdomain.status, 403);

    // 4. Sec-Fetch-Site: cross-site without matching Origin is blocked with 403
    let cross_site = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Sec-Fetch-Site", "cross-site")
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: allowlist,
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(cross_site.status, 403);
    assert_eq!(
        cross_site.parse_json().unwrap_or(Value::Null)["code"],
        "origin_not_allowed"
    );

    // 5. Unknown subroute returns 404; unsupported method returns 405
    let unknown_route = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/nonexistent")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions::default(),
    )
    .await;
    assert_eq!(unknown_route.status, 404);
    assert_security_headers(&unknown_route);

    let bad_method = handle_request_with_transport(
        &AdminHttpRequest::new("DELETE", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport.as_ref(),
        &AdminRuntimeOptions::default(),
    )
    .await;
    assert_eq!(bad_method.status, 405);
    assert_eq!(
        bad_method.header("Allow"),
        Some("GET, POST, PATCH, OPTIONS")
    );
}

#[tokio::test]
async fn missing_jwt_invalid_jwt_expired_jwt_unverified_email_and_auth_outage() {
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    // 1. Missing Bearer token -> 401 before touching network
    let transport_unused =
        MockHttpTransport::new(|_| Err(TransportError::Network(String::from("should not call"))));
    let missing_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status"),
        test_config(),
        transport_unused.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(missing_res.status, 401);
    assert_eq!(transport_unused.requests().len(), 0);

    // 2. Invalid token rejected by GoTrue -> 401
    let transport_invalid = MockHttpTransport::new(|_| {
        Ok(OutboundHttpResponse::json(
            401,
            &json!({ "msg": "Invalid JWT" }),
        ))
    });
    let invalid_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", "Bearer invalid-token"),
        test_config(),
        transport_invalid.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(invalid_res.status, 401);

    // 3. Expired JWT exp claim -> 401 before GoTrue call
    let expired_jwt = make_jwt(&json!({
        "sub": "editor-1",
        "aal": "aal2",
        "exp": fixed_now().timestamp() - 60
    }));
    let expired_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", format!("Bearer {expired_jwt}")),
        test_config(),
        transport_unused.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(expired_res.status, 401);

    // 4. Unverified email (email_confirmed_at: null) -> 403 email_not_verified
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let transport_unverified = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&json!({
                "id": "editor-1",
                "email": "editor@readchairside.com",
                "email_confirmed_at": null,
                "factors": [{ "id": "factor-1", "factor_type": "totp", "status": "verified" }]
            })));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });
    let unverified_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport_unverified.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(unverified_res.status, 403);
    assert_eq!(
        unverified_res.parse_json().unwrap_or(Value::Null)["code"],
        "email_not_verified"
    );

    // 5. GoTrue upstream 503 -> fail-closed 503
    let transport_down = MockHttpTransport::new(|_| {
        Err(TransportError::Timeout(String::from(
            "GoTrue connection timeout",
        )))
    });
    let down_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport_down.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(down_res.status, 503);
}

#[tokio::test]
async fn allowlist_enforcement_and_fail_closed_on_lookup_errors() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    // 1. Non-allowlisted user -> 403
    let transport_empty = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });
    let res_not_listed = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport_empty.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(res_not_listed.status, 403);
    assert_eq!(
        res_not_listed.parse_json().unwrap_or(Value::Null)["code"],
        "not_allowlisted"
    );

    // 2. Inactive allowlist row -> 403
    let transport_inactive = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([{
            "user_id": "editor-1",
            "email": "editor@readchairside.com",
            "active": false
        }])))
    });
    let res_inactive = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport_inactive.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(res_inactive.status, 403);

    // 3. Mismatched email in allowlist -> 403
    let transport_mismatch = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([{
            "user_id": "editor-1",
            "email": "different@readchairside.com"
        }])))
    });
    let res_mismatch = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "list" })),
        test_config(),
        transport_mismatch.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(res_mismatch.status, 403);

    // 4. Allowlist PostgREST HTTP 500 -> fail-closed 503 with zero downstream queries
    let transport_500 = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::new(500, "database unavailable"));
        }
        panic!("downstream stories endpoint must never be called when allowlist fails");
    });
    let res_fail_closed = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?status=pending_review")
            .with_header("Authorization", format!("Bearer {aal2_jwt}")),
        test_config(),
        transport_500.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(res_fail_closed.status, 503);
    assert_eq!(
        res_fail_closed.parse_json().unwrap_or(Value::Null)["code"],
        "allowlist_unavailable"
    );
}

#[tokio::test]
async fn mfa_aal2_enforced_on_all_writes_with_auth_status_guidance() {
    let aal1_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal1" }));
    let spoofed_sub_jwt = make_jwt(&json!({ "sub": "other-user", "aal": "aal2" }));
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));

    let transport_with_factor = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            if req.url.contains("id=eq.story-1") {
                return Ok(OutboundHttpResponse::json_ok(&json!([base_story_json()])));
            }
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") {
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        if req.url.contains("/rest/v1/rpc/admin_transition_story") {
            let mut published = base_story_json();
            published["status"] = json!("published");
            published["updated_at"] = json!("2026-12-08T10:05:00.000Z");
            return Ok(OutboundHttpResponse::json_ok(&published));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // 1. Verified factor enrolled + aal1 => GET auth_status returns needs_mfa_verification, write fails 403 even if require_mfa=false
    let status_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", format!("Bearer {aal1_jwt}")),
        test_config(),
        transport_with_factor.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: false,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(status_res.status, 200);
    let status_json = status_res.parse_json().unwrap_or(Value::Null);
    assert_eq!(status_json["auth_status"]["aal"], "aal1");
    assert_eq!(status_json["auth_status"]["needs_mfa_verification"], true);
    assert_eq!(status_json["auth_status"]["can_write"], false);
    assert_eq!(
        status_json["auth_status"]["verified_totp_factor_ids"],
        json!(["factor-1"])
    );
    assert_eq!(status_json["fieldLimits"]["headline"]["maxWords"], 24);

    let write_blocked = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal1_jwt}"))
            .with_json_body(&json!({
                "action": "approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z"
            })),
        test_config(),
        transport_with_factor.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: false,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(write_blocked.status, 403);
    assert_eq!(
        write_blocked.parse_json().unwrap_or(Value::Null)["code"],
        "mfa_aal2_required"
    );

    // 2. Spoofed sub claim cannot elevate to aal2
    let patch_spoofed = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {spoofed_sub_jwt}"))
            .with_json_body(&json!({
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": { "headline": "Updated headline" }
            })),
        test_config(),
        transport_with_factor.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(patch_spoofed.status, 403);
    assert_eq!(
        patch_spoofed.parse_json().unwrap_or(Value::Null)["code"],
        "mfa_aal2_required"
    );

    // 3. Zero enrolled factors + require_mfa=true => needs_mfa_enrollment
    let transport_no_factors = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&json!({
                "id": "editor-1",
                "email": "editor@readchairside.com",
                "email_confirmed_at": "2026-12-01T00:00:00.000Z",
                "factors": []
            })));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([{
            "user_id": "editor-1",
            "email": "editor@readchairside.com"
        }])))
    });
    let enroll_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=auth_status")
            .with_header("Authorization", format!("Bearer {aal1_jwt}")),
        test_config(),
        transport_no_factors.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(enroll_res.status, 200);
    let enroll_json = enroll_res.parse_json().unwrap_or(Value::Null);
    assert_eq!(enroll_json["auth_status"]["needs_mfa_enrollment"], true);
    assert_eq!(enroll_json["auth_status"]["can_write"], false);

    // 4. Valid aal2 JWT permits writes
    let allowed_write = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z"
            })),
        test_config(),
        transport_with_factor.as_ref(),
        &AdminRuntimeOptions {
            allowed_origin: None,
            require_mfa: true,
            now: fixed_now(),
        },
    )
    .await;
    assert_eq!(allowed_write.status, 200);
}

#[test]
fn edition_capacity_cap_6_and_dynamic_2_slot_supportive_care_reservation() {
    let published_today = vec![
        EditionPublishedRow {
            id: String::from("p1"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Breast")),
            retraction_status: Some(String::from("clear")),
        },
        EditionPublishedRow {
            id: String::from("p2"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Lung")),
            retraction_status: Some(String::from("clear")),
        },
        EditionPublishedRow {
            id: String::from("p3"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Melanoma")),
            retraction_status: Some(String::from("clear")),
        },
        EditionPublishedRow {
            id: String::from("p4"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Prostate")),
            retraction_status: Some(String::from("clear")),
        },
        EditionPublishedRow {
            id: String::from("p5"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Sarcoma")),
            retraction_status: Some(String::from("clear")),
        },
        EditionPublishedRow {
            id: String::from("p-flagged-1"),
            is_supportive_care: false,
            cancer_tag: Some(String::from("Breast")),
            retraction_status: Some(String::from("flagged")),
        },
        EditionPublishedRow {
            id: String::from("p-flagged-2"),
            is_supportive_care: true,
            cancer_tag: Some(String::from("Supportive Care")),
            retraction_status: Some(String::from("flagged")),
        },
    ];

    let non_supp =
        check_edition_capacity("2026-12-08", "cand-non-supp", false, &published_today, 2);
    assert!(!non_supp.allowed);
    assert_eq!(non_supp.reason, Some("supportive_care_slots_reserved"));
    assert_eq!(non_supp.quota.published_total, 5);
    assert_eq!(non_supp.quota.published_supportive_care, 0);
    assert_eq!(non_supp.quota.supportive_care_reserve_target, 2);
    assert_eq!(non_supp.quota.supportive_in_review_count, 2);
    assert_eq!(non_supp.quota.effective_supportive_reserve, 1);
    assert_eq!(non_supp.quota.reserved_supportive_remaining, 1);
    assert_eq!(non_supp.quota.general_slots_remaining, 0);

    let zero_queue = check_edition_capacity(
        "2026-12-08",
        "cand-open-slot",
        false,
        &published_today[..4],
        0,
    );
    assert!(zero_queue.allowed);
    assert_eq!(zero_queue.quota.effective_supportive_reserve, 0);
    assert_eq!(zero_queue.quota.general_slots_remaining, 2);

    let one_queue = check_edition_capacity(
        "2026-12-08",
        "cand-open-slot-2",
        false,
        &published_today[..4],
        1,
    );
    assert!(one_queue.allowed);
    assert_eq!(one_queue.quota.effective_supportive_reserve, 1);
    assert_eq!(one_queue.quota.general_slots_remaining, 1);

    let supp_allowed = check_edition_capacity("2026-12-08", "cand-supp", true, &published_today, 1);
    assert!(supp_allowed.allowed);
    assert_eq!(supp_allowed.quota.effective_supportive_reserve, 1);

    let mut full_list = published_today;
    full_list.push(EditionPublishedRow {
        id: String::from("p6"),
        is_supportive_care: true,
        cancer_tag: Some(String::from("Supportive Care")),
        retraction_status: Some(String::from("clear")),
    });
    let full_check = check_edition_capacity("2026-12-08", "cand-extra", true, &full_list, 1);
    assert!(!full_check.allowed);
    assert_eq!(full_check.reason, Some("edition_cap_reached"));
    assert_eq!(full_check.quota.general_slots_remaining, 0);
}

#[tokio::test]
async fn optimistic_concurrency_editor_grounding_notes_primary_url_lock_and_rpc_chaining() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    let transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            if req.url.contains("id=eq.story-1") {
                return Ok(OutboundHttpResponse::json_ok(&json!([base_story_json()])));
            }
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "PATCH" {
            let mut saved = base_story_json();
            if let Some(ref body_str) = req.body
                && let Ok(Value::Object(patch)) = serde_json::from_str::<Value>(body_str)
                && let Some(obj) = saved.as_object_mut()
            {
                for (k, v) in patch {
                    obj.insert(k, v);
                }
            }
            saved["updated_at"] = json!("2026-12-08T11:22:33.000Z");
            return Ok(OutboundHttpResponse::json_ok(&json!([saved])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") {
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        if req.url.contains("/rest/v1/rpc/admin_transition_story") {
            let mut pub_story = base_story_json();
            pub_story["status"] = json!("published");
            pub_story["updated_at"] = json!("2026-12-08T11:22:34.000Z");
            return Ok(OutboundHttpResponse::json_ok(&pub_story));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // 1. Missing expected_updated_at -> 400
    let missing_token = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "approve", "storyId": "story-1" })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(missing_token.status, 400);
    assert_eq!(
        missing_token.parse_json().unwrap_or(Value::Null)["code"],
        "expected_updated_at_required"
    );

    // 2. Stale expected_updated_at -> 409 Conflict
    let stale_token = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T08:00:00.000Z"
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(stale_token.status, 409);
    assert_eq!(
        stale_token.parse_json().unwrap_or(Value::Null)["code"],
        "conflict"
    );

    // 3. Draft edit attempting to tamper with primary_source_url -> 422 primary_source_url_locked
    let url_tamper = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "primary_source_url": "https://evil.example/tampered"
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(url_tamper.status, 422);
    let url_tamper_json = url_tamper.parse_json().unwrap_or(Value::Null);
    assert_eq!(url_tamper_json["code"], "primary_source_url_locked");
    assert_eq!(
        url_tamper_json["errors"],
        json!(["primary_source_url:locked_url_mismatch"])
    );

    let url_http = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "primary_source_url": "http://pubmed.ncbi.nlm.nih.gov/39990001/"
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(url_http.status, 422);
    assert_eq!(
        url_http.parse_json().unwrap_or(Value::Null)["errors"],
        json!(["primary_source_url:must_be_https"])
    );

    // 4. Draft edit breaking banned stems, numeric grounding, or 0007 single-event headline -> 422
    let bad_edit = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "headline": "A miracle therapy cures multiple cancer therapies",
                    "layer1": "Helped 99% of patients."
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(bad_edit.status, 422);

    // 5. edit_and_approve with 11.4 months grounded ONLY in editor_grounding_notes chains refreshed updated_at into RPC
    let grounded_approve = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "headline": "Oral therapy slows progression in advanced breast cancer trial",
                    "layer1": "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 11.4 months compared with 5.2 months.",
                    "editor_grounding_notes": "Full-paper Table 3 reports updated median PFS 11.4 months in central review.",
                    "source_name": "NEJM / PubMed",
                    "source_published_at": "2026-12-06",
                    "edition_date": "2026-12-08"
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(grounded_approve.status, 200);

    let recorded = transport.requests();
    let rpc_call = recorded
        .iter()
        .find(|r| r.url.contains("/rest/v1/rpc/admin_transition_story"))
        .cloned();
    assert!(rpc_call.is_some());
    let rpc_payload: Value =
        serde_json::from_str(rpc_call.and_then(|r| r.body).as_deref().unwrap_or("{}"))
            .unwrap_or(Value::Null);
    assert_eq!(rpc_payload["p_action"], "approve");
    assert_eq!(
        rpc_payload["p_expected_updated_at"],
        "2026-12-08T11:22:33.000Z"
    );
}

#[tokio::test]
async fn retraction_flag_guards_confirm_retraction_clear_flag_and_rpc_error_mapping() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    let transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            let mut flagged = base_story_json();
            flagged["status"] = json!("published");
            flagged["retraction_status"] = json!("flagged");
            return Ok(OutboundHttpResponse::json_ok(&json!([flagged])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") {
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        if req.url.contains("/rest/v1/rpc/admin_transition_story") {
            let body: Value =
                serde_json::from_str(req.body.as_deref().unwrap_or("{}")).unwrap_or(Value::Null);
            let mut out = base_story_json();
            if body["p_action"] == "confirm_retraction" {
                out["status"] = json!("archived");
                out["retraction_status"] = body["p_retraction_outcome"].clone();
                out["correction_note"] = body["p_correction_note"].clone();
            } else {
                out["status"] = json!("published");
                out["retraction_status"] = json!("clear");
            }
            return Ok(OutboundHttpResponse::json_ok(&out));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // 1. Block sneak reset of retraction_status in edits
    let sneak_reset = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": { "retraction_status": "clear" }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(sneak_reset.status, 409);
    assert_eq!(
        sneak_reset.parse_json().unwrap_or(Value::Null)["code"],
        "retraction_status_protected"
    );

    // 2. Block approve on flagged story without explicitRetractionResolution + auditNote
    let approve_flagged = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z"
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(approve_flagged.status, 409);
    assert_eq!(
        approve_flagged.parse_json().unwrap_or(Value::Null)["code"],
        "retraction_flagged"
    );

    // 3. clear_retraction_flag requires auditNote
    let clear_missing = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "clear_retraction_flag",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z"
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(clear_missing.status, 422);

    let clear_ok = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "clear_retraction_flag",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "auditNote": "Verified publisher erratum affects author middle initial only."
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(clear_ok.status, 200);
    assert_eq!(
        clear_ok.parse_json().unwrap_or(Value::Null)["story"]["retraction_status"],
        "clear"
    );

    // 4. confirm_retraction transitions to archived + withdrawn
    let confirm_ok = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "confirm_retraction",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "retractionOutcome": "withdrawn",
                "auditNote": "FDA accelerated approval voluntarily withdrawn following confirmatory trial."
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(confirm_ok.status, 200);
    let confirm_json = confirm_ok.parse_json().unwrap_or(Value::Null);
    assert_eq!(confirm_json["story"]["status"], "archived");
    assert_eq!(confirm_json["story"]["retraction_status"], "withdrawn");

    // 5. RPC error mappings
    assert_eq!(map_rpc_error("CONFLICT: stale row", 400).status, 409);
    assert_eq!(
        map_rpc_error("EDITION_CAP_REACHED: full", 400).code,
        "edition_cap_reached"
    );
    assert_eq!(
        map_rpc_error("SUPPORTIVE_CARE_RESERVED: reserved", 400).code,
        "supportive_care_slots_reserved"
    );
    assert_eq!(
        map_rpc_error("RETRACTION_FLAGGED: needs note", 400).status,
        409
    );
    assert_eq!(
        map_rpc_error("INVALID_TRANSITION: bad state", 400).status,
        409
    );
    assert_eq!(map_rpc_error("NOT_FOUND: missing", 400).status, 404);
    assert_eq!(map_rpc_error("VALIDATION_ERROR: empty", 400).status, 422);
}

#[tokio::test]
async fn list_zero_n_plus_1_pending_review_sort_null_published_at_fallback_and_sources_health() {
    let aal1_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal1" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    let mut s_null = base_story_json();
    s_null["id"] = json!("s-null");
    s_null["created_at"] = json!("2026-12-08T12:00:00.000Z");
    s_null["source_published_at"] = Value::Null;
    s_null["raw_candidates"]["source_published_at"] = json!("2026-12-05T00:00:00.000Z");

    let mut s_84_old = base_story_json();
    s_84_old["id"] = json!("s-84-old");
    s_84_old["created_at"] = json!("2026-12-08T08:00:00.000Z");

    let mut s_92 = base_story_json();
    s_92["id"] = json!("s-92");
    s_92["created_at"] = json!("2026-12-08T06:00:00.000Z");
    s_92["raw_candidates"]["vet_attempts"] = json!(2);
    s_92["raw_candidates"]["last_vet_error"] = json!("prior timeout");

    let mut s_84_new = base_story_json();
    s_84_new["id"] = json!("s-84-new");
    s_84_new["created_at"] = json!("2026-12-08T11:00:00.000Z");

    let transport = MockHttpTransport::new(move |req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") {
            if req.url.contains("edition_date=eq.")
                || req.url.contains("is_supportive_care.eq.true")
            {
                return Ok(OutboundHttpResponse::json_ok(&json!([])));
            }
            return Ok(OutboundHttpResponse::json_ok(&json!([
                s_null, s_84_old, s_92, s_84_new
            ])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") {
            return Ok(OutboundHttpResponse::json_ok(&json!([
                {
                    "story_id": "s-92",
                    "raw_candidate_id": "cand-1",
                    "evidence_stage_score": 0,
                    "human_relevance_score": 0,
                    "readability_score": 0,
                    "constructive_hope_score": 0,
                    "hard_fail_triggered": false,
                    "hard_fail_reasons": [],
                    "validator_warnings": [],
                    "event_type": "editorial_transition",
                    "editorial_action": "edit",
                    "audit_note": "Clarified dosage",
                    "created_at": "2026-12-08T11:00:00.000Z"
                },
                {
                    "story_id": "s-92",
                    "raw_candidate_id": null,
                    "evidence_stage_score": 24,
                    "human_relevance_score": 23,
                    "readability_score": 23,
                    "constructive_hope_score": 22,
                    "hard_fail_triggered": false,
                    "hard_fail_reasons": [],
                    "validator_warnings": [],
                    "raw_llm_json": { "reasoning": "Strong Phase III absolute survival metric." },
                    "event_type": "ai_vet",
                    "created_at": "2026-12-08T08:00:00.000Z"
                },
                {
                    "story_id": "s-84-old",
                    "raw_candidate_id": null,
                    "evidence_stage_score": 21,
                    "human_relevance_score": 21,
                    "readability_score": 21,
                    "constructive_hope_score": 21,
                    "hard_fail_triggered": false,
                    "hard_fail_reasons": [],
                    "validator_warnings": [],
                    "event_type": "ai_vet"
                },
                {
                    "story_id": "s-84-new",
                    "raw_candidate_id": null,
                    "evidence_stage_score": 22,
                    "human_relevance_score": 21,
                    "readability_score": 21,
                    "constructive_hope_score": 20,
                    "hard_fail_triggered": false,
                    "hard_fail_reasons": [],
                    "validator_warnings": [],
                    "event_type": "ai_vet"
                }
            ])));
        }
        if req.url.contains("/rest/v1/sources") {
            return Ok(OutboundHttpResponse::json_ok(&json!([
                {
                    "id": "src-healthy",
                    "name": "AAA Healthy Source",
                    "feed_url": "https://www.fda.gov/rss/ok.xml",
                    "source_kind": "rss",
                    "active": true,
                    "last_fetched_at": "2026-12-08T06:00:00.000Z",
                    "last_attempted_at": "2026-12-08T06:00:00.000Z",
                    "last_fetch_status": "ok",
                    "last_fetch_error": null,
                    "consecutive_failures": 0
                },
                {
                    "id": "src-failing",
                    "name": "ZZZ Failing Source",
                    "feed_url": "https://www.ebi.ac.uk/europepmc/webservices/rest/search",
                    "source_kind": "europe_pmc_query",
                    "active": true,
                    "last_fetched_at": "2026-12-06T06:00:00.000Z",
                    "last_attempted_at": "2026-12-08T06:00:00.000Z",
                    "last_fetch_status": "error",
                    "last_fetch_error": "Europe PMC timed out (TimeoutError)",
                    "consecutive_failures": 3
                }
            ])));
        }
        if req.url.contains("/rest/v1/raw_candidates") {
            return Ok(OutboundHttpResponse::json_ok(&json!([
                {
                    "source_id": "src-failing",
                    "ingest_status": "vetted_pass",
                    "fetched_at": "2026-12-07T06:00:00.000Z",
                    "vet_attempts": 1,
                    "last_vet_error": null
                },
                {
                    "source_id": "src-failing",
                    "ingest_status": "vet_failed",
                    "fetched_at": "2026-11-20T06:00:00.000Z",
                    "vet_attempts": 3,
                    "last_vet_error": "LLM timeout"
                }
            ])));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    let list_res = handle_request_with_transport(
        &AdminHttpRequest::new(
            "GET",
            "/api/admin/stories?status=pending_review&limit=25&offset=10",
        )
        .with_header("Authorization", format!("Bearer {aal1_jwt}")),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(list_res.status, 200);
    let list_json = list_res.parse_json().unwrap_or(Value::Null);

    // Zero N+1 raw_candidates calls during list!
    let list_reqs = transport.requests();
    assert_eq!(
        list_reqs
            .iter()
            .filter(|r| r.url.contains("/rest/v1/raw_candidates"))
            .count(),
        0
    );
    assert!(list_reqs.iter().any(|r| {
        r.url.contains("/rest/v1/stories")
            && r.url.contains("raw_candidates(")
            && r.url.contains("status=eq.in_review")
            && r.url.contains("limit=26&offset=10")
    }));

    let stories_arr = list_json["stories"].as_array().cloned().unwrap_or_default();
    let ids: Vec<&str> = stories_arr
        .iter()
        .filter_map(|s| s.get("id").and_then(Value::as_str))
        .collect();
    assert_eq!(ids, vec!["s-92", "s-84-new", "s-84-old", "s-null"]);
    assert_eq!(stories_arr[0]["composite_score"], 92);
    assert_eq!(
        stories_arr[0]["reasoning"],
        "Strong Phase III absolute survival metric."
    );
    assert_eq!(
        stories_arr[0]["editorial_transitions"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(stories_arr[0]["vet_attempts"], 2);
    assert_eq!(stories_arr[0]["last_vet_error"], "prior timeout");
    assert_eq!(stories_arr[0]["license_tier"], "open_access");

    // Verify NULL stories.source_published_at fell back to raw_candidates.source_published_at!
    assert_eq!(
        stories_arr[3]["source_published_at"],
        "2026-12-05T00:00:00.000Z"
    );
    assert_eq!(
        stories_arr[3]["raw_source_published_at"],
        "2026-12-05T00:00:00.000Z"
    );

    // Sources health view puts failing active source first and aggregates 7d/30d counts
    let health_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?view=sources_health")
            .with_header("Authorization", format!("Bearer {aal1_jwt}")),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(health_res.status, 200);
    let health_json = health_res.parse_json().unwrap_or(Value::Null);
    assert_eq!(health_json["sources"][0]["id"], "src-failing");
    assert_eq!(health_json["sources"][0]["last_fetch_status"], "error");
    assert_eq!(health_json["sources"][0]["consecutive_failures"], 3);
    assert_eq!(
        health_json["sources"][0]["last_fetch_error"],
        "Europe PMC timed out (TimeoutError)"
    );
    assert_eq!(health_json["sources"][0]["recent_candidates_7d"], 1);
    assert_eq!(health_json["sources"][0]["recent_candidates_30d"], 2);
    assert_eq!(health_json["sources"][0]["vetted_pass_count"], 1);
    assert_eq!(health_json["sources"][0]["vet_failed_count"], 1);
    assert_eq!(health_json["sources"][0]["error_count"], 1);
    assert_eq!(health_json["sources"][0]["last_vet_error"], "LLM timeout");
}

#[tokio::test]
async fn manual_draft_placeholder_block_and_post_14_day_purge_corrections() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    // 1. rescue_quarantine blocks unedited [Manual draft required] placeholders
    let manual_transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") {
            let mut manual = base_story_json();
            manual["status"] = json!("quarantined_auto");
            manual["badge"] = json!("Manual Draft Required \u{00B7} Breast");
            manual["why_it_matters"] = json!(
                "[Manual draft required] Closed-access citation held by the free-tier license guard."
            );
            manual["layer_two_body"] = json!(
                "[Manual draft required] Summarize treatment delivery and side effects from the primary publication."
            );
            manual["study_context"] =
                json!("Study context and limits: [Manual draft required] Source: J Clin Oncol.");
            return Ok(OutboundHttpResponse::json_ok(&json!([manual])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") {
            return Ok(OutboundHttpResponse::json_ok(&json!([])));
        }
        panic!("RPC or story update must never run when placeholder validation fails");
    });

    for body_val in [
        json!({
            "action": "rescue_quarantine",
            "storyId": "story-1",
            "expected_updated_at": "2026-12-08T09:00:00.000Z",
            "edits": {}
        }),
        json!({
            "action": "rescue_quarantine",
            "storyId": "story-1",
            "expected_updated_at": "2026-12-08T09:00:00.000Z"
        }),
    ] {
        let res = handle_request_with_transport(
            &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
                .with_header("Authorization", format!("Bearer {aal2_jwt}"))
                .with_json_body(&body_val),
            test_config(),
            manual_transport.as_ref(),
            &opts,
        )
        .await;
        assert_eq!(res.status, 422);
        let err_json = res.parse_json().unwrap_or(Value::Null);
        let errs = err_json["errors"].as_array().cloned().unwrap_or_default();
        assert!(errs.contains(&json!("badge:unreplaced_manual_draft_placeholder")));
        assert!(errs.contains(&json!("layer1:unreplaced_manual_draft_placeholder")));
    }

    // 2. Post-14-day TDM purge ("", null, "[purged...]") allows corrections on existing numbers and requires editor_grounding_notes for new numbers
    for purged_raw in [
        json!(""),
        Value::Null,
        json!("[purged post-editorial-decision per TDM retention policy]"),
    ] {
        let purged_clone = purged_raw.clone();
        let purged_transport = MockHttpTransport::new(move |req| {
            if req.url.contains("/auth/v1/user") {
                return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
            }
            if req.url.contains("/rest/v1/editor_allowlist") {
                return Ok(OutboundHttpResponse::json_ok(&json!([{
                    "user_id": "editor-1",
                    "email": "editor@readchairside.com"
                }])));
            }
            if req.url.contains("/rest/v1/stories") && req.method == "GET" {
                let mut pub_story = base_story_json();
                pub_story["status"] = json!("published");
                pub_story["published_at"] = json!("2026-11-15T12:00:00.000Z");
                pub_story["raw_candidates"]["raw_text"] = purged_clone.clone();
                return Ok(OutboundHttpResponse::json_ok(&json!([pub_story])));
            }
            if req.url.contains("/rest/v1/stories") && req.method == "PATCH" {
                let mut updated = base_story_json();
                updated["status"] = json!("published");
                updated["updated_at"] = json!("2026-12-08T10:00:00.000Z");
                return Ok(OutboundHttpResponse::json_ok(&json!([updated])));
            }
            Ok(OutboundHttpResponse::json_ok(&json!([])))
        });

        let corr_ok = handle_request_with_transport(
            &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
                .with_header("Authorization", format!("Bearer {aal2_jwt}"))
                .with_json_body(&json!({
                    "action": "add_correction",
                    "storyId": "story-1",
                    "expected_updated_at": "2026-12-08T09:00:00.000Z",
                    "correctionNote": "Clarified dosing schedule per publisher erratum."
                })),
            test_config(),
            purged_transport.as_ref(),
            &opts,
        )
        .await;
        assert_eq!(corr_ok.status, 200);

        let ungrounded = handle_request_with_transport(
            &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
                .with_header("Authorization", format!("Bearer {aal2_jwt}"))
                .with_json_body(&json!({
                    "action": "add_correction",
                    "storyId": "story-1",
                    "expected_updated_at": "2026-12-08T09:00:00.000Z",
                    "correctionNote": "Updated survival figure per erratum.",
                    "edits": {
                        "layer1": "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 19.5 months compared with 5.2 months."
                    }
                })),
            test_config(),
            purged_transport.as_ref(),
            &opts,
        )
        .await;
        assert_eq!(ungrounded.status, 422);
        let ungrounded_errs = ungrounded.parse_json().unwrap_or(Value::Null)["errors"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(ungrounded_errs.contains(&json!("layer1:ungrounded_number:19.5")));

        let grounded = handle_request_with_transport(
            &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
                .with_header("Authorization", format!("Bearer {aal2_jwt}"))
                .with_json_body(&json!({
                    "action": "add_correction",
                    "storyId": "story-1",
                    "expected_updated_at": "2026-12-08T09:00:00.000Z",
                    "correctionNote": "Updated median PFS per publisher erratum.",
                    "edits": {
                        "layer1": "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 19.5 months compared with 5.2 months.",
                        "editor_grounding_notes": "Publisher erratum corrected median PFS to 19.5 months."
                    }
                })),
            test_config(),
            purged_transport.as_ref(),
            &opts,
        )
        .await;
        assert_eq!(grounded.status, 200);
    }
}

#[tokio::test]
async fn ct_gov_grounding_registered_outcomes_and_deterministic_rescoring_audit_suffix() {
    let aal1_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal1" }));
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    let ct_grounding_text = [
        "ClinicalTrials.gov record NCT05551234: Phase 3 Trial in Advanced Lung Cancer.",
        "Enrollment: 520 participants.",
        "PRIMARY Outcome: Median Overall Survival (36 months). Results: Oral Tablet: 24.8 months vs Chemotherapy: 17.4 months. Statistics: Hazard Ratio 0.68, p = 0.0004.",
    ]
    .join("\n");

    let purged_flag = Arc::new(Mutex::new(false));
    let purged_flag_ref = Arc::clone(&purged_flag);

    let transport = MockHttpTransport::new(move |req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            if req.url.contains("edition_date=eq.")
                || req.url.contains("is_supportive_care.eq.true")
            {
                return Ok(OutboundHttpResponse::json_ok(&json!([])));
            }
            let is_purged = purged_flag_ref.lock().map(|g| *g).unwrap_or(false);
            let raw_text = if is_purged {
                "[purged after 14 days]"
            } else {
                "Journal: N Engl J Med | Closed-access publisher abstract withheld."
            };
            let mut ct_story = base_story_json();
            ct_story["id"] = json!("story-ct-1");
            ct_story["raw_candidate_id"] = json!("cand-ct-1");
            ct_story["headline"] =
                json!("Oral targeted therapy extended survival in advanced lung cancer trial");
            ct_story["badge"] = json!("Phase III Trial \u{00B7} Lung Cancer");
            ct_story["why_it_matters"] = json!(
                "In 520 adults with lung cancer, median overall survival reached 24.8 months vs 17.4 months (HR 0.68)."
            );
            ct_story["layer_two_body"] = json!(
                "Participants took an oral tablet once daily with 36 months of primary follow-up."
            );
            ct_story["study_context"] = json!(
                "Study context and limits: Phase 3 trial in 520 adults; overall survival 24.8 vs 17.4 months (HR 0.68)."
            );
            ct_story["primary_source_url"] = json!("https://pubmed.ncbi.nlm.nih.gov/49600001/");
            ct_story["cancer_tag"] = json!("Lung");
            ct_story["editor_grounding_notes"] = json!(FREE_TIER_CT_GOV_GROUNDING_NOTE);
            ct_story["raw_candidates"] = json!({
                "id": "cand-ct-1",
                "title": "Phase III trial in advanced lung cancer",
                "raw_text": raw_text,
                "external_url": "https://pubmed.ncbi.nlm.nih.gov/49600001/"
            });
            return Ok(OutboundHttpResponse::json_ok(&json!([ct_story])));
        }
        if req.url.contains("/rest/v1/curation_audit_logs") && req.method == "GET" {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "story_id": "story-ct-1",
                "raw_candidate_id": "cand-ct-1",
                "evidence_stage_score": 25,
                "human_relevance_score": 22,
                "readability_score": 24,
                "constructive_hope_score": 14,
                "hard_fail_triggered": false,
                "hard_fail_reasons": [],
                "validator_warnings": ["marginal_surrogate_magnitude_cap"],
                "event_type": "ai_vet",
                "raw_llm_json": {
                    "reasoning": "Model scored 96. [Deterministic audit: scores clamped 96 -> 85]",
                    "code_scores": {
                        "evidence_stage_score": 25,
                        "human_relevance_score": 22,
                        "readability_score": 24,
                        "constructive_hope_score": 14,
                        "composite_score": 85
                    },
                    "model_self_scores": {
                        "evidence_stage_score": 25,
                        "human_relevance_score": 25,
                        "readability_score": 25,
                        "constructive_hope_score": 25,
                        "composite_score": 100
                    },
                    "ct_gov_grounding_text": ct_grounding_text,
                    "registered_primary_outcomes": ["Overall Survival [Time Frame: 60 months]"]
                }
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "PATCH" {
            let mut saved = base_story_json();
            saved["id"] = json!("story-ct-1");
            saved["updated_at"] = json!("2026-12-08T10:00:00.000Z");
            return Ok(OutboundHttpResponse::json_ok(&json!([saved])));
        }
        if req.url.contains("/rest/v1/rpc/admin_transition_story") {
            let mut pub_story = base_story_json();
            pub_story["id"] = json!("story-ct-1");
            pub_story["status"] = json!("published");
            pub_story["updated_at"] = json!("2026-12-08T10:05:00.000Z");
            return Ok(OutboundHttpResponse::json_ok(&pub_story));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // 1. list exposes code_scores and model_self_scores
    let list_res = handle_request_with_transport(
        &AdminHttpRequest::new("GET", "/api/admin/stories?status=in_review")
            .with_header("Authorization", format!("Bearer {aal1_jwt}")),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(list_res.status, 200);
    let list_json = list_res.parse_json().unwrap_or(Value::Null);
    assert_eq!(
        list_json["stories"][0]["code_scores"]["composite_score"],
        85
    );
    assert_eq!(
        list_json["stories"][0]["model_self_scores"]["composite_score"],
        100
    );

    // 2. approve succeeds against ct_gov_grounding_text even when raw_candidates.raw_text is withheld
    let approve_res = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "approve",
                "storyId": "story-ct-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z"
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(approve_res.status, 200);

    // 3. After 14-day purge, edit_and_approve citing 60 months from registered_primary_outcomes succeeds & preserves FREE_TIER_CT_GOV_GROUNDING_NOTE
    if let Ok(mut guard) = purged_flag.lock() {
        *guard = true;
    }
    let edit_approve_res = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-ct-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "study_context": "Study context and limits: Phase 3 trial in 520 adults; primary outcome tracked up to 60 months (24.8 vs 17.4 months, HR 0.68)."
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(edit_approve_res.status, 200);

    let patch_reqs: Vec<OutboundHttpRequest> = transport
        .requests()
        .into_iter()
        .filter(|r| r.url.contains("/rest/v1/stories") && r.method == "PATCH")
        .collect();
    assert_eq!(patch_reqs.len(), 1);
    let patch_json: Value =
        serde_json::from_str(patch_reqs[0].body.as_deref().unwrap_or("{}")).unwrap_or(Value::Null);
    assert_eq!(
        patch_json["editor_grounding_notes"],
        FREE_TIER_CT_GOV_GROUNDING_NOTE
    );

    // 4. PATCH edit returns code_scores, model_self_scores, and [Deterministic audit: ...] rationale suffix without duplication
    let patch_res = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit",
                "storyId": "story-ct-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "study_context": "Study context and limits: Phase 3 trial in 520 adults; primary outcome tracked up to 60 months (24.8 vs 17.4 months, HR 0.68)."
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(patch_res.status, 200);
    let patch_resp_json = patch_res.parse_json().unwrap_or(Value::Null);
    assert!(patch_resp_json["code_scores"]["composite_score"].is_number());
    assert_eq!(patch_resp_json["model_self_scores"]["composite_score"], 100);
    let reasoning_str = patch_resp_json["reasoning"].as_str().unwrap_or("");
    assert!(reasoning_str.contains("[Deterministic audit:"));
    assert_eq!(reasoning_str.matches("[Deterministic audit:").count(), 1);

    // 5. Unfounded number (99.5%) still fails 422
    let bad_edit = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-ct-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "layer2": "Oral tablets achieved 99.5% adherence."
                }
            })),
        test_config(),
        transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(bad_edit.status, 422);
}

#[tokio::test]
async fn dismiss_all_quarantined_and_requeue_vet_failed_rpc_and_null_date_fallback() {
    let aal1_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal1" }));
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };

    // 1. dismiss_all_quarantined + requeue_vet_failed via rpc/requeue_vet_failed_candidates
    let rpc_transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "PATCH" {
            return Ok(OutboundHttpResponse::json_ok(&json!([
                { "id": "q-1" },
                { "id": "q-2" },
                { "id": "q-3" }
            ])));
        }
        if req
            .url
            .contains("/rest/v1/rpc/requeue_vet_failed_candidates")
        {
            return Ok(OutboundHttpResponse::json_ok(&json!(4)));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    // Rejects aal1 (403) and PATCH (405)
    let aal1_dismiss = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal1_jwt}"))
            .with_json_body(&json!({ "action": "dismiss_all_quarantined" })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(aal1_dismiss.status, 403);

    let patch_dismiss = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "dismiss_all_quarantined" })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(patch_dismiss.status, 405);

    let ok_dismiss = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "dismiss_all_quarantined" })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(ok_dismiss.status, 200);
    assert_eq!(
        ok_dismiss.parse_json().unwrap_or(Value::Null)["dismissedCount"],
        3
    );

    // requeue_vet_failed rejects aal1 (403) and PATCH (405), and accepts both flat and `0273c97` `payload` envelopes
    let aal1_requeue = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal1_jwt}"))
            .with_json_body(&json!({ "action": "requeue_vet_failed", "maxAgeDays": 30 })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(aal1_requeue.status, 403);

    let patch_requeue = handle_request_with_transport(
        &AdminHttpRequest::new("PATCH", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "requeue_vet_failed" })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(patch_requeue.status, 405);

    let payload_requeue = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({
                "payload": {
                    "action": "requeue_vet_failed",
                    "maxAgeDays": 21
                }
            })),
        test_config(),
        rpc_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(payload_requeue.status, 200);
    let payload_requeue_json = payload_requeue.parse_json().unwrap_or(Value::Null);
    assert_eq!(payload_requeue_json["ok"], true);
    assert_eq!(payload_requeue_json["requeuedCount"], 4);

    let rpc_req = rpc_transport
        .requests()
        .into_iter()
        .find(|r| r.url.contains("/rest/v1/rpc/requeue_vet_failed_candidates"));
    assert!(rpc_req.is_some());
    let rpc_args: Value =
        serde_json::from_str(rpc_req.and_then(|r| r.body).as_deref().unwrap_or("{}"))
            .unwrap_or(Value::Null);
    assert_eq!(rpc_args["p_max_age_days"], 21);

    // 2. Fallback when rpc/requeue_vet_failed_candidates returns 404 uses exact `0273c97` NULL source_published_at PostgREST filter
    let fallback_transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req
            .url
            .contains("/rest/v1/rpc/requeue_vet_failed_candidates")
        {
            return Ok(OutboundHttpResponse::new(404, "RPC not found"));
        }
        if req.url.contains("/rest/v1/raw_candidates") && req.method == "PATCH" {
            return Ok(OutboundHttpResponse::json_ok(&json!([
                { "id": "cand-fail-1" },
                { "id": "cand-null-date" }
            ])));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    let fallback_res = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_json_body(&json!({ "action": "requeue_vet_failed", "maxAgeDays": 30 })),
        test_config(),
        fallback_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(fallback_res.status, 200);
    let fb_json = fallback_res.parse_json().unwrap_or(Value::Null);
    assert_eq!(fb_json["requeuedCount"], 2);
    assert_eq!(
        fb_json["candidateIds"],
        json!(["cand-fail-1", "cand-null-date"])
    );

    let patch_cand = fallback_transport
        .requests()
        .into_iter()
        .find(|r| r.url.contains("/rest/v1/raw_candidates") && r.method == "PATCH")
        .map(|r| r.url)
        .unwrap_or_default();
    assert!(patch_cand.contains("?and=(or(status.eq.vet_failed,ingest_status.eq.vet_failed"));
    assert!(patch_cand.contains("or(source_published_at.gte."));
    assert!(patch_cand.contains(",and(source_published_at.is.null,fetched_at.gte."));
}

#[tokio::test]
async fn blocks_direct_publish_from_quarantine_and_0007_omnibus_or_banned_stems() {
    let opts = AdminRuntimeOptions {
        allowed_origin: Some(String::from("https://readchairside.com")),
        require_mfa: true,
        now: fixed_now(),
    };
    let aal2_jwt = make_jwt(&json!({
        "sub": "editor-1",
        "aal": "aal2",
        "exp": 1_900_000_000
    }));

    // 1. Direct edit_and_approve on a quarantined_auto story is blocked with 409 invalid_transition
    //    and performs zero partial story updates or RPC calls (must rescue_quarantine first).
    let quarantined_transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            let mut s = base_story_json();
            s["status"] = json!("quarantined_auto");
            return Ok(OutboundHttpResponse::json_ok(&json!([s])));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    let blocked_quarantine_pub = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_header("Origin", "https://readchairside.com")
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "headline": "Oral therapy slows progression in advanced breast cancer trial"
                }
            })),
        test_config(),
        quarantined_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(blocked_quarantine_pub.status, 409);
    let bq_json = blocked_quarantine_pub.parse_json().unwrap_or(Value::Null);
    assert_eq!(bq_json["code"], "invalid_transition");
    assert!(
        !quarantined_transport
            .requests()
            .iter()
            .any(|r| r.method == "PATCH" || r.url.contains("/rpc/admin_transition_story"))
    );

    // 2. 0007 single-event editorial desk invariant: omnibus multi-therapy headline and banned
    //    hype stems are rejected with 422 before any PATCH or RPC publish occurs.
    let in_review_transport = MockHttpTransport::new(|req| {
        if req.url.contains("/auth/v1/user") {
            return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
        }
        if req.url.contains("/rest/v1/editor_allowlist") {
            return Ok(OutboundHttpResponse::json_ok(&json!([{
                "user_id": "editor-1",
                "email": "editor@readchairside.com"
            }])));
        }
        if req.url.contains("/rest/v1/stories") && req.method == "GET" {
            return Ok(OutboundHttpResponse::json_ok(&json!([base_story_json()])));
        }
        Ok(OutboundHttpResponse::json_ok(&json!([])))
    });

    let omnibus_res = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_header("Origin", "https://readchairside.com")
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "headline": "FDA approves multiple cancer therapies in quarterly oncology roundup"
                }
            })),
        test_config(),
        in_review_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(omnibus_res.status, 422);
    let omnibus_json = omnibus_res.parse_json().unwrap_or(Value::Null);
    let omnibus_errors = omnibus_json["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        omnibus_errors.iter().any(|e| e
            .as_str()
            .is_some_and(|s| s.contains("omnibus_multi_therapy_headline"))),
        "expected omnibus_multi_therapy_headline in {omnibus_errors:?}"
    );

    let hype_res = handle_request_with_transport(
        &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
            .with_header("Authorization", format!("Bearer {aal2_jwt}"))
            .with_header("Origin", "https://readchairside.com")
            .with_json_body(&json!({
                "action": "edit_and_approve",
                "storyId": "story-1",
                "expected_updated_at": "2026-12-08T09:00:00.000Z",
                "edits": {
                    "headline": "Miracle oral therapy slows progression in advanced breast cancer trial"
                }
            })),
        test_config(),
        in_review_transport.as_ref(),
        &opts,
    )
    .await;
    assert_eq!(hype_res.status, 422);
    assert!(
        !in_review_transport
            .requests()
            .iter()
            .any(|r| r.method == "PATCH" || r.url.contains("/rpc/admin_transition_story"))
    );
}

#[tokio::test]
async fn opaque_sb_keys_send_apikey_only_on_service_calls_while_gotrue_keeps_user_bearer() {
    let aal2_jwt = make_jwt(&json!({ "sub": "editor-1", "aal": "aal2" }));
    let opts = AdminRuntimeOptions {
        allowed_origin: None,
        require_mfa: true,
        now: fixed_now(),
    };
    let legacy_service_jwt =
        "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoic2VydmljZV9yb2xlIn0.svc";
    let legacy_anon_jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoiYW5vbiJ9.anon";

    // (service_role_key, anon_key, service key is opaque)
    let cases: [(&str, &str, bool); 3] = [
        (
            "sb_secret_service_role_test",
            "sb_publishable_anon_test",
            true,
        ),
        (
            "SB_SECRET_Mixed_Case_Test",
            "SB_PUBLISHABLE_Mixed_Case",
            true,
        ),
        (legacy_service_jwt, legacy_anon_jwt, false),
    ];

    for (service_key, anon_key, opaque) in cases {
        let transport = MockHttpTransport::new(|req| {
            if req.url.contains("/auth/v1/user") {
                return Ok(OutboundHttpResponse::json_ok(&default_user_json()));
            }
            if req.url.contains("/rest/v1/editor_allowlist") {
                return Ok(OutboundHttpResponse::json_ok(&json!([{
                    "user_id": "editor-1",
                    "email": "editor@readchairside.com"
                }])));
            }
            if req
                .url
                .contains("/rest/v1/rpc/requeue_vet_failed_candidates")
            {
                return Ok(OutboundHttpResponse::json_ok(&json!(2)));
            }
            Ok(OutboundHttpResponse::json_ok(&json!([])))
        });
        let config = match SupabaseAdminConfig::new_https(
            "https://chairsideprod.supabase.co",
            service_key,
            Some(anon_key),
        ) {
            Ok(cfg) => cfg,
            Err(err) => panic!("config must be valid for {service_key}: {err:?}"),
        };

        let res = handle_request_with_transport(
            &AdminHttpRequest::new("POST", ADMIN_STORIES_PATH)
                .with_header("Authorization", format!("Bearer {aal2_jwt}"))
                .with_json_body(&json!({ "action": "requeue_vet_failed", "maxAgeDays": 30 })),
            Ok(config),
            transport.as_ref(),
            &opts,
        )
        .await;
        assert_eq!(res.status, 200, "requeue must succeed for {service_key}");

        let requests = transport.requests();
        let gotrue: Vec<_> = requests
            .iter()
            .filter(|r| r.url.contains("/auth/v1/user"))
            .collect();
        assert_eq!(gotrue.len(), 1);
        for req in gotrue {
            // GoTrue user verification is unchanged: publishable/anon apikey + editor JWT Bearer.
            assert_eq!(req.header("apikey"), Some(anon_key));
            assert_eq!(
                req.header("Authorization"),
                Some(format!("Bearer {aal2_jwt}").as_str())
            );
        }

        let service: Vec<_> = requests
            .iter()
            .filter(|r| r.url.contains("/rest/v1/"))
            .collect();
        assert!(
            service
                .iter()
                .any(|r| r.url.contains("/rest/v1/editor_allowlist"))
        );
        assert!(
            service
                .iter()
                .any(|r| r.url.contains("/rest/v1/rpc/requeue_vet_failed_candidates"))
        );
        for req in service {
            assert_eq!(req.header("apikey"), Some(service_key));
            if opaque {
                assert_eq!(
                    req.header("Authorization"),
                    None,
                    "opaque service key must never be sent as Bearer ({})",
                    req.url
                );
            } else {
                assert_eq!(
                    req.header("Authorization"),
                    Some(format!("Bearer {service_key}").as_str())
                );
            }
        }
    }
}
