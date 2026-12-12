//! Module 2b (`FeedEngine`): Zero-PII PostgREST feed parsing (`limit=360`), `https://`
//! `primary_source_url` enforcement with graceful row quarantine, pure in-memory diagnosis
//! and `Saved` filtering with `SESSION_CAP = 6` calm session batching, `EndOfFeedCard` and
//! empty-state metadata, and offline-safe `SavedStoryEntry` retraction/removal reconciliation.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use chairside_types::{
    ALL_CANCER_ADVANCES_FILTER, ApprovalPathway, CANCER_TAG_LABELS, CANONICAL_EDITORIAL_EMAIL,
    CANONICAL_IOS_BUNDLE_ID, CANONICAL_PUBLIC_ORIGIN, CancerTag, EditorialStatus, EvidenceStage,
    FEED_FETCH_LIMIT, Jurisdiction, RetractionStatus, SAVED_STORIES_FILTER, SESSION_CAP,
    is_opaque_supabase_api_key,
};
use serde::{Deserialize, Serialize};

use crate::error::ChairsideCoreError;
use crate::persistence::{
    encode_saved_snapshots_json, encode_story_id_list, normalize_filter_tag_str,
    normalize_story_id_list,
};
use crate::utc_date::{format_iso_calendar_date, parse_utc_timestamp};
use crate::visit_prep::clamp_clinic_question;

/// Locked single unparameterized PostgREST path and query string for zero-PII public feed reads.
pub const PUBLISHED_STORIES_FEED_PATH_AND_QUERY: &str =
    "/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360";

/// HTTP request timeout in seconds enforced on every feed fetch (`AppConfig.httpTimeout`).
pub const FEED_HTTP_TIMEOUT_SECONDS: u32 = 12;

/// Offline edition cache staleness threshold in seconds (`7` days).
pub const STALE_CACHE_THRESHOLD_SECONDS: i64 = 7 * 86_400;

/// Locked number of canonical `public.cancer_tag` diagnosis categories (`13`).
pub const ALL_DIAGNOSIS_TAGS_COUNT: usize = CANCER_TAG_LABELS.len();

/// Home-screen and masthead application title (zero oncology words on home screen).
pub const APP_TITLE: &str = "Chairside";

/// Masthead companion subtitle (`QuietPresenceHeader`).
pub const QUIET_COMPANY_LINE: &str = "Curated for quiet company in the chair";

/// Masthead educational disclaimer line (`QuietPresenceHeader`).
pub const HEADER_DISCLAIMER_LINE: &str =
    "Curated oncology research summaries \u{00B7} Educational only, not medical advice";

/// Terminal resting heading on `EndOfFeedCard` for live/filtered editions.
pub const CAUGHT_UP_MESSAGE: &str = "You're all caught up for today. Rest easy.";

/// Terminal resting heading on `EndOfFeedCard` in the `Saved` Clinic Visit Prep view.
pub const SAVED_END_OF_FEED_MESSAGE: &str = "End of your saved stories";

/// Concise medical-disclaimer footer on `EndOfFeedCard`.
pub const END_OF_FEED_DISCLAIMER: &str = "For informational reading only, not medical advice. Always discuss treatment options with your oncologist or care team.";

/// Calm banner shown when serving `chairside_cached_edition_v2.json` offline.
pub const OFFLINE_CACHE_BANNER_TEXT: &str = "Offline - showing your last saved edition";

/// Secondary notice shown inside the offline banner when `cached_at` is older than 7 days.
pub const STALE_CACHE_NOTICE_TEXT: &str = "Saved edition is more than 7 days old.";

/// Locked care-team verification banner shown on saved stories absent from a live 360-story fetch.
pub const INACTIVE_SAVED_STORY_BANNER_TEXT: &str = "Verify status with your care team: this summary is no longer active in the live Chairside feed";

/// Verbatim non-device medical disclaimer (`AboutSafetySheet` & Clinic Visit Prep export footer).
pub const MEDICAL_DISCLAIMER_VERBATIM: &str = "Chairside is not a medical device and does not diagnose, treat, cure, or prevent any medical condition.";

/// Verbatim clinician discussion guidance (`AboutSafetySheet` & Clinic Visit Prep export footer).
pub const CLINICIAN_GUIDANCE: &str = "Chairside shares plain-language summaries of published cancer research for informational reading only. Always discuss treatments, clinical trials, and side effects with your oncologist or care team before making any care decisions.";

/// Editorial masthead credit (`AboutSafetySheet`).
pub const EDITORIAL_MASTHEAD: &str = "Chairside Editorial Desk";

/// Canonical public privacy policy URL.
pub const PRIVACY_POLICY_URL: &str = "https://readchairside.com/privacy";

/// Canonical public editorial standards URL.
pub const EDITORIAL_STANDARDS_URL: &str = "https://readchairside.com/editorial-standards";

/// FFI-exported 13-category `CancerTag` enum matching PostgreSQL `public.cancer_tag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum ReaderCancerTag {
    Breast,
    Lung,
    ColorectalAndGi,
    BloodAndMarrow,
    Prostate,
    Gynecologic,
    Melanoma,
    KidneyAndBladder,
    BrainAndCns,
    HeadAndNeck,
    Sarcoma,
    OtherAndMultiCancer,
    SupportiveCare,
}

impl From<CancerTag> for ReaderCancerTag {
    fn from(tag: CancerTag) -> Self {
        match tag {
            CancerTag::Breast => Self::Breast,
            CancerTag::Lung => Self::Lung,
            CancerTag::ColorectalAndGi => Self::ColorectalAndGi,
            CancerTag::BloodAndMarrow => Self::BloodAndMarrow,
            CancerTag::Prostate => Self::Prostate,
            CancerTag::Gynecologic => Self::Gynecologic,
            CancerTag::Melanoma => Self::Melanoma,
            CancerTag::KidneyAndBladder => Self::KidneyAndBladder,
            CancerTag::BrainAndCns => Self::BrainAndCns,
            CancerTag::HeadAndNeck => Self::HeadAndNeck,
            CancerTag::Sarcoma => Self::Sarcoma,
            CancerTag::OtherAndMultiCancer => Self::OtherAndMultiCancer,
            CancerTag::SupportiveCare => Self::SupportiveCare,
        }
    }
}

impl From<ReaderCancerTag> for CancerTag {
    fn from(tag: ReaderCancerTag) -> Self {
        match tag {
            ReaderCancerTag::Breast => Self::Breast,
            ReaderCancerTag::Lung => Self::Lung,
            ReaderCancerTag::ColorectalAndGi => Self::ColorectalAndGi,
            ReaderCancerTag::BloodAndMarrow => Self::BloodAndMarrow,
            ReaderCancerTag::Prostate => Self::Prostate,
            ReaderCancerTag::Gynecologic => Self::Gynecologic,
            ReaderCancerTag::Melanoma => Self::Melanoma,
            ReaderCancerTag::KidneyAndBladder => Self::KidneyAndBladder,
            ReaderCancerTag::BrainAndCns => Self::BrainAndCns,
            ReaderCancerTag::HeadAndNeck => Self::HeadAndNeck,
            ReaderCancerTag::Sarcoma => Self::Sarcoma,
            ReaderCancerTag::OtherAndMultiCancer => Self::OtherAndMultiCancer,
            ReaderCancerTag::SupportiveCare => Self::SupportiveCare,
        }
    }
}

/// Validated zero-PII PostgREST HTTP GET specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FeedRequestSpec {
    pub url: String,
    pub apikey_header: String,
    pub authorization_header: String,
    pub timeout_seconds: u32,
}

