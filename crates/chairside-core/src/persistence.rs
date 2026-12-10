//! Module 2a (`PersistenceCodec`): `NSUserDefaults` `v1` key definitions (including legacy
//! `flutter.`-prefixed fallback keys and `chairside_cached_edition_v1` purge keys) and
//! 100% wire-compatible codecs for `ComfortPreferences`, `nodded_ids`, `saved_ids`,
//! `saved_snapshots`, and `visit_note`.

use std::collections::{BTreeMap, BTreeSet};

use chairside_types::{ALL_CANCER_ADVANCES_FILTER, CancerTag, SAVED_STORIES_FILTER};
use serde::{Deserialize, Serialize};

use crate::design_tokens::normalize_text_scale;
use crate::feed_engine::{ReaderStory, SavedStoryEntry};
use crate::utc_date::parse_utc_timestamp;
use crate::visit_prep::clamp_clinic_question;

/// Locked `NSUserDefaults` `v1` keys preserved for backward compatibility across upgrades.
pub const USER_DEFAULTS_COMFORT_PREFS_KEY: &str = "chairside_comfort_preferences_v1";
pub const USER_DEFAULTS_NODDED_IDS_KEY: &str = "chairside_nodded_ids_v1";
pub const USER_DEFAULTS_SAVED_IDS_KEY: &str = "chairside_saved_ids_v1";
pub const USER_DEFAULTS_SAVED_SNAPSHOTS_KEY: &str = "chairside_saved_snapshots_v1";
pub const USER_DEFAULTS_VISIT_NOTE_KEY: &str = "chairside_visit_note_v1";

/// Legacy `flutter.`-prefixed `NSUserDefaults` keys written by `shared_preferences_foundation` in `v1.0`.
pub const LEGACY_FLUTTER_COMFORT_PREFS_KEY: &str = "flutter.chairside_comfort_preferences_v1";
pub const LEGACY_FLUTTER_NODDED_IDS_KEY: &str = "flutter.chairside_nodded_ids_v1";
pub const LEGACY_FLUTTER_SAVED_IDS_KEY: &str = "flutter.chairside_saved_ids_v1";
pub const LEGACY_FLUTTER_SAVED_SNAPSHOTS_KEY: &str = "flutter.chairside_saved_snapshots_v1";
pub const LEGACY_FLUTTER_VISIT_NOTE_KEY: &str = "flutter.chairside_visit_note_v1";

/// Oversized legacy `NSUserDefaults` edition cache keys that must be purged automatically on startup/cache write.
pub const LEGACY_USER_DEFAULTS_EDITION_CACHE_KEY: &str = "chairside_cached_edition_v1";
pub const LEGACY_FLUTTER_EDITION_CACHE_KEY: &str = "flutter.chairside_cached_edition_v1";

/// Temporary offline edition cache filename (stored in the iOS Caches/temp directory, excluded from iCloud Backup).
pub const OFFLINE_EDITION_CACHE_FILENAME: &str = "chairside_cached_edition_v2.json";

/// Ancient Flutter `shared_preferences` base64 prefix for string lists (`"This is the prefix for a list."`).
const FLUTTER_LEGACY_LIST_PREFIX: &str = "VGhpcyBpcyB0aGUgcHJlZml4IGZvciBhIGxpc3Qu";

/// Handedness alignment for `BottomThumbBar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum ThumbAlignment {
    Left,
    Right,
}

impl ThumbAlignment {
    #[must_use]
    pub const fn as_wire_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    #[must_use]
    pub fn from_wire_str(raw: &str) -> Self {
        if raw.trim() == "left" {
            Self::Left
        } else {
            Self::Right
        }
    }
}

/// Persisted reader comfort preferences (`chairside_comfort_preferences_v1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct ComfortPreferences {
    pub paper_mode: bool,
    pub text_scale: f64,
    pub thumb_alignment: ThumbAlignment,
    pub cancer_tag: String,
}

impl Default for ComfortPreferences {
    fn default() -> Self {
        Self {
            paper_mode: false,
            text_scale: 1.0,
            thumb_alignment: ThumbAlignment::Right,
            cancer_tag: String::from(ALL_CANCER_ADVANCES_FILTER),
        }
    }
}

