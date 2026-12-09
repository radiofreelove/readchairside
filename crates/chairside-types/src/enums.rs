//! Strongly typed clinical, editorial, provenance, and copyright-tier enums matching
//! exact PostgreSQL and PostgREST JSON wire representations (`0001` through `0008`).

use core::fmt;
use core::str::FromStr;
use serde::{Deserialize, Serialize};

/// Error returned when parsing an unrecognized enum wire string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseEnumError {
    pub type_name: &'static str,
    pub invalid_value: String,
}

impl fmt::Display for ParseEnumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid {} wire value: {:?}",
            self.type_name, self.invalid_value
        )
    }
}

impl std::error::Error for ParseEnumError {}

/// Canonical 13-value `public.cancer_tag` PostgreSQL enum (`0001` + `0002_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CancerTag {
    #[serde(rename = "Breast")]
    Breast,
    #[serde(rename = "Lung")]
    Lung,
    #[serde(rename = "Colorectal & GI")]
    ColorectalAndGi,
    #[serde(rename = "Blood & Marrow")]
    BloodAndMarrow,
    #[serde(rename = "Prostate")]
    Prostate,
    #[serde(rename = "Gynecologic")]
    Gynecologic,
    #[serde(rename = "Melanoma")]
    Melanoma,
    #[serde(rename = "Kidney & Bladder")]
    KidneyAndBladder,
    #[serde(rename = "Brain & CNS")]
    BrainAndCns,
    #[serde(rename = "Head & Neck")]
    HeadAndNeck,
    #[serde(rename = "Sarcoma")]
    Sarcoma,
    #[serde(rename = "Other & Multi-Cancer")]
    OtherAndMultiCancer,
    #[serde(rename = "Supportive Care")]
    SupportiveCare,
}

impl CancerTag {
    /// All 13 locked `CancerTag` variants in canonical display order.
    pub const ALL: [Self; 13] = [
        Self::Breast,
        Self::Lung,
        Self::ColorectalAndGi,
        Self::BloodAndMarrow,
        Self::Prostate,
        Self::Gynecologic,
        Self::Melanoma,
        Self::KidneyAndBladder,
        Self::BrainAndCns,
        Self::HeadAndNeck,
        Self::Sarcoma,
        Self::OtherAndMultiCancer,
        Self::SupportiveCare,
    ];

