#![forbid(unsafe_code)]

//! Native Rust clinical pipeline (`ingest`, `vet`, `check-retractions`) executed directly in GitHub Actions.

pub mod dedupe;
pub mod error;
pub mod http;
pub mod ingest;
pub mod integrity;
pub mod prompt;
pub(crate) mod regex_util;
pub mod retractions;
pub mod sources;
pub mod supabase;
pub mod vet;

/// Canonical subcommands supported by the Chairside editorial cron pipeline.
pub const PIPELINE_TARGETS: [&str; 3] = ["ingest", "vet", "retractions"];

/// Locked hard-fail identifier for the `$0` free-tier closed-access copyright guard.
pub const FREE_TIER_MANUAL_DRAFT_REASON: &str = chairside_types::FREE_TIER_MANUAL_DRAFT_REASON;

/// Number of canonical `public.cancer_tag` categories recognized by the pipeline.
pub const SUPPORTED_CANCER_TAG_COUNT: usize = chairside_types::CANCER_TAG_LABELS.len();

/// Minimum composite Science Editor score enforced before `in_review` promotion.
pub const PIPELINE_MIN_COMPOSITE_SCORE: u8 = chairside_validator::MIN_COMPOSITE_SCORE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_targets_and_gate_link_cleanly() {
        assert_eq!(PIPELINE_TARGETS, ["ingest", "vet", "retractions"]);
        assert_eq!(
            FREE_TIER_MANUAL_DRAFT_REASON,
            "free_tier_closed_access_manual_draft"
        );
        assert_eq!(SUPPORTED_CANCER_TAG_COUNT, 13);
        assert_eq!(PIPELINE_MIN_COMPOSITE_SCORE, 76);
        assert!(chairside_validator::passes_editorial_gate(
            21, 20, 22, 19, false
        ));
    }

    #[test]
    fn all_static_pipeline_regexes_compile_without_error() {
        for (idx, re) in dedupe::all_dedupe_regexes().into_iter().enumerate() {
            assert!(re.is_some(), "dedupe regex #{idx} failed to compile");
        }
        for (idx, re) in integrity::all_integrity_regexes().into_iter().enumerate() {
            assert!(re.is_some(), "integrity regex #{idx} failed to compile");
        }
        for (idx, re) in ingest::all_ingest_regexes().into_iter().enumerate() {
            assert!(re.is_some(), "ingest regex #{idx} failed to compile");
        }
        for (idx, re) in vet::all_vet_regexes().into_iter().enumerate() {
            assert!(re.is_some(), "vet regex #{idx} failed to compile");
        }
        for (idx, re) in retractions::all_retraction_regexes()
            .into_iter()
            .enumerate()
        {
            assert!(re.is_some(), "retractions regex #{idx} failed to compile");
        }
    }
}
