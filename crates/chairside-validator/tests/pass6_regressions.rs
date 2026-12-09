#![forbid(unsafe_code)]

//! Dedicated regression tests for every `0273c97` Pass 6 clinical pipeline audit fix:
//! - Strict per-sentence `has_verified_survival_benefit` (`"per os"`, lowercase `"os"`,
//!   immature/not-reached/ongoing/secondary/non-significant OS, and CT.gov registered outcomes).
//! - Phase 3 zero-cohort score (`23` vs `25`).
//! - Exact `[Deterministic audit: ...]` rationale suffix formatting and unclamped passthrough.
//! - Admin-edit grounding with `ct_gov_grounding_text` + `registered_primary_outcomes` +
//!   `editor_grounding_notes` + `persisted_story_baseline` before and after 14-day TDM purge.

use chairside_types::{
    ApprovalPathway, CancerTag, DeterministicEvaluationInput, EvidenceStage,
    FREE_TIER_CT_GOV_GROUNDING_NOTE, GroundingContext, Jurisdiction, ScienceEditorOutput,
    StoryDraftInput,
};
use chairside_validator::{
    evaluate_candidate_deterministically, has_verified_survival_benefit,
    split_clinical_survival_units, validate_draft,
};

fn base_pass6_model_output(url: &str) -> ScienceEditorOutput {
    ScienceEditorOutput {
        headline: String::from(
            "Oral capsule X extended progression-free survival slightly in gastric cancer",
        ),
        badge: String::from("Phase III Trial \u{00B7} Colorectal & GI"),
        layer1: String::from(
            "In 380 patients with gastric cancer, median progression-free survival was 5.5 vs 4.2 months (HR 0.82).",
        ),
        layer2: String::from(
            "Capsules were taken daily by mouth during outpatient clinic visits, and mild fatigue was the most common side effect.",
        ),
        study_context: String::from("Study context and limits: Phase 3 trial in 380 patients."),
        primary_source_url: String::from(url),
        cancer_tag: CancerTag::ColorectalAndGi,
        evidence_stage: EvidenceStage::FdaApproval,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: false,
        evidence_stage_score: 23,
        human_relevance_score: 23,
        readability_score: 22,
        constructive_hope_score: 22,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from("Model claimed approval and high hope score."),
    }
}

#[test]
fn pass6_survival_rejects_latin_per_os_oral_administration_and_lowercase_os() {
    for oral_dosing_sentence in [
        "Patients received 40 mg capsules improved per os twice daily; median PFS was 5.5 vs 4.2 months.",
        "Treatment prolonged progression-free survival when administered Per Os (HR 0.68).",
        "Oral tablets taken PER OS were longer tolerated than intravenous chemotherapy.",
        "Metastatic lesion in the os ilium was improved after radiation; median PFS 5.2 vs 4.1 months.",
        "Improved os lesions were noted on bone scan without survival gain.",
    ] {
        assert!(
            !has_verified_survival_benefit(oral_dosing_sentence),
            "Expected false for oral/anatomical 'per os'/'os' sentence: {oral_dosing_sentence}"
        );
    }

    // In the same paragraph, "per os" in clause 1 + true uppercase "OS" benefit in clause 2 MUST pass!
    assert!(has_verified_survival_benefit(
        "Patients received tablets administered per os once daily. Median OS was 24.0 vs 16.0 months (HR 0.66)."
    ));
}

#[test]
fn pass6_survival_rejects_immature_not_reached_ongoing_and_secondary_endpoint_os() {
    let negative_or_immature_cases = [
        "Secondary endpoints included overall survival.",
        "Key secondary endpoints were overall survival and duration of response.",
        "Overall survival was a secondary endpoint.",
        "OS is an exploratory outcome.",
        "Overall survival data were at 24% maturity and follow-up for overall survival is ongoing.",
        "OS follow-up remains ongoing across participating centers.",
        "Median OS was not yet reached in either treatment arm.",
        "Overall survival remained immature at the interim data cutoff.",
        "Overall survival did not statistically significantly improve (18.6 vs 18.3 months).",
        "Treatment failed to prolong overall survival compared with chemotherapy.",
        "There was no statistically significant difference in overall survival between arms.",
        "Median overall survival was 14.0 vs 16.2 months in the control group.", // inverted X < Y
        "Median overall survival moved from 18.0 months to 16.5 months.", // inverted to < from
    ];

    for text in negative_or_immature_cases {
        assert!(
            !has_verified_survival_benefit(text),
            "Expected has_verified_survival_benefit=false for: {text}"
        );
    }
}

