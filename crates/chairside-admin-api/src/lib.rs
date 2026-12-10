#![forbid(unsafe_code)]

//! Stateless HTTPS Cloudflare Worker (`workers-rs`) serving same-origin `/api/admin/*`.
//!
//! Architecture:
//! - Target-independent core (`auth`, `error`, `handler`, `http`, `models`, `supabase`) parameterized
//!   over [`http::HttpTransport`] / [`supabase::AdminBackend`] so `cargo test` exercises 100% of
//!   routing, GoTrue identity & email verification, fail-closed `public.editor_allowlist` checks,
//!   TOTP `aal2` MFA enforcement, `chairside-validator` clinical grounding & deterministic scoring,
//!   and atomic `public.admin_transition_story` / `public.requeue_vet_failed_candidates` RPCs
//!   natively on Linux `x86_64`.
//! - Thin `#[cfg(target_arch = "wasm32")]` adapter (`wasm_worker`) implementing [`http::HttpTransport`]
//!   over stateless `worker::Fetch` with zero TCP sockets, zero `sqlx`, and zero `experimental_tokio`.

pub mod auth;
pub mod error;
pub mod handler;
pub mod http;
pub mod models;
pub mod supabase;

#[cfg(target_arch = "wasm32")]
mod wasm_worker;

/// Base route prefix for same-origin editorial workbench API calls.
pub const ADMIN_API_PREFIX: &str = "/api/admin";

/// Primary `/api/admin/stories` endpoint URL configured in `/admin/config.js` and `/admin/app.js`.
pub const ADMIN_STORIES_PATH: &str = "/api/admin/stories";

/// Required Supabase GoTrue Authenticator Assurance Level for all editorial writes.
pub const REQUIRED_WRITE_AAL: &str = "aal2";

/// Maximum clear published stories permitted per edition date (`6`).
pub const EDITION_CAP: usize = chairside_types::SESSION_CAP;

/// Target supportive-care slot reservation per 6-story edition (`2`).
pub const SUPPORTIVE_CARE_RESERVE: usize = chairside_types::SUPPORTIVE_CARE_RESERVE;

/// Default page size for `/api/admin/stories` list queries (`50`).
pub const DEFAULT_LIST_LIMIT: usize = 50;

/// Maximum page size for `/api/admin/stories` list queries (`100`).
pub const MAX_LIST_LIMIT: usize = 100;

/// Server-side check that a cancer category label belongs to the 13-value `cancer_tag` enum.
#[must_use]
pub fn validate_admin_cancer_tag(label: &str) -> bool {
    chairside_validator::is_valid_cancer_tag_label(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_api_constants_match_security_contract() {
        assert_eq!(ADMIN_API_PREFIX, "/api/admin");
        assert_eq!(ADMIN_STORIES_PATH, "/api/admin/stories");
        assert_eq!(REQUIRED_WRITE_AAL, "aal2");
        assert_eq!(EDITION_CAP, 6);
        assert_eq!(SUPPORTIVE_CARE_RESERVE, 2);
        assert_eq!(DEFAULT_LIST_LIMIT, 50);
        assert_eq!(MAX_LIST_LIMIT, 100);
        assert!(validate_admin_cancer_tag("Melanoma"));
        assert!(!validate_admin_cancer_tag("Unknown"));
    }
}