    /// Exact PostgreSQL / PostgREST / JSON wire string for this category.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Breast => "Breast",
            Self::Lung => "Lung",
            Self::ColorectalAndGi => "Colorectal & GI",
            Self::BloodAndMarrow => "Blood & Marrow",
            Self::Prostate => "Prostate",
            Self::Gynecologic => "Gynecologic",
            Self::Melanoma => "Melanoma",
            Self::KidneyAndBladder => "Kidney & Bladder",
            Self::BrainAndCns => "Brain & CNS",
            Self::HeadAndNeck => "Head & Neck",
            Self::Sarcoma => "Sarcoma",
            Self::OtherAndMultiCancer => "Other & Multi-Cancer",
            Self::SupportiveCare => "Supportive Care",
        }
    }

    /// Alias for [`Self::as_str`] returning the canonical wire label.
    #[must_use]
    pub const fn wire_label(self) -> &'static str {
        self.as_str()
    }

    /// Human-facing filter sheet and chip display label.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        self.as_str()
    }

    /// Stable snake_case identifier slug for internal keys and diagnostics.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Breast => "breast",
            Self::Lung => "lung",
            Self::ColorectalAndGi => "colorectal_and_gi",
            Self::BloodAndMarrow => "blood_and_marrow",
            Self::Prostate => "prostate",
            Self::Gynecologic => "gynecologic",
            Self::Melanoma => "melanoma",
            Self::KidneyAndBladder => "kidney_and_bladder",
            Self::BrainAndCns => "brain_and_cns",
            Self::HeadAndNeck => "head_and_neck",
            Self::Sarcoma => "sarcoma",
            Self::OtherAndMultiCancer => "other_and_multi_cancer",
            Self::SupportiveCare => "supportive_care",
        }
    }

    /// Concise topic label used in story credibility badges (e.g. `"FDA Approval · Breast Cancer"`).
    #[must_use]
    pub const fn badge_topic_label(self) -> &'static str {
        match self {
            Self::Breast => "Breast Cancer",
            Self::Lung => "Lung Cancer",
            Self::ColorectalAndGi => "Colorectal & GI",
            Self::BloodAndMarrow => "Blood & Marrow",
            Self::Prostate => "Prostate Cancer",
            Self::Gynecologic => "Gynecologic Cancer",
            Self::Melanoma => "Melanoma",
            Self::KidneyAndBladder => "Kidney & Bladder",
            Self::BrainAndCns => "Brain & CNS",
            Self::HeadAndNeck => "Head & Neck",
            Self::Sarcoma => "Sarcoma",
            Self::OtherAndMultiCancer => "Other & Multi-Cancer",
            Self::SupportiveCare => "Supportive Care",
        }
    }

    /// Returns `true` when this category is [`Self::SupportiveCare`].
    #[must_use]
    pub const fn is_supportive_care(self) -> bool {
        matches!(self, Self::SupportiveCare)
    }

    /// Parses only the 13 exact Postgres/JSON wire strings.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "Breast" => Some(Self::Breast),
            "Lung" => Some(Self::Lung),
            "Colorectal & GI" => Some(Self::ColorectalAndGi),
            "Blood & Marrow" => Some(Self::BloodAndMarrow),
            "Prostate" => Some(Self::Prostate),
            "Gynecologic" => Some(Self::Gynecologic),
            "Melanoma" => Some(Self::Melanoma),
            "Kidney & Bladder" => Some(Self::KidneyAndBladder),
            "Brain & CNS" => Some(Self::BrainAndCns),
            "Head & Neck" => Some(Self::HeadAndNeck),
            "Sarcoma" => Some(Self::Sarcoma),
            "Other & Multi-Cancer" => Some(Self::OtherAndMultiCancer),
            "Supportive Care" => Some(Self::SupportiveCare),
            _ => None,
        }
    }

    /// Parses the 13 canonical wire strings plus legacy `NSUserDefaults` `v1` aliases
    /// (`"GI"` -> [`Self::ColorectalAndGi`], `"Blood"` -> [`Self::BloodAndMarrow`])
    /// and snake_case slugs.
    #[must_use]
    pub fn from_wire_or_legacy_alias(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some(exact) = Self::from_wire(trimmed) {
            return Some(exact);
        }
        match trimmed {
            "GI" | "colorectal_and_gi" => Some(Self::ColorectalAndGi),
            "Blood" | "blood_and_marrow" => Some(Self::BloodAndMarrow),
            "breast" => Some(Self::Breast),
            "lung" => Some(Self::Lung),
            "prostate" => Some(Self::Prostate),
            "gynecologic" => Some(Self::Gynecologic),
            "melanoma" => Some(Self::Melanoma),
            "kidney_and_bladder" => Some(Self::KidneyAndBladder),
            "brain_and_cns" => Some(Self::BrainAndCns),
            "head_and_neck" => Some(Self::HeadAndNeck),
            "sarcoma" => Some(Self::Sarcoma),
            "other_and_multi_cancer" => Some(Self::OtherAndMultiCancer),
            "supportive_care" => Some(Self::SupportiveCare),
            _ => None,
        }
    }
}