#[test]
fn pass6_survival_rejects_non_significant_hr_p_value_and_ci_crossing_one() {
    let non_sig_cases = [
        "Median overall survival was 19.2 vs 17.8 months (HR 0.96; p = 0.42).",
        "Overall survival favored treatment numerically (21.0 vs 18.4 months; HR 0.95).",
        "Median OS was 22.0 vs 18.5 months (HR 0.81; p = 0.06).",
        "Overall survival improved numerically (22.0 vs 18.5 months; p >= 0.05).",
        "Overall survival hazard ratio (95% CI, 0.71 to 1.04) was 0.86.",
        "OS HR [95% CI: 0.69-1.02] showed no significant benefit.",
    ];
    for text in non_sig_cases {
        assert!(
            !has_verified_survival_benefit(text),
            "Expected non-significant OS to be rejected: {text}"
        );
    }

    // Duration range after CI ("2 months") must not be mistaken for an HR CI upper bound >= 1
    assert!(has_verified_survival_benefit(
        "Overall survival improved significantly; HR, 95% CI 0.54 to 0.78, checkups every 1 to 2 months."
    ));
}

#[test]
fn pass6_survival_ignores_ct_gov_registered_primary_outcomes_header_and_metadata() {
    let text_with_registered_header = [
        "Registered primary outcomes: Overall Survival (OS) [Time Frame: 60 months]",
        "Randomized Phase 3 trial enrolled 380 adults with advanced gastric cancer receiving capsules administered per os.",
        "Median progression-free survival was 5.5 vs 4.2 months (HR 0.82; p = 0.04).",
        "Secondary endpoints included overall survival. Overall survival data were at 24% maturity.",
    ]
    .join("\n");

    let units = split_clinical_survival_units(&text_with_registered_header);
    assert!(
        !units.iter().any(|u| u
            .to_ascii_lowercase()
            .starts_with("registered primary outcomes")),
        "split_clinical_survival_units must drop Registered primary outcomes header: {units:?}"
    );
    assert!(!has_verified_survival_benefit(&text_with_registered_header));

    // And inside evaluate_candidate_deterministically, registered_primary_outcomes mentioning
    // "Overall Survival" must NEVER prevent marginal_surrogate_magnitude_cap!
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4950001/";
    let marginal_det = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Phase 3 randomized trial of therapy X in advanced gastric cancer"),
        raw_text: String::from(
            "Randomized Phase 3 trial enrolled 380 adults with advanced gastric cancer receiving capsules administered per os. Median progression-free survival was 5.5 vs 4.2 months (HR 0.82; p = 0.04). Secondary endpoints included overall survival. Overall survival data were at 24% maturity and follow-up for overall survival is ongoing.",
        ),
        external_url: String::from(url),
        model_output: base_pass6_model_output(url),
        evidence_stage_hint: None,
        registered_primary_outcomes: vec![String::from("Overall Survival [Time Frame: 60 months]")],
    });

    assert!(
        marginal_det
            .warnings
            .contains(&String::from("marginal_surrogate_magnitude_cap")),
        "Expected marginal_surrogate_magnitude_cap, got {:?}",
        marginal_det.warnings
    );
    assert!(marginal_det.constructive_hope_score <= 14);
    assert!(!marginal_det.passes_editorial_gate);
}

#[test]
fn pass6_survival_recognizes_all_true_positive_os_benefit_patterns() {
    let positive_cases = [
        // 1) Positive verb before OS
        "In 420 patients, adjuvant therapy significantly prolonged overall survival.",
        // 2) Positive verb after OS
        "Overall survival was statistically significantly longer in the combination arm.",
        // 3) Median OS X vs Y (X > Y) + semicolon inside parens preserved
        "Secondary endpoints included progression-free survival. Median OS 24.0 vs 16.0 months (HR 0.66; p = 0.0003).",
        // 4) Median OS from X to Y (Y > X)
        "The oral regimen extended median overall survival from 15.2 months to 22.6 months.",
        // 5) OS / risk of death followed by HR < 0.95
        "Treatment reduced risk of death with HR 0.71 (95% CI 0.58 to 0.87).",
        // 6) HR for death / OS < 0.95
        "The hazard ratio for death was 0.68 in the intention-to-treat population.",
        // 7) Structured ClinicalTrials.gov PRIMARY Outcome line
        "PRIMARY Outcome: Median Overall Survival (36 months). Results: Oral Tablet: 24.8 months vs Chemotherapy: 17.4 months. Statistics: Hazard Ratio 0.68, p = 0.0004.",
        // 8) OS Landmark percentage rate X% vs Y% (X > Y)
        "Three-year overall survival was 74.2% versus 58.1% with placebo.",
    ];

    for text in positive_cases {
        assert!(
            has_verified_survival_benefit(text),
            "Expected has_verified_survival_benefit=true for: {text}"
        );
    }
}