/// Complete registry of `NSUserDefaults` `v1` keys, legacy `flutter.` fallback keys,
/// legacy purge keys, and the offline Caches filename exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PersistenceKeySpec {
    pub comfort_preferences_key: String,
    pub legacy_flutter_comfort_preferences_key: String,
    pub nodded_ids_key: String,
    pub legacy_flutter_nodded_ids_key: String,
    pub saved_ids_key: String,
    pub legacy_flutter_saved_ids_key: String,
    pub saved_snapshots_key: String,
    pub legacy_flutter_saved_snapshots_key: String,
    pub visit_note_key: String,
    pub legacy_flutter_visit_note_key: String,
    pub offline_edition_cache_filename: String,
    pub legacy_edition_cache_keys_to_purge: Vec<String>,
}

/// Hydrated local reader state combining canonical `v1` keys with seamless fallback/migration
/// from legacy `flutter.`-prefixed `NSUserDefaults` entries.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HydratedLocalState {
    pub comfort_preferences: ComfortPreferences,
    pub nodded_ids: Vec<String>,
    pub saved_ids: Vec<String>,
    pub saved_snapshots: Vec<SavedStoryEntry>,
    pub general_visit_note: String,
    pub encoded_comfort_preferences_json: String,
    pub encoded_saved_snapshots_json: String,
}

#[derive(Serialize)]
struct WireComfortPreferences<'a> {
    #[serde(rename = "paperMode")]
    paper_mode: bool,
    #[serde(rename = "textScale")]
    text_scale: f64,
    #[serde(rename = "thumbAlignment")]
    thumb_alignment: &'a str,
    #[serde(rename = "cancerTag")]
    cancer_tag: &'a str,
}

/// Returns all locked `NSUserDefaults` `v1` keys, `flutter.` fallback keys, and cache filenames.
#[uniffi::export]
#[must_use]
pub fn persistence_keys() -> PersistenceKeySpec {
    PersistenceKeySpec {
        comfort_preferences_key: String::from(USER_DEFAULTS_COMFORT_PREFS_KEY),
        legacy_flutter_comfort_preferences_key: String::from(LEGACY_FLUTTER_COMFORT_PREFS_KEY),
        nodded_ids_key: String::from(USER_DEFAULTS_NODDED_IDS_KEY),
        legacy_flutter_nodded_ids_key: String::from(LEGACY_FLUTTER_NODDED_IDS_KEY),
        saved_ids_key: String::from(USER_DEFAULTS_SAVED_IDS_KEY),
        legacy_flutter_saved_ids_key: String::from(LEGACY_FLUTTER_SAVED_IDS_KEY),
        saved_snapshots_key: String::from(USER_DEFAULTS_SAVED_SNAPSHOTS_KEY),
        legacy_flutter_saved_snapshots_key: String::from(LEGACY_FLUTTER_SAVED_SNAPSHOTS_KEY),
        visit_note_key: String::from(USER_DEFAULTS_VISIT_NOTE_KEY),
        legacy_flutter_visit_note_key: String::from(LEGACY_FLUTTER_VISIT_NOTE_KEY),
        offline_edition_cache_filename: String::from(OFFLINE_EDITION_CACHE_FILENAME),
        legacy_edition_cache_keys_to_purge: vec![
            String::from(LEGACY_USER_DEFAULTS_EDITION_CACHE_KEY),
            String::from(LEGACY_FLUTTER_EDITION_CACHE_KEY),
        ],
    }
}

/// Normalizes a filter tag string (`"All Cancer Advances"`, `"Saved"`, the 13 `CancerTag` labels,
/// plus legacy `"GI"` -> `"Colorectal & GI"` and `"Blood"` -> `"Blood & Marrow"` aliases),
/// falling back to `"All Cancer Advances"` for unrecognized strings.
#[uniffi::export]
#[must_use]
pub fn normalize_filter_tag(raw_tag: Option<String>) -> String {
    let Some(raw) = raw_tag else {
        return String::from(ALL_CANCER_ADVANCES_FILTER);
    };
    normalize_filter_tag_str(&raw)
}

#[must_use]
pub(crate) fn normalize_filter_tag_str(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == ALL_CANCER_ADVANCES_FILTER || trimmed == SAVED_STORIES_FILTER {
        return String::from(trimmed);
    }
    if let Some(tag) = CancerTag::from_wire_or_legacy_alias(trimmed) {
        return String::from(tag.as_str());
    }
    String::from(ALL_CANCER_ADVANCES_FILTER)
}

