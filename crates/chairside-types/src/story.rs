//! Public reader view (`public.published_stories`, 23 columns), edition payload,
//! and study identifier models.

use serde::{Deserialize, Deserializer, Serialize};

use crate::enums::{
    ApprovalPathway, CancerTag, EditorialStatus, EvidenceStage, Jurisdiction, RetractionStatus,
};

/// Exact 23 column names exposed by `public.published_stories` (`0003_pass2_hardening.sql`),
/// excluding internal audit columns (`raw_candidate_id`, `reviewed_by`, `reviewed_at`,
/// `archived_at`, `retraction_checked_at`, `editor_grounding_notes`).
pub const PUBLISHED_STORIES_COLUMNS: [&str; 23] = [
    "id",
    "edition_date",
    "status",
    "badge",
    "cancer_tag",
    "headline",
    "why_it_matters",
    "layer_two_body",
    "study_context",
    "primary_source_label",
    "primary_source_url",
    "source_name",
    "source_published_at",
    "evidence_stage",
    "jurisdiction",
    "approval_pathway",
    "is_supportive_care",
    "nod_count",
    "retraction_status",
    "correction_note",
    "published_at",
    "created_at",
    "updated_at",
];

/// Canonical `"All Cancer Advances"` diagnosis filter label.
pub const ALL_CANCER_ADVANCES_FILTER: &str = "All Cancer Advances";

/// Canonical `"Saved"` bookmark filter label.
pub const SAVED_STORIES_FILTER: &str = "Saved";

const DEFAULT_PRIMARY_SOURCE_LABEL: &str = "Read the primary source";
const DEFAULT_SOURCE_NAME: &str = "Primary Source";

const fn default_published_status() -> EditorialStatus {
    EditorialStatus::Published
}

fn default_primary_source_label() -> String {
    String::from(DEFAULT_PRIMARY_SOURCE_LABEL)
}

fn default_source_name() -> String {
    String::from(DEFAULT_SOURCE_NAME)
}

const fn default_jurisdiction() -> Jurisdiction {
    Jurisdiction::UsFda
}

const fn default_approval_pathway() -> ApprovalPathway {
    ApprovalPathway::NotApplicable
}

const fn default_retraction_status() -> RetractionStatus {
    RetractionStatus::Clear
}

fn deserialize_null_or_default_source_name<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(default_source_name))
}

fn deserialize_null_or_default_primary_source_label<'de, D>(
    deserializer: D,
) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(default_primary_source_label))
}

fn deserialize_null_or_default_status<'de, D>(deserializer: D) -> Result<EditorialStatus, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<EditorialStatus>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_else(default_published_status))
}

fn deserialize_null_or_default_jurisdiction<'de, D>(
    deserializer: D,
) -> Result<Jurisdiction, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<Jurisdiction>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_else(default_jurisdiction))
}

fn deserialize_null_or_default_approval_pathway<'de, D>(
    deserializer: D,
) -> Result<ApprovalPathway, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<ApprovalPathway>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_else(default_approval_pathway))
}

fn deserialize_null_or_default_retraction_status<'de, D>(
    deserializer: D,
) -> Result<RetractionStatus, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<RetractionStatus>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_else(default_retraction_status))
}

fn deserialize_null_or_zero_u32<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<i64>::deserialize(deserializer)?;
    let clamped = opt.unwrap_or(0).max(0);
    Ok(u32::try_from(clamped).unwrap_or(u32::MAX))
}

/// Strongly typed row matching all 23 columns of the `public.published_stories` reader view
/// (`security_invoker = true`), compatible with both PostgREST `/rest/v1/published_stories`
/// and `assets/fixtures/sample_edition.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedStory {
    pub id: String,
    #[serde(default)]
    pub edition_date: Option<String>,
    #[serde(
        default = "default_published_status",
        deserialize_with = "deserialize_null_or_default_status"
    )]
    pub status: EditorialStatus,
    pub badge: String,
    pub cancer_tag: CancerTag,
    pub headline: String,
    pub why_it_matters: String,
    pub layer_two_body: String,
    pub study_context: String,
    #[serde(
        default = "default_primary_source_label",
        deserialize_with = "deserialize_null_or_default_primary_source_label"
    )]
    pub primary_source_label: String,
    pub primary_source_url: String,
    #[serde(
        default = "default_source_name",
        deserialize_with = "deserialize_null_or_default_source_name"
    )]
    pub source_name: String,
    #[serde(default)]
    pub source_published_at: Option<String>,
    pub evidence_stage: EvidenceStage,
    #[serde(
        default = "default_jurisdiction",
        deserialize_with = "deserialize_null_or_default_jurisdiction"
    )]
    pub jurisdiction: Jurisdiction,
    #[serde(
        default = "default_approval_pathway",
        deserialize_with = "deserialize_null_or_default_approval_pathway"
    )]
    pub approval_pathway: ApprovalPathway,
    #[serde(default)]
    pub is_supportive_care: bool,
    #[serde(default, deserialize_with = "deserialize_null_or_zero_u32")]
    pub nod_count: u32,
    #[serde(
        default = "default_retraction_status",
        deserialize_with = "deserialize_null_or_default_retraction_status"
    )]
    pub retraction_status: RetractionStatus,
    #[serde(default)]
    pub correction_note: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

impl PublishedStory {
    /// Credibility badge normalized to use middle dots (`·`) instead of spaced hyphens.
    #[must_use]
    pub fn formatted_badge(&self) -> String {
        self.badge.replace(" - ", " \u{00B7} ")
    }

    /// Effective supportive-care classification (`is_supportive_care || cancer_tag == SupportiveCare`).
    #[must_use]
    pub const fn effective_is_supportive_care(&self) -> bool {
        self.is_supportive_care || self.cancer_tag.is_supportive_care()
    }

    /// Returns `true` when a non-empty `correction_note` is attached.
    #[must_use]
    pub fn has_correction_note(&self) -> bool {
        self.correction_note
            .as_deref()
            .is_some_and(|note| !note.trim().is_empty())
    }

    /// Preferred ISO-8601 display timestamp (`source_published_at` falling back to `published_at`).
    #[must_use]
    pub fn display_timestamp(&self) -> Option<&str> {
        self.source_published_at
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.published_at
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    /// On-device topic filter check supporting `"All Cancer Advances"`, all 13 `CancerTag` labels,
    /// and legacy `"GI"` / `"Blood"` aliases without network transmission.
    #[must_use]
    pub fn matches_diagnosis_filter(&self, selected_filter: &str) -> bool {
        let trimmed = selected_filter.trim();
        if trimmed.is_empty() || trimmed == ALL_CANCER_ADVANCES_FILTER {
            return true;
        }
        let Some(target_tag) = CancerTag::from_wire_or_legacy_alias(trimmed) else {
            return false;
        };
        if target_tag == CancerTag::SupportiveCare {
            return self.effective_is_supportive_care();
        }
        self.cancer_tag == target_tag
    }
}

/// Fetched, fixture, or locally cached edition corpus (`sample_edition.json` / `chairside_cached_edition_v2.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditionPayload {
    #[serde(default)]
    pub edition_date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_at: Option<String>,
    pub stories: Vec<PublishedStory>,
}

/// Extracted clinical study identifiers stored in `raw_candidates.extracted_ids`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedStudyIds {
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub pmid: Option<String>,
    #[serde(default)]
    pub nct_ids: Vec<String>,
}
