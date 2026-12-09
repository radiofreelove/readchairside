#![forbid(unsafe_code)]

//! Complete `prefilter` and `editorial_scorer` parity test suite ported from
//! `radiofreelove/chairside` (`0273c97+`).

use chairside_types::{
    ApprovalPathway, CancerTag, DeterministicEvaluationInput, EditorialSubscores, EvidenceStage,
    Jurisdiction, ScienceEditorOutput,
};
use chairside_validator::{
    PrefilterInput, compute_composite_score, evaluate_candidate_deterministically,
    passes_editorial_gate, passes_editorial_gate_output, passes_editorial_gate_scores, prefilter,
};

const CLINICAL_PADDING: &str = "Eligible adult participants were randomized equally across treatment arms and followed prospectively for progression-free survival, overall survival, confirmed objective response rates, health-related quality of life scores, dose modifications, laboratory safety biomarkers, and graded treatment-emergent adverse events monitored closely at scheduled outpatient clinic visits throughout the multicenter study period.";

fn make_inflated_model_output(
    url: &str,
    tag: CancerTag,
    stage: EvidenceStage,
) -> ScienceEditorOutput {
    ScienceEditorOutput {
        headline: String::from("Oral therapy evaluated in clinical oncology study"),
        badge: String::from("Phase III Trial \u{00B7} Oncology"),
        layer1: String::from(
            "In 310 patients, median progression-free survival was 4.1 months vs 3.5 months (HR 0.85).",
        ),
        layer2: String::from(
            "Patients took daily oral capsules with routine outpatient monitoring and manageable mild fatigue.",
        ),
        study_context: String::from("Study context and limits: Multicenter clinical study."),
        primary_source_url: String::from(url),
        cancer_tag: tag,
        evidence_stage: stage,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: false,
        evidence_stage_score: 24,
        human_relevance_score: 24,
        readability_score: 24,
        constructive_hope_score: 24,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from("Model self-reported inflated scores."),
    }
}

#[test]
fn prefilter_keeps_human_fda_oncology_approvals_and_clinical_cohorts() {
    let text = format!(
        "The FDA approved datopotamab deruxtecan based on a Phase III trial in 732 patients with HR-positive, HER2-negative breast cancer. {CLINICAL_PADDING}"
    );
    let res = prefilter(&PrefilterInput {
        title: "FDA approves datopotamab deruxtecan for breast cancer",
        url: "https://www.fda.gov/drugs/cancer-approvals/example",
        text: &text,
        source_name: Some("FDA Press Releases RSS"),
        is_general_feed: Some(true),
        published_at: Some("2026-12-01T00:00:00Z"),
        now: Some("2026-12-07T00:00:00Z"),
        ..PrefilterInput::default()
    });
    assert!(res.keep, "Unexpected rejection: {:?}", res.reasons);
    assert!(res.reasons.is_empty());
}

#[test]
fn prefilter_requires_oncology_or_supportive_match_on_general_feeds() {
    let text = format!(
        "Phase III trial in 1,100 patients demonstrated efficacy against bacterial infections. {CLINICAL_PADDING}"
    );
    let res = prefilter(&PrefilterInput {
        title: "FDA approves new antibiotic for complicated urinary tract infections",
        url: "https://www.fda.gov/news-events/press-announcements/example",
        text: &text,
        source_name: Some("FDA Press Releases RSS"),
        require_published_at: Some(false),
        ..PrefilterInput::default()
    });
    assert!(!res.keep);
    assert!(
        res.reasons
            .contains(&String::from("non_oncology_general_feed"))
    );
}