#[test]
fn pass6_phase_3_omitting_sample_size_drops_200_patient_bonus_scoring_23() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4950003/";
    let mut model = base_pass6_model_output(url);
    model.evidence_stage = EvidenceStage::Phase3Trial;
    model.cancer_tag = CancerTag::Melanoma;
    model.evidence_stage_score = 25;

    let det = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Randomized Phase 3 study of oral drug Y in melanoma"),
        raw_text: String::from(
            "Randomized Phase 3 trial evaluated progression-free survival with oral tablets (14.2 vs 8.6 months, HR 0.62).",
        ),
        external_url: String::from(url),
        model_output: model,
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert_eq!(
        det.code_scores.evidence_stage_score, 23,
        "Phase 3 omitting enrollment count must score 19 + 2 (randomized) + 2 (efficacy) = 23, not 25"
    );
    assert_eq!(det.evidence_stage_score, 23);
}

#[test]
fn pass6_audit_note_formats_exact_suffix_when_clamped_and_preserves_clean_rationale() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4950001/";
    let clamped = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Phase 3 randomized trial of therapy X in advanced gastric cancer"),
        raw_text: String::from(
            "Randomized Phase 3 trial enrolled 380 adults with advanced gastric cancer receiving capsules administered per os. Median progression-free survival was 5.5 vs 4.2 months (HR 0.82; p = 0.04). Secondary endpoints included overall survival. Overall survival data were at 24% maturity and follow-up for overall survival is ongoing.",
        ),
        external_url: String::from(url),
        model_output: base_pass6_model_output(url),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    let Some(note) = clamped.deterministic_audit_note.as_deref() else {
        panic!("Expected deterministic_audit_note when stage and hope were clamped");
    };
    assert!(note.starts_with("[Deterministic audit: "));
    assert!(note.contains("stage fda_approval -> phase_3_trial"));
    assert!(note.contains("scores clamped 90 -> "));
    assert!(note.contains("marginal_surrogate_magnitude_cap"));
    assert!(
        clamped
            .formatted_rationale
            .starts_with("Model claimed approval and high hope score. [Deterministic audit: ")
    );

    let with_defects =
        clamped.format_rationale_with_defects(&[String::from("layer1:ungrounded_number:99")]);
    assert!(with_defects.ends_with("[Post-validator defects: layer1:ungrounded_number:99]"));

    // Clean positive OS trial where model self-scores <= code_scores -> deterministic_audit_note is None
    // and formatted_rationale is byte-identical to model reasoning!
    let clean_url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4950002/";
    let clean_model = ScienceEditorOutput {
        headline: String::from("Oral therapy improved lung cancer survival in Phase 3 study"),
        badge: String::from("Phase III Trial \u{00B7} Lung Cancer"),
        layer1: String::from(
            "In 350 patients with lung cancer, median OS was 24.0 vs 16.0 months (HR 0.66).",
        ),
        layer2: String::from(
            "Patients took oral tablets once daily during outpatient follow-up, and mild fatigue was the most common side effect.",
        ),
        study_context: String::from("Study context and limits: Phase 3 trial in 350 patients."),
        primary_source_url: String::from(clean_url),
        cancer_tag: CancerTag::Lung,
        evidence_stage: EvidenceStage::Phase3Trial,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: false,
        evidence_stage_score: 25,
        human_relevance_score: 22,
        readability_score: 24,
        constructive_hope_score: 22,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from("Meaningful overall survival benefit."),
    };

    let clean_scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Randomized Phase 3 trial in 350 adults with lung cancer"),
        raw_text: String::from(
            "Randomized Phase 3 study enrolled 350 patients with advanced lung cancer. Secondary endpoints included progression-free survival. Median OS 24.0 vs 16.0 months (HR 0.66). Oral tablets caused mild fatigue.",
        ),
        external_url: String::from(clean_url),
        model_output: clean_model,
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert!(clean_scores.passes_editorial_gate);
    assert_eq!(clean_scores.deterministic_audit_note, None);
    assert_eq!(
        clean_scores.formatted_rationale,
        "Meaningful overall survival benefit."
    );
}