impl fmt::Display for CancerTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CancerTag {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "CancerTag",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 6-value `public.evidence_stage` PostgreSQL enum (`0001_initial_schema.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EvidenceStage {
    #[serde(rename = "fda_approval")]
    FdaApproval,
    #[serde(rename = "phase_3_trial")]
    Phase3Trial,
    #[serde(rename = "phase_2_trial")]
    Phase2Trial,
    #[serde(rename = "phase_1_trial")]
    Phase1Trial,
    #[serde(rename = "real_world_outcomes")]
    RealWorldOutcomes,
    #[serde(rename = "supportive_care_guideline")]
    SupportiveCareGuideline,
}

impl EvidenceStage {
    /// All 6 locked `EvidenceStage` variants.
    pub const ALL: [Self; 6] = [
        Self::FdaApproval,
        Self::Phase3Trial,
        Self::Phase2Trial,
        Self::Phase1Trial,
        Self::RealWorldOutcomes,
        Self::SupportiveCareGuideline,
    ];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FdaApproval => "fda_approval",
            Self::Phase3Trial => "phase_3_trial",
            Self::Phase2Trial => "phase_2_trial",
            Self::Phase1Trial => "phase_1_trial",
            Self::RealWorldOutcomes => "real_world_outcomes",
            Self::SupportiveCareGuideline => "supportive_care_guideline",
        }
    }

    /// Human-readable evidence stage label.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::FdaApproval => "FDA Approval",
            Self::Phase3Trial => "Phase III Trial",
            Self::Phase2Trial => "Phase II Trial",
            Self::Phase1Trial => "Phase I Trial",
            Self::RealWorldOutcomes => "Real-World Outcomes",
            Self::SupportiveCareGuideline => "Supportive Care Guideline",
        }
    }

    /// Parses an exact `evidence_stage` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "fda_approval" => Some(Self::FdaApproval),
            "phase_3_trial" => Some(Self::Phase3Trial),
            "phase_2_trial" => Some(Self::Phase2Trial),
            "phase_1_trial" => Some(Self::Phase1Trial),
            "real_world_outcomes" => Some(Self::RealWorldOutcomes),
            "supportive_care_guideline" => Some(Self::SupportiveCareGuideline),
            _ => None,
        }
    }
}

impl fmt::Display for EvidenceStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EvidenceStage {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "EvidenceStage",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 5-value `jurisdiction` domain (`0002_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Jurisdiction {
    #[serde(rename = "US_FDA")]
    UsFda,
    #[serde(rename = "GLOBAL_TRIAL")]
    GlobalTrial,
    #[serde(rename = "EU_EMA")]
    EuEma,
    #[serde(rename = "UK_MHRA")]
    UkMhra,
    #[serde(rename = "HEALTH_CANADA")]
    HealthCanada,
}

impl Jurisdiction {
    /// All 5 locked `Jurisdiction` variants.
    pub const ALL: [Self; 5] = [
        Self::UsFda,
        Self::GlobalTrial,
        Self::EuEma,
        Self::UkMhra,
        Self::HealthCanada,
    ];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UsFda => "US_FDA",
            Self::GlobalTrial => "GLOBAL_TRIAL",
            Self::EuEma => "EU_EMA",
            Self::UkMhra => "UK_MHRA",
            Self::HealthCanada => "HEALTH_CANADA",
        }
    }

    /// Regulatory badge shown on reader cards (`None` for [`Self::GlobalTrial`]).
    #[must_use]
    pub const fn regulatory_badge(self) -> Option<&'static str> {
        match self {
            Self::UsFda => Some("U.S. FDA"),
            Self::EuEma => Some("EU EMA"),
            Self::UkMhra => Some("UK MHRA"),
            Self::HealthCanada => Some("Health Canada"),
            Self::GlobalTrial => None,
        }
    }

    /// Human-readable label for admin and reader surfaces.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::UsFda => "U.S. FDA",
            Self::GlobalTrial => "Global Clinical Trial",
            Self::EuEma => "EU EMA",
            Self::UkMhra => "UK MHRA",
            Self::HealthCanada => "Health Canada",
        }
    }

    /// Parses an exact `jurisdiction` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "US_FDA" => Some(Self::UsFda),
            "GLOBAL_TRIAL" => Some(Self::GlobalTrial),
            "EU_EMA" => Some(Self::EuEma),
            "UK_MHRA" => Some(Self::UkMhra),
            "HEALTH_CANADA" => Some(Self::HealthCanada),
            _ => None,
        }
    }
}

impl fmt::Display for Jurisdiction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Jurisdiction {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "Jurisdiction",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 3-value `approval_pathway` domain (`0002_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ApprovalPathway {
    #[serde(rename = "regular")]
    Regular,
    #[serde(rename = "accelerated")]
    Accelerated,
    #[serde(rename = "not_applicable")]
    NotApplicable,
}

impl ApprovalPathway {
    /// All 3 locked `ApprovalPathway` variants.
    pub const ALL: [Self; 3] = [Self::Regular, Self::Accelerated, Self::NotApplicable];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Accelerated => "accelerated",
            Self::NotApplicable => "not_applicable",
        }
    }

    /// Returns `true` when this pathway is [`Self::Accelerated`].
    #[must_use]
    pub const fn is_accelerated(self) -> bool {
        matches!(self, Self::Accelerated)
    }

    /// Parses an exact `approval_pathway` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "regular" => Some(Self::Regular),
            "accelerated" => Some(Self::Accelerated),
            "not_applicable" => Some(Self::NotApplicable),
            _ => None,
        }
    }
}

impl fmt::Display for ApprovalPathway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ApprovalPathway {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "ApprovalPathway",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 6-value `public.editorial_status` PostgreSQL enum (`0001_initial_schema.sql` + `0008_pipeline_audit_fixes.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EditorialStatus {
    #[serde(rename = "quarantined_auto")]
    QuarantinedAuto,
    #[serde(rename = "in_review")]
    InReview,
    #[serde(rename = "published")]
    Published,
    #[serde(rename = "rejected_human")]
    RejectedHuman,
    #[serde(rename = "archived")]
    Archived,
    #[serde(rename = "vet_failed")]
    VetFailed,
}

impl EditorialStatus {
    /// All 6 locked `public.editorial_status` PostgreSQL enum variants.
    pub const ALL: [Self; 6] = [
        Self::QuarantinedAuto,
        Self::InReview,
        Self::Published,
        Self::RejectedHuman,
        Self::Archived,
        Self::VetFailed,
    ];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QuarantinedAuto => "quarantined_auto",
            Self::InReview => "in_review",
            Self::Published => "published",
            Self::RejectedHuman => "rejected_human",
            Self::Archived => "archived",
            Self::VetFailed => "vet_failed",
        }
    }