fn parse_text_scale_json_value(val: Option<&serde_json::Value>) -> f64 {
    let Some(v) = val else {
        return 1.0;
    };
    if let Some(n) = v.as_f64() {
        return normalize_text_scale(n);
    }
    if let Some(s) = v.as_str()
        && let Ok(parsed) = s.trim().parse::<f64>()
    {
        return normalize_text_scale(parsed);
    }
    1.0
}

/// Decodes `chairside_comfort_preferences_v1` from either its JSON wire format
/// (`{"paperMode":true,"textScale":1.4,"thumbAlignment":"left","cancerTag":"Colorectal & GI"}`)
/// or the legacy pipe-delimited format (`"paper|1.2|left|GI"`), safely defaulting any corrupt
/// or out-of-range fields without failing.
#[uniffi::export]
#[must_use]
pub fn decode_comfort_preferences(raw: Option<String>) -> ComfortPreferences {
    let Some(raw_str) = raw else {
        return ComfortPreferences::default();
    };
    let trimmed = raw_str.trim();
    if trimmed.is_empty() {
        return ComfortPreferences::default();
    }

    if let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let paper_mode = obj
            .get("paperMode")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let text_scale = parse_text_scale_json_value(obj.get("textScale"));
        let thumb_alignment = obj
            .get("thumbAlignment")
            .and_then(serde_json::Value::as_str)
            .map_or(ThumbAlignment::Right, ThumbAlignment::from_wire_str);
        let cancer_tag = obj
            .get("cancerTag")
            .and_then(serde_json::Value::as_str)
            .map_or_else(
                || String::from(ALL_CANCER_ADVANCES_FILTER),
                normalize_filter_tag_str,
            );
        return ComfortPreferences {
            paper_mode,
            text_scale,
            thumb_alignment,
            cancer_tag,
        };
    }

    // Best-effort migration from legacy pipe-delimited string (`paper|1.2|left|GI`).
    let parts: Vec<&str> = trimmed.split('|').collect();
    if parts.len() == 4 {
        let paper_mode = parts[0].trim() == "paper";
        let text_scale = parts[1]
            .trim()
            .parse::<f64>()
            .map_or(1.0, normalize_text_scale);
        let thumb_alignment = ThumbAlignment::from_wire_str(parts[2]);
        let cancer_tag = normalize_filter_tag_str(parts[3]);
        return ComfortPreferences {
            paper_mode,
            text_scale,
            thumb_alignment,
            cancer_tag,
        };
    }

    ComfortPreferences::default()
}

/// Encodes [`ComfortPreferences`] to exact `chairside_comfort_preferences_v1` JSON wire format.
#[uniffi::export]
#[must_use]
pub fn encode_comfort_preferences(prefs: &ComfortPreferences) -> String {
    let normalized_scale = normalize_text_scale(prefs.text_scale);
    let normalized_tag = normalize_filter_tag_str(&prefs.cancer_tag);
    let wire = WireComfortPreferences {
        paper_mode: prefs.paper_mode,
        text_scale: normalized_scale,
        thumb_alignment: prefs.thumb_alignment.as_wire_str(),
        cancer_tag: &normalized_tag,
    };
    serde_json::to_string(&wire).unwrap_or_else(|_| {
        String::from(
            r#"{"paperMode":false,"textScale":1.0,"thumbAlignment":"right","cancerTag":"All Cancer Advances"}"#,
        )
    })
}

/// Deduplicates, trims, removes blank entries, and lexicographically sorts a list of story IDs
/// (`chairside_nodded_ids_v1` / `chairside_saved_ids_v1`).
#[uniffi::export]
#[must_use]
pub fn normalize_story_id_list(ids: Vec<String>) -> Vec<String> {
    let mut set = BTreeSet::new();
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            set.insert(String::from(trimmed));
        }
    }
    set.into_iter().collect()
}