/// All locked editorial, safety, disclaimer, and canonical URL strings exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderCopyConstants {
    pub ios_bundle_id: String,
    pub public_origin: String,
    pub app_title: String,
    pub quiet_company_line: String,
    pub header_disclaimer_line: String,
    pub caught_up_message: String,
    pub saved_end_of_feed_message: String,
    pub end_of_feed_disclaimer: String,
    pub offline_cache_banner_text: String,
    pub stale_cache_notice_text: String,
    pub inactive_saved_story_banner_text: String,
    pub medical_disclaimer_verbatim: String,
    pub clinician_guidance: String,
    pub editorial_masthead: String,
    pub privacy_policy_url: String,
    pub editorial_standards_url: String,
    pub editorial_email: String,
    pub published_stories_path_and_query: String,
    pub session_cap: u32,
    pub feed_fetch_limit: u32,
}

/// Validated public reader story record exported across `UniFFI`, carrying all 23 safe
/// `public.published_stories` columns plus precomputed display & VoiceOver metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReaderStory {
    pub id: String,
    pub edition_date: Option<String>,
    pub status: String,
    pub badge: String,
    pub formatted_badge: String,
    pub spoken_badge: String,
    pub cancer_tag: String,
    pub cancer_tag_enum: ReaderCancerTag,
    pub headline: String,
    pub why_it_matters: String,
    pub layer_two_body: String,
    pub study_context: String,
    pub primary_source_label: String,
    pub primary_source_url: String,
    pub source_name: Option<String>,
    pub resolved_source_name: String,
    pub source_published_at: Option<String>,
    pub published_at: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub formatted_date: Option<String>,
    pub evidence_stage: Option<String>,
    pub jurisdiction: Option<String>,
    pub jurisdiction_badge: Option<String>,
    pub approval_pathway: Option<String>,
    pub is_accelerated_approval: bool,
    pub is_supportive_care: bool,
    pub nod_count: u32,
    pub retraction_status: String,
    pub correction_note: Option<String>,
    pub has_correction_note: bool,
}

/// Locally persisted saved story snapshot + private clinic question + live reconciliation status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SavedStoryEntry {
    pub story: ReaderStory,
    pub question: String,
    pub saved_at: Option<String>,
    pub is_inactive: bool,
    pub inactive_banner_text: Option<String>,
}

/// Parsed edition corpus (`limit=360` PostgREST feed or `chairside_cached_edition_v2.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ParsedEdition {
    pub edition_date: String,
    pub formatted_edition_date: Option<String>,
    pub cached_at: Option<String>,
    pub stories: Vec<ReaderStory>,
    pub quarantined_row_count: u32,
}

/// Output of reconciling local `SavedStoryEntry` snapshots against an in-memory edition corpus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SavedReconciliationResult {
    pub saved_ids: Vec<String>,
    pub saved_entries: Vec<SavedStoryEntry>,
    pub inactive_saved_ids: Vec<String>,
    pub changed_snapshots: bool,
    pub encoded_saved_ids_json: String,
    pub encoded_snapshots_json: String,
}

/// Terminal `EndOfFeedCard` copy and batching metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct EndOfFeedCardMeta {
    pub heading: String,
    pub disclaimer: String,
    pub is_saved_view: bool,
    pub show_refresh_button: bool,
    pub has_next_calm_batch: bool,
    pub next_batch_index: Option<u32>,
}

/// Distinguishes why the current filtered feed view has zero visible cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum EmptyFeedKind {
    SavedEmpty,
    ServerEmpty,
    DiagnosisEmpty,
}

/// Calm empty-state card copy (`_EmptyFilterCard`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct EmptyFeedCardMeta {
    pub kind: EmptyFeedKind,
    pub headline: String,
    pub detail: String,
    pub action_label: String,
}

/// Formatted `_EditionFreshnessBar` visible text, VoiceOver spoken label, and `>7d` staleness flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct EditionFreshnessStamp {
    pub visible_text: String,
    pub accessibility_label: String,
    pub is_stale_cache: bool,
}

/// Complete, pure in-memory projection of one reading session (`SESSION_CAP = 6` for live/topic
/// views, full saved list for `Saved` Clinic Visit Prep view).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FeedSessionView {
    pub visible_stories: Vec<ReaderStory>,
    pub saved_entries: Vec<SavedStoryEntry>,
    pub inactive_saved_ids: Vec<String>,
    pub saved_count: u32,
    pub total_matching_stories: u32,
    pub session_cap: u32,
    pub batch_index: u32,
    pub has_next_calm_batch: bool,
    pub next_batch_index: Option<u32>,
    pub is_saved_view: bool,
    pub has_active_filter: bool,
    pub active_filter_label: String,
    pub active_filter_strip_text: Option<String>,
    pub filter_button_accessibility_label: String,
    pub end_of_feed_card: Option<EndOfFeedCardMeta>,
    pub empty_state: Option<EmptyFeedCardMeta>,
}