    /// Parses an exact `public.editorial_status` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "quarantined_auto" => Some(Self::QuarantinedAuto),
            "in_review" => Some(Self::InReview),
            "published" => Some(Self::Published),
            "rejected_human" => Some(Self::RejectedHuman),
            "archived" => Some(Self::Archived),
            "vet_failed" => Some(Self::VetFailed),
            _ => None,
        }
    }
}

impl fmt::Display for EditorialStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EditorialStatus {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "EditorialStatus",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 8-value `raw_candidates.ingest_status` queue state domain (`0002` + `0003_pass2_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IngestStatus {
    #[serde(rename = "pending_vet")]
    PendingVet,
    #[serde(rename = "vetted_pass")]
    VettedPass,
    #[serde(rename = "vetted_fail")]
    VettedFail,
    #[serde(rename = "skipped_duplicate")]
    SkippedDuplicate,
    #[serde(rename = "vet_failed")]
    VetFailed,
    #[serde(rename = "vetted")]
    Vetted,
    #[serde(rename = "rejected_prefilter")]
    RejectedPrefilter,
    #[serde(rename = "duplicate")]
    Duplicate,
}

impl IngestStatus {
    /// All 8 locked `raw_candidates.ingest_status` variants.
    pub const ALL: [Self; 8] = [
        Self::PendingVet,
        Self::VettedPass,
        Self::VettedFail,
        Self::SkippedDuplicate,
        Self::VetFailed,
        Self::Vetted,
        Self::RejectedPrefilter,
        Self::Duplicate,
    ];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingVet => "pending_vet",
            Self::VettedPass => "vetted_pass",
            Self::VettedFail => "vetted_fail",
            Self::SkippedDuplicate => "skipped_duplicate",
            Self::VetFailed => "vet_failed",
            Self::Vetted => "vetted",
            Self::RejectedPrefilter => "rejected_prefilter",
            Self::Duplicate => "duplicate",
        }
    }

    /// Returns `true` when an existing cluster peer in this state must never suppress an incoming candidate.
    #[must_use]
    pub const fn is_non_suppressing_cluster_peer(self) -> bool {
        matches!(
            self,
            Self::VettedFail | Self::VetFailed | Self::RejectedPrefilter | Self::SkippedDuplicate
        )
    }

    /// Parses an exact `ingest_status` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "pending_vet" => Some(Self::PendingVet),
            "vetted_pass" => Some(Self::VettedPass),
            "vetted_fail" => Some(Self::VettedFail),
            "skipped_duplicate" => Some(Self::SkippedDuplicate),
            "vet_failed" => Some(Self::VetFailed),
            "vetted" => Some(Self::Vetted),
            "rejected_prefilter" => Some(Self::RejectedPrefilter),
            "duplicate" => Some(Self::Duplicate),
            _ => None,
        }
    }
}

impl fmt::Display for IngestStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for IngestStatus {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "IngestStatus",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 4-value `stories.retraction_status` domain (`0002_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RetractionStatus {
    #[serde(rename = "clear")]
    Clear,
    #[serde(rename = "flagged")]
    Flagged,
    #[serde(rename = "retracted")]
    Retracted,
    #[serde(rename = "withdrawn")]
    Withdrawn,
}

impl RetractionStatus {
    /// All 4 locked `retraction_status` variants.
    pub const ALL: [Self; 4] = [Self::Clear, Self::Flagged, Self::Retracted, Self::Withdrawn];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Flagged => "flagged",
            Self::Retracted => "retracted",
            Self::Withdrawn => "withdrawn",
        }
    }

    /// Returns `true` when the story is clear for public reading (`retraction_status = 'clear'`).
    #[must_use]
    pub const fn is_clear(self) -> bool {
        matches!(self, Self::Clear)
    }

