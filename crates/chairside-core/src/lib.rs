#![forbid(unsafe_code)]

//! Synchronous Rust client core for the native SwiftUI Chairside iOS / iPadOS reader (`com.readchairside.app`).

/// Canonical iOS bundle identifier.
pub const IOS_BUNDLE_ID: &str = chairside_types::CANONICAL_IOS_BUNDLE_ID;

/// Locked single unparameterized PostgREST path and query string for zero-PII public feed reads.
pub const PUBLISHED_STORIES_FEED_PATH_AND_QUERY: &str =
    "/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360";

/// Locked `NSUserDefaults` `v1` keys preserved for backward compatibility.
pub const USER_DEFAULTS_COMFORT_PREFS_KEY: &str = "chairside_comfort_preferences_v1";
pub const USER_DEFAULTS_NODDED_IDS_KEY: &str = "chairside_nodded_ids_v1";
pub const USER_DEFAULTS_SAVED_IDS_KEY: &str = "chairside_saved_ids_v1";
pub const USER_DEFAULTS_SAVED_SNAPSHOTS_KEY: &str = "chairside_saved_snapshots_v1";
pub const USER_DEFAULTS_VISIT_NOTE_KEY: &str = "chairside_visit_note_v1";

/// Temporary offline edition cache filename (stored in the iOS Caches/temp directory, excluded from iCloud Backup).
pub const OFFLINE_EDITION_CACHE_FILENAME: &str = "chairside_cached_edition_v2.json";

/// Validates whether a diagnosis filter label matches a canonical `cancer_tag` category.
#[must_use]
pub fn is_canonical_diagnosis_tag(label: &str) -> bool {
    chairside_validator::is_valid_cancer_tag_label(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_pii_feed_query_and_v1_keys_are_locked() {
        assert_eq!(IOS_BUNDLE_ID, "com.readchairside.app");
        assert!(!PUBLISHED_STORIES_FEED_PATH_AND_QUERY.contains("cancer_tag"));
        assert!(PUBLISHED_STORIES_FEED_PATH_AND_QUERY.ends_with("limit=360"));
        assert!(is_canonical_diagnosis_tag("Breast"));
        assert!(!is_canonical_diagnosis_tag("Saved"));
        assert_eq!(
            USER_DEFAULTS_COMFORT_PREFS_KEY,
            "chairside_comfort_preferences_v1"
        );
        assert_eq!(
            OFFLINE_EDITION_CACHE_FILENAME,
            "chairside_cached_edition_v2.json"
        );
    }
}
