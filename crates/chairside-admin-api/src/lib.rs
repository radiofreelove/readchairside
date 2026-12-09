#![forbid(unsafe_code)]

//! Stateless HTTPS Cloudflare Worker (`workers-rs` in Phase 4) serving same-origin `/api/admin/*`.

/// Base route prefix for same-origin editorial workbench API calls.
pub const ADMIN_API_PREFIX: &str = "/api/admin";

/// Required Supabase GoTrue Authenticator Assurance Level for all editorial writes.
pub const REQUIRED_WRITE_AAL: &str = "aal2";

/// Maximum clear published stories permitted per edition date.
pub const EDITION_CAP: usize = chairside_types::SESSION_CAP;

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
        assert_eq!(REQUIRED_WRITE_AAL, "aal2");
        assert_eq!(EDITION_CAP, 6);
        assert!(validate_admin_cancer_tag("Melanoma"));
        assert!(!validate_admin_cancer_tag("Unknown"));
    }
}
