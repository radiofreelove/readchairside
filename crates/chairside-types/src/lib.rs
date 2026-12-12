#![forbid(unsafe_code)]

//! Canonical clinical, editorial, and privacy-preserving domain constants and types for Chairside.

pub mod design;
pub mod editorial;
pub mod enums;
pub mod story;

pub use design::{ClinicalTermEntry, ClinicalTermsCatalog, PaletteTokens, RgbColor};
pub use editorial::{
    DEFAULT_FIELD_LIMITS, DeterministicEvaluationInput, EditorialScores, EditorialSubscores,
    FieldLimit, FieldLimits, GroundingContext, MAX_CORRECTION_NOTE_WORDS, ScienceEditorOutput,
    StoryDraft, StoryDraftInput, ValidationResult,
};
pub use enums::{
    ApprovalPathway, AuthorityTier, CancerTag, EditorialStatus, EvidenceStage, IngestStatus,
    Jurisdiction, LicenseTier, ParseEnumError, RetractionStatus,
};
pub use story::{
    ALL_CANCER_ADVANCES_FILTER, EditionPayload, ExtractedStudyIds, PUBLISHED_STORIES_COLUMNS,
    PublishedStory, SAVED_STORIES_FILTER,
};

/// Canonical public website origin.
pub const CANONICAL_PUBLIC_ORIGIN: &str = "https://readchairside.com";

/// Canonical Apple iOS / iPadOS bundle identifier.
pub const CANONICAL_IOS_BUNDLE_ID: &str = "com.readchairside.app";

/// Canonical editorial desk contact address.
pub const CANONICAL_EDITORIAL_EMAIL: &str = "editorial@readchairside.com";

/// Finite reading session story cap per edition.
pub const SESSION_CAP: usize = 6;

/// Target supportive-care slot reservation per 6-story edition.
pub const SUPPORTIVE_CARE_RESERVE: usize = 2;

/// Single unparameterized PostgREST fetch limit against `public.published_stories`.
pub const FEED_FETCH_LIMIT: usize = 360;

/// Opaque (non-JWT) Supabase API key prefixes: `sb_publishable_...` (client) and `sb_secret_...`
/// (server). Hosted PostgREST and GoTrue reject these with `HTTP 401` when sent as
/// `Authorization: Bearer`, so they travel strictly on the `apikey` header.
pub const OPAQUE_SUPABASE_API_KEY_PREFIXES: [&str; 2] = ["sb_publishable_", "sb_secret_"];