fn split_https_host_and_rest(raw: &str) -> Option<(&str, &str)> {
    let trimmed = raw.trim();
    if trimmed.len() < 9
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    let scheme = trimmed.get(0..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let after_scheme = trimmed.get(8..)?;
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = after_scheme.get(0..authority_end)?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = if let Some(colon_idx) = authority.rfind(':') {
        let port_str = authority.get(colon_idx + 1..)?;
        if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port: u32 = port_str.parse().ok()?;
        if !(1..=65535).contains(&port) {
            return None;
        }
        authority.get(0..colon_idx)?
    } else {
        authority
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    let rest = after_scheme.get(authority_end..)?;
    Some((host, rest))
}

#[must_use]
pub(crate) fn is_valid_https_url(raw: &str) -> bool {
    split_https_host_and_rest(raw).is_some()
}

fn matches_host_domain(host_lower: &str, domain: &str) -> bool {
    host_lower == domain
        || (host_lower.len() > domain.len()
            && host_lower.ends_with(domain)
            && host_lower
                .as_bytes()
                .get(host_lower.len() - domain.len() - 1)
                == Some(&b'.'))
}

/// Resolves concise primary-source attribution for Layer 1 (`Story.resolvedSourceName` in `chairside/app`).
#[must_use]
pub fn resolve_primary_source_name(source_name: Option<&str>, primary_source_url: &str) -> String {
    if let Some(explicit) = source_name.map(str::trim)
        && !explicit.is_empty()
        && !explicit.eq_ignore_ascii_case("primary source")
    {
        return String::from(explicit);
    }

    let host_lower = split_https_host_and_rest(primary_source_url)
        .map(|(h, _)| h.to_ascii_lowercase())
        .unwrap_or_default();

    if matches_host_domain(&host_lower, "fda.gov") {
        return String::from("U.S. FDA");
    }
    if matches_host_domain(&host_lower, "pubmed.ncbi.nlm.nih.gov")
        || matches_host_domain(&host_lower, "ncbi.nlm.nih.gov")
    {
        return String::from("PubMed");
    }
    if matches_host_domain(&host_lower, "europepmc.org") {
        return String::from("Europe PMC");
    }
    if matches_host_domain(&host_lower, "clinicaltrials.gov") {
        return String::from("ClinicalTrials.gov");
    }
    if matches_host_domain(&host_lower, "cancer.gov") {
        return String::from("NCI");
    }
    if matches_host_domain(&host_lower, "asco.org") {
        return String::from("ASCO");
    }
    if matches_host_domain(&host_lower, "esmo.org") {
        return String::from("ESMO");
    }
    if matches_host_domain(&host_lower, "nejm.org") {
        return String::from("NEJM");
    }
    if matches_host_domain(&host_lower, "thelancet.com") {
        return String::from("The Lancet");
    }
    if matches_host_domain(&host_lower, "jamanetwork.com") {
        return String::from("JAMA Oncology");
    }
    if matches_host_domain(&host_lower, "ema.europa.eu") {
        return String::from("European Medicines Agency");
    }
    if matches_host_domain(&host_lower, "gov.uk") {
        return String::from("UK MHRA");
    }
    if matches_host_domain(&host_lower, "canada.ca") {
        return String::from("Health Canada");
    }
    if matches_host_domain(&host_lower, "bmj.com") {
        return String::from("BMJ");
    }
    if matches_host_domain(&host_lower, "nature.com") {
        return String::from("Nature Medicine");
    }
    if matches_host_domain(&host_lower, "cochranelibrary.com") {
        return String::from("Cochrane Library");
    }

    let cleaned = host_lower.strip_prefix("www.").unwrap_or(&host_lower);
    if cleaned.is_empty() {
        String::from("Primary Source")
    } else {
        String::from(cleaned)
    }
}

fn format_spoken_badge(formatted_badge: &str) -> String {
    let parts: Vec<&str> = formatted_badge
        .split('\u{00B7}')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        String::from(formatted_badge)
    } else {
        parts.join(", ")
    }
}

impl ReaderStory {
    /// Parses and validates a single JSON object into a [`ReaderStory`].
    /// When `enforce_live_publication_gate` is `true`, non-`published` or non-`clear` rows are rejected.
    #[must_use]
    pub(crate) fn from_json_value(
        val: &serde_json::Value,
        enforce_live_publication_gate: bool,
    ) -> Option<Self> {
        let obj = val.as_object()?;

        let id = obj.get("id")?.as_str()?.trim();
        if id.is_empty() {
            return None;
        }
        let badge = obj.get("badge")?.as_str()?;
        let raw_cancer_tag = obj.get("cancer_tag")?.as_str()?;
        let cancer_tag_typed = CancerTag::from_wire_or_legacy_alias(raw_cancer_tag)?;

        let headline = obj.get("headline")?.as_str()?;
        if headline.trim().is_empty() {
            return None;
        }
        let why_it_matters = obj.get("why_it_matters")?.as_str()?;
        let layer_two_body = obj.get("layer_two_body")?.as_str()?;
        let study_context = obj.get("study_context")?.as_str()?;
        let primary_source_label = obj.get("primary_source_label")?.as_str()?;
        let primary_source_url = obj.get("primary_source_url")?.as_str()?.trim();
        if !is_valid_https_url(primary_source_url) {
            return None;
        }

        let status_enum = match obj.get("status") {
            None | Some(serde_json::Value::Null) => EditorialStatus::Published,
            Some(v) => EditorialStatus::from_wire(v.as_str()?.trim())?,
        };
        let retraction_enum = match obj.get("retraction_status") {
            None | Some(serde_json::Value::Null) => RetractionStatus::Clear,
            Some(v) => RetractionStatus::from_wire(v.as_str()?.trim())?,
        };
        if enforce_live_publication_gate
            && (status_enum != EditorialStatus::Published || !retraction_enum.is_clear())
        {
            return None;
        }

        let evidence_stage = match obj.get("evidence_stage") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let s = v.as_str()?.trim();
                if s.is_empty() {
                    None
                } else {
                    Some(String::from(EvidenceStage::from_wire(s)?.as_str()))
                }
            }
        };

        let jurisdiction_typed = match obj.get("jurisdiction") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let s = v.as_str()?.trim();
                if s.is_empty() {
                    None
                } else {
                    let upper = s.to_ascii_uppercase();
                    Some(Jurisdiction::from_wire(&upper)?)
                }
            }
        };

        let approval_pathway_typed = match obj.get("approval_pathway") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let s = v.as_str()?.trim();
                if s.is_empty() {
                    None
                } else {
                    let lower = s.to_ascii_lowercase();
                    Some(ApprovalPathway::from_wire(&lower)?)
                }
            }
        };

        let is_supportive_care = match obj.get("is_supportive_care") {
            Some(serde_json::Value::Bool(b)) => *b,
            _ => cancer_tag_typed.is_supportive_care(),
        };

        let nod_count = match obj.get("nod_count") {
            None | Some(serde_json::Value::Null) => 0,
            Some(v) => {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .unwrap_or(0)
                    .max(0);
                u32::try_from(n).unwrap_or(u32::MAX)
            }
        };

        let optional_non_empty_str = |key: &str| -> Option<String> {
            obj.get(key)
                .and_then(serde_json::Value::as_str)
                .map(String::from)
        };

        let edition_date = optional_non_empty_str("edition_date");
        let source_name = optional_non_empty_str("source_name");
        let source_published_at = optional_non_empty_str("source_published_at");
        let published_at = optional_non_empty_str("published_at");
        let created_at = optional_non_empty_str("created_at");
        let updated_at = optional_non_empty_str("updated_at");
        let correction_note = optional_non_empty_str("correction_note");

        let formatted_badge = badge.replace(" - ", " \u{00B7} ");
        let spoken_badge = format_spoken_badge(&formatted_badge);
        let resolved_source_name =
            resolve_primary_source_name(source_name.as_deref(), primary_source_url);
        let formatted_date = source_published_at
            .as_deref()
            .and_then(format_iso_calendar_date)
            .or_else(|| published_at.as_deref().and_then(format_iso_calendar_date));
        let jurisdiction_badge = jurisdiction_typed
            .and_then(Jurisdiction::regulatory_badge)
            .map(String::from);
        let is_accelerated_approval =
            approval_pathway_typed.is_some_and(ApprovalPathway::is_accelerated);
        let has_correction_note = correction_note
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());

        Some(Self {
            id: String::from(id),
            edition_date,
            status: String::from(status_enum.as_str()),
            badge: String::from(badge),
            formatted_badge,
            spoken_badge,
            cancer_tag: String::from(cancer_tag_typed.as_str()),
            cancer_tag_enum: ReaderCancerTag::from(cancer_tag_typed),
            headline: String::from(headline),
            why_it_matters: String::from(why_it_matters),
            layer_two_body: String::from(layer_two_body),
            study_context: String::from(study_context),
            primary_source_label: String::from(primary_source_label),
            primary_source_url: String::from(primary_source_url),
            source_name,
            resolved_source_name,
            source_published_at,
            published_at,
            created_at,
            updated_at,
            formatted_date,
            evidence_stage,
            jurisdiction: jurisdiction_typed.map(|j| String::from(j.as_str())),
            jurisdiction_badge,
            approval_pathway: approval_pathway_typed.map(|p| String::from(p.as_str())),
            is_accelerated_approval,
            is_supportive_care,
            nod_count,
            retraction_status: String::from(retraction_enum.as_str()),
            correction_note,
            has_correction_note,
        })
    }

    /// Serializes [`ReaderStory`] to a JSON object compatible with both `chairside_saved_snapshots_v1`
    /// (`Story.toJson()` in `chairside`) and `chairside_cached_edition_v2.json`.
    #[must_use]
    pub(crate) fn to_json_value(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert(
            String::from("id"),
            serde_json::Value::String(self.id.clone()),
        );
        if let Some(ed) = &self.edition_date {
            map.insert(
                String::from("edition_date"),
                serde_json::Value::String(ed.clone()),
            );
        }
        map.insert(
            String::from("status"),
            serde_json::Value::String(self.status.clone()),
        );
        map.insert(
            String::from("badge"),
            serde_json::Value::String(self.badge.clone()),
        );
        map.insert(
            String::from("cancer_tag"),
            serde_json::Value::String(self.cancer_tag.clone()),
        );
        map.insert(
            String::from("headline"),
            serde_json::Value::String(self.headline.clone()),
        );
        map.insert(
            String::from("why_it_matters"),
            serde_json::Value::String(self.why_it_matters.clone()),
        );
        map.insert(
            String::from("layer_two_body"),
            serde_json::Value::String(self.layer_two_body.clone()),
        );
        map.insert(
            String::from("study_context"),
            serde_json::Value::String(self.study_context.clone()),
        );
        map.insert(
            String::from("primary_source_label"),
            serde_json::Value::String(self.primary_source_label.clone()),
        );
        map.insert(
            String::from("primary_source_url"),
            serde_json::Value::String(self.primary_source_url.clone()),
        );
        if let Some(sn) = &self.source_name {
            map.insert(
                String::from("source_name"),
                serde_json::Value::String(sn.clone()),
            );
        }
        if let Some(spa) = &self.source_published_at {
            map.insert(
                String::from("source_published_at"),
                serde_json::Value::String(spa.clone()),
            );
        }
        if let Some(es) = &self.evidence_stage {
            map.insert(
                String::from("evidence_stage"),
                serde_json::Value::String(es.clone()),
            );
        }
        if let Some(j) = &self.jurisdiction {
            map.insert(
                String::from("jurisdiction"),
                serde_json::Value::String(j.clone()),
            );
        }
        if let Some(ap) = &self.approval_pathway {
            map.insert(
                String::from("approval_pathway"),
                serde_json::Value::String(ap.clone()),
            );
        }
        map.insert(
            String::from("is_supportive_care"),
            serde_json::Value::Bool(self.is_supportive_care),
        );
        map.insert(
            String::from("nod_count"),
            serde_json::Value::Number(serde_json::Number::from(self.nod_count)),
        );
        map.insert(
            String::from("retraction_status"),
            serde_json::Value::String(self.retraction_status.clone()),
        );
        if let Some(cn) = &self.correction_note {
            map.insert(
                String::from("correction_note"),
                serde_json::Value::String(cn.clone()),
            );
        }
        if let Some(pa) = &self.published_at {
            map.insert(
                String::from("published_at"),
                serde_json::Value::String(pa.clone()),
            );
        }
        if let Some(ca) = &self.created_at {
            map.insert(
                String::from("created_at"),
                serde_json::Value::String(ca.clone()),
            );
        }
        if let Some(ua) = &self.updated_at {
            map.insert(
                String::from("updated_at"),
                serde_json::Value::String(ua.clone()),
            );
        }
        serde_json::Value::Object(map)
    }

    #[must_use]
    pub(crate) fn display_epoch_seconds(&self) -> Option<i64> {
        self.source_published_at
            .as_deref()
            .and_then(parse_utc_timestamp)
            .or_else(|| self.published_at.as_deref().and_then(parse_utc_timestamp))
            .map(|ts| ts.epoch_seconds)
    }

    /// Pure on-device diagnosis filter predicate (`"All Cancer Advances"`, 13 `CancerTag` labels,
    /// legacy `"GI"` / `"Blood"`, and supportive-care flag union).
    #[must_use]
    pub fn matches_diagnosis_tag(&self, selected_tag: &str) -> bool {
        let trimmed = selected_tag.trim();
        if trimmed.is_empty() || trimmed == ALL_CANCER_ADVANCES_FILTER {
            return true;
        }
        let Some(target) = CancerTag::from_wire_or_legacy_alias(trimmed) else {
            return false;
        };
        if target == CancerTag::SupportiveCare {
            return self.is_supportive_care
                || self.cancer_tag_enum == ReaderCancerTag::SupportiveCare;
        }
        CancerTag::from(self.cancer_tag_enum) == target
    }
}

