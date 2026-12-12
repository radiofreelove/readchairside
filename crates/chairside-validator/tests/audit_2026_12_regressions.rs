#![forbid(unsafe_code)]

//! Regression tests for the 2026-12 clinical reliability audit:
//! - Unphased randomized supportive-care / survivorship trials must resolve to the
//!   supportive-care tier instead of being downgraded to `real_world_outcomes`.
//! - MASCC (and ONS / SIO / generic) clinical practice and consensus statements must set
//!   `is_guideline`, scoring >= 20 instead of falling to the unflagged `13` floor.
//! - Source stage enumerations ("Stage II, IIIA, and IIIB") and Unicode en/em dash ranges
//!   must ground draft stage ranges (`stage:2-3b`) only when both endpoints appear in the source.

use chairside_types::{
    ApprovalPathway, CancerTag, DeterministicEvaluationInput, EvidenceStage, GroundingContext,
    Jurisdiction, ScienceEditorOutput, StoryDraftInput,
};
use chairside_validator::{
    ExtractNumbersOptions, evaluate_candidate_deterministically, extract_phases_and_numbers,
    is_stage_range_grounded_by_endpoints, validate_draft,
};

fn supportive_model_output(url: &str, stage: EvidenceStage, tag: CancerTag) -> ScienceEditorOutput {
    ScienceEditorOutput {
        headline: String::from("Supportive care study reported quality of life findings"),
        badge: String::from("Supportive Care \u{00B7} Breast Cancer"),
        layer1: String::from(
            "In 412 long-term breast cancer survivors, quality of life was maintained with the program.",
        ),
        layer2: String::from(
            "Participants used a home program and reported fewer symptoms during follow-up visits.",
        ),
        study_context: String::from("Study context and limits: randomized study of 412 survivors."),
        primary_source_url: String::from(url),
        cancer_tag: tag,
        evidence_stage: stage,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: true,
        evidence_stage_score: 22,
        human_relevance_score: 20,
        readability_score: 20,
        constructive_hope_score: 20,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from("Supportive-care regression fixture."),
    }
}

#[test]
fn unphased_randomized_breast_survivorship_qol_trial_resolves_to_supportive_care_tier() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/41000001/";
    for claimed in [EvidenceStage::Phase3Trial, EvidenceStage::Phase2Trial] {
        let det = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
            title: String::from(
                "eHealth intervention prevents quality of life decline in long-term breast cancer survivors: a randomized controlled trial",
            ),
            raw_text: String::from(
                "In this randomized controlled trial, 412 long-term breast cancer survivors were assigned to an eHealth self-management intervention or usual care. Global quality of life declined in the usual care group but remained stable with the intervention at 12 months.",
            ),
            external_url: String::from(url),
            model_output: supportive_model_output(url, claimed, CancerTag::Breast),
            evidence_stage_hint: None,
            registered_primary_outcomes: Vec::new(),
        });

        assert_eq!(
            det.evidence_stage,
            EvidenceStage::SupportiveCareGuideline,
            "claimed {claimed:?} on an unphased randomized supportive trial must map to the supportive-care tier"
        );
        assert!(
            !det.warnings
                .iter()
                .any(|w| w.contains("real_world_outcomes")),
            "must not be downgraded to real_world_outcomes: {:?}",
            det.warnings
        );
        assert!(
            det.code_scores.evidence_stage_score >= 20,
            "randomized supportive-care tier must score >= 20, got {}",
            det.code_scores.evidence_stage_score
        );
    }

    // Control: an unphased, non-randomized retrospective supportive cohort still falls back to
    // real-world outcomes when the model over-claims Phase 3.
    let observational = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from(
            "Quality of life in breast cancer survivors: a retrospective cohort study",
        ),
        raw_text: String::from(
            "This retrospective cohort study reviewed quality of life questionnaires from 412 breast cancer survivors.",
        ),
        external_url: String::from(url),
        model_output: supportive_model_output(url, EvidenceStage::Phase3Trial, CancerTag::Breast),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });
    assert_eq!(
        observational.evidence_stage,
        EvidenceStage::RealWorldOutcomes
    );
}

#[test]
fn mascc_clinical_practice_statement_sets_guideline_flag_and_scores_at_least_20() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/41000002/";
    for (title, raw_text) in [
        (
            "Multinational Association of Supportive Care in Cancer clinical practice statement for nutrition impact symptoms in advanced cancer",
            "This clinical practice statement provides recommendations for assessing and managing nutrition impact symptoms such as nausea, taste change, and early satiety in adults with advanced cancer.",
        ),
        (
            "MASCC/ISOO clinical practice statements on oral mucositis care",
            "The MASCC/ISOO consensus statements summarize recommendations for preventing and treating oral mucositis in adults receiving chemotherapy.",
        ),
        (
            "ONS guideline for cancer-related fatigue",
            "The ONS guideline offers recommendations for managing cancer-related fatigue in adults during and after treatment.",
        ),
        (
            "SIO clinical practice statement on acupuncture for chemotherapy-induced nausea",
            "The SIO statement provides recommendations on acupuncture for nausea in adults receiving chemotherapy.",
        ),
    ] {
        let det = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
            title: String::from(title),
            raw_text: String::from(raw_text),
            external_url: String::from(url),
            model_output: supportive_model_output(
                url,
                EvidenceStage::SupportiveCareGuideline,
                CancerTag::SupportiveCare,
            ),
            evidence_stage_hint: None,
            registered_primary_outcomes: Vec::new(),
        });
        assert_eq!(det.evidence_stage, EvidenceStage::SupportiveCareGuideline);
        assert!(
            det.code_scores.evidence_stage_score >= 20,
            "{title}: guideline-flagged supportive statement must score >= 20, got {}",
            det.code_scores.evidence_stage_score
        );
    }
}

