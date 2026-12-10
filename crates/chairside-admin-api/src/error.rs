//! Domain error envelopes and PostgreSQL / PostgREST RPC error mapping (`admin-stories` parity).

use core::fmt;
use serde_json::{Map, Value, json};

/// Structured HTTP domain error matching the JSON error contract consumed by `/admin/app.js`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub details: Map<String, Value>,
}

impl AdminApiError {
    /// Creates an [`AdminApiError`] with status, machine-readable `code`, and human-readable `message`.
    #[must_use]
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            details: Map::new(),
        }
    }

    /// Attaches an arbitrary JSON detail key-value pair to the top-level error object.
    #[must_use]
    pub fn with_detail(mut self, key: impl Into<String>, value: Value) -> Self {
        self.details.insert(key.into(), value);
        self
    }

    /// `400 Bad Request` helper.
    #[must_use]
    pub fn bad_request(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(400, code, message)
    }

    /// `401 Unauthorized` helper.
    #[must_use]
    pub fn unauthorized(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(401, code, message)
    }

    /// `403 Forbidden` helper.
    #[must_use]
    pub fn forbidden(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(403, code, message)
    }

    /// `404 Not Found` helper.
    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "not_found", message)
    }

    /// `405 Method Not Allowed` helper.
    #[must_use]
    pub fn method_not_allowed(message: impl Into<String>) -> Self {
        Self::new(405, "method_not_allowed", message)
    }

    /// `409 Conflict` helper.
    #[must_use]
    pub fn conflict(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }

    /// `422 Unprocessable Entity` validation helper with optional diagnostic `errors` and `warnings`.
    #[must_use]
    pub fn validation(
        code: impl Into<String>,
        message: impl Into<String>,
        errors: Vec<String>,
        warnings: Vec<String>,
    ) -> Self {
        let mut err = Self::new(422, code, message);
        if !errors.is_empty() {
            err.details.insert(String::from("errors"), json!(errors));
        }
        if !warnings.is_empty() {
            err.details
                .insert(String::from("warnings"), json!(warnings));
        }
        err
    }

    /// `500 Internal Server Error` helper.
    #[must_use]
    pub fn internal(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(500, code, message)
    }

    /// `503 Service Unavailable` fail-closed upstream helper.
    #[must_use]
    pub fn service_unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(503, code, message)
    }

    /// Serializes this error into the exact JSON envelope expected by `/admin/app.js`:
    /// - `callAdminStories` reads `(data.message || data.error)` and `(data.code || data.error)`,
    ///   plus optional `data.errors` array.
    /// - For `mfa_aal2_required`, preserves `{ error: "mfa_aal2_required", code: "mfa_aal2_required", message, auth_status }`.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let mut obj = Map::new();
        if self.code == "mfa_aal2_required" {
            obj.insert(
                String::from("error"),
                Value::String(String::from("mfa_aal2_required")),
            );
            obj.insert(
                String::from("code"),
                Value::String(String::from("mfa_aal2_required")),
            );
            obj.insert(String::from("message"), Value::String(self.message.clone()));
        } else {
            obj.insert(String::from("error"), Value::String(self.message.clone()));
            obj.insert(String::from("code"), Value::String(self.code.clone()));
        }
        for (k, v) in &self.details {
            obj.insert(k.clone(), v.clone());
        }
        Value::Object(obj)
    }
}

impl fmt::Display for AdminApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HTTP {} ({}): {}", self.status, self.code, self.message)
    }
}

impl std::error::Error for AdminApiError {}

/// Maps PostgreSQL / PostgREST RPC failure messages and SQLSTATE codes from
/// `public.admin_transition_story` and `public.requeue_vet_failed_candidates` into structured
/// HTTP domain errors (`admin-stories/index.ts` `mapRpcError` 1-to-1 parity).
#[must_use]
pub fn map_rpc_error(raw_message: &str, status_code: u16) -> AdminApiError {
    if raw_message.contains("CONFLICT:") || raw_message.contains("40001") {
        return AdminApiError::conflict(
            "conflict",
            "Story was modified concurrently; refresh and retry.",
        );
    }
    if raw_message.contains("EDITION_CAP_REACHED:") {
        return AdminApiError::conflict("edition_cap_reached", raw_message);
    }
    if raw_message.contains("SUPPORTIVE_CARE_RESERVED:") {
        return AdminApiError::conflict("supportive_care_slots_reserved", raw_message);
    }
    if raw_message.contains("RETRACTION_FLAGGED:") {
        return AdminApiError::conflict("retraction_flagged", raw_message);
    }
    if raw_message.contains("INVALID_TRANSITION:") {
        return AdminApiError::conflict("invalid_transition", raw_message);
    }
    if raw_message.contains("NOT_FOUND:") || raw_message.contains("P0002") {
        return AdminApiError::not_found(raw_message);
    }
    if raw_message.contains("VALIDATION_ERROR:") || raw_message.contains("22023") {
        return AdminApiError::new(422, "validation_error", raw_message);
    }
    let resolved_status = if (400..600).contains(&status_code) {
        status_code
    } else {
        500
    };
    AdminApiError::new(resolved_status, "rpc_error", raw_message)
}
