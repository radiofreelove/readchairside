#![forbid(unsafe_code)]

//! Native Rust clinical pipeline (`ingest`, `vet`, `retractions`) executed directly in GitHub Actions.

/// Canonical subcommands supported by the Chairside editorial cron pipeline.
pub const PIPELINE_TARGETS: [&str; 3] = ["ingest", "vet", "retractions"];

/// Locked hard-fail identifier for the `$0` free-tier closed-access copyright guard.
pub const FREE_TIER_MANUAL_DRAFT_REASON: &str = "free_tier_closed_access_manual_draft";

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
}