/// Decodes a persisted story ID list (`chairside_nodded_ids_v1` or `chairside_saved_ids_v1`)
/// from a JSON string array (`["id1","id2"]`), legacy Flutter list-prefixed JSON string,
/// or newline/comma-separated fallback.
#[uniffi::export]
#[must_use]
pub fn decode_story_id_list(raw_json: Option<String>) -> Vec<String> {
    let Some(raw) = raw_json else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let stripped = trimmed
        .strip_prefix(FLUTTER_LEGACY_LIST_PREFIX)
        .unwrap_or(trimmed)
        .trim();
    if let Ok(parsed) = serde_json::from_str::<Vec<serde_json::Value>>(stripped) {
        let strings: Vec<String> = parsed
            .into_iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        return normalize_story_id_list(strings);
    }
    Vec::new()
}

/// Encodes a normalized story ID list into deterministic sorted JSON (`["id1","id2"]`).
#[uniffi::export]
#[must_use]
pub fn encode_story_id_list(ids: Vec<String>) -> String {
    let normalized = normalize_story_id_list(ids);
    serde_json::to_string(&normalized).unwrap_or_else(|_| String::from("[]"))
}

/// Toggles a `story_id` inside a local ID set (`Quiet Nod` toggle) with deterministic sorting.
#[uniffi::export]
#[must_use]
pub fn toggle_story_id_in_list(ids: Vec<String>, story_id: &str) -> Vec<String> {
    let target = story_id.trim();
    if target.is_empty() {
        return normalize_story_id_list(ids);
    }
    let mut set: BTreeSet<String> = normalize_story_id_list(ids).into_iter().collect();
    if !set.remove(target) {
        set.insert(String::from(target));
    }
    set.into_iter().collect()
}

/// Decodes `chairside_saved_snapshots_v1` (`Map<String, SavedStoryEntry>` JSON object),
/// skipping any malformed individual snapshot without losing valid saved stories.
#[uniffi::export]
#[must_use]
pub fn decode_saved_snapshots_json(raw_json: Option<String>) -> Vec<SavedStoryEntry> {
    let Some(raw) = raw_json else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed)
    else {
        return Vec::new();
    };

    let mut entries = Vec::with_capacity(map.len());
    let mut seen_ids = BTreeSet::new();

    for (map_key, value) in map {
        let Some(entry_obj) = value.as_object() else {
            continue;
        };
        let Some(story_val) = entry_obj.get("story") else {
            continue;
        };
        let Some(mut story) = ReaderStory::from_json_value(story_val, false) else {
            continue;
        };
        let key_trimmed = map_key.trim();
        if story.id.is_empty() && !key_trimmed.is_empty() {
            story.id = String::from(key_trimmed);
        }
        if story.id.is_empty() || !seen_ids.insert(story.id.clone()) {
            continue;
        }
        let question = entry_obj
            .get("question")
            .and_then(serde_json::Value::as_str)
            .map(clamp_clinic_question)
            .unwrap_or_default();
        let saved_at = entry_obj
            .get("saved_at")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| parse_utc_timestamp(s).is_some())
            .map(String::from);

        entries.push(SavedStoryEntry {
            story,
            question,
            saved_at,
            is_inactive: false,
            inactive_banner_text: None,
        });
    }

    entries
}

/// Encodes [`SavedStoryEntry`] items to exact `chairside_saved_snapshots_v1` JSON object format
/// (`{"<story_id>": {"story": {...}, "question": "...", "saved_at": "..."}}`).
#[uniffi::export]
#[must_use]
pub fn encode_saved_snapshots_json(entries: &[SavedStoryEntry]) -> String {
    let mut map = BTreeMap::new();
    for entry in entries {
        let id = entry.story.id.trim();
        if id.is_empty() {
            continue;
        }
        let mut obj = serde_json::Map::new();
        obj.insert(String::from("story"), entry.story.to_json_value());
        let clamped_q = clamp_clinic_question(&entry.question);
        if !clamped_q.is_empty() {
            obj.insert(
                String::from("question"),
                serde_json::Value::String(clamped_q),
            );
        }
        if let Some(saved_at) = entry.saved_at.as_deref().map(str::trim)
            && parse_utc_timestamp(saved_at).is_some()
        {
            obj.insert(
                String::from("saved_at"),
                serde_json::Value::String(String::from(saved_at)),
            );
        }
        map.insert(String::from(id), serde_json::Value::Object(obj));
    }
    serde_json::to_string(&map).unwrap_or_else(|_| String::from("{}"))
}

