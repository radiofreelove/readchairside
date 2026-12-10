//! Zero-trust Bearer JWT extraction, GoTrue user & email verification, TOTP MFA (`aal2`) gate,
//! and strict exact-match `Origin` / `Sec-Fetch-Site` CSRF validation.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

use crate::REQUIRED_WRITE_AAL;
use crate::error::AdminApiError;
use crate::http::{AdminHttpRequest, HttpMethod};

/// Distinguishes omitted JSON keys from explicit `null` values in GoTrue user payloads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NullableString {
    #[default]
    Absent,
    Null,
    Value(String),
}

impl<'de> Deserialize<'de> for NullableString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let opt = Option::<String>::deserialize(deserializer)?;
        Ok(match opt {
            None => Self::Null,
            Some(s) => Self::Value(s),
        })
    }
}

/// GoTrue MFA factor entry returned on `GET /auth/v1/user`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MfaFactor {
    pub id: String,
    #[serde(default)]
    pub factor_type: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub friendly_name: Option<String>,
}

/// GoTrue user record returned by `GET /auth/v1/user`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct AuthUser {
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_confirmed_at: NullableString,
    #[serde(default)]
    pub confirmed_at: NullableString,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub factors: Vec<MfaFactor>,
    #[serde(default)]
    pub app_metadata: Map<String, Value>,
    #[serde(default)]
    pub user_metadata: Map<String, Value>,
}

impl AuthUser {
    /// Convenience constructor for verified editor users in unit tests.
    #[must_use]
    pub fn verified_editor(id: impl Into<String>, email: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            email: Some(email.into()),
            email_confirmed_at: NullableString::Value(String::from("2026-12-01T00:00:00Z")),
            confirmed_at: NullableString::Absent,
            email_verified: Some(true),
            factors: vec![MfaFactor {
                id: String::from("factor-1"),
                factor_type: Some(String::from("totp")),
                status: Some(String::from("verified")),
                friendly_name: None,
            }],
            app_metadata: Map::new(),
            user_metadata: Map::new(),
        }
    }
}

/// Server-computed authentication & MFA readiness summary consumed by `/admin/app.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAuthStatus {
    pub user_id: String,
    pub email: Option<String>,
    pub aal: String,
    pub mfa_required: bool,
    pub has_verified_mfa_factor: bool,
    pub verified_factor_count: usize,
    pub verified_totp_factor_ids: Vec<String>,
    pub needs_mfa_enrollment: bool,
    pub needs_mfa_verification: bool,
    pub can_write: bool,
}

/// Result of evaluating CORS response headers and `Origin` / `Sec-Fetch-Site` CSRF policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorsEvaluation {
    pub headers: Vec<(String, String)>,
    pub origin_matched: bool,
    pub request_origin: Option<String>,
    pub csrf_blocked: bool,
}

/// Parses a comma-separated `ADMIN_ALLOWED_ORIGIN` string into exact, normalized origins.
///
/// Security invariants:
/// - Rejects empty tokens, `"*"`, and `"null"`.
/// - Permits `https://` origins and explicit local-development `http://localhost[:port]` /
///   `http://127.0.0.1[:port]` origins only; rejects arbitrary cleartext `http://` origins,
///   paths, queries, fragments, or userinfo credentials.
#[must_use]
pub fn parse_allowed_origins(raw: Option<&str>) -> Vec<String> {
    let Some(raw_str) = raw else {
        return Vec::new();
    };
    let mut origins = Vec::new();
    for part in raw_str.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() || trimmed == "*" || trimmed.eq_ignore_ascii_case("null") {
            continue;
        }
        let Ok(parsed) = Url::parse(trimmed) else {
            continue;
        };
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || (parsed.path() != "/" && !parsed.path().is_empty())
        {
            continue;
        }
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let scheme = parsed.scheme();
        let is_local_http = scheme == "http" && (host == "localhost" || host == "127.0.0.1");
        if scheme != "https" && !is_local_http {
            continue;
        }
        let normalized = match parsed.port() {
            Some(port) => format!("{scheme}://{host}:{port}"),
            None => format!("{scheme}://{host}"),
        };
        if !origins.contains(&normalized) {
            origins.push(normalized);
        }
    }
    origins
}