    /// Returns `true` when the story has a confirmed retraction or withdrawal.
    #[must_use]
    pub const fn is_terminal_compromised(self) -> bool {
        matches!(self, Self::Retracted | Self::Withdrawn)
    }

    /// Parses an exact `retraction_status` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "clear" => Some(Self::Clear),
            "flagged" => Some(Self::Flagged),
            "retracted" => Some(Self::Retracted),
            "withdrawn" => Some(Self::Withdrawn),
            _ => None,
        }
    }
}

impl fmt::Display for RetractionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RetractionStatus {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "RetractionStatus",
            invalid_value: s.to_owned(),
        })
    }
}

/// Canonical 3-value `raw_candidates.license_tier` copyright/TDM retention domain (`0004_pass3_hardening.sql`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LicenseTier {
    #[serde(rename = "public_domain")]
    PublicDomain,
    #[serde(rename = "open_access")]
    OpenAccess,
    #[serde(rename = "restricted")]
    Restricted,
}

impl LicenseTier {
    /// All 3 locked `license_tier` variants.
    pub const ALL: [Self; 3] = [Self::PublicDomain, Self::OpenAccess, Self::Restricted];

    /// Exact PostgreSQL / JSON wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PublicDomain => "public_domain",
            Self::OpenAccess => "open_access",
            Self::Restricted => "restricted",
        }
    }

    /// Higher-wins cluster tiebreak rank (`public_domain = 3 > open_access = 2 > restricted = 1`).
    #[must_use]
    pub const fn authority_tiebreak_rank(self) -> u8 {
        match self {
            Self::PublicDomain => 3,
            Self::OpenAccess => 2,
            Self::Restricted => 1,
        }
    }

    /// Lower-runs-first vetting queue priority (`public_domain = 0`, `open_access = 1`, `restricted = 2`).
    #[must_use]
    pub const fn vet_queue_priority(self) -> u8 {
        match self {
            Self::PublicDomain => 0,
            Self::OpenAccess => 1,
            Self::Restricted => 2,
        }
    }

    /// Returns `true` when closed-access publisher prose must be withheld on free-tier LLMs
    /// and purged 14 days post-editorial-decision.
    #[must_use]
    pub const fn is_restricted(self) -> bool {
        matches!(self, Self::Restricted)
    }

    /// Parses an exact `license_tier` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "public_domain" => Some(Self::PublicDomain),
            "open_access" => Some(Self::OpenAccess),
            "restricted" => Some(Self::Restricted),
            _ => None,
        }
    }
}

impl fmt::Display for LicenseTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LicenseTier {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "LicenseTier",
            invalid_value: s.to_owned(),
        })
    }
}

/// Source authority tier used for study-identifier (`story_cluster_key`) deduplication.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AuthorityTier {
    #[serde(rename = "us_fda")]
    UsFda,
    #[serde(rename = "peer_reviewed_journal")]
    PeerReviewedJournal,
    #[serde(rename = "nci_society")]
    NciSociety,
    #[serde(rename = "secondary")]
    Secondary,
}

impl AuthorityTier {
    /// All 4 locked `AuthorityTier` variants from highest to lowest authority.
    pub const ALL: [Self; 4] = [
        Self::UsFda,
        Self::PeerReviewedJournal,
        Self::NciSociety,
        Self::Secondary,
    ];

    /// Exact wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UsFda => "us_fda",
            Self::PeerReviewedJournal => "peer_reviewed_journal",
            Self::NciSociety => "nci_society",
            Self::Secondary => "secondary",
        }
    }

    /// Numeric authority rank (`us_fda = 100`, `peer_reviewed_journal = 80`, `nci_society = 60`, `secondary = 40`).
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::UsFda => 100,
            Self::PeerReviewedJournal => 80,
            Self::NciSociety => 60,
            Self::Secondary => 40,
        }
    }

    /// Parses an exact `AuthorityTier` wire string.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "us_fda" => Some(Self::UsFda),
            "peer_reviewed_journal" => Some(Self::PeerReviewedJournal),
            "nci_society" => Some(Self::NciSociety),
            "secondary" => Some(Self::Secondary),
            _ => None,
        }
    }
}

impl fmt::Display for AuthorityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AuthorityTier {
    type Err = ParseEnumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_wire(s).ok_or_else(|| ParseEnumError {
            type_name: "AuthorityTier",
            invalid_value: s.to_owned(),
        })
    }
}