/// Returns `true` when `key` (after trimming surrounding whitespace) is one of Supabase's opaque
/// non-JWT `sb_publishable_` / `sb_secret_` API keys (ASCII case-insensitive prefix match).
///
/// Callers must send such keys only on the `apikey` header and never as
/// `Authorization: Bearer <key>`. Legacy `eyJ...` JWT anon / service-role keys return `false`
/// and continue to send both `apikey` and `Authorization: Bearer`.
#[must_use]
pub fn is_opaque_supabase_api_key(key: &str) -> bool {
    let trimmed = key.trim().as_bytes();
    OPAQUE_SUPABASE_API_KEY_PREFIXES.iter().any(|prefix| {
        let prefix = prefix.as_bytes();
        trimmed
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// Locked hard-fail identifier for the `$0` free-tier closed-access copyright guard.
pub const FREE_TIER_MANUAL_DRAFT_REASON: &str = "free_tier_closed_access_manual_draft";

/// Locked `editor_grounding_notes` reminder attached to free-tier ClinicalTrials.gov-grounded drafts.
pub const FREE_TIER_CT_GOV_GROUNDING_NOTE: &str = "Drafted from public ClinicalTrials.gov record only (free-tier license guard); verify against linked journal article before publishing.";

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

    const SAMPLE_EDITION_JSON: &str = include_str!("../../../assets/fixtures/sample_edition.json");
    const CLINICAL_TERMS_JSON: &str = include_str!("../../../assets/clinical/clinical_terms.json");

    #[test]
    fn opaque_supabase_api_keys_are_detected_case_insensitively() {
        assert!(is_opaque_supabase_api_key("sb_publishable_abc123"));
        assert!(is_opaque_supabase_api_key("sb_secret_abc123"));
        assert!(is_opaque_supabase_api_key("  SB_Publishable_abc123\n"));
        assert!(is_opaque_supabase_api_key("SB_SECRET_abc123"));
        assert!(is_opaque_supabase_api_key("sb_publishable_"));
        assert!(is_opaque_supabase_api_key("sb_secret_"));
        assert!(!is_opaque_supabase_api_key(
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoiYW5vbiJ9.sig"
        ));
        assert!(!is_opaque_supabase_api_key("sb_other_abc123"));
        assert!(!is_opaque_supabase_api_key("xsb_secret_abc123"));
        assert!(!is_opaque_supabase_api_key(""));
        assert!(!is_opaque_supabase_api_key("sb_publishabl"));
    }

    #[test]
    fn canonical_identifiers_and_caps_are_locked() {
        assert_eq!(CANONICAL_PUBLIC_ORIGIN, "https://readchairside.com");
        assert_eq!(CANONICAL_IOS_BUNDLE_ID, "com.readchairside.app");
        assert_eq!(CANONICAL_EDITORIAL_EMAIL, "editorial@readchairside.com");
        assert_eq!(SESSION_CAP, 6);
        assert_eq!(SUPPORTIVE_CARE_RESERVE, 2);
        assert_eq!(FEED_FETCH_LIMIT, 360);
        assert_eq!(CANCER_TAG_LABELS.len(), 13);
        assert_eq!(PUBLISHED_STORIES_COLUMNS.len(), 23);
    }

    #[test]
    fn all_enum_variants_round_trip_exact_postgres_wire_strings() -> Result<(), serde_json::Error> {
        for (idx, tag) in CancerTag::ALL.iter().copied().enumerate() {
            assert_eq!(tag.as_str(), CANCER_TAG_LABELS[idx]);
            assert_eq!(CancerTag::from_wire(tag.as_str()), Some(tag));
            assert_eq!(CancerTag::from_wire_or_legacy_alias(tag.slug()), Some(tag));
            let json = serde_json::to_string(&tag)?;
            assert_eq!(json, format!("{:?}", tag.as_str()));
            let decoded: CancerTag = serde_json::from_str(&json)?;
            assert_eq!(decoded, tag);
            assert!(!tag.badge_topic_label().is_empty());
        }
        assert_eq!(CancerTag::from_wire("GI"), None);
        assert_eq!(CancerTag::from_wire("Blood"), None);
        assert_eq!(
            CancerTag::from_wire_or_legacy_alias("GI"),
            Some(CancerTag::ColorectalAndGi)
        );
        assert_eq!(
            CancerTag::from_wire_or_legacy_alias("Blood"),
            Some(CancerTag::BloodAndMarrow)
        );

        let expected_stages = [
            (EvidenceStage::FdaApproval, "fda_approval"),
            (EvidenceStage::Phase3Trial, "phase_3_trial"),
            (EvidenceStage::Phase2Trial, "phase_2_trial"),
            (EvidenceStage::Phase1Trial, "phase_1_trial"),
            (EvidenceStage::RealWorldOutcomes, "real_world_outcomes"),
            (
                EvidenceStage::SupportiveCareGuideline,
                "supportive_care_guideline",
            ),
        ];
        assert_eq!(EvidenceStage::ALL.len(), expected_stages.len());
        for (variant, wire) in expected_stages {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: EvidenceStage = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_editorial = [
            (EditorialStatus::QuarantinedAuto, "quarantined_auto"),
            (EditorialStatus::InReview, "in_review"),
            (EditorialStatus::Published, "published"),
            (EditorialStatus::RejectedHuman, "rejected_human"),
            (EditorialStatus::Archived, "archived"),
            (EditorialStatus::VetFailed, "vet_failed"),
        ];
        assert_eq!(EditorialStatus::ALL.len(), expected_editorial.len());
        for (variant, wire) in expected_editorial {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: EditorialStatus = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_ingest = [
            (IngestStatus::PendingVet, "pending_vet"),
            (IngestStatus::VettedPass, "vetted_pass"),
            (IngestStatus::VettedFail, "vetted_fail"),
            (IngestStatus::SkippedDuplicate, "skipped_duplicate"),
            (IngestStatus::VetFailed, "vet_failed"),
            (IngestStatus::Vetted, "vetted"),
            (IngestStatus::RejectedPrefilter, "rejected_prefilter"),
            (IngestStatus::Duplicate, "duplicate"),
        ];
        assert_eq!(IngestStatus::ALL.len(), expected_ingest.len());
        for (variant, wire) in expected_ingest {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: IngestStatus = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_retraction = [
            (RetractionStatus::Clear, "clear"),
            (RetractionStatus::Flagged, "flagged"),
            (RetractionStatus::Retracted, "retracted"),
            (RetractionStatus::Withdrawn, "withdrawn"),
        ];
        assert_eq!(RetractionStatus::ALL.len(), expected_retraction.len());
        for (variant, wire) in expected_retraction {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: RetractionStatus = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_license = [
            (LicenseTier::PublicDomain, "public_domain"),
            (LicenseTier::OpenAccess, "open_access"),
            (LicenseTier::Restricted, "restricted"),
        ];
        assert_eq!(LicenseTier::ALL.len(), expected_license.len());
        for (variant, wire) in expected_license {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: LicenseTier = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_jurisdictions = [
            (Jurisdiction::UsFda, "US_FDA"),
            (Jurisdiction::GlobalTrial, "GLOBAL_TRIAL"),
            (Jurisdiction::EuEma, "EU_EMA"),
            (Jurisdiction::UkMhra, "UK_MHRA"),
            (Jurisdiction::HealthCanada, "HEALTH_CANADA"),
        ];
        assert_eq!(Jurisdiction::ALL.len(), expected_jurisdictions.len());
        for (variant, wire) in expected_jurisdictions {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: Jurisdiction = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        let expected_pathways = [
            (ApprovalPathway::Regular, "regular"),
            (ApprovalPathway::Accelerated, "accelerated"),
            (ApprovalPathway::NotApplicable, "not_applicable"),
        ];
        assert_eq!(ApprovalPathway::ALL.len(), expected_pathways.len());
        for (variant, wire) in expected_pathways {
            assert_eq!(variant.as_str(), wire);
            let json = serde_json::to_string(&variant)?;
            assert_eq!(json, format!("{wire:?}"));
            let decoded: ApprovalPathway = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        for variant in AuthorityTier::ALL {
            let json = serde_json::to_string(&variant)?;
            let decoded: AuthorityTier = serde_json::from_str(&json)?;
            assert_eq!(decoded, variant);
        }

        Ok(())
    }

    #[test]
    fn sample_edition_fixture_and_23_column_postgrest_row_round_trip()
    -> Result<(), serde_json::Error> {
        let edition: EditionPayload = serde_json::from_str(SAMPLE_EDITION_JSON)?;
        assert_eq!(edition.edition_date, "2026-12-06");
        assert_eq!(edition.stories.len(), SESSION_CAP);

        let reserialized = serde_json::to_string(&edition)?;
        let reparsed: EditionPayload = serde_json::from_str(&reserialized)?;
        assert_eq!(edition, reparsed);

        // Verify serialized PublishedStory contains exact 23 columns of public.published_stories.
        let full_row_json = serde_json::json!({
            "id": "c1a50001-0001-4001-8001-000000000001",
            "edition_date": "2026-12-06",
            "status": "published",
            "badge": "FDA Approval \u{00B7} Breast Cancer",
            "cancer_tag": "Breast",
            "headline": "FDA approves datopotamab deruxtecan for hormone receptor positive breast cancer",
            "why_it_matters": "Gives adults another treatment option.",
            "layer_two_body": "Delivers treatment directly to TROP2 cells.",
            "study_context": "Study context and limits: Phase III TROPION-Breast01 trial, 732 patients.",
            "primary_source_label": "Read the FDA approval summary",
            "primary_source_url": "https://www.fda.gov/drugs/cancer-approvals/example",
            "source_name": "U.S. FDA",
            "source_published_at": "2025-01-17T00:00:00Z",
            "evidence_stage": "fda_approval",
            "jurisdiction": "US_FDA",
            "approval_pathway": "regular",
            "is_supportive_care": false,
            "nod_count": 4,
            "retraction_status": "clear",
            "correction_note": null,
            "published_at": "2026-12-06T12:00:00Z",
            "created_at": "2026-12-06T11:30:00Z",
            "updated_at": "2026-12-06T12:00:00Z"
        });

        let parsed_row: PublishedStory = serde_json::from_value(full_row_json.clone())?;
        let round_tripped_val = serde_json::to_value(&parsed_row)?;
        assert_eq!(round_tripped_val, full_row_json);

        if let Some(obj) = round_tripped_val.as_object() {
            assert_eq!(obj.len(), 23);
            for col in PUBLISHED_STORIES_COLUMNS {
                assert!(
                    obj.contains_key(col),
                    "missing published_stories column {col}"
                );
            }
        } else {
            panic!("PublishedStory must serialize as a JSON object");
        }

        // Verify diagnosis filter behavior including legacy aliases and Supportive Care.
        assert!(edition.stories[0].matches_diagnosis_filter("All Cancer Advances"));
        assert!(edition.stories[0].matches_diagnosis_filter("Breast"));
        assert!(!edition.stories[0].matches_diagnosis_filter("Lung"));
        assert!(edition.stories[2].matches_diagnosis_filter("GI"));
        assert!(edition.stories[2].matches_diagnosis_filter("Colorectal & GI"));
        assert!(edition.stories[3].matches_diagnosis_filter("Blood"));
        assert!(edition.stories[3].matches_diagnosis_filter("Blood & Marrow"));
        assert!(edition.stories[5].matches_diagnosis_filter("Supportive Care"));

        Ok(())
    }

    #[test]
    fn clinical_terms_and_four_warm_palettes_uphold_invariants() -> Result<(), serde_json::Error> {
        let catalog: ClinicalTermsCatalog = serde_json::from_str(CLINICAL_TERMS_JSON)?;
        assert_eq!(catalog.version, 1);
        assert!(!catalog.terms.is_empty());
        let round_trip: ClinicalTermsCatalog =
            serde_json::from_str(&serde_json::to_string(&catalog)?)?;
        assert_eq!(catalog, round_trip);

        for palette in PaletteTokens::ALL {
            for color in palette.all_colors() {
                assert!(
                    !color.is_pure_white(),
                    "palette {} contains forbidden #FFFFFF",
                    palette.name
                );
                assert!(
                    color.satisfies_warmth_invariant(),
                    "palette {} color {} violates zero-hospital-blue warmth invariant",
                    palette.name,
                    color.to_hex()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn editorial_scores_and_grounding_context_round_trip() -> Result<(), serde_json::Error> {
        let model_self = EditorialSubscores::new(25, 22, 24, 19);
        assert_eq!(model_self.composite_score, 90);
        let code = EditorialSubscores::new(25, 22, 24, 14);
        assert_eq!(code.composite_score, 85);

        let scores = EditorialScores {
            evidence_stage: EvidenceStage::Phase3Trial,
            evidence_stage_score: 25,
            human_relevance_score: 22,
            readability_score: 24,
            constructive_hope_score: 14,
            composite_score: 85,
            model_self_scores: model_self,
            code_scores: code,
            hard_fail_triggered: false,
            hard_fail_reasons: Vec::new(),
            warnings: vec![String::from("marginal_surrogate_magnitude_cap")],
            passes_editorial_gate: false,
            deterministic_audit_note: Some(String::from(
                "[Deterministic audit: scores clamped 90 -> 85 (hope 19 -> 14: marginal_surrogate_magnitude_cap)]",
            )),
            formatted_rationale: String::from(
                "Model scored 90. [Deterministic audit: scores clamped 90 -> 85 (hope 19 -> 14: marginal_surrogate_magnitude_cap)]",
            ),
        };
        let encoded = serde_json::to_string(&scores)?;
        let decoded: EditorialScores = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, scores);
        assert_eq!(
            decoded.format_rationale_with_defects(&[String::from("layer1:ungrounded_number:99")]),
            "Model scored 90. [Deterministic audit: scores clamped 90 -> 85 (hope 19 -> 14: marginal_surrogate_magnitude_cap)] [Post-validator defects: layer1:ungrounded_number:99]"
        );

        let grounding = GroundingContext::for_admin_story(
            "https://pubmed.ncbi.nlm.nih.gov/49600001/",
            Some(String::from("Phase 3 Lung Cancer Trial")),
            true,
            Some(String::from("[purged after 14 days]")),
            Some(String::from("2026-12-06T00:00:00Z")),
            Some(String::from(FREE_TIER_CT_GOV_GROUNDING_NOTE)),
            Some(String::from("ClinicalTrials.gov record NCT05551234")),
            vec![String::from("Overall Survival [Time Frame: 60 months]")],
            None,
        );
        assert!(!grounding.skip_number_grounding);
        assert_eq!(grounding.raw_source_text, None);
        assert_eq!(
            grounding.ct_gov_grounding_text.as_deref(),
            Some("ClinicalTrials.gov record NCT05551234")
        );
        let grounding_rt: GroundingContext =
            serde_json::from_str(&serde_json::to_string(&grounding)?)?;
        assert_eq!(grounding_rt, grounding);

        Ok(())
    }
}