/// Returns all locked editorial, disclaimer, and canonical identifier constants.
#[uniffi::export]
#[must_use]
pub fn reader_copy_constants() -> ReaderCopyConstants {
    ReaderCopyConstants {
        ios_bundle_id: String::from(CANONICAL_IOS_BUNDLE_ID),
        public_origin: String::from(CANONICAL_PUBLIC_ORIGIN),
        app_title: String::from(APP_TITLE),
        quiet_company_line: String::from(QUIET_COMPANY_LINE),
        header_disclaimer_line: String::from(HEADER_DISCLAIMER_LINE),
        caught_up_message: String::from(CAUGHT_UP_MESSAGE),
        saved_end_of_feed_message: String::from(SAVED_END_OF_FEED_MESSAGE),
        end_of_feed_disclaimer: String::from(END_OF_FEED_DISCLAIMER),
        offline_cache_banner_text: String::from(OFFLINE_CACHE_BANNER_TEXT),
        stale_cache_notice_text: String::from(STALE_CACHE_NOTICE_TEXT),
        inactive_saved_story_banner_text: String::from(INACTIVE_SAVED_STORY_BANNER_TEXT),
        medical_disclaimer_verbatim: String::from(MEDICAL_DISCLAIMER_VERBATIM),
        clinician_guidance: String::from(CLINICIAN_GUIDANCE),
        editorial_masthead: String::from(EDITORIAL_MASTHEAD),
        privacy_policy_url: String::from(PRIVACY_POLICY_URL),
        editorial_standards_url: String::from(EDITORIAL_STANDARDS_URL),
        editorial_email: String::from(CANONICAL_EDITORIAL_EMAIL),
        published_stories_path_and_query: String::from(PUBLISHED_STORIES_FEED_PATH_AND_QUERY),
        session_cap: SESSION_CAP as u32,
        feed_fetch_limit: FEED_FETCH_LIMIT as u32,
    }
}

/// Returns all 13 canonical `cancer_tag` strings in locked display order.
#[uniffi::export]
#[must_use]
pub fn all_diagnosis_tags() -> Vec<String> {
    CANCER_TAG_LABELS.into_iter().map(String::from).collect()
}

/// Returns all 13 typed [`ReaderCancerTag`] variants in locked display order.
#[uniffi::export]
#[must_use]
pub fn all_reader_cancer_tags() -> Vec<ReaderCancerTag> {
    CancerTag::ALL
        .into_iter()
        .map(ReaderCancerTag::from)
        .collect()
}

/// Validates whether a diagnosis filter label matches one of the 13 canonical `cancer_tag` categories.
#[uniffi::export]
#[must_use]
pub fn is_canonical_diagnosis_tag(label: &str) -> bool {
    CancerTag::from_wire(label).is_some()
}

/// Normalizes a Supabase base URL (`AppConfig.normalizeBaseUrl`), enforcing `https://`,
/// non-empty host, zero userinfo, zero query parameters, zero fragments, and stripping trailing slashes.
/// Returns `""` when invalid.
#[uniffi::export]
#[must_use]
pub fn normalize_supabase_base_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim().trim_end_matches('/');
    let Some((host, rest)) = split_https_host_and_rest(trimmed) else {
        return String::new();
    };
    if rest.contains('?') || rest.contains('#') {
        return String::new();
    }
    let after_scheme = trimmed.get(8..).unwrap_or(host);
    format!("https://{after_scheme}")
}