#[test]
fn prefilter_blocks_preclinical_studies_even_with_background_patients_or_phase_in() {
    let mouse_text = format!(
        "In murine organoid and cell line in vitro models, CAR-T shrank tumors in rats and mice, which could one day help patients when regulators phase in new therapies. {CLINICAL_PADDING}"
    );
    let mouse_res = prefilter(&PrefilterInput {
        title: "Novel CAR-T cells clear xenograft tumors in mice",
        url: "https://www.nature.com/articles/example",
        text: &mouse_text,
        require_published_at: Some(false),
        ..PrefilterInput::default()
    });
    assert!(!mouse_res.keep);
    assert!(
        mouse_res
            .reasons
            .contains(&String::from("preclinical_title"))
            || mouse_res
                .reasons
                .contains(&String::from("preclinical_no_human_markers"))
    );

    let preclin_body_res = prefilter(&PrefilterInput {
        title: "Targeted degrader shows activity in solid tumor models",
        url: "https://www.nature.com/articles/example2",
        text: "Preclinical rat and mouse xenograft findings suggest potential future relevance for cancer patients after laboratory western blot protein assays, flow cytometry measurements, tissue immunostaining validation, biochemical pathway characterization, dosage titration curves, and experimental cellular proliferation analysis across cultured laboratory plates.",
        require_published_at: Some(false),
        ..PrefilterInput::default()
    });
    assert!(!preclin_body_res.keep);
    assert!(
        preclin_body_res
            .reasons
            .contains(&String::from("preclinical_no_human_markers"))
    );
}

#[test]
fn prefilter_spares_dr_petri_and_rate_or_radiation_substrings() {
    let text = format!(
        "In 420 patients enrolled in this randomized trial, local control rate improved with moderate hypofractionated radiation. {CLINICAL_PADDING}"
    );
    let res = prefilter(&PrefilterInput {
        title: "Dr. Petri reports Phase III radiation therapy trial results in 420 breast cancer patients",
        url: "https://pubmed.ncbi.nlm.nih.gov/99999999/",
        text: &text,
        published_at: Some("2026-12-06T00:00:00Z"),
        now: Some("2026-12-07T00:00:00Z"),
        ..PrefilterInput::default()
    });
    assert!(
        res.keep,
        "Dr. Petri should not be blocked: {:?}",
        res.reasons
    );
    assert!(res.reasons.is_empty());
}

#[test]
fn prefilter_blocks_protocols_errata_commentaries_recalls_press_wires_scare_and_stat_plus() {
    let body = format!("Phase III trial in 500 cancer patients. {CLINICAL_PADDING}");
    let title_cases = [
        (
            "Study protocol for a randomized trial of exercise during chemotherapy",
            "https://www.esmo.org/example",
            "blocked_protocol",
        ),
        (
            "Trial in progress: Phase III study of drug X in lung cancer",
            "https://www.esmo.org/example",
            "blocked_protocol",
        ),
        (
            "Erratum: Durvalumab in gastric cancer",
            "https://www.esmo.org/example",
            "blocked_erratum",
        ),
        (
            "Commentary: Rethinking surrogate endpoints in oncology",
            "https://www.esmo.org/example",
            "blocked_commentary",
        ),
        (
            "FDA announces voluntary recall of contaminated cisplatin vials",
            "https://www.esmo.org/example",
            "blocked_recall",
        ),
        (
            "STAT+: Inside the latest lung cancer approval",
            "https://www.esmo.org/example",
            "paywalled_stat_plus",
        ),
        (
            "Processed meat consumption increases the risk of cancer in adults",
            "https://www.esmo.org/example",
            "epidemiology_scare_headline",
        ),
        (
            "Phase III lung cancer results announced",
            "https://www.prnewswire.com/news-releases/lung-cancer-30001.html",
            "press_wire",
        ),
    ];

    for (title, url, expected_reason) in title_cases {
        let res = prefilter(&PrefilterInput {
            title,
            url,
            text: &body,
            require_published_at: Some(false),
            ..PrefilterInput::default()
        });
        assert!(!res.keep, "Expected {title} to be blocked");
        assert!(
            res.reasons.contains(&String::from(expected_reason)),
            "{title}: expected {expected_reason}, got {:?}",
            res.reasons
        );
    }
}