/// Evaluates exact-match CORS headers and `Origin` / `Sec-Fetch-Site` CSRF defenses.
#[must_use]
pub fn evaluate_cors_and_csrf(
    req: &AdminHttpRequest,
    allowed_origin: Option<&str>,
) -> CorsEvaluation {
    let allowlist = parse_allowed_origins(allowed_origin);
    let request_origin = req
        .header("origin")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut headers = vec![
        (
            String::from("Access-Control-Allow-Methods"),
            String::from("GET, POST, PATCH, OPTIONS"),
        ),
        (
            String::from("Access-Control-Allow-Headers"),
            String::from("authorization, x-client-info, apikey, content-type"),
        ),
        (String::from("Vary"), String::from("Origin")),
    ];

    let origin_matched = request_origin
        .as_ref()
        .is_some_and(|orig| allowlist.iter().any(|allowed| allowed == orig));

    if origin_matched && let Some(ref orig) = request_origin {
        headers.push((String::from("Access-Control-Allow-Origin"), orig.clone()));
    }

    let mut csrf_blocked = false;
    if req.method != HttpMethod::Options {
        // 1. Any request carrying an explicit Origin header that does not match the allowlist
        //    is rejected immediately (blocks cross-origin reads and state-changing CSRF).
        if request_origin.is_some() && !origin_matched {
            csrf_blocked = true;
        }

        // 2. Fetch Metadata defense: reject cross-site / same-site browser requests unless
        //    an explicit Origin header was sent and matched the configured allowlist.
        if let Some(sec_fetch_site) = req
            .header("sec-fetch-site")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let lower = sec_fetch_site.to_ascii_lowercase();
            let is_same_or_direct = lower == "same-origin" || lower == "none";
            if !is_same_or_direct && !origin_matched {
                csrf_blocked = true;
            }
        }
    }

    CorsEvaluation {
        headers,
        origin_matched,
        request_origin,
        csrf_blocked,
    }
}

/// Extracts a non-empty Bearer JWT from an `Authorization` header.
#[must_use]
pub fn extract_bearer_token(auth_header: Option<&str>) -> Option<String> {
    let raw = auth_header?.trim();
    if raw.len() < 8 {
        return None;
    }
    let prefix = raw.get(..6)?;
    if !prefix.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let rest = raw.get(6..)?.trim();
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return None;
    }
    Some(rest.to_owned())
}

fn decode_base64_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Pure-Rust base64 / base64url decoder supporting padded and unpadded JWT segments.
#[must_use]
pub fn decode_base64_flexible(input: &str) -> Option<Vec<u8>> {
    let stripped = input.trim().trim_end_matches('=');
    if stripped.is_empty() {
        return Some(Vec::new());
    }
    if stripped.len() % 4 == 1 {
        return None;
    }

    let mut out = Vec::with_capacity((stripped.len() * 3) / 4);
    let bytes = stripped.as_bytes();
    let mut idx = 0usize;

    while idx < bytes.len() {
        let b0 = decode_base64_nibble(*bytes.get(idx)?)?;
        let b1 = decode_base64_nibble(*bytes.get(idx + 1)?)?;
        out.push((b0 << 2) | (b1 >> 4));

        if let Some(&c2) = bytes.get(idx + 2) {
            let b2 = decode_base64_nibble(c2)?;
            out.push(((b1 & 0x0F) << 4) | (b2 >> 2));

            if let Some(&c3) = bytes.get(idx + 3) {
                let b3 = decode_base64_nibble(c3)?;
                out.push(((b2 & 0x03) << 6) | b3);
            }
        }
        idx += 4;
    }

    Some(out)
}

/// Decodes the JSON payload claims object from a 3-segment JWT string.
#[must_use]
pub fn decode_jwt_payload(jwt: &str) -> Option<Map<String, Value>> {
    let mut parts = jwt.split('.');
    let header_seg = parts.next()?;
    let payload_seg = parts.next()?;
    let sig_seg = parts.next()?;
    if parts.next().is_some()
        || header_seg.is_empty()
        || payload_seg.is_empty()
        || sig_seg.is_empty()
    {
        return None;
    }

    let decoded_bytes = decode_base64_flexible(payload_seg)?;
    let decoded_utf8 = std::str::from_utf8(&decoded_bytes).ok()?;
    match serde_json::from_str::<Value>(decoded_utf8).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// Returns `true` when the JWT carries an `exp` claim strictly earlier than `now`.
#[must_use]
pub fn is_jwt_expired(claims: &Map<String, Value>, now: DateTime<Utc>) -> bool {
    let Some(exp_val) = claims.get("exp") else {
        return false;
    };
    let exp_secs = exp_val
        .as_i64()
        .or_else(|| exp_val.as_u64().and_then(|u| i64::try_from(u).ok()))
        .or_else(|| {
            exp_val
                .as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.floor() as i64)
        });
    exp_secs.is_some_and(|exp| exp < now.timestamp())
}