/// Builds the single unparameterized PostgREST request specification against `public.published_stories`
/// (`limit=360`). Legacy JWT anon keys yield `Authorization: Bearer <key>`; opaque
/// `sb_publishable_` / `sb_secret_` keys yield an empty `authorization_header`. Fails fast when `SUPABASE_URL` (`https://`) or `SUPABASE_ANON_KEY` is missing or invalid.
#[uniffi::export]
pub fn build_published_stories_feed_request(
    supabase_url: &str,
    supabase_anon_key: &str,
    is_release_build: bool,
) -> Result<FeedRequestSpec, ChairsideCoreError> {
    let normalized_base = normalize_supabase_base_url(supabase_url);
    let trimmed_key = supabase_anon_key.trim();
    if normalized_base.is_empty() || trimmed_key.is_empty() {
        let mode_label = if is_release_build {
            "release"
        } else {
            "client"
        };
        return Err(ChairsideCoreError::InvalidReleaseConfig {
            detail: format!(
                "Missing valid HTTPS SUPABASE_URL or SUPABASE_ANON_KEY in {mode_label} build."
            ),
        });
    }
    // Opaque `sb_publishable_...` / `sb_secret_...` keys are not JWTs: hosted PostgREST returns
    // `HTTP 401` when they arrive as `Authorization: Bearer`, so they travel on `apikey` only and
    // `authorization_header` stays empty (the Swift client then omits the header entirely).
    let authorization_header = if is_opaque_supabase_api_key(trimmed_key) {
        String::new()
    } else {
        format!("Bearer {trimmed_key}")
    };
    Ok(FeedRequestSpec {
        url: format!("{normalized_base}{PUBLISHED_STORIES_FEED_PATH_AND_QUERY}"),
        apikey_header: String::from(trimmed_key),
        authorization_header,
        timeout_seconds: FEED_HTTP_TIMEOUT_SECONDS,
    })
}

fn infer_formatted_edition_date(edition_date: &str, stories: &[ReaderStory]) -> Option<String> {
    if let Some(direct) = format_iso_calendar_date(edition_date) {
        return Some(direct);
    }
    let first = stories.first()?;
    if let Some(ed) = first
        .edition_date
        .as_deref()
        .and_then(format_iso_calendar_date)
    {
        return Some(ed);
    }
    if let Some(pa) = first
        .published_at
        .as_deref()
        .and_then(format_iso_calendar_date)
    {
        return Some(pa);
    }
    first
        .source_published_at
        .as_deref()
        .and_then(format_iso_calendar_date)
}

fn parse_stories_array(
    items: &[serde_json::Value],
    enforce_live_publication_gate: bool,
) -> (Vec<ReaderStory>, u32) {
    let mut stories = Vec::with_capacity(items.len().min(FEED_FETCH_LIMIT));
    let mut quarantined: u32 = 0;
    let mut seen_ids = BTreeSet::new();

    for item in items {
        if stories.len() >= FEED_FETCH_LIMIT {
            break;
        }
        match ReaderStory::from_json_value(item, enforce_live_publication_gate) {
            Some(story) if seen_ids.insert(story.id.clone()) => {
                stories.push(story);
            }
            Some(_) | None => {
                quarantined = quarantined.saturating_add(1);
            }
        }
    }

    (stories, quarantined)
}

/// Parses a live PostgREST `GET /rest/v1/published_stories` JSON array response (`limit=360`),
/// enforcing `https://` `primary_source_url` and gracefully quarantining any malformed row.
#[uniffi::export]
pub fn parse_postgrest_stories_json(
    raw_json: &str,
    fetched_at_iso: Option<String>,
) -> Result<ParsedEdition, ChairsideCoreError> {
    let decoded: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|err| ChairsideCoreError::InvalidFeedJson {
            detail: format!("Invalid PostgREST JSON payload: {err}"),
        })?;
    let Some(items) = decoded.as_array() else {
        return Err(ChairsideCoreError::InvalidFeedJson {
            detail: String::from("Expected JSON array of published_stories rows."),
        });
    };

    let (stories, quarantined_row_count) = parse_stories_array(items, true);
    let edition_date = stories
        .iter()
        .filter_map(|s| s.edition_date.as_deref().map(str::trim))
        .find(|d| !d.is_empty())
        .map(String::from)
        .unwrap_or_default();
    let formatted_edition_date = infer_formatted_edition_date(&edition_date, &stories);
    let cached_at = fetched_at_iso
        .as_deref()
        .map(str::trim)
        .filter(|s| parse_utc_timestamp(s).is_some())
        .map(String::from);

    Ok(ParsedEdition {
        edition_date,
        formatted_edition_date,
        cached_at,
        stories,
        quarantined_row_count,
    })
}

/// Parses an `EditionPayload` JSON object (`chairside_cached_edition_v2.json`, legacy
/// `chairside_cached_edition_v1`, or `#if DEBUG` `sample_edition.json`), enforcing `https://`
/// `primary_source_url` and gracefully quarantining any malformed row.
#[uniffi::export]
pub fn parse_edition_cache_json(raw_json: &str) -> Result<ParsedEdition, ChairsideCoreError> {
    let decoded: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|err| ChairsideCoreError::InvalidFeedJson {
            detail: format!("Invalid edition JSON object: {err}"),
        })?;
    let Some(obj) = decoded.as_object() else {
        return Err(ChairsideCoreError::InvalidFeedJson {
            detail: String::from("Expected JSON object in EditionPayload."),
        });
    };
    let Some(raw_list) = obj.get("stories").and_then(serde_json::Value::as_array) else {
        return Err(ChairsideCoreError::InvalidFeedJson {
            detail: String::from("Expected \"stories\" array in EditionPayload."),
        });
    };

    let (stories, quarantined_row_count) = parse_stories_array(raw_list, true);
    let explicit_date = obj
        .get("edition_date")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    let edition_date = if explicit_date.is_empty() {
        stories
            .iter()
            .filter_map(|s| s.edition_date.as_deref().map(str::trim))
            .find(|d| !d.is_empty())
            .map(String::from)
            .unwrap_or_default()
    } else {
        String::from(explicit_date)
    };
    let formatted_edition_date = infer_formatted_edition_date(&edition_date, &stories);
    let cached_at = obj
        .get("cached_at")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| parse_utc_timestamp(s).is_some())
        .map(String::from);

    Ok(ParsedEdition {
        edition_date,
        formatted_edition_date,
        cached_at,
        stories,
        quarantined_row_count,
    })
}

/// Encodes a [`ParsedEdition`] into deterministic JSON for `chairside_cached_edition_v2.json`.
#[uniffi::export]
pub fn encode_edition_cache_json(edition: &ParsedEdition) -> Result<String, ChairsideCoreError> {
    let mut obj = serde_json::Map::new();
    obj.insert(
        String::from("edition_date"),
        serde_json::Value::String(edition.edition_date.clone()),
    );
    if let Some(cached_at) = edition
        .cached_at
        .as_deref()
        .map(str::trim)
        .filter(|s| parse_utc_timestamp(s).is_some())
    {
        obj.insert(
            String::from("cached_at"),
            serde_json::Value::String(String::from(cached_at)),
        );
    }
    let stories_json: Vec<serde_json::Value> = edition
        .stories
        .iter()
        .map(ReaderStory::to_json_value)
        .collect();
    obj.insert(
        String::from("stories"),
        serde_json::Value::Array(stories_json),
    );
    serde_json::to_string(&serde_json::Value::Object(obj)).map_err(|err| {
        ChairsideCoreError::SerializationFailure {
            detail: format!("Failed to serialize edition cache JSON: {err}"),
        }
    })
}

