//! Synchronous, side-effect-free `UniFFI` Rust client core for the native SwiftUI
//! Chairside iOS / iPadOS reader (`com.readchairside.app`).
//!
//! Exports only 100% synchronous, pure records, enums, and functions across `UniFFI`
//! (zero `async`, zero network sockets, zero filesystem I/O, zero system clock syscalls),
//! guaranteeing `Sendable`-clean Swift 6 bindings and zero Apple `ITMS-91053` Required Reason API symbols.

pub mod design_tokens;
pub mod error;
pub mod feed_engine;
pub mod glossary;
pub mod persistence;
pub mod utc_date;
pub mod visit_prep;

pub use design_tokens::{
    ALLOWED_TEXT_SCALES, BODY_FONT_FAMILY, BOTTOM_THUMB_BAR_HEIGHT_PT, CompanionPalette,
    DesignLayoutTokens, EXTRA_BOTTOM_SAFE_BUFFER_PT, FOCUS_RING_WIDTH_PT, HEADER_SAFE_TOP_FRACTION,
    MAX_EFFECTIVE_TEXT_SCALE, MAX_FEED_CONTENT_WIDTH_PT, MIN_BOTTOM_THUMB_HEIGHT_PT,
    MIN_EFFECTIVE_TEXT_SCALE, MIN_PILL_HEIGHT_PT, MIN_PILL_WIDTH_PT, MONO_FONT_FAMILY,
    PaletteVariant, SERIF_FONT_FAMILY, SrgbColor, THUMB_BAR_WRAP_SCALE_THRESHOLD,
    VERTICAL_PILL_STACK_SCALE_THRESHOLD, WARM_BLUE_CEILING_DELTA, all_companion_palettes,
    clamp_effective_text_scale, color_satisfies_warmth_ceiling, companion_palette_for_variant,
    design_layout_tokens, normalize_text_scale, resolve_companion_palette, scale_font_size_pt,
    wcag_contrast_ratio, wcag_relative_luminance,
};
pub use error::ChairsideCoreError;
pub use feed_engine::{
    ALL_DIAGNOSIS_TAGS_COUNT, APP_TITLE, CAUGHT_UP_MESSAGE, CLINICIAN_GUIDANCE, EDITORIAL_MASTHEAD,
    EDITORIAL_STANDARDS_URL, END_OF_FEED_DISCLAIMER, EditionFreshnessStamp, EmptyFeedCardMeta,
    EmptyFeedKind, EndOfFeedCardMeta, FEED_HTTP_TIMEOUT_SECONDS, FeedRequestSpec, FeedSessionView,
    HEADER_DISCLAIMER_LINE, INACTIVE_SAVED_STORY_BANNER_TEXT, MEDICAL_DISCLAIMER_VERBATIM,
    OFFLINE_CACHE_BANNER_TEXT, PRIVACY_POLICY_URL, PUBLISHED_STORIES_FEED_PATH_AND_QUERY,
    ParsedEdition, QUIET_COMPANY_LINE, ReaderCancerTag, ReaderCopyConstants, ReaderStory,
    SAVED_END_OF_FEED_MESSAGE, STALE_CACHE_NOTICE_TEXT, STALE_CACHE_THRESHOLD_SECONDS,
    SavedReconciliationResult, SavedStoryEntry, all_diagnosis_tags, all_reader_cancer_tags,
    build_issue_report_mailto_url, build_published_stories_feed_request, build_story_speech_script,
    encode_edition_cache_json, filter_feed_calm_batch, filter_feed_session,
    format_edition_freshness_stamp, is_allowed_external_url, is_canonical_diagnosis_tag,
    is_edition_cache_stale, normalize_supabase_base_url, parse_edition_cache_json,
    parse_postgrest_stories_json, reader_copy_constants, reconcile_saved_stories,
    resolve_primary_source_name, set_saved_story_question, should_overwrite_edition_cache,
    toggle_saved_story,
};
pub use glossary::{
    DEFAULT_VISIBLE_GLOSSARY_TERMS, EMBEDDED_CLINICAL_TERMS_JSON, GlossaryTerm, GlossaryTextSpan,
    StoryGlossarySummary, all_clinical_glossary_terms, annotate_clinical_terms,
    match_story_clinical_terms, summarize_story_clinical_glossary,
};
pub use persistence::{
    ComfortPreferences, HydratedLocalState, LEGACY_FLUTTER_COMFORT_PREFS_KEY,
    LEGACY_FLUTTER_EDITION_CACHE_KEY, LEGACY_FLUTTER_NODDED_IDS_KEY, LEGACY_FLUTTER_SAVED_IDS_KEY,
    LEGACY_FLUTTER_SAVED_SNAPSHOTS_KEY, LEGACY_FLUTTER_VISIT_NOTE_KEY,
    LEGACY_USER_DEFAULTS_EDITION_CACHE_KEY, OFFLINE_EDITION_CACHE_FILENAME, PersistenceKeySpec,
    ThumbAlignment, USER_DEFAULTS_COMFORT_PREFS_KEY, USER_DEFAULTS_NODDED_IDS_KEY,
    USER_DEFAULTS_SAVED_IDS_KEY, USER_DEFAULTS_SAVED_SNAPSHOTS_KEY, USER_DEFAULTS_VISIT_NOTE_KEY,
    decode_comfort_preferences, decode_saved_snapshots_json, decode_story_id_list,
    decode_visit_note, encode_comfort_preferences, encode_saved_snapshots_json,
    encode_story_id_list, encode_visit_note, hydrate_local_reader_state, normalize_filter_tag,
    normalize_story_id_list, persistence_keys, toggle_story_id_in_list,
};
pub use visit_prep::{
    MAX_CLINIC_QUESTION_GRAPHEMES, VISIT_PREP_SHARE_SUBJECT, append_starter_clinic_question,
    clamp_clinic_question, clinic_question_grapheme_count, clinic_starter_questions,
    format_visit_prep_export,
};

/// Canonical iOS bundle identifier.
pub const IOS_BUNDLE_ID: &str = chairside_types::CANONICAL_IOS_BUNDLE_ID;

uniffi::setup_scaffolding!();