#[test]
fn pass6_admin_ct_gov_grounding_and_registered_outcomes_before_and_after_14_day_tdm_purge() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/49600001/";
    let ct_grounding_text = [
        "ClinicalTrials.gov record NCT05551234: Phase 3 Trial in Advanced Lung Cancer.",
        "Enrollment: 520 participants.",
        "PRIMARY Outcome: Median Overall Survival (36 months). Results: Oral Tablet: 24.8 months vs Chemotherapy: 17.4 months. Statistics: Hazard Ratio 0.68, p = 0.0004.",
    ]
    .join("\n");

    let base_ct_draft = StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Lung Cancer")),
        headline: Some(String::from(
            "Oral targeted therapy extended survival in advanced lung cancer trial",
        )),
        layer1: Some(String::from(
            "In 520 adults with lung cancer, median overall survival reached 24.8 months vs 17.4 months (HR 0.68).",
        )),
        layer2: Some(String::from(
            "Participants took an oral tablet once daily with 36 months of primary follow-up.",
        )),
        study_context: Some(String::from(
            "Study context and limits: Phase 3 trial in 520 adults; overall survival 24.8 vs 17.4 months (HR 0.68).",
        )),
        primary_source_url: Some(String::from(url)),
        cancer_tag: Some(String::from("Lung")),
        evidence_stage: Some(String::from("phase_3_trial")),
        jurisdiction: Some(String::from("GLOBAL_TRIAL")),
        approval_pathway: Some(String::from("not_applicable")),
        is_supportive_care: Some(false),
        ..StoryDraftInput::default()
    };

    // 1) Before 14-day purge: raw_candidates.raw_text has withheld publisher placeholder (plus a
    //    secret publisher number 88.8% that was never shown to the model); ct_gov_grounding_text
    //    grounds 520, 24.8, 17.4, 0.68, 36 while blocking 88.8%!
    let pre_purge_ctx = GroundingContext::for_admin_story(
        url,
        Some(String::from(
            "Phase III oral therapy in advanced lung cancer",
        )),
        true,
        Some(String::from(
            "Journal: N Engl J Med | Closed-access publisher abstract withheld (88.8%).",
        )),
        Some(String::from("2026-12-06T00:00:00.000Z")),
        Some(String::from(FREE_TIER_CT_GOV_GROUNDING_NOTE)),
        Some(ct_grounding_text.clone()),
        vec![String::from("Overall Survival [Time Frame: 60 months]")],
        None,
    );
    let approve_res = validate_draft(&base_ct_draft, &pre_purge_ctx);
    assert!(
        approve_res.valid,
        "CT.gov-grounded approve failed: {:?}",
        approve_res.errors
    );

    let mut leaked_publisher_num = base_ct_draft.clone();
    leaked_publisher_num.layer2 = Some(String::from(
        "Participants took an oral tablet once daily with 88.8% adherence.",
    ));
    let leaked_res = validate_draft(&leaked_publisher_num, &pre_purge_ctx);
    assert!(!leaked_res.valid);
    assert!(
        leaked_res
            .errors
            .contains(&String::from("layer2:ungrounded_number:88.8"))
    );

    // 2) After 14-day TDM purge (`raw_text = "[purged after 14 days]"`): editing study_context to
    //    cite 60 months from registered_primary_outcomes succeeds, while unfounded 99.5% and the
    //    purged-placeholder digit "14" both fail!
    let post_purge_ctx = GroundingContext::for_admin_story(
        url,
        Some(String::from(
            "Phase III oral therapy in advanced lung cancer",
        )),
        true,
        Some(String::from("[purged after 14 days]")),
        Some(String::from("2026-12-06T00:00:00.000Z")),
        Some(String::from(FREE_TIER_CT_GOV_GROUNDING_NOTE)),
        Some(ct_grounding_text),
        vec![String::from("Overall Survival [Time Frame: 60 months]")],
        None,
    );

    let mut edited_60m = base_ct_draft.clone();
    edited_60m.study_context = Some(String::from(
        "Study context and limits: Phase 3 trial in 520 adults; primary outcome tracked up to 60 months (24.8 vs 17.4 months, HR 0.68).",
    ));
    let edit_ok = validate_draft(&edited_60m, &post_purge_ctx);
    assert!(
        edit_ok.valid,
        "60 months from registered_primary_outcomes should be grounded: {:?}",
        edit_ok.errors
    );

    let mut unfounded_995 = base_ct_draft;
    unfounded_995.layer2 = Some(String::from("Oral tablets achieved 99.5% adherence."));
    let bad_edit = validate_draft(&unfounded_995, &post_purge_ctx);
    assert!(!bad_edit.valid);
    assert!(
        bad_edit
            .errors
            .contains(&String::from("layer2:ungrounded_number:99.5"))
    );

    // 3) Non-CT.gov story after 14-day TDM purge (`""`, `None`, `"[purged post-editorial-decision...]"`):
    //    existing persisted story numbers remain valid, "[purged after 14 days]" does NOT leak "14",
    //    and brand-new numbers require editor_grounding_notes.
    let baseline = "Phase III Trial Breast Cancer Oral therapy slows progression in advanced breast cancer trial In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 8.4 months compared with 5.2 months. Study context and limits: Phase III randomized trial of 320 patients (8.4 months vs 5.2 months, HR 0.70).";
    let breast_url = "https://pubmed.ncbi.nlm.nih.gov/39990001/";
    let breast_draft = StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Breast Cancer")),
        headline: Some(String::from(
            "Oral therapy slows progression in advanced breast cancer trial",
        )),
        layer1: Some(String::from(
            "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 8.4 months compared with 5.2 months.",
        )),
        layer2: Some(String::from(
            "Patients took one tablet daily with routine blood count checks. Fatigue and mild nausea were the most common side effects.",
        )),
        study_context: Some(String::from(
            "Study context and limits: Phase III randomized trial of 320 patients (8.4 months vs 5.2 months, HR 0.70).",
        )),
        primary_source_url: Some(String::from(breast_url)),
        cancer_tag: Some(String::from("Breast")),
        evidence_stage: Some(String::from("phase_3_trial")),
        ..StoryDraftInput::default()
    };

    for purged_raw in [
        None,
        Some(String::new()),
        Some(String::from(
            "[purged post-editorial-decision per TDM retention policy]",
        )),
        Some(String::from("[purged after 14 days]")),
    ] {
        let purged_ctx = GroundingContext::for_admin_story(
            breast_url,
            Some(String::from(
                "Phase III oral therapy in advanced breast cancer",
            )),
            true,
            purged_raw.clone(),
            Some(String::from("2026-12-06T00:00:00.000Z")),
            None,
            None,
            Vec::new(),
            Some(String::from(baseline)),
        );

        let corr_ok = validate_draft(&breast_draft, &purged_ctx);
        assert!(
            corr_ok.valid,
            "Post-purge baseline correction failed for {purged_raw:?}: {:?}",
            corr_ok.errors
        );

        // Purged marker "[purged after 14 days]" must NOT leak "14" into grounded numbers!
        let mut leak_14 = breast_draft.clone();
        leak_14.layer2 = Some(String::from(
            "Patients took tablets across 14 clinic visits with mild fatigue.",
        ));
        let leak_14_res = validate_draft(&leak_14, &purged_ctx);
        assert!(!leak_14_res.valid);
        assert!(
            leak_14_res
                .errors
                .contains(&String::from("layer2:ungrounded_number:14"))
        );

        // Brand-new number 19.5 fails without editor_grounding_notes...
        let mut new_num = breast_draft.clone();
        new_num.layer1 = Some(String::from(
            "In a Phase III study of 320 patients, oral therapy lowered progression risk by 30% and extended median progression-free survival to 19.5 months compared with 5.2 months.",
        ));
        let ungrounded_new = validate_draft(&new_num, &purged_ctx);
        assert!(!ungrounded_new.valid);
        assert!(
            ungrounded_new
                .errors
                .contains(&String::from("layer1:ungrounded_number:19.5"))
        );

        // ...and succeeds when documented in editor_grounding_notes!
        let mut grounded_ctx = purged_ctx;
        grounded_ctx.editor_grounding_notes = Some(String::from(
            "Publisher erratum corrected median PFS to 19.5 months.",
        ));
        let grounded_new = validate_draft(&new_num, &grounded_ctx);
        assert!(
            grounded_new.valid,
            "Grounded post-purge update failed: {:?}",
            grounded_new.errors
        );
    }
}