/// Decodes `chairside_visit_note_v1`, clamping to 280 Unicode extended grapheme clusters.
#[uniffi::export]
#[must_use]
pub fn decode_visit_note(raw: Option<String>) -> String {
    let Some(s) = raw else {
        return String::new();
    };
    clamp_clinic_question(&s)
}

/// Encodes `chairside_visit_note_v1` (`None` when blank so `NSUserDefaults` removes the key,
/// matching `FeedNotifier._persistGeneralNote`).
#[uniffi::export]
#[must_use]
pub fn encode_visit_note(raw: &str) -> Option<String> {
    let clamped = clamp_clinic_question(raw);
    if clamped.is_empty() {
        None
    } else {
        Some(clamped)
    }
}

/// Hydrates all 5 `NSUserDefaults` `v1` reader domains with automatic fallback/merge from
/// legacy `flutter.`-prefixed keys so upgrading an existing `com.readchairside.app` install
/// preserves 100% of comfort settings, quiet nods, saved bookmarks, snapshots, and clinic questions.
#[uniffi::export]
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn hydrate_local_reader_state(
    comfort_v1_raw: Option<String>,
    legacy_flutter_comfort_raw: Option<String>,
    nodded_ids_v1: Vec<String>,
    legacy_flutter_nodded_ids: Vec<String>,
    saved_ids_v1: Vec<String>,
    legacy_flutter_saved_ids: Vec<String>,
    saved_snapshots_v1_raw: Option<String>,
    legacy_flutter_saved_snapshots_raw: Option<String>,
    visit_note_v1_raw: Option<String>,
    legacy_flutter_visit_note_raw: Option<String>,
) -> HydratedLocalState {
    let effective_comfort_raw = comfort_v1_raw
        .filter(|s| !s.trim().is_empty())
        .or_else(|| legacy_flutter_comfort_raw.filter(|s| !s.trim().is_empty()));
    let comfort_preferences = decode_comfort_preferences(effective_comfort_raw);
    let encoded_comfort_preferences_json = encode_comfort_preferences(&comfort_preferences);

    let mut all_nodded = nodded_ids_v1;
    all_nodded.extend(legacy_flutter_nodded_ids);
    let nodded_ids = normalize_story_id_list(all_nodded);

    let primary_snapshots = decode_saved_snapshots_json(saved_snapshots_v1_raw);
    let legacy_snapshots = decode_saved_snapshots_json(legacy_flutter_saved_snapshots_raw);

    let mut snapshot_by_id: BTreeMap<String, SavedStoryEntry> = BTreeMap::new();
    for entry in legacy_snapshots {
        snapshot_by_id.insert(entry.story.id.clone(), entry);
    }
    // Canonical v1 snapshots take precedence over legacy `flutter.` snapshots on duplicate IDs,
    // while preserving any non-empty legacy question if the new entry's question was blank.
    for mut entry in primary_snapshots {
        if entry.question.is_empty()
            && let Some(prev) = snapshot_by_id.get(&entry.story.id)
            && !prev.question.is_empty()
        {
            entry.question.clone_from(&prev.question);
        }
        if entry.saved_at.is_none()
            && let Some(prev) = snapshot_by_id.get(&entry.story.id)
            && prev.saved_at.is_some()
        {
            entry.saved_at.clone_from(&prev.saved_at);
        }
        snapshot_by_id.insert(entry.story.id.clone(), entry);
    }

    let mut all_saved = saved_ids_v1;
    all_saved.extend(legacy_flutter_saved_ids);
    all_saved.extend(snapshot_by_id.keys().cloned());
    let saved_ids = normalize_story_id_list(all_saved);

    let saved_snapshots: Vec<SavedStoryEntry> = snapshot_by_id.into_values().collect();
    let encoded_saved_snapshots_json = encode_saved_snapshots_json(&saved_snapshots);

    let primary_note = decode_visit_note(visit_note_v1_raw);
    let general_visit_note = if primary_note.is_empty() {
        decode_visit_note(legacy_flutter_visit_note_raw)
    } else {
        primary_note
    };

    HydratedLocalState {
        comfort_preferences,
        nodded_ids,
        saved_ids,
        saved_snapshots,
        general_visit_note,
        encoded_comfort_preferences_json,
        encoded_saved_snapshots_json,
    }
}
