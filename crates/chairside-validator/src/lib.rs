#![forbid(unsafe_code)]

//! Deterministic clinical grounding, rubric gating, style, and banned-stem validation for Chairside.

pub mod editorial_scorer;
pub mod post_validator;
pub mod prefilter;
pub(crate) mod regex_util;

use chairside_types::{EditorialSubscores, ScienceEditorOutput};

pub use editorial_scorer::{
    compute_composite_score, evaluate_candidate_deterministically, format_deterministic_audit_note,
    has_verified_survival_benefit, split_clinical_survival_units,
};
pub use post_validator::{
    BANNED_STEM_LABELS, ExtractNumbersOptions, ExtractedPhasesAndNumbers,
    MAX_PROMPT_RAW_TEXT_CHARS, PROMPT_TRUNCATION_MARKER, canonicalize_number_token,
    check_banned_stems, check_style_and_banned_stems, clip_raw_text_for_prompt, count_sentences,
    count_words, extract_phases_and_numbers, has_absolute_metric,
    is_stage_range_grounded_by_endpoints, is_valid_https_url, is_verbatim_https_primary_source_url,
    normalize_leading_decimals, normalize_llm_draft_typography, normalize_llm_prose_field,
    strip_prompt_truncation_marker, validate_correction_note, validate_draft,
};
pub use prefilter::{
    PrefilterInput, PrefilterResult, count_substantive_words, is_general_feed_item,
    parse_iso8601_utc_millis, prefilter,
};

/// Maximum score for each of the four rubric dimensions (`0..=25`).
pub const MAX_DIMENSION_SUBSCORE: u8 = 25;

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

/// Evaluates the code-enforced four-part Science Editor rubric gate
/// (`_shared/science_editor_prompt.ts` `passesEditorialGate`).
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
    if evidence_stage_score > MAX_DIMENSION_SUBSCORE
        || human_relevance_score > MAX_DIMENSION_SUBSCORE
        || readability_score > MAX_DIMENSION_SUBSCORE
        || constructive_hope_score > MAX_DIMENSION_SUBSCORE
    {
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

/// Evaluates [`passes_editorial_gate`] directly on an [`EditorialSubscores`] bundle.
#[must_use]
pub const fn passes_editorial_gate_scores(
    scores: EditorialSubscores,
    hard_fail_triggered: bool,
) -> bool {
    passes_editorial_gate(
        scores.evidence_stage_score,
        scores.human_relevance_score,
        scores.readability_score,
        scores.constructive_hope_score,
        hard_fail_triggered,
    )
}

/// Evaluates [`passes_editorial_gate`] directly on a [`ScienceEditorOutput`].
#[must_use]
pub const fn passes_editorial_gate_output(output: &ScienceEditorOutput) -> bool {
    passes_editorial_gate(
        output.evidence_stage_score,
        output.human_relevance_score,
        output.readability_score,
        output.constructive_hope_score,
        output.hard_fail_triggered,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editorial_gate_and_tag_check_enforce_locked_thresholds() {
        assert_eq!(BANNED_STEM_RULE_COUNT, 12);
        assert_eq!(BANNED_STEM_LABELS.len(), BANNED_STEM_RULE_COUNT);
        assert!(is_valid_cancer_tag_label("Supportive Care"));
        assert!(is_valid_cancer_tag_label("Colorectal & GI"));
        assert!(!is_valid_cancer_tag_label("GI"));
        assert!(passes_editorial_gate(20, 20, 18, 18, false));
        assert!(!passes_editorial_gate(20, 20, 18, 18, true));
        assert!(!passes_editorial_gate(14, 22, 22, 22, false));
        assert!(!passes_editorial_gate(20, 22, 22, 17, false));
        assert!(!passes_editorial_gate(15, 19, 19, 18, false));
        assert!(!passes_editorial_gate(26, 20, 20, 20, false));
    }

    #[test]
    fn all_static_validator_regexes_compile_without_error() {
        for (idx, re) in prefilter::all_prefilter_regexes().into_iter().enumerate() {
            assert!(re.is_some(), "prefilter regex #{idx} failed to compile");
        }
        for (idx, re) in post_validator::all_post_validator_regexes()
            .into_iter()
            .enumerate()
        {
            assert!(
                re.is_some(),
                "post_validator regex #{idx} failed to compile"
            );
        }
        for (idx, re) in editorial_scorer::all_editorial_scorer_regexes()
            .into_iter()
            .enumerate()
        {
            assert!(
                re.is_some(),
                "editorial_scorer regex #{idx} failed to compile"
            );
        }
        for (idx, re) in editorial_scorer::all_editorial_scorer_extra_regexes()
            .into_iter()
            .enumerate()
        {
            assert!(
                re.is_some(),
                "editorial_scorer extra regex #{idx} failed to compile"
            );
        }
    }
}
