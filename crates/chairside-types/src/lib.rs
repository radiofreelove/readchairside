#![forbid(unsafe_code)]

//! Canonical clinical, editorial, and privacy-preserving domain constants and types for Chairside.

/// Canonical public website origin.
pub const CANONICAL_PUBLIC_ORIGIN: &str = "https://readchairside.com";

/// Canonical Apple iOS / iPadOS bundle identifier.
pub const CANONICAL_IOS_BUNDLE_ID: &str = "com.readchairside.app";

/// Canonical editorial desk contact address.
pub const CANONICAL_EDITORIAL_EMAIL: &str = "editorial@readchairside.com";

/// Finite reading session story cap per edition.
pub const SESSION_CAP: usize = 6;

/// Single unparameterized PostgREST fetch limit against `public.published_stories`.
pub const FEED_FETCH_LIMIT: usize = 360;

/// Canonical 13 `public.cancer_tag` PostgreSQL enum labels.
pub const CANCER_TAG_LABELS: [&str; 13] = [
    "Breast",
    "Lung",
    "Colorectal & GI",
    "Blood & Marrow",
    "Prostate",
    "Gynecologic",
    "Melanoma",
    "Kidney & Bladder",
    "Brain & CNS",
    "Head & Neck",
    "Sarcoma",
    "Other & Multi-Cancer",
    "Supportive Care",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_identifiers_and_caps_are_locked() {
        assert_eq!(CANONICAL_PUBLIC_ORIGIN, "https://readchairside.com");
        assert_eq!(CANONICAL_IOS_BUNDLE_ID, "com.readchairside.app");
        assert_eq!(CANONICAL_EDITORIAL_EMAIL, "editorial@readchairside.com");
        assert_eq!(SESSION_CAP, 6);
        assert_eq!(FEED_FETCH_LIMIT, 360);
        assert_eq!(CANCER_TAG_LABELS.len(), 13);
    }
}