/// Guards `chairside_cached_edition_v2.json` against accidental wipe when a server returns `[]`
/// (`CachedRestFeedRepository.loadEdition`: never overwrite a valid non-empty cache with `[]`).
#[uniffi::export]
#[must_use]
pub fn should_overwrite_edition_cache(
    fresh_edition: &ParsedEdition,
    has_existing_valid_cache: bool,
) -> bool {
    !fresh_edition.stories.is_empty() || !has_existing_valid_cache
}

/// Pure, clock-free `> 7 days` staleness check (`EditionPayload.isStaleAt` in `chairside/app`).
#[uniffi::export]
#[must_use]
pub fn is_edition_cache_stale(cached_at_iso: Option<String>, now_utc_iso: &str) -> bool {
    let Some(cached_raw) = cached_at_iso else {
        return false;
    };
    let Some(cached_ts) = parse_utc_timestamp(&cached_raw) else {
        return false;
    };
    let Some(now_ts) = parse_utc_timestamp(now_utc_iso) else {
        return false;
    };
    now_ts.epoch_seconds.saturating_sub(cached_ts.epoch_seconds) > STALE_CACHE_THRESHOLD_SECONDS
}

fn format_updated_ago(cached_epoch: i64, now_epoch: i64) -> String {
    let diff = now_epoch.saturating_sub(cached_epoch);
    if now_epoch < cached_epoch || diff < 60 {
        return String::from("Updated just now");
    }
    let mins = diff / 60;
    if mins < 60 {
        return format!("Updated {mins}m ago");
    }
    let hours = diff / 3600;
    if hours < 24 {
        return format!("Updated {hours}h ago");
    }
    let days = diff / 86_400;
    format!("Updated {days}d ago")
}

/// Formats `_EditionFreshnessBar` visible and VoiceOver strings deterministically without clock syscalls.
#[uniffi::export]
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn format_edition_freshness_stamp(
    edition_date: &str,
    stories: &[ReaderStory],
    cached_at_iso: Option<String>,
    now_utc_iso: Option<String>,
    is_offline_cache: bool,
    refreshing: bool,
    selected_filter: &str,
    saved_count: u32,
) -> EditionFreshnessStamp {
    let edition_date_label = infer_formatted_edition_date(edition_date, stories);
    let is_stale_cache = is_offline_cache
        && now_utc_iso
            .as_deref()
            .is_some_and(|now| is_edition_cache_stale(cached_at_iso.clone(), now));

    let (base_text, base_spoken) = if is_offline_cache {
        let saved_date = cached_at_iso
            .as_deref()
            .and_then(format_iso_calendar_date)
            .or(edition_date_label);
        if let Some(d) = saved_date {
            (
                format!("Offline edition \u{00B7} saved {d}"),
                format!("Offline edition, saved {d}"),
            )
        } else {
            (
                String::from("Offline edition \u{00B7} saved locally"),
                String::from("Offline edition, saved locally"),
            )
        }
    } else {
        let live_date = edition_date_label.unwrap_or_else(|| String::from("Latest"));
        let updated_suffix = if refreshing {
            Some(String::from("Updating..."))
        } else if let (Some(c_iso), Some(n_iso)) =
            (cached_at_iso.as_deref(), now_utc_iso.as_deref())
            && let (Some(c_ts), Some(n_ts)) =
                (parse_utc_timestamp(c_iso), parse_utc_timestamp(n_iso))
        {
            Some(format_updated_ago(c_ts.epoch_seconds, n_ts.epoch_seconds))
        } else {
            None
        };
        if let Some(suffix) = updated_suffix {
            (
                format!("Edition: {live_date} \u{00B7} {suffix}"),
                format!("Edition, {live_date}, {suffix}"),
            )
        } else {
            (
                format!("Edition: {live_date}"),
                format!("Edition, {live_date}"),
            )
        }
    };

    let normalized_filter = normalize_filter_tag_str(selected_filter);
    let active_filter_label = if normalized_filter == ALL_CANCER_ADVANCES_FILTER {
        None
    } else if normalized_filter == SAVED_STORIES_FILTER {
        Some(format!("Saved ({saved_count})"))
    } else {
        Some(normalized_filter)
    };

    let (visible_text, accessibility_label) = if let Some(filter_lbl) = active_filter_label {
        (
            format!("{base_text} \u{00B7} {filter_lbl}"),
            format!("{base_spoken}, filtered by {filter_lbl}"),
        )
    } else {
        (base_text, base_spoken)
    };

    EditionFreshnessStamp {
        visible_text,
        accessibility_label,
        is_stale_cache,
    }
}

fn entry_sort_epoch(entry: &SavedStoryEntry) -> Option<i64> {
    entry
        .saved_at
        .as_deref()
        .and_then(parse_utc_timestamp)
        .map(|ts| ts.epoch_seconds)
        .or_else(|| entry.story.display_epoch_seconds())
}