/// Verifies that the authenticated GoTrue user has a non-empty, confirmed email address.
pub fn verify_user_email_confirmed(user: &AuthUser) -> Result<(), AdminApiError> {
    if user.id.trim().is_empty() {
        return Err(AdminApiError::unauthorized(
            "invalid_token",
            "Unauthorized: invalid or expired Supabase Auth token.",
        ));
    }

    let email = user.email.as_deref().map(str::trim).unwrap_or("");
    if email.is_empty() || !email.contains('@') {
        return Err(AdminApiError::forbidden(
            "email_not_verified",
            "Forbidden: authenticated account has no verified email address.",
        ));
    }

    if user.email_verified == Some(false)
        || user.user_metadata.get("email_verified") == Some(&Value::Bool(false))
    {
        return Err(AdminApiError::forbidden(
            "email_not_verified",
            "Forbidden: editor email address is not verified.",
        ));
    }

    let confirmed_via_legacy = matches!(
        &user.confirmed_at,
        NullableString::Value(s) if !s.trim().is_empty()
    );

    match &user.email_confirmed_at {
        NullableString::Null if !confirmed_via_legacy => {
            return Err(AdminApiError::forbidden(
                "email_not_verified",
                "Forbidden: editor email address is not verified.",
            ));
        }
        NullableString::Value(ts) if ts.trim().is_empty() && !confirmed_via_legacy => {
            return Err(AdminApiError::forbidden(
                "email_not_verified",
                "Forbidden: editor email address is not verified.",
            ));
        }
        _ => {}
    }

    Ok(())
}

/// Computes [`AdminAuthStatus`] from live GoTrue `user` factors and decoded JWT `sub`/`aal` claims
/// (`admin-stories/index.ts` `buildAuthStatus` 1-to-1 parity).
#[must_use]
pub fn build_auth_status(user: &AuthUser, jwt: &str, require_mfa: bool) -> AdminAuthStatus {
    let claims = decode_jwt_payload(jwt);
    let is_verified_aal2 = claims.as_ref().is_some_and(|c| {
        c.get("sub").and_then(Value::as_str) == Some(user.id.as_str())
            && c.get("aal").and_then(Value::as_str) == Some(REQUIRED_WRITE_AAL)
    });
    let aal = if is_verified_aal2 {
        String::from(REQUIRED_WRITE_AAL)
    } else {
        String::from("aal1")
    };

    let verified_factors: Vec<&MfaFactor> = user
        .factors
        .iter()
        .filter(|f| f.status.as_deref() == Some("verified"))
        .collect();

    let verified_totp_factor_ids: Vec<String> = verified_factors
        .iter()
        .filter(|f| {
            let ft = f.factor_type.as_deref().unwrap_or("");
            ft.is_empty() || ft == "totp"
        })
        .map(|f| f.id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect();

    let has_verified_mfa_factor = !verified_factors.is_empty();
    let mfa_required = has_verified_mfa_factor || require_mfa;
    let can_write = !mfa_required || aal == REQUIRED_WRITE_AAL;

    AdminAuthStatus {
        user_id: user.id.clone(),
        email: user.email.clone(),
        aal: aal.clone(),
        mfa_required,
        has_verified_mfa_factor,
        verified_factor_count: verified_factors.len(),
        verified_totp_factor_ids,
        needs_mfa_enrollment: mfa_required && !has_verified_mfa_factor,
        needs_mfa_verification: mfa_required
            && has_verified_mfa_factor
            && aal != REQUIRED_WRITE_AAL,
        can_write,
    }
}

/// Constructs the locked `403 mfa_aal2_required` error envelope expected by `/admin/app.js`.
#[must_use]
pub fn mfa_aal2_required_error(auth_status: &AdminAuthStatus) -> AdminApiError {
    let status_val = serde_json::to_value(auth_status).unwrap_or(Value::Null);
    AdminApiError::forbidden(
        "mfa_aal2_required",
        "Two-factor authentication (TOTP aal2) is required for editorial write actions.",
    )
    .with_detail("auth_status", json!(status_val))
}