fn stage_range_draft(study_context: &str) -> StoryDraftInput {
    StoryDraftInput {
        badge: Some(String::from("Phase 3 Trial \u{00B7} Breast Cancer")),
        headline: Some(String::from("Therapy tested in breast cancer")),
        layer1: Some(String::from(
            "In a Phase 3 trial of 412 patients, the therapy was studied after surgery.",
        )),
        layer2: Some(String::from("Treatment was given after surgery.")),
        study_context: Some(String::from(study_context)),
        primary_source_url: Some(String::from("https://www.fda.gov/example-stage")),
        ..StoryDraftInput::default()
    }
}

fn stage_range_grounding(raw_source_text: &str) -> GroundingContext {
    GroundingContext {
        title: Some(String::from("Phase III adjuvant trial in breast cancer")),
        raw_source_text: Some(String::from(raw_source_text)),
        external_url: String::from("https://www.fda.gov/example-stage"),
        ..GroundingContext::default()
    }
}

#[test]
fn stage_range_is_grounded_when_both_endpoints_are_enumerated_in_source() {
    let draft = stage_range_draft(
        "Study context and limits: Phase 3 trial in 412 patients with stages II to IIIB breast cancer.",
    );
    for source in [
        "Phase III trial enrolled 412 patients with Stage II, IIIA, and IIIB breast cancer.",
        "Phase III trial enrolled 412 patients with Stages II and IIIB breast cancer.",
        "Phase III trial enrolled 412 patients with Stage II\u{2013}IIIB breast cancer.",
        "Phase III trial enrolled 412 patients with Stage II\u{2014}IIIB breast cancer.",
    ] {
        let res = validate_draft(&draft, &stage_range_grounding(source));
        assert!(
            !res.errors.iter().any(|e| e.contains("stage:")),
            "source {source:?} should ground stage:2-3b, got {:?}",
            res.errors
        );
    }

    let enumerated = extract_phases_and_numbers(
        "Stage II, IIIA, and IIIB breast cancer",
        ExtractNumbersOptions {
            expand_sub_labels: true,
            ..ExtractNumbersOptions::default()
        },
    );
    for tok in ["stage:2", "stage:3a", "stage:3b", "stage:3"] {
        assert!(
            enumerated.phases.contains(tok),
            "missing {tok}: {:?}",
            enumerated.phases
        );
    }
    assert!(is_stage_range_grounded_by_endpoints(
        "stage:2-3b",
        &enumerated.phases
    ));

    let en_dash =
        extract_phases_and_numbers("Stage II\u{2013}IIIB", ExtractNumbersOptions::default());
    assert!(
        en_dash.phases.contains("stage:2-3b"),
        "{:?}",
        en_dash.phases
    );
}

#[test]
fn stage_range_with_an_endpoint_absent_from_source_stays_ungrounded() {
    let draft = stage_range_draft(
        "Study context and limits: Phase 3 trial in 412 patients with stages II to IIIB breast cancer.",
    );
    let res = validate_draft(
        &draft,
        &stage_range_grounding(
            "Phase III trial enrolled 412 patients with Stage II and IIIA breast cancer.",
        ),
    );
    assert!(!res.valid);
    assert!(
        res.errors
            .iter()
            .any(|e| e == "study_context:ungrounded_number:stage:2-3b"),
        "expected stage:2-3b to stay ungrounded, got {:?}",
        res.errors
    );
    assert!(
        res.errors
            .iter()
            .any(|e| e == "study_context:ungrounded_number:stage:3b"),
        "expected stage:3b endpoint to stay ungrounded, got {:?}",
        res.errors
    );

    let source_phases = extract_phases_and_numbers(
        "Stage II and IIIA",
        ExtractNumbersOptions {
            expand_sub_labels: true,
            ..ExtractNumbersOptions::default()
        },
    )
    .phases;
    assert!(!is_stage_range_grounded_by_endpoints(
        "stage:2-3b",
        &source_phases
    ));
    assert!(!is_stage_range_grounded_by_endpoints(
        "stage:4",
        &source_phases
    ));
    assert!(!is_stage_range_grounded_by_endpoints(
        "phase:2-3",
        &source_phases
    ));
}