/// Reconciles persisted `SavedStoryEntry` snapshots against the active `limit=360` live story corpus.
///
/// - When `live_network_fetch_succeeded == true`, any saved story absent from `live_stories` is
///   flagged `is_inactive = true` with `inactive_banner_text = Some(INACTIVE_SAVED_STORY_BANNER_TEXT)`
///   while preserving the patient's saved snapshot and custom clinic question intact.
/// - When `live_network_fetch_succeeded == false` (offline cache mode), bookmarks are NEVER falsely
///   marked retracted/inactive.
/// - Orders `saved_entries` with active live stories first (in feed order), followed by retained
///   offline snapshots sorted by `(saved_at ?? story.displayDate)` descending.
#[uniffi::export]
#[must_use]
pub fn reconcile_saved_stories(
    live_stories: &[ReaderStory],
    live_network_fetch_succeeded: bool,
    saved_ids: Vec<String>,
    current_snapshots: &[SavedStoryEntry],
) -> SavedReconciliationResult {
    let mut combined_ids: BTreeSet<String> =
        normalize_story_id_list(saved_ids).into_iter().collect();
    let mut snapshots_by_id: BTreeMap<String, SavedStoryEntry> = BTreeMap::new();

    for entry in current_snapshots {
        let id = entry.story.id.trim();
        if !id.is_empty() {
            combined_ids.insert(String::from(id));
            snapshots_by_id.insert(
                String::from(id),
                SavedStoryEntry {
                    story: entry.story.clone(),
                    question: clamp_clinic_question(&entry.question),
                    saved_at: entry.saved_at.clone(),
                    is_inactive: false,
                    inactive_banner_text: None,
                },
            );
        }
    }

    let mut live_by_id: BTreeMap<&str, &ReaderStory> = BTreeMap::new();
    for story in live_stories {
        live_by_id.insert(story.id.as_str(), story);
    }

    let mut inactive_set = BTreeSet::new();
    let mut changed_snapshots = false;

    for id in &combined_ids {
        if let Some(&live_story) = live_by_id.get(id.as_str()) {
            match snapshots_by_id.get_mut(id) {
                Some(existing) => {
                    if existing.story != *live_story {
                        existing.story = live_story.clone();
                        changed_snapshots = true;
                    }
                    existing.is_inactive = false;
                    existing.inactive_banner_text = None;
                }
                None => {
                    snapshots_by_id.insert(
                        id.clone(),
                        SavedStoryEntry {
                            story: live_story.clone(),
                            question: String::new(),
                            saved_at: None,
                            is_inactive: false,
                            inactive_banner_text: None,
                        },
                    );
                    changed_snapshots = true;
                }
            }
        } else if live_network_fetch_succeeded {
            inactive_set.insert(id.clone());
            if let Some(existing) = snapshots_by_id.get_mut(id) {
                existing.is_inactive = true;
                existing.inactive_banner_text =
                    Some(String::from(INACTIVE_SAVED_STORY_BANNER_TEXT));
            }
        }
    }

    // Order: active live stories first (in live feed order), then retained snapshots sorted by date DESC.
    let mut ordered_entries = Vec::with_capacity(snapshots_by_id.len());
    let mut seen = BTreeSet::new();

    for story in live_stories {
        if combined_ids.contains(&story.id)
            && let Some(entry) = snapshots_by_id.get(&story.id)
        {
            ordered_entries.push(entry.clone());
            seen.insert(story.id.clone());
        }
    }

    let mut retained: Vec<SavedStoryEntry> = snapshots_by_id
        .into_iter()
        .filter(|(id, _)| !seen.contains(id) && combined_ids.contains(id))
        .map(|(_, entry)| entry)
        .collect();

    retained.sort_by(|a, b| match (entry_sort_epoch(a), entry_sort_epoch(b)) {
        (Some(ea), Some(eb)) => eb.cmp(&ea).then_with(|| a.story.id.cmp(&b.story.id)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.story.id.cmp(&b.story.id),
    });

    ordered_entries.extend(retained);

    let final_saved_ids: Vec<String> = combined_ids.into_iter().collect();
    let inactive_saved_ids: Vec<String> = inactive_set.into_iter().collect();
    let encoded_saved_ids_json = encode_story_id_list(final_saved_ids.clone());
    let encoded_snapshots_json = encode_saved_snapshots_json(&ordered_entries);

    SavedReconciliationResult {
        saved_ids: final_saved_ids,
        saved_entries: ordered_entries,
        inactive_saved_ids,
        changed_snapshots,
        encoded_saved_ids_json,
        encoded_snapshots_json,
    }
}

/// Toggles a `"Save for my oncologist"` bookmark and updates the persisted local snapshot atomically.
#[uniffi::export]
#[must_use]
pub fn toggle_saved_story(
    story_id: &str,
    live_stories: &[ReaderStory],
    live_network_fetch_succeeded: bool,
    saved_ids: Vec<String>,
    current_snapshots: &[SavedStoryEntry],
    saved_at_iso: Option<String>,
) -> SavedReconciliationResult {
    let target = story_id.trim();
    if target.is_empty() {
        return reconcile_saved_stories(
            live_stories,
            live_network_fetch_succeeded,
            saved_ids,
            current_snapshots,
        );
    }

    let mut next_ids: BTreeSet<String> = normalize_story_id_list(saved_ids).into_iter().collect();
    for entry in current_snapshots {
        let id = entry.story.id.trim();
        if !id.is_empty() {
            next_ids.insert(String::from(id));
        }
    }

    let mut next_snapshots: Vec<SavedStoryEntry> = current_snapshots.to_vec();

    if next_ids.contains(target) {
        next_ids.remove(target);
        next_snapshots.retain(|e| e.story.id != target);
    } else {
        next_ids.insert(String::from(target));
        let valid_saved_at = saved_at_iso
            .as_deref()
            .map(str::trim)
            .filter(|s| parse_utc_timestamp(s).is_some())
            .map(String::from);

        if let Some(existing) = next_snapshots.iter_mut().find(|e| e.story.id == target) {
            if existing.saved_at.is_none() {
                existing.saved_at = valid_saved_at;
            }
        } else if let Some(live) = live_stories.iter().find(|s| s.id == target) {
            next_snapshots.push(SavedStoryEntry {
                story: live.clone(),
                question: String::new(),
                saved_at: valid_saved_at,
                is_inactive: false,
                inactive_banner_text: None,
            });
        }
    }

    let mut result = reconcile_saved_stories(
        live_stories,
        live_network_fetch_succeeded,
        next_ids.into_iter().collect(),
        &next_snapshots,
    );
    result.changed_snapshots = true;
    result
}

/// Saves or clears a private per-story `"Question for my oncologist"` (clamped to 280 extended
/// grapheme clusters). Adding a non-empty question automatically bookmarks the story.
#[uniffi::export]
#[must_use]
pub fn set_saved_story_question(
    story: &ReaderStory,
    raw_question: &str,
    live_stories: &[ReaderStory],
    live_network_fetch_succeeded: bool,
    saved_ids: Vec<String>,
    current_snapshots: &[SavedStoryEntry],
    saved_at_iso: Option<String>,
) -> SavedReconciliationResult {
    let clamped = clamp_clinic_question(raw_question);
    let mut next_ids: BTreeSet<String> = normalize_story_id_list(saved_ids).into_iter().collect();
    for entry in current_snapshots {
        let id = entry.story.id.trim();
        if !id.is_empty() {
            next_ids.insert(String::from(id));
        }
    }
    let mut next_snapshots: Vec<SavedStoryEntry> = current_snapshots.to_vec();
    let valid_saved_at = saved_at_iso
        .as_deref()
        .map(str::trim)
        .filter(|s| parse_utc_timestamp(s).is_some())
        .map(String::from);

    if !clamped.is_empty() {
        next_ids.insert(story.id.clone());
        if let Some(existing) = next_snapshots.iter_mut().find(|e| e.story.id == story.id) {
            existing.question = clamped;
            if existing.saved_at.is_none() {
                existing.saved_at = valid_saved_at;
            }
        } else {
            next_snapshots.push(SavedStoryEntry {
                story: story.clone(),
                question: clamped,
                saved_at: valid_saved_at,
                is_inactive: false,
                inactive_banner_text: None,
            });
        }
    } else if let Some(existing) = next_snapshots.iter_mut().find(|e| e.story.id == story.id) {
        existing.question.clear();
    } else if next_ids.contains(&story.id) {
        next_snapshots.push(SavedStoryEntry {
            story: story.clone(),
            question: String::new(),
            saved_at: valid_saved_at,
            is_inactive: false,
            inactive_banner_text: None,
        });
    }

    let mut result = reconcile_saved_stories(
        live_stories,
        live_network_fetch_succeeded,
        next_ids.into_iter().collect(),
        &next_snapshots,
    );
    result.changed_snapshots = true;
    result
}

/// Projects the default calm reading session (`batch_index = 0`, `SESSION_CAP = 6` active stories
/// for `"All Cancer Advances"` and diagnosis filters, or full saved list for `"Saved"`).
#[uniffi::export]
#[must_use]
pub fn filter_feed_session(
    live_stories: &[ReaderStory],
    selected_filter: &str,
    saved_ids: Vec<String>,
    saved_snapshots: &[SavedStoryEntry],
    live_network_fetch_succeeded: bool,
) -> FeedSessionView {
    filter_feed_calm_batch(
        live_stories,
        selected_filter,
        0,
        saved_ids,
        saved_snapshots,
        live_network_fetch_succeeded,
    )
}

/// Projects a specific calm batch (`batch_index * 6 .. (batch_index + 1) * 6`) for `"All Cancer Advances"`
/// or any of the 13 `CancerTag` categories, or the full saved Clinic Visit Prep list when `selected_filter == "Saved"`.
#[uniffi::export]
#[must_use]
pub fn filter_feed_calm_batch(
    live_stories: &[ReaderStory],
    selected_filter: &str,
    batch_index: u32,
    saved_ids: Vec<String>,
    saved_snapshots: &[SavedStoryEntry],
    live_network_fetch_succeeded: bool,
) -> FeedSessionView {
    let normalized_filter = normalize_filter_tag_str(selected_filter);
    let reconciled = reconcile_saved_stories(
        live_stories,
        live_network_fetch_succeeded,
        saved_ids,
        saved_snapshots,
    );

    let resolved_saved_count = if !reconciled.saved_entries.is_empty() {
        reconciled.saved_entries.len() as u32
    } else {
        reconciled.saved_ids.len() as u32
    };

    let is_saved_view = normalized_filter == SAVED_STORIES_FILTER;
    let has_active_filter = normalized_filter != ALL_CANCER_ADVANCES_FILTER;

    let active_filter_strip_text = if !has_active_filter {
        None
    } else if is_saved_view {
        Some(format!("Showing: Saved ({resolved_saved_count})"))
    } else {
        Some(format!("Showing: {normalized_filter}"))
    };

    let filter_button_accessibility_label = if is_saved_view {
        let noun = if resolved_saved_count == 1 {
            "story"
        } else {
            "stories"
        };
        format!("Filter, currently Saved, {resolved_saved_count} {noun}")
    } else {
        format!("Filter, currently {normalized_filter}")
    };

    let (visible_stories, total_matching_stories, effective_batch_index, has_next_calm_batch) =
        if is_saved_view {
            let all_saved: Vec<ReaderStory> = reconciled
                .saved_entries
                .iter()
                .map(|e| e.story.clone())
                .collect();
            let count = all_saved.len() as u32;
            (all_saved, count, 0, false)
        } else {
            let matching: Vec<ReaderStory> = live_stories
                .iter()
                .filter(|s| s.matches_diagnosis_tag(&normalized_filter))
                .cloned()
                .collect();
            let total = matching.len();
            let max_batch = if total == 0 {
                0
            } else {
                (total - 1) / SESSION_CAP
            };
            let clamped_batch = (batch_index as usize).min(max_batch);
            let start = clamped_batch * SESSION_CAP;
            let end = (start + SESSION_CAP).min(total);
            let slice = matching.get(start..end).unwrap_or(&[]).to_vec();
            let has_next = end < total;
            (slice, total as u32, clamped_batch as u32, has_next)
        };

    let next_batch_index = if has_next_calm_batch {
        Some(effective_batch_index.saturating_add(1))
    } else {
        None
    };

    let (end_of_feed_card, empty_state) = if visible_stories.is_empty() {
        let meta = if is_saved_view {
            EmptyFeedCardMeta {
                kind: EmptyFeedKind::SavedEmpty,
                headline: String::from("No saved stories yet"),
                detail: String::from(
                    "Tap \"Save for my oncologist\" on any card to keep it handy for your next clinic visit.",
                ),
                action_label: String::from("Show all cancer advances"),
            }
        } else if live_stories.is_empty() || normalized_filter == ALL_CANCER_ADVANCES_FILTER {
            EmptyFeedCardMeta {
                kind: EmptyFeedKind::ServerEmpty,
                headline: String::from("No stories available right now"),
                detail: String::from(
                    "The latest curated edition has no published stories yet. Check back soon or refresh to check for new summaries.",
                ),
                action_label: String::from("Refresh edition"),
            }
        } else {
            EmptyFeedCardMeta {
                kind: EmptyFeedKind::DiagnosisEmpty,
                headline: format!("No {normalized_filter} stories in this edition yet"),
                detail: String::from(
                    "Every published story is filtered privately on your device. You can return to all curated advances anytime.",
                ),
                action_label: String::from("Show all cancer advances"),
            }
        };
        (None, Some(meta))
    } else {
        let heading = if is_saved_view {
            String::from(SAVED_END_OF_FEED_MESSAGE)
        } else {
            String::from(CAUGHT_UP_MESSAGE)
        };
        (
            Some(EndOfFeedCardMeta {
                heading,
                disclaimer: String::from(END_OF_FEED_DISCLAIMER),
                is_saved_view,
                show_refresh_button: true,
                has_next_calm_batch,
                next_batch_index,
            }),
            None,
        )
    };

    FeedSessionView {
        visible_stories,
        saved_entries: reconciled.saved_entries,
        inactive_saved_ids: reconciled.inactive_saved_ids,
        saved_count: resolved_saved_count,
        total_matching_stories,
        session_cap: SESSION_CAP as u32,
        batch_index: effective_batch_index,
        has_next_calm_batch,
        next_batch_index,
        is_saved_view,
        has_active_filter,
        active_filter_label: normalized_filter,
        active_filter_strip_text,
        filter_button_accessibility_label,
        end_of_feed_card,
        empty_state,
    }
}

/// Validates whether an external link is safe to open (`https://` with non-empty host or `mailto:`
/// with non-empty recipient, rejecting `http://`, `javascript:`, `file://`, and `data:`).
#[uniffi::export]
#[must_use]
pub fn is_allowed_external_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if is_valid_https_url(trimmed) {
        return true;
    }
    if trimmed.len() > 7
        && trimmed
            .get(0..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("mailto:"))
    {
        let after = trimmed.get(7..).unwrap_or("");
        if after
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        {
            return false;
        }
        let recipient = after.split('?').next().unwrap_or("").trim();
        return !recipient.is_empty() && recipient.contains('@');
    }
    false
}

