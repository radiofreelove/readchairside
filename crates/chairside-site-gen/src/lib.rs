#![forbid(unsafe_code)]

//! Static zero-JS public site (`/`, `/privacy`, `/editorial-standards`) and `/admin/` workbench bundler.

/// Canonical public origin embedded in generated metadata.
pub const PUBLIC_ORIGIN: &str = chairside_types::CANONICAL_PUBLIC_ORIGIN;

/// Canonical editorial contact email embedded in public pages.
pub const EDITORIAL_EMAIL: &str = chairside_types::CANONICAL_EDITORIAL_EMAIL;

/// Canonical zero-JS public routes served under `script-src 'none'`.
pub const PUBLIC_ZERO_JS_ROUTES: [&str; 3] = ["/", "/privacy", "/editorial-standards"];

/// Default output bundle directory for Cloudflare Pages / Workers static assets.
pub const DEFAULT_DIST_DIR: &str = "dist_site";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_routes_and_origin_match_spec() {
        assert_eq!(PUBLIC_ZERO_JS_ROUTES.len(), 3);
        assert_eq!(DEFAULT_DIST_DIR, "dist_site");
        assert_eq!(PUBLIC_ORIGIN, "https://readchairside.com");
        assert_eq!(EDITORIAL_EMAIL, "editorial@readchairside.com");
    }
}
