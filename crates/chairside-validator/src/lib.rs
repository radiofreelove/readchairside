#![forbid(unsafe_code)]

//! Deterministic clinical grounding, rubric gating, style, and banned-stem validation for Chairside.

/// Minimum composite rubric score required to enter the human review queue.
pub const MIN_COMPOSITE_SCORE: u8 = 76;

/// Minimum `evidence_stage_score` subscore required by the editorial gate.
pub const MIN_EVIDENCE_STAGE_SCORE: u8 = 15;

/// Minimum `constructive_hope_score` subscore required by the editorial gate.
pub const MIN_CONSTRUCTIVE_HOPE_SCORE: u8 = 18;

/// Locked count of banned hype and martial stem rules.
pub const BANNED_STEM_RULE_COUNT: usize = 12;

/// Returns `true` when `label` matches one of the 13 canonical `public.cancer_tag` enum values.
#[must_use]
pub fn is_valid_cancer_tag_label(label: &str) -> bool {
    chairside_types::CANCER_TAG_LABELS.contains(&label)
}

/// Evaluates the code-enforced four-part Science Editor rubric gate.
#[must_use]
pub const fn passes_editorial_gate(
    evidence_stage_score: u8,
    human_relevance_score: u8,
    readability_score: u8,
    constructive_hope_score: u8,
    hard_fail_triggered: bool,
) -> bool {
    if hard_fail_triggered {
        return false;
    }
    let composite = evidence_stage_score
        .saturating_add(human_relevance_score)
        .saturating_add(readability_score)
        .saturating_add(constructive_hope_score);
    composite >= MIN_COMPOSITE_SCORE
        && evidence_stage_score >= MIN_EVIDENCE_STAGE_SCORE
        && constructive_hope_score >= MIN_CONSTRUCTIVE_HOPE_SCORE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editorial_gate_and_tag_check_enforce_locked_thresholds() {
        assert_eq!(BANNED_STEM_RULE_COUNT, 12);
        assert!(is_valid_cancer_tag_label("Supportive Care"));
        assert!(is_valid_cancer_tag_label("Colorectal & GI"));
        assert!(!is_valid_cancer_tag_label("GI"));
        assert!(passes_editorial_gate(20, 20, 18, 18, false));
        assert!(!passes_editorial_gate(20, 20, 18, 18, true));
        assert!(!passes_editorial_gate(14, 22, 22, 22, false));
        assert!(!passes_editorial_gate(20, 22, 22, 17, false));
        assert!(!passes_editorial_gate(15, 19, 19, 18, false));
    }
}