fn percent_encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let hi = char::from_digit(u32::from(b >> 4), 16)
                .unwrap_or('0')
                .to_ascii_uppercase();
            let lo = char::from_digit(u32::from(b & 0x0F), 16)
                .unwrap_or('0')
                .to_ascii_uppercase();
            out.push('%');
            out.push(hi);
            out.push(lo);
        }
    }
    out
}

/// Builds the RFC 3986 percent-encoded `mailto:editorial@readchairside.com` issue-report URL
/// for Layer 2 (`SafeUrlLauncher.buildIssueReportUri` in `chairside/app`).
#[uniffi::export]
#[must_use]
pub fn build_issue_report_mailto_url(story: &ReaderStory) -> String {
    let subject =
        percent_encode_uri_component(&format!("Chairside summary issue: {}", story.headline));
    let body = percent_encode_uri_component(&format!(
        "Story ID: {}\nSource: {}\n\nPlease describe what looks inaccurate, unclear, or outdated:\n",
        story.id, story.resolved_source_name
    ));
    format!("mailto:{CANONICAL_EDITORIAL_EMAIL}?subject={subject}&body={body}")
}

fn ensure_sentence_end(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.ends_with('.') || trimmed.ends_with('?') {
        Some(String::from(trimmed))
    } else {
        Some(format!("{trimmed}."))
    }
}

/// Formats the calm spoken script for on-device `AVSpeechSynthesizer` read-aloud
/// (`ClinicToolsChannel.buildSpeechText` in `chairside/app`).
#[uniffi::export]
#[must_use]
pub fn build_story_speech_script(story: &ReaderStory, include_study_notes: bool) -> String {
    let mut segments = Vec::with_capacity(4);
    if let Some(s) = ensure_sentence_end(&story.headline) {
        segments.push(s);
    }
    if let Some(s) = ensure_sentence_end(&story.why_it_matters) {
        segments.push(s);
    }
    if include_study_notes {
        if let Some(s) = ensure_sentence_end(&story.layer_two_body) {
            segments.push(s);
        }
        if let Some(s) = ensure_sentence_end(&story.study_context) {
            segments.push(s);
        }
    }
    segments.join(" ")
}