#[test]
fn prefilter_enforces_30d_standard_and_90d_guideline_recency_windows() {
    let now = "2026-12-07T00:00:00Z";
    let trial_body = format!("Randomized trial in 300 patients. {CLINICAL_PADDING}");

    let stale_trial = prefilter(&PrefilterInput {
        title: "Phase III trial of therapy in lung cancer",
        url: "https://pubmed.ncbi.nlm.nih.gov/11111111/",
        text: &trial_body,
        published_at: Some("2026-11-01T00:00:00Z"),
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(!stale_trial.keep);
    assert!(
        stale_trial
            .reasons
            .contains(&String::from("stale_item_over_30d"))
    );

    let guideline_body = format!(
        "Guideline recommendations for supportive care in patients receiving chemotherapy. {CLINICAL_PADDING}"
    );
    let fresh_guideline = prefilter(&PrefilterInput {
        title: "ASCO Clinical Practice Guideline on antiemetics in oncology",
        url: "https://ascopubs.org/doi/10.1200/JCO.2026.001",
        text: &guideline_body,
        published_at: Some("2026-10-01T00:00:00Z"),
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(
        fresh_guideline.keep,
        "67d guideline should pass: {:?}",
        fresh_guideline.reasons
    );

    let stale_guideline = prefilter(&PrefilterInput {
        title: "ESMO Clinical Practice Guideline on febrile neutropenia",
        url: "https://www.esmo.org/guidelines/example",
        text: &guideline_body,
        published_at: Some("2026-08-01T00:00:00Z"),
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(!stale_guideline.keep);
    assert!(
        stale_guideline
            .reasons
            .contains(&String::from("stale_guideline_over_90d"))
    );
}

#[test]
fn prefilter_allows_completed_per_study_protocol_matches_histologies_and_blocks_stubs_marketing_and_hubs()
 {
    let now = "2026-12-07T00:00:00Z";
    let recent = "2026-12-05T00:00:00Z";

    let completed = prefilter(&PrefilterInput {
        title: "Phase III trial of adjuvant therapy in resected cholangiocarcinoma",
        url: "https://pubmed.ncbi.nlm.nih.gov/39990001/",
        text: "In this Phase III study of 450 patients treated per the study protocol and assessed according to the study protocol, median overall survival reached 26.4 months versus 19.2 months (HR 0.68; p < 0.001). Dose reductions occurred in 12% of participants across participating academic oncology centers during scheduled clinical visits.",
        is_general_feed: Some(true),
        published_at: Some(recent),
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(
        completed.keep,
        "Completed per-protocol trial failed: {:?}",
        completed.reasons
    );

    let protocol_only = prefilter(&PrefilterInput {
        title: "Randomized evaluation of targeted therapy in advanced disease",
        url: "https://pubmed.ncbi.nlm.nih.gov/39990002/",
        text: "This article describes the study protocol for a randomized Phase III multicenter clinical investigation planned to enroll 600 adult participants across oncology centers in North America and Europe over three years.",
        published_at: Some(recent),
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(!protocol_only.keep);
    assert!(
        protocol_only
            .reasons
            .contains(&String::from("blocked_protocol"))
    );

    for term in [
        "adenocarcinoma",
        "cholangiocarcinoma",
        "urothelial carcinoma",
        "hepatocellular carcinoma",
        "osteosarcoma",
        "liposarcoma",
        "rhabdomyosarcoma",
        "neuroblastoma",
        "glioblastoma",
        "mesothelioma",
    ] {
        let title = format!("Phase III randomized trial in {term}");
        let body = format!(
            "A randomized multicenter Phase III study enrolled 320 adult patients with {term} and evaluated overall survival and progression-free survival across standard clinic follow-up intervals, response assessments, quality of life questionnaires, and safety endpoints. {CLINICAL_PADDING}"
        );
        let res = prefilter(&PrefilterInput {
            title: &title,
            url: "https://www.fda.gov/drugs/news-events/example",
            text: &body,
            is_general_feed: Some(true),
            published_at: Some(recent),
            now: Some(now),
            ..PrefilterInput::default()
        });
        assert!(res.keep, "{term} failed: {:?}", res.reasons);
    }

    let short_stub = prefilter(&PrefilterInput {
        title: "Phase III trial in breast cancer",
        url: "https://pubmed.ncbi.nlm.nih.gov/39990003/",
        text: "Phase III study in 300 patients showed benefit.",
        require_published_at: Some(false),
        ..PrefilterInput::default()
    });
    assert!(!short_stub.keep);
    assert!(
        short_stub
            .reasons
            .contains(&String::from("paywall_or_stub_snippet"))
    );

    for pitch in [
        "Schedule an appointment at our comprehensive center today to speak with a specialist about new clinical options.",
        "Our physicians work at a ranked #1 cancer center with multidisciplinary clinics ready to accept new consultations.",
        "Patients seeking personalized second opinions can call our clinic today for expedited appointments with our oncology specialists.",
    ] {
        let body = format!("Phase III trial in 500 patients. {pitch} {CLINICAL_PADDING}");
        let m_res = prefilter(&PrefilterInput {
            title: "Phase III trial in prostate cancer",
            url: "https://hospital.example.org/news",
            text: &body,
            require_published_at: Some(false),
            ..PrefilterInput::default()
        });
        assert!(!m_res.keep);
        assert!(
            m_res
                .reasons
                .contains(&String::from("hospital_promotional_marketing"))
        );
    }

    let body =
        format!("Phase III randomized study in 500 patients with lung cancer. {CLINICAL_PADDING}");
    for blocked_url in [
        "https://www.fda.gov/drugs/cancer-approvals/verified-clinical-benefit-cancer-accelerated-approvals",
        "https://www.fda.gov/drugs/cancer-approvals/ongoing-cancer-accelerated-approvals",
        "https://www.fda.gov/drugs/cancer-approvals/withdrawn-cancer-accelerated-approvals",
        "https://www.fda.gov/drugs/cancer-approvals/other-cancer-accelerated-approvals",
        "https://www.fda.gov/drugs/cancer-approvals/oncology-cancerhematologic-malignancies-approval-notifications",
        "https://www.gov.uk/government/collections/mhra-oncology-guidance",
        "https://wayback.archive-it.org/7993/2026/https://www.fda.gov/drugs/cancer-approvals/example",
        "https://web.archive.org/web/20261201/https://www.fda.gov/drugs/cancer-approvals/example",
    ] {
        let res = prefilter(&PrefilterInput {
            title: "FDA approves therapy for lung cancer in 500 patients",
            url: blocked_url,
            text: &body,
            published_at: Some(recent),
            now: Some(now),
            ..PrefilterInput::default()
        });
        assert!(!res.keep, "Expected blocked URL: {blocked_url}");
        assert!(
            res.reasons
                .contains(&String::from("blocked_index_or_roundup"))
        );
    }

    for blocked_title in [
        "Meeting highlights from the Committee for Medicinal Products for Human Use (CHMP) 10-13 November 2026",
        "Meeting highlights from the Pharmacovigilance Risk Assessment Committee (PRAC) 24-27 November 2026",
        "A Conversation with Dr. Jane Doe on Cancer Survivorship Research",
        "Reflections on Progress in Pancreatic Cancer Care",
        "Top Priorities from the Annual Oncology Leadership Forum",
        "HHS Secretary Swears in New NCI Director",
        "#MedSafetyWeek highlights importance of reporting medication side effects",
        "New NCI Funding Opportunity for Translational Oncology Grants",
        "MHRA launches regulatory sandbox for AI medical devices",
        "Regulatory work-sharing initiatives across oncology agencies",
        "Use of real-world data in clinical studies to support regulatory decisions",
    ] {
        let res = prefilter(&PrefilterInput {
            title: blocked_title,
            url: "https://www.cancer.gov/news-events/cancer-currents-blog/2026/example",
            text: &body,
            published_at: Some(recent),
            now: Some(now),
            ..PrefilterInput::default()
        });
        assert!(!res.keep, "Expected blocked title: {blocked_title}");
        assert!(
            res.reasons
                .contains(&String::from("blocked_index_or_roundup"))
        );
    }

    let missing_date_default = prefilter(&PrefilterInput {
        title: "FDA approves oral therapy for lung cancer",
        url: "https://www.fda.gov/drugs/resources-information-approved-drugs/example-lung",
        text: &body,
        published_at: None,
        now: Some(now),
        ..PrefilterInput::default()
    });
    assert!(!missing_date_default.keep);
    assert!(
        missing_date_default
            .reasons
            .contains(&String::from("missing_published_date"))
    );
}

#[test]
fn editorial_gate_enforces_76_composite_15_evidence_18_hope_25_ceiling_and_no_hard_fail() {
    assert_eq!(compute_composite_score(22, 20, 21, 18), 81);
    assert!(!passes_editorial_gate(22, 20, 21, 17, false));
    assert!(passes_editorial_gate(22, 20, 21, 18, false));
    assert!(!passes_editorial_gate(14, 22, 22, 22, false));
    assert!(!passes_editorial_gate(19, 19, 19, 18, false)); // 75 < 76
    assert!(passes_editorial_gate(19, 20, 19, 18, false)); // 76 == 76
    assert!(!passes_editorial_gate(24, 24, 24, 24, true));
    assert!(!passes_editorial_gate(26, 20, 20, 20, false));

    let subscores = EditorialSubscores::new(22, 20, 21, 18);
    assert!(passes_editorial_gate_scores(subscores, false));
    assert!(!passes_editorial_gate_scores(subscores, true));

    let model = make_inflated_model_output(
        "https://www.fda.gov/drugs/example",
        CancerTag::Breast,
        EvidenceStage::FdaApproval,
    );
    assert!(passes_editorial_gate_output(&model));
}

#[test]
fn deterministic_scorer_hard_fails_preclinical_mouse_study_with_inflated_model_scores() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/49100001/";
    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Novel inhibitor shrinks pancreatic tumors in mouse xenograft models"),
        raw_text: String::from(
            "In murine xenograft models (n = 24 mice), daily inhibitor treatment reduced tumor volume by 65% compared with vehicle control.",
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::ColorectalAndGi,
            EvidenceStage::Phase2Trial,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert!(scores.hard_fail_triggered);
    assert!(!scores.passes_editorial_gate);
    assert!(
        scores
            .hard_fail_reasons
            .contains(&String::from("deterministic:preclinical_title"))
    );
    assert_eq!(scores.model_self_scores.composite_score, 96);
}

#[test]
fn deterministic_scorer_downgrades_and_clamps_small_phase_1_dose_escalation() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4910002/";
    let mut model = make_inflated_model_output(
        url,
        CancerTag::OtherAndMultiCancer,
        EvidenceStage::Phase2Trial,
    );
    model.evidence_stage_score = 23;
    model.human_relevance_score = 23;
    model.readability_score = 23;
    model.constructive_hope_score = 23;

    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from(
            "First-in-human Phase 1 dose-escalation study of XYZ-101 in advanced solid tumors",
        ),
        raw_text: String::from(
            "In a Phase 1 dose-escalation study enrolling 18 patients with refractory solid tumors, pharmacokinetic profiles were linear and maximum tolerated dose was established. Two of 18 patients (11%) had partial responses.",
        ),
        external_url: String::from(url),
        model_output: model,
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert_eq!(scores.evidence_stage, EvidenceStage::Phase1Trial);
    assert!(scores.evidence_stage_score < 15);
    assert_eq!(scores.code_scores.evidence_stage_score, 9);
    assert_eq!(scores.model_self_scores.evidence_stage_score, 23);
    assert!(scores.constructive_hope_score <= 15);
    assert!(scores.warnings.contains(&String::from(
        "stage_downgraded:phase_2_trial->phase_1_trial"
    )));
    assert!(
        scores
            .warnings
            .contains(&String::from("early_small_cohort_hope_cap"))
    );
    assert!(!scores.passes_editorial_gate);
}

#[test]
fn deterministic_scorer_caps_esmo_mcbs_marginal_surrogate_pfs_gain_to_14() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4910003/";
    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Randomized Phase 3 trial of agent B in refractory sarcoma"),
        raw_text: String::from(
            "In 310 patients with refractory sarcoma, median progression-free survival was 4.1 months versus 3.5 months on placebo (HR 0.85; p = 0.04). Overall survival did not improve (10.2 vs 10.1 months).",
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::Sarcoma,
            EvidenceStage::Phase3Trial,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert!(scores.constructive_hope_score <= 14);
    assert!(
        scores
            .warnings
            .contains(&String::from("marginal_surrogate_magnitude_cap"))
    );
    assert!(!scores.passes_editorial_gate);
}

#[test]
fn deterministic_scorer_hard_fails_negative_primary_endpoint_while_sparing_non_inferiority_and_coprimary()
 {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4910004/";
    let neg_scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Phase 3 randomized study of agent C in ovarian cancer"),
        raw_text: String::from(
            "In 540 patients with ovarian cancer, this randomized Phase 3 study did not meet its primary endpoint of overall survival (16.4 vs 16.0 months, HR 0.96, p = 0.61).",
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::Gynecologic,
            EvidenceStage::Phase3Trial,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });
    assert!(neg_scores.hard_fail_triggered);
    assert!(neg_scores.hard_fail_reasons.contains(&String::from(
        "deterministic:negative_primary_endpoint_in_source"
    )));
    assert!(!neg_scores.passes_editorial_gate);

    // Non-inferiority confirmed is spared from negative_primary_endpoint_in_source
    let non_inf_scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Randomized Phase 3 non-inferiority study in breast cancer"),
        raw_text: format!(
            "In 600 patients with early-stage breast cancer, the oral regimen showed no statistically significant difference in disease-free survival (92% vs 91%) and non-inferiority was confirmed across scheduled clinic follow-up. {CLINICAL_PADDING}"
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::Breast,
            EvidenceStage::Phase3Trial,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });
    assert!(!non_inf_scores.hard_fail_reasons.contains(&String::from(
        "deterministic:negative_primary_endpoint_in_source"
    )));

    // Coprimary endpoint met + FDA approval is spared from negative_primary_endpoint_in_source
    let coprimary_scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("FDA approves therapy after Phase 3 lung cancer trial"),
        raw_text: format!(
            "FDA approves therapy based on Phase 3 study in 700 patients where the coprimary endpoint of progression-free survival was met (14.0 vs 8.0 months, HR 0.60), though it did not significantly improve overall survival at interim look. {CLINICAL_PADDING}"
        ),
        external_url: String::from(
            "https://www.fda.gov/drugs/resources-information-approved-drugs/example",
        ),
        model_output: make_inflated_model_output(
            "https://www.fda.gov/drugs/resources-information-approved-drugs/example",
            CancerTag::Lung,
            EvidenceStage::FdaApproval,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });
    assert!(!coprimary_scores.hard_fail_reasons.contains(&String::from(
        "deterministic:negative_primary_endpoint_in_source"
    )));
}

#[test]
fn deterministic_scorer_downgrades_unverified_fda_approval_and_honors_valid_stage_hints() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4990001/";
    let downgraded_rwo = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Retrospective real-world cohort analysis of melanoma outcomes"),
        raw_text: String::from(
            "In a retrospective cohort analysis of 620 adult patients in the SEER database treated across academic oncology clinics, median overall survival was 28.0 vs 21.0 months alongside routine laboratory monitoring, tumor response assessments, dose modifications, and graded treatment-emergent adverse events recorded over longitudinal outpatient follow-up.",
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::Melanoma,
            EvidenceStage::FdaApproval,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });
    assert_eq!(
        downgraded_rwo.evidence_stage,
        EvidenceStage::RealWorldOutcomes
    );
    assert!(downgraded_rwo.warnings.contains(&String::from(
        "stage_downgraded:fda_approval->real_world_outcomes"
    )));

    let downgraded_supportive = evaluate_candidate_deterministically(
        &DeterministicEvaluationInput {
            title: String::from("Randomized antiemetic trial for chemotherapy-induced nausea"),
            raw_text: format!(
                "Randomized supportive care study in 410 adult cancer patients evaluating quality of life and antiemetic response. {CLINICAL_PADDING}"
            ),
            external_url: String::from(url),
            model_output: make_inflated_model_output(
                url,
                CancerTag::SupportiveCare,
                EvidenceStage::FdaApproval,
            ),
            evidence_stage_hint: None,
            registered_primary_outcomes: Vec::new(),
        },
    );
    assert_eq!(
        downgraded_supportive.evidence_stage,
        EvidenceStage::SupportiveCareGuideline
    );
    assert!(downgraded_supportive.warnings.contains(&String::from(
        "stage_downgraded:fda_approval->supportive_care_guideline"
    )));

    // FDA shortage URL + evidence_stage_hint = FdaApproval promotes stage to FdaApproval
    let shortage_url = "https://www.accessdata.fda.gov/scripts/drugshortages/dsp_ActiveIngredientDetails.cfm?AI=Cisplatin&st=c";
    let hinted = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Cisplatin Injection Drug Shortage Update"),
        raw_text: format!(
            "Current oncology drug shortage notice for cisplatin intravenous injection across adult cancer clinics. {CLINICAL_PADDING}"
        ),
        external_url: String::from(shortage_url),
        model_output: make_inflated_model_output(
            shortage_url,
            CancerTag::SupportiveCare,
            EvidenceStage::RealWorldOutcomes,
        ),
        evidence_stage_hint: Some(EvidenceStage::FdaApproval),
        registered_primary_outcomes: Vec::new(),
    });
    assert_eq!(hinted.evidence_stage, EvidenceStage::FdaApproval);
    assert_eq!(hinted.code_scores.evidence_stage_score, 22);
}

#[test]
fn deterministic_scorer_penalizes_unexplained_acronyms_untranslated_jargon_and_long_sentences() {
    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4990009/";
    let mut jargon_model =
        make_inflated_model_output(url, CancerTag::BloodAndMarrow, EvidenceStage::Phase3Trial);
    jargon_model.headline = String::from("TIGIT and LAG3 blockade tested with BCL2 and BTK");
    jargon_model.layer1 = String::from(
        "In 450 patients, TIGIT, LAG3, BCL2, and BTK modulation produced pharmacokinetic shifts alongside severe myelosuppression, pancytopenia, thrombocytopenia, and hyperbilirubinemia across treatment arms while extending median overall survival to 28.0 months compared with 18.0 months during continuous outpatient monitoring.",
    );
    jargon_model.layer2 = String::from("Short layer two.");

    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Phase 3 randomized study in 450 lymphoma patients"),
        raw_text: format!(
            "Randomized Phase 3 study in 450 patients; median overall survival 28.0 vs 18.0 months (HR 0.65). {CLINICAL_PADDING}"
        ),
        external_url: String::from(url),
        model_output: jargon_model,
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert!(
        scores
            .warnings
            .iter()
            .any(|w| w.starts_with("readability:unexplained_acronyms:")),
        "Expected unexplained acronyms warning, got {:?}",
        scores.warnings
    );
    assert!(
        scores.code_scores.readability_score <= 12,
        "Expected heavy readability clamp, got {}",
        scores.code_scores.readability_score
    );
}

#[test]
fn deterministic_scorer_flags_explicit_paywall_and_multi_drug_roundup_titles() {
    let url = "https://example.org/oncology-roundup";
    let scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: String::from("Summary of FDA approvals for multiple cancer therapies"),
        raw_text: format!(
            "Subscribe to continue reading this institutional access required article on 500 cancer patients. {CLINICAL_PADDING}"
        ),
        external_url: String::from(url),
        model_output: make_inflated_model_output(
            url,
            CancerTag::OtherAndMultiCancer,
            EvidenceStage::FdaApproval,
        ),
        evidence_stage_hint: None,
        registered_primary_outcomes: Vec::new(),
    });

    assert!(scores.hard_fail_triggered);
    assert!(
        scores
            .hard_fail_reasons
            .contains(&String::from("deterministic:explicit_paywall_snippet"))
    );
    assert!(
        scores
            .hard_fail_reasons
            .contains(&String::from("deterministic:multi_drug_omnibus_roundup"))
    );
}
