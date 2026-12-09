#![forbid(unsafe_code)]

//! Complete `post_validator` parity test suite ported from `radiofreelove/chairside` (`0273c97+`).

use chairside_types::{
    ApprovalPathway, CancerTag, DEFAULT_FIELD_LIMITS, EditionPayload, EvidenceStage,
    GroundingContext, Jurisdiction, ScienceEditorOutput, StoryDraftInput,
};
use chairside_validator::{
    BANNED_STEM_LABELS, BANNED_STEM_RULE_COUNT, ExtractNumbersOptions, canonicalize_number_token,
    check_banned_stems, clip_raw_text_for_prompt, count_sentences, count_words,
    extract_phases_and_numbers, has_absolute_metric, is_valid_https_url,
    is_verbatim_https_primary_source_url, normalize_leading_decimals,
    normalize_llm_draft_typography, passes_editorial_gate, validate_correction_note,
    validate_draft,
};

const SAMPLE_EDITION_JSON: &str = include_str!("../../../assets/fixtures/sample_edition.json");

fn sample_story_source(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "c1a50001-0001-4001-8001-000000000001" => Some((
            "FDA approves datopotamab deruxtecan-dlnk for unresectable or metastatic HR-positive, HER2-negative breast cancer",
            "TROPION-Breast01 Phase III trial randomized 732 patients 1:1 (365 to datopotamab deruxtecan vs 367 to investigator's choice of chemotherapy). TROP2-directed antibody-drug conjugate for HR-positive, HER2-negative breast cancer. Median progression-free survival was 6.9 months vs 4.9 months (HR 0.63; p < 0.0001); confirmed overall response rate 36% vs 23%. Final median overall survival was 18.6 months vs 18.3 months (HR 1.01; 95% CI 0.83 to 1.22). Common adverse reactions included stomatitis, nausea, fatigue, alopecia, constipation, dry eye, keratitis, interstitial lung disease.",
        )),
        "c1a50002-0002-4002-8002-000000000002" => Some((
            "FDA approves lazertinib with amivantamab-vmjw for EGFR-mutated non-small cell lung cancer",
            "Phase III MARIPOSA trial enrolled 1,074 patients across 3 arms in a 2:2:1 ratio with EGFR exon 19 deletion or exon 21 L858R mutations. Efficacy in the two approved arms included 858 patients (429 receiving amivantamab plus lazertinib vs 429 receiving osimertinib; 216 received lazertinib monotherapy). Median PFS was 23.7 vs 16.6 months (HR 0.70; p = 0.0002). Overall survival at 55% of prespecified deaths showed no detriment. Venous thromboembolism occurred more often; prophylactic anticoagulation recommended for the first 4 months.",
        )),
        "c1a50003-0003-4003-8003-000000000003" => Some((
            "FDA approves durvalumab for resectable gastric or gastroesophageal junction adenocarcinoma",
            "Phase III MATTERHORN trial randomized 948 patients 1:1 with Stage II to IVA resectable disease to durvalumab plus FLOT chemotherapy (fluorouracil, leucovorin, oxaliplatin, docetaxel) or placebo plus FLOT. Median EFS was not reached vs 32.8 months (HR 0.71; p < 0.001). Pathological complete response was 19.2% vs 7.2% (p < 0.001). Median overall survival not reached (HR 0.78; 95% CI 0.63 to 0.96; p = 0.021).",
        )),
        "c1a50004-0004-4004-8004-000000000004" => Some((
            "FDA approves axatilimab-csfr for chronic graft-versus-host disease",
            "Open-label AGAVE-201 dose-ranging Phase II trial evaluated 3 doses across 241 total patients after at least two prior lines of therapy. Among 79 patients (adults and pediatric patients at least 40 kg) receiving the recommended 0.3 mg/kg 30-minute intravenous infusion every 2 weeks (up to 35 mg), overall response rate through Cycle 7 Day 1 was 75% (95% CI 64% to 84%), median time to first response 1.5 months, and 60% of responders remained free of death or new systemic therapy for at least 12 months. CSF-1R inhibitor; AST, ALT, amylase, lipase elevations.",
        )),
        "c1a50005-0005-4005-8005-000000000005" => Some((
            "FDA approves darolutamide for metastatic castration-sensitive prostate cancer",
            "Phase III randomized, double-blind ARANOTE trial in 669 patients receiving darolutamide tablets twice daily or placebo with androgen deprivation therapy. Radiographic progression-free survival improved significantly (HR 0.54; 95% CI 0.41 to 0.71; p < 0.0001; median not reached vs 25.0 months [95% CI 19 months to not reached]). Final overall survival HR 0.78 (95% CI 0.58 to 1.05).",
        )),
        "c1a50006-0006-4006-8006-000000000006" => Some((
            "Olanzapine 5 mg plus standard antiemetic regimen for cisplatin-induced nausea and vomiting (J-FORCE)",
            "Randomized Phase III double-blind J-FORCE trial across 26 hospitals in Japan enrolled 710 patients with solid tumors scheduled for first-time cisplatin (>=50 mg/m2). Efficacy analysis included 705 patients taking 5 mg olanzapine vs older 10 mg dose on days 1 to 4 with aprepitant, palonosetron, and dexamethasone over 24 to 120 hours (days 2 through 5). Delayed complete response was 280/354 (79%) vs 231/351 (66%), p < 0.0001. One patient each had grade 3 somnolence or constipation.",
        )),
        _ => None,
    }
}

fn make_base_draft(url: &str) -> StoryDraftInput {
    StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Lung Cancer")),
        headline: Some(String::from(
            "Oral therapy improved outcomes in lung cancer study",
        )),
        layer1: Some(String::from(
            "In a Phase 3 study of 400 patients, oral therapy extended median overall survival to 24.0 months compared with 16.0 months.",
        )),
        why_it_matters: None,
        layer2: Some(String::from(
            "Patients took daily oral tablets. Mild fatigue was the most common side effect.",
        )),
        layer_two_body: None,
        study_context: Some(String::from(
            "Study context and limits: Phase 3 trial in 400 patients; survival 24.0 vs 16.0 months.",
        )),
        primary_source_url: Some(String::from(url)),
        cancer_tag: Some(String::from("Lung")),
        evidence_stage: Some(String::from("phase_3_trial")),
        jurisdiction: Some(String::from("GLOBAL_TRIAL")),
        approval_pathway: Some(String::from("not_applicable")),
        is_supportive_care: Some(false),
    }
}

#[test]
fn sample_edition_all_6_stories_pass_clinical_validation() -> Result<(), serde_json::Error> {
    let edition: EditionPayload = serde_json::from_str(SAMPLE_EDITION_JSON)?;
    assert_eq!(edition.stories.len(), 6);

    for story in &edition.stories {
        let Some((title, raw_text)) = sample_story_source(&story.id) else {
            panic!("missing fixture source for story {}", story.id);
        };
        let draft_input = StoryDraftInput::from(story);
        let grounding = GroundingContext {
            title: Some(String::from(title)),
            raw_source_text: Some(String::from(raw_text)),
            external_url: story.primary_source_url.clone(),
            ..GroundingContext::default()
        };
        let result = validate_draft(&draft_input, &grounding);
        assert!(
            result.valid,
            "Sample story {} failed validation: {:?}",
            story.id, result.errors
        );
        assert_eq!(result.draft.primary_source_url, story.primary_source_url);
    }

    Ok(())
}

#[test]
fn normalizes_commas_trailing_point_zero_phases_and_hr_complements() {
    assert_eq!(canonicalize_number_token("1,074"), "1074");
    assert_eq!(canonicalize_number_token("25.0"), "25");
    assert_eq!(canonicalize_number_token("0.540"), "0.54");
    assert_eq!(canonicalize_number_token(".71"), "0.71");

    let grounding = GroundingContext {
        title: Some(String::from("ARANOTE and MARIPOSA trials in patients")),
        raw_source_text: Some(String::from(
            "Phase III trial enrolled 1,074 patients across 2 arms. Median PFS was 25.0 months on placebo. Radiographic progression-free survival HR 0.54 (95% CI 0.41 to 0.71).",
        )),
        external_url: String::from("https://www.fda.gov/drugs/example"),
        ..GroundingContext::default()
    };

    let draft = StoryDraftInput {
        badge: Some(String::from("FDA Approval \u{00B7} Prostate Cancer")),
        headline: Some(String::from(
            "Oral therapy lowered risk of cancer growth in a Phase 3 study",
        )),
        layer1: Some(String::from(
            "Among 1074 patients in the Phase 3 trial, the relative risk of progression or death fell by 46% (HR 0.54), compared with a median of 25 months on placebo.",
        )),
        layer2: Some(String::from(
            "The tablets are taken twice daily and compared against placebo over 25 months of follow-up.",
        )),
        study_context: Some(String::from(
            "Study context and limits: Phase 3 study of 1074 patients, HR 0.54 (95% CI 0.41 to 0.71), median 25 months on placebo.",
        )),
        primary_source_url: Some(String::from("https://www.fda.gov/drugs/example")),
        ..StoryDraftInput::default()
    };

    let res = validate_draft(&draft, &grounding);
    assert!(res.valid, "Unexpected errors: {:?}", res.errors);
}

#[test]
fn blocks_unrelated_number_grounded_only_by_roman_phase_iii() {
    let draft = StoryDraftInput {
        badge: Some(String::from("Phase 3 Trial \u{00B7} Lung Cancer")),
        headline: Some(String::from("Therapy tested in lung cancer")),
        layer1: Some(String::from(
            "Patients lived 3 months longer without progression.",
        )),
        layer2: Some(String::from("Given every two weeks.")),
        study_context: Some(String::from(
            "Study context and limits: Phase 3 study of 500 patients.",
        )),
        primary_source_url: Some(String::from("https://www.fda.gov/example")),
        ..StoryDraftInput::default()
    };
    let grounding = GroundingContext {
        title: Some(String::from("Phase III trial")),
        raw_source_text: Some(String::from("Phase III study in 500 patients.")),
        external_url: String::from("https://www.fda.gov/example"),
        ..GroundingContext::default()
    };

    let res = validate_draft(&draft, &grounding);
    assert!(!res.valid);
    assert!(
        res.errors.iter().any(|e| e.contains("ungrounded_number:3")),
        "Expected ungrounded_number:3, got {:?}",
        res.errors
    );
}

#[test]
fn enforces_straight_quotes_https_url_limits_banned_stems_and_absolute_metric() {
    let bad_draft = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("FDA Approval")),
            headline: Some(String::from(
                "A \u{201C}miracle\u{201D} cure! Battling cancer with a silver bullet",
            )),
            layer1: Some(String::from(
                "This game changer is a breakthrough for patients fighting the war on cancer. Every warrior will not lose the battle. It lowered risk by 40%!",
            )),
            layer2: Some(String::from(" ")),
            study_context: Some(String::from(
                "One. Two. Three. Four. Five. Six sentences exceeds limit\u{2014}plus curly\u{2019}s.",
            )),
            primary_source_url: Some(String::from("http://insecure.example.com/x")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Trial")),
            raw_source_text: Some(String::from("40% risk reduction in 100 patients.")),
            external_url: String::from("http://insecure.example.com/x"),
            ..GroundingContext::default()
        },
    );

    assert!(!bad_draft.valid);
    for expected in [
        "primary_source_url:must_be_https",
        "headline:curly_quotes",
        "headline:exclamation_mark",
        "headline:banned_word:miracle",
        "headline:banned_word:cure",
        "headline:banned_word:battling",
        "headline:banned_word:silver_bullet",
        "layer1:banned_word:game_changer",
        "layer1:banned_word:breakthrough",
        "layer1:banned_word:fighting",
        "layer1:banned_word:war_on_cancer",
        "layer1:banned_word:warrior",
        "layer1:banned_word:lose_the_battle",
        "layer2:empty_required_field",
        "study_context:em_or_en_dash",
        "study_context:sentence_limit_exceeded:6_gt_5",
        "missing_absolute_metric_for_relative_reduction",
    ] {
        assert!(
            bad_draft.errors.iter().any(|e| e == expected),
            "Missing expected error {expected} in {:?}",
            bad_draft.errors
        );
    }

    assert_eq!(
        validate_correction_note(""),
        vec![String::from("correction_note:empty_required_field")]
    );
    assert!(validate_correction_note("Updated trial numbers after label review.").is_empty());
}

#[test]
fn all_12_banned_stem_rules_individually_rejected() {
    assert_eq!(BANNED_STEM_LABELS.len(), BANNED_STEM_RULE_COUNT);

    let cases: [(&str, &str); 16] = [
        ("cure", "This regimen cures advanced disease."),
        ("cure", "Patients were cured in the cohort."),
        ("miracle", "Researchers described a miraculous response."),
        ("miracle", "Patients hoped for miracles."),
        ("breakthrough", "A major breakthrough for lung cancer."),
        ("game_changer", "Clinicians called the pill a game-changer."),
        ("game_changer", "A game changing oncology regimen."),
        (
            "magic_bullet",
            "Described as a magic bullet against tumors.",
        ),
        ("silver_bullet", "Not a silver-bullet treatment."),
        ("war_on_cancer", "Progress in the war on cancer."),
        ("fighting", "Patients fighting advanced lymphoma."),
        ("fighting", "A new cancer fighter in clinic."),
        ("battling", "Adults battling metastatic disease."),
        ("warrior", "Every cancer warrior in infusion."),
        (
            "lose_the_battle",
            "Patients did not lose their battle with disease.",
        ),
        ("revolutionary", "A revolutionary oral targeted inhibitor."),
    ];

    for (expected_label, text) in cases {
        let errs = check_banned_stems("layer1", text);
        let expected_err = format!("layer1:banned_word:{expected_label}");
        assert!(
            errs.contains(&expected_err),
            "Expected {expected_err} for {text:?}, got {errs:?}"
        );
    }
}

#[test]
fn banned_stem_clinical_exceptions_allow_all_legitimate_clinical_terms() {
    let base_source = GroundingContext {
        title: Some(String::from("Clinical study in 400 patients")),
        raw_source_text: Some(String::from(
            "Phase III trial in 400 patients. Median overall survival was 20.0 months vs 14.0 months.",
        )),
        external_url: String::from("https://www.fda.gov/drugs/example-breakthrough"),
        ..GroundingContext::default()
    };

    let clinical_allowed = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from(
                "FDA Breakthrough Therapy \u{00B7} Supportive Care",
            )),
            headline: Some(String::from(
                "FDA's Breakthrough Therapy helps manage breakthrough pain in 400 patients",
            )),
            layer1: Some(String::from(
                "The medicine received Breakthrough Therapy designation to treat breakthrough cancer pain, breakthrough nausea, breakthrough emesis, and breakthrough bleeding, with median survival 20.0 months vs 14.0 months.",
            )),
            layer2: Some(String::from(
                "Clinicians monitored for breakthrough seizure, breakthrough seizures, breakthrough infection, breakthrough infections, and breakthrough hemolysis while protecting infection-fighting white blood cells and infection-fighting neutrophils.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 3 study in 400 patients; survival 20.0 vs 14.0 months.",
            )),
            primary_source_url: Some(String::from(
                "https://www.fda.gov/drugs/example-breakthrough",
            )),
            ..StoryDraftInput::default()
        },
        &base_source,
    );
    assert!(
        clinical_allowed.valid,
        "Legitimate clinical exceptions must pass: {:?}",
        clinical_allowed.errors
    );

    let hype_rejected = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Breakthroughs in Cancer")),
            headline: Some(String::from(
                "A miraculous breakthrough therapy helps patients fight cancer",
            )),
            layer1: Some(String::from(
                "These miracles include a breakthrough in survival (20.0 vs 14.0 months) and cancer-fighting white blood cells.",
            )),
            layer2: Some(String::from(
                "Patients continue fighting in a battle against disease as part of the war on cancer.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 3 study in 400 patients; survival 20.0 vs 14.0 months.",
            )),
            primary_source_url: Some(String::from(
                "https://www.fda.gov/drugs/example-breakthrough",
            )),
            ..StoryDraftInput::default()
        },
        &base_source,
    );
    assert!(!hype_rejected.valid);
    for expected in [
        "badge:banned_word:breakthrough",
        "headline:banned_word:miracle",
        "headline:banned_word:breakthrough",
        "headline:banned_word:fighting",
        "layer1:banned_word:miracle",
        "layer1:banned_word:breakthrough",
        "layer1:banned_word:fighting",
        "layer2:banned_word:fighting",
        "layer2:banned_word:battling",
        "layer2:banned_word:war_on_cancer",
    ] {
        assert!(
            hype_rejected.errors.iter().any(|e| e == expected),
            "Missing {expected} in {:?}",
            hype_rejected.errors
        );
    }
}

#[test]
fn field_limits_enforce_exact_word_and_sentence_ceilings() {
    assert_eq!(DEFAULT_FIELD_LIMITS.badge.max_words, 12);
    assert_eq!(DEFAULT_FIELD_LIMITS.badge.max_sentences, None);
    assert_eq!(DEFAULT_FIELD_LIMITS.headline.max_words, 24);
    assert_eq!(DEFAULT_FIELD_LIMITS.headline.max_sentences, Some(1));
    assert_eq!(DEFAULT_FIELD_LIMITS.layer1.max_words, 100);
    assert_eq!(DEFAULT_FIELD_LIMITS.layer1.max_sentences, Some(4));
    assert_eq!(DEFAULT_FIELD_LIMITS.layer2.max_words, 160);
    assert_eq!(DEFAULT_FIELD_LIMITS.layer2.max_sentences, Some(6));
    assert_eq!(DEFAULT_FIELD_LIMITS.study_context.max_words, 140);
    assert_eq!(DEFAULT_FIELD_LIMITS.study_context.max_sentences, Some(5));

    // Abbreviations, decimals, and URLs do not inflate sentence counts.
    assert_eq!(
        count_sentences(
            "U.S. FDA and Dr. Smith et al. reported 24.5 vs. 18.2 months (e.g. oral dosing, i.e. daily tablets) at https://www.fda.gov/drugs/example.html."
        ),
        1
    );
    assert_eq!(count_words("  one   two\tthree\nfour  "), 4);

    let url = "https://www.fda.gov/drugs/limits";
    let over_limits = StoryDraftInput {
        badge: Some(vec!["word"; 13].join(" ")),
        headline: Some(format!("{}. Second sentence.", vec!["word"; 23].join(" "))),
        layer1: Some(format!("{}. S2. S3. S4. S5.", vec!["word"; 97].join(" "))),
        layer2: Some(format!(
            "{}. S2. S3. S4. S5. S6. S7.",
            vec!["word"; 155].join(" ")
        )),
        study_context: Some(format!(
            "{}. S2. S3. S4. S5. S6.",
            vec!["word"; 136].join(" ")
        )),
        primary_source_url: Some(String::from(url)),
        ..StoryDraftInput::default()
    };
    let mut grounding = GroundingContext::new(url, "Trial text");
    grounding.skip_number_grounding = true;

    let res = validate_draft(&over_limits, &grounding);
    assert!(!res.valid);
    for expected in [
        "badge:word_limit_exceeded:13_gt_12",
        "headline:word_limit_exceeded:25_gt_24",
        "headline:sentence_limit_exceeded:2_gt_1",
        "layer1:word_limit_exceeded:101_gt_100",
        "layer1:sentence_limit_exceeded:5_gt_4",
        "layer2:word_limit_exceeded:161_gt_160",
        "layer2:sentence_limit_exceeded:7_gt_6",
        "study_context:word_limit_exceeded:141_gt_140",
        "study_context:sentence_limit_exceeded:6_gt_5",
    ] {
        assert!(
            res.errors.iter().any(|e| e == expected),
            "Expected {expected} in {:?}",
            res.errors
        );
    }

    let note_80 = vec!["word"; 80].join(" ");
    assert!(validate_correction_note(&note_80).is_empty());
    let note_81 = vec!["word"; 81].join(" ");
    assert_eq!(
        validate_correction_note(&note_81),
        vec![String::from("correction_note:word_limit_exceeded")]
    );
}

#[test]
fn primary_source_url_verbatim_https_locking_rejects_http_and_mutations() {
    let canonical = "https://www.fda.gov/drugs/cancer-approvals/example?id=42";
    assert!(is_valid_https_url(canonical));
    assert!(!is_valid_https_url("http://www.fda.gov/drugs/example"));
    assert!(!is_valid_https_url("https://"));
    assert!(!is_valid_https_url(""));

    assert!(is_verbatim_https_primary_source_url(canonical, canonical));
    // Reject HTTP downgrade, query stripping, query injection, fragment injection, and host swaps:
    assert!(!is_verbatim_https_primary_source_url(
        "http://www.fda.gov/drugs/cancer-approvals/example?id=42",
        canonical
    ));
    assert!(!is_verbatim_https_primary_source_url(
        "https://www.fda.gov/drugs/cancer-approvals/example",
        canonical
    ));
    assert!(!is_verbatim_https_primary_source_url(
        "https://www.fda.gov/drugs/cancer-approvals/example?id=42&utm_source=llm",
        canonical
    ));
    assert!(!is_verbatim_https_primary_source_url(
        "https://www.fda.gov/drugs/cancer-approvals/example?id=42#sec",
        canonical
    ));
    assert!(!is_verbatim_https_primary_source_url(
        "https://attacker.example/drugs/cancer-approvals/example?id=42",
        canonical
    ));

    // validate_draft relocks mutated draft primary_source_url verbatim to canonical external_url
    // and emits the relock warning.
    let mut mutated_draft = make_base_draft("https://evil.example/swapped");
    let grounding = GroundingContext::new(
        canonical,
        "Phase 3 study of 400 patients; median overall survival 24.0 vs 16.0 months.",
    );
    let relocked = validate_draft(&mutated_draft, &grounding);
    assert!(relocked.valid, "Errors: {:?}", relocked.errors);
    assert_eq!(relocked.draft.primary_source_url, canonical);
    assert!(relocked.warnings.contains(&String::from(
        "primary_source_url_relocked_to_raw_candidate"
    )));

    // Empty canonical + empty draft URL -> empty_required_field.
    mutated_draft.primary_source_url = Some(String::new());
    let empty_url_res = validate_draft(
        &mutated_draft,
        &GroundingContext::new(
            "",
            "Phase 3 study of 400 patients; median overall survival 24.0 vs 16.0 months.",
        ),
    );
    assert!(!empty_url_res.valid);
    assert!(
        empty_url_res
            .errors
            .contains(&String::from("primary_source_url:empty_required_field"))
    );
}

#[test]
fn enum_wire_validation_flags_invalid_tags_stages_jurisdictions_and_pathways() {
    let url = "https://www.fda.gov/drugs/example";
    let draft = StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Lung Cancer")),
        headline: Some(String::from("Oral therapy tested in lung cancer")),
        layer1: None,
        why_it_matters: Some(String::from(
            "In 400 patients, survival was 24.0 vs 16.0 months.",
        )),
        layer2: None,
        layer_two_body: Some(String::from("Taken as a daily oral tablet.")),
        study_context: Some(String::from(
            "Study context and limits: 400 patients; 24.0 vs 16.0 months.",
        )),
        primary_source_url: Some(String::from(url)),
        cancer_tag: Some(String::from("GI")),
        evidence_stage: Some(String::from("phase_4_trial")),
        jurisdiction: Some(String::from("WHO")),
        approval_pathway: Some(String::from("conditional")),
        is_supportive_care: Some(false),
    };
    let grounding = GroundingContext::new(url, "400 patients; survival 24.0 vs 16.0 months.");
    let res = validate_draft(&draft, &grounding);
    assert!(!res.valid);
    for expected in [
        "cancer_tag:invalid_enum:GI",
        "evidence_stage:invalid_enum:phase_4_trial",
        "jurisdiction:invalid_enum:WHO",
        "approval_pathway:invalid_enum:conditional",
    ] {
        assert!(
            res.errors.contains(&String::from(expected)),
            "Missing {expected} in {:?}",
            res.errors
        );
    }
}

#[test]
fn normalizes_leading_dot_decimals_and_roman_sub_phase_stage_tokens_preserving_identifiers() {
    assert_eq!(
        normalize_leading_decimals(
            "HR .71 (95% CI .41-.71), P < .001, p=.021, JCO.26.0001, 10.1056/NEJMoa, Section 2.1.4, Fig.3, ...3"
        ),
        "HR 0.71 (95% CI 0.41-0.71), P < 0.001, p=0.021, JCO.26.0001, 10.1056/NEJMoa, Section 2.1.4, Fig.3, ...3"
    );

    let res = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 1b/2a Trial \u{00B7} Gastric Cancer")),
            headline: Some(String::from(
                "Targeted regimen tested in Stage 2 to 4A gastric cancer",
            )),
            layer1: Some(String::from(
                "In a Phase 1b/2a study of 220 patients with Stage 2 to 4A disease, median progression-free survival was 14.2 months compared with 9.4 months (HR 0.71, P < 0.001).",
            )),
            layer2: Some(String::from(
                "Patients received intravenous therapy every 3 weeks. Fatigue and nausea were manageable.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 1b/2a trial of 220 patients with Stage 2 to 4A disease; PFS 14.2 vs 9.4 months (HR 0.71, P < 0.001).",
            )),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/91234567/")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from(
                "Phase Ib/IIa trial in Stage II to IVA gastric cancer",
            )),
            raw_source_text: Some(String::from(
                "Enrolled 220 patients treated every 3 weeks. Median PFS was 14.2 vs 9.4 months (HR .71, P < .001).",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/91234567/"),
            ..GroundingContext::default()
        },
    );
    assert!(res.valid, "Errors: {:?}", res.errors);

    // Reverse direction: draft uses .71 while source uses 0.71
    let reverse_decimal = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 2 Trial \u{00B7} Lung Cancer")),
            headline: Some(String::from(
                "Therapy slowed progression in lung cancer study",
            )),
            layer1: Some(String::from(
                "Among 180 patients, median PFS was 11.5 months vs 7.2 months (HR .71, P < .001).",
            )),
            layer2: Some(String::from("Daily oral tablet caused mild diarrhea.")),
            study_context: Some(String::from(
                "Study context and limits: Phase 2 trial in 180 patients; PFS 11.5 vs 7.2 months.",
            )),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/91234568/")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Phase II trial")),
            raw_source_text: Some(String::from(
                "Enrolled 180 patients. Median PFS was 11.5 vs 7.2 months (HR 0.71, P < 0.001).",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/91234568/"),
            ..GroundingContext::default()
        },
    );
    assert!(
        reverse_decimal.valid,
        "Reverse decimal errors: {:?}",
        reverse_decimal.errors
    );

    // Stage III must never ground "3 months", nor Phase Ib ground Phase 1a
    let stage_leak = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 1b Trial \u{00B7} Melanoma")),
            headline: Some(String::from("Study in Stage 3 melanoma")),
            layer1: Some(String::from(
                "Patients lived 3 months longer without progression.",
            )),
            layer2: Some(String::from("Evaluated in Phase 1a cohort.")),
            study_context: Some(String::from("Study context and limits: 100 patients.")),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/91234569/")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Phase Ib trial in Stage III melanoma")),
            raw_source_text: Some(String::from(
                "Enrolled 100 patients with Stage III melanoma.",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/91234569/"),
            ..GroundingContext::default()
        },
    );
    assert!(!stage_leak.valid);
    assert!(
        stage_leak
            .errors
            .iter()
            .any(|e| e.contains("ungrounded_number:3"))
    );
    assert!(
        stage_leak
            .errors
            .iter()
            .any(|e| e.contains("ungrounded_number:phase:1a"))
    );

    assert!(
        extract_phases_and_numbers("Stage II to IVA", ExtractNumbersOptions::default())
            .phases
            .contains("stage:2-4a")
    );
    assert!(passes_editorial_gate(20, 20, 18, 18, false));
}

#[test]
fn hr_complement_tolerances_and_relative_risk_sentence_framing_requirement() {
    // HR 0.625 -> complement exact 1-decimal 37.5% AND rounded integer 38%
    let url = "https://pubmed.ncbi.nlm.nih.gov/92000111/";
    let grounding = GroundingContext::new(
        url,
        "Phase III trial in 500 patients. Median overall survival was 24.0 vs 16.0 months (HR 0.625).",
    );

    for complement in ["37.5%", "38%"] {
        let mut draft = make_base_draft(url);
        draft.layer1 = Some(format!(
            "In 500 patients, oral therapy lowered risk of death by {complement} (HR 0.625), extending median overall survival to 24.0 months compared with 16.0 months."
        ));
        draft.study_context = Some(String::from(
            "Study context and limits: Phase 3 study in 500 patients; survival 24.0 vs 16.0 months.",
        ));
        let res = validate_draft(&draft, &grounding);
        assert!(
            res.valid,
            "Complement {complement} should pass: {:?}",
            res.errors
        );
    }

    // Using HR complement number (38) WITHOUT relative-risk framing in the sentence must fail!
    let mut unframed = make_base_draft(url);
    unframed.layer1 = Some(String::from(
        "In 500 patients, median overall survival was 24.0 months compared with 16.0 months.",
    ));
    unframed.layer2 = Some(String::from(
        "Patients were treated across 38 hospital clinics with daily oral tablets.",
    ));
    unframed.study_context = Some(String::from(
        "Study context and limits: Phase 3 study in 500 patients; survival 24.0 vs 16.0 months.",
    ));
    let unframed_res = validate_draft(&unframed, &grounding);
    assert!(!unframed_res.valid);
    assert!(
        unframed_res
            .errors
            .contains(&String::from("layer2:ungrounded_number:38")),
        "Expected layer2:ungrounded_number:38, got {:?}",
        unframed_res.errors
    );

    // Reverse derivation: source states "46% lower risk" -> grounds HR 0.54 in draft!
    let reverse_grounding = GroundingContext::new(
        url,
        "Phase III trial in 500 patients showed 46% lower risk of progression with median PFS 24.0 vs 16.0 months.",
    );
    let mut reverse_draft = make_base_draft(url);
    reverse_draft.layer1 = Some(String::from(
        "In 500 patients, oral therapy slowed progression (HR 0.54), extending median progression-free survival to 24.0 months compared with 16.0 months.",
    ));
    reverse_draft.study_context = Some(String::from(
        "Study context and limits: Phase 3 study in 500 patients; PFS 24.0 vs 16.0 months.",
    ));
    let reverse_res = validate_draft(&reverse_draft, &reverse_grounding);
    assert!(
        reverse_res.valid,
        "Reverse HR derivation failed: {:?}",
        reverse_res.errors
    );
}

#[test]
fn mandatory_absolute_metric_pairing_and_layer1_self_containment() {
    assert!(!has_absolute_metric(
        "Median follow-up was 24.5 months across arms."
    ));
    assert!(!has_absolute_metric(
        "Median age was 62 vs 61 years at baseline."
    ));
    assert!(!has_absolute_metric(
        "Median duration of follow-up was 36 months."
    ));
    assert!(!has_absolute_metric(
        "Patients received a median of 6 cycles (median cycles 6 vs 4)."
    ));

    let url = "https://pubmed.ncbi.nlm.nih.gov/92345678/";
    let grounding = GroundingContext {
        title: Some(String::from("Phase III oncology study")),
        raw_source_text: Some(String::from(
            "Phase III trial in 500 patients. Median follow-up was 24.5 months; median age 62 years; median cycles 6. HR 0.54 (46% reduction). Median PFS was 18.2 vs 11.4 months; ORR 58% vs 34%.",
        )),
        external_url: String::from(url),
        ..GroundingContext::default()
    };

    let median_followup_trick = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 3 Trial \u{00B7} Lung Cancer")),
            headline: Some(String::from(
                "Oral therapy cut mortality by 46% (HR 0.54) in lung cancer",
            )),
            layer1: Some(String::from(
                "In 500 patients, treatment reduced progression with HR 0.54 over a median follow-up of 24.5 months and median age 62 years.",
            )),
            layer2: Some(String::from(
                "Given as daily oral tablets after a median of 6 cycles.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 3 study in 500 patients; median duration of follow-up 24.5 months.",
            )),
            primary_source_url: Some(String::from(url)),
            ..StoryDraftInput::default()
        },
        &grounding,
    );
    assert!(!median_followup_trick.valid);
    assert!(median_followup_trick.errors.contains(&String::from(
        "missing_absolute_metric_for_relative_reduction"
    )));
    assert!(median_followup_trick.errors.contains(&String::from(
        "missing_absolute_metric_in_layer1_for_relative_reduction"
    )));

    let deferred_headlines = [
        "Therapy showed HR 0.54 in lung cancer patients",
        "Therapy showed hazard ratio 0.54 in lung cancer",
        "Therapy had a hazard ratio of 0.54 in lung cancer",
        "Therapy reduced progression by 46% in lung cancer",
        "Therapy cut mortality by 46% in lung cancer",
        "Patients had 46% lower risk of progression",
    ];
    for headline_text in deferred_headlines {
        let deferred = validate_draft(
            &StoryDraftInput {
                badge: Some(String::from("Phase 3 Trial \u{00B7} Lung Cancer")),
                headline: Some(String::from(headline_text)),
                layer1: Some(String::from(
                    "In 500 patients evaluated in this Phase 3 trial, the treatment lowered risk compared with standard care.",
                )),
                layer2: Some(String::from(
                    "Median progression-free survival was 18.2 months vs 11.4 months (58% vs 34% response rate).",
                )),
                study_context: Some(String::from(
                    "Study context and limits: Phase 3 trial in 500 patients; PFS 18.2 vs 11.4 months.",
                )),
                primary_source_url: Some(String::from(url)),
                ..StoryDraftInput::default()
            },
            &grounding,
        );
        assert!(!deferred.valid, "Expected failure for {headline_text}");
        assert!(
            deferred.errors.contains(&String::from(
                "missing_absolute_metric_in_layer1_for_relative_reduction"
            )),
            "{headline_text}: {:?}",
            deferred.errors
        );
    }

    // Self-contained Layer 1 + editor_grounding_notes passes cleanly
    let with_editor_notes = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 3 Trial \u{00B7} Lung Cancer")),
            headline: Some(String::from(
                "Oral therapy slowed cancer growth (HR 0.54) in Phase 3 trial",
            )),
            layer1: Some(String::from(
                "Among 500 patients, the drug achieved HR 0.54, extending median progression-free survival to 18.2 months compared with 11.4 months.",
            )),
            layer2: Some(String::from(
                "Response occurred in 58% vs 34% of patients, and grade 3 rash occurred in 12% of patients.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 3 study in 500 patients; PFS 18.2 vs 11.4 months.",
            )),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/92345679/")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Short RSS abstract")),
            raw_source_text: Some(String::from(
                "Phase III trial in 500 patients reported HR 0.54 with improved outcomes.",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/92345679/"),
            editor_grounding_notes: Some(String::from(
                "Editor verified from full NEJM PDF: Median PFS 18.2 vs 11.4 months; ORR 58% vs 34%; grade 3 rash 12%.",
            )),
            ..GroundingContext::default()
        },
    );
    assert!(
        with_editor_notes.valid,
        "Unexpected errors: {:?}",
        with_editor_notes.errors
    );
}

#[test]
fn omnibus_multi_therapy_headline_rejected_while_preserving_multiple_myeloma() {
    let omnibus = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("FDA Approval \u{00B7} Oncology")),
            headline: Some(String::from(
                "FDA grants traditional approval to multiple cancer therapies following confirmatory trials",
            )),
            layer1: Some(String::from(
                "Confirmatory studies in 300 patients showed median overall survival of 21.0 months compared with 15.0 months.",
            )),
            layer2: Some(String::from(
                "Treatments are administered according to each approved cancer drug regimen.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Confirmatory data in 300 patients; survival 21.0 vs 15.0 months.",
            )),
            primary_source_url: Some(String::from(
                "https://www.fda.gov/drugs/cancer-approvals/example-conversion",
            )),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("FDA accelerated approval conversions")),
            raw_source_text: Some(String::from(
                "Confirmatory trials evaluated 300 patients across treatment arms with median overall survival of 21.0 months vs 15.0 months.",
            )),
            external_url: String::from(
                "https://www.fda.gov/drugs/cancer-approvals/example-conversion",
            ),
            ..GroundingContext::default()
        },
    );
    assert!(!omnibus.valid);
    assert!(
        omnibus
            .errors
            .contains(&String::from("omnibus_multi_therapy_headline"))
    );

    let single_myeloma = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("FDA Approval \u{00B7} Blood & Marrow")),
            headline: Some(String::from(
                "FDA approves daratumumab regimen for multiple myeloma in Phase 3 study",
            )),
            layer1: Some(String::from(
                "In a Phase 3 study of 450 patients with multiple myeloma, the daratumumab regimen extended median progression-free survival to 38.4 months compared with 24.6 months.",
            )),
            layer2: Some(String::from(
                "Treatment is given intravenously and commonly caused neutropenia and fatigue.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Phase 3 trial in 450 patients; median progression-free survival 38.4 vs 24.6 months (HR 0.62; p < 0.001).",
            )),
            primary_source_url: Some(String::from(
                "https://www.fda.gov/drugs/cancer-approvals/daratumumab-multiple-myeloma",
            )),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from(
                "Phase III trial of daratumumab regimen in multiple myeloma",
            )),
            raw_source_text: Some(String::from(
                "Phase III randomized study enrolled 450 patients with newly diagnosed multiple myeloma. Median progression-free survival was 38.4 months vs 24.6 months (HR 0.62; p < 0.001). Common side effects included neutropenia and fatigue.",
            )),
            external_url: String::from(
                "https://www.fda.gov/drugs/cancer-approvals/daratumumab-multiple-myeloma",
            ),
            ..GroundingContext::default()
        },
    );
    assert!(
        single_myeloma.valid,
        "Multiple myeloma errors: {:?}",
        single_myeloma.errors
    );
}

#[test]
fn endpoint_attribution_comparator_direction_half_life_and_timestamp_guards() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/49000001/";
    let source_base = GroundingContext {
        title: Some(String::from(
            "Phase III trial of targeted agent in advanced colorectal cancer",
        )),
        raw_source_text: Some(String::from(
            "In a Phase III trial of 400 patients, overall response rate was 42% and median progression-free survival was 14.2 months vs 9.6 months (HR 0.65). Median overall survival was 24.8 months vs 17.4 months (HR 0.72). Grade 3 diarrhea occurred in 18% of patients. Half-life was 14 hours.",
        )),
        external_url: String::from(url),
        published_at: Some(String::from("2026-12-08T14:49:00Z")),
        ..GroundingContext::default()
    };

    let base_draft = StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Colorectal & GI")),
        headline: Some(String::from(
            "Oral therapy improved outcomes in advanced colorectal cancer trial",
        )),
        layer1: Some(String::from(
            "In a Phase III study of 400 patients, oral therapy extended median overall survival to 24.8 months compared with 17.4 months (HR 0.72).",
        )),
        layer2: Some(String::from(
            "Patients took oral tablets daily; Grade 3 diarrhea occurred in 18% of participants.",
        )),
        study_context: Some(String::from(
            "Study context and limits: Phase III trial in 400 patients; median progression-free survival 14.2 months vs 9.6 months (HR 0.65).",
        )),
        primary_source_url: Some(String::from(url)),
        cancer_tag: Some(String::from("Colorectal & GI")),
        evidence_stage: Some(String::from("phase_3_trial")),
        ..StoryDraftInput::default()
    };

    let clean_res = validate_draft(&base_draft, &source_base);
    assert!(
        clean_res.valid,
        "Clean control failed: {:?}",
        clean_res.errors
    );

    // 1) Endpoint swap: attributing 42% (ORR) to OS
    let mut swapped_ep = base_draft.clone();
    swapped_ep.layer1 = Some(String::from(
        "In a Phase III study of 400 patients, overall survival rate reached 42% compared with standard chemotherapy (HR 0.72).",
    ));
    let swapped_res = validate_draft(&swapped_ep, &source_base);
    assert!(!swapped_res.valid);
    assert!(
        swapped_res
            .errors
            .iter()
            .any(|e| e.contains("endpoint_number_mismatch:os:42")),
        "Expected endpoint_number_mismatch:os:42, got {:?}",
        swapped_res.errors
    );

    // 2) Inverted comparator direction ("extended ... to 17.4 months compared with 24.8 months")
    let mut inverted_comp = base_draft.clone();
    inverted_comp.layer1 = Some(String::from(
        "In a Phase III study of 400 patients, oral therapy extended median overall survival to 17.4 months compared with 24.8 months (HR 0.72).",
    ));
    let inverted_res = validate_draft(&inverted_comp, &source_base);
    assert!(!inverted_res.valid);
    assert!(
        inverted_res
            .errors
            .iter()
            .any(|e| e.contains("inverted_comparator_direction:17.4_lt_24.8")),
        "Expected inverted_comparator_direction, got {:?}",
        inverted_res.errors
    );

    // 3) Unpaired numbers from separate outcomes paired via vs (42% vs 18%)
    let mut unpaired_comp = base_draft.clone();
    unpaired_comp.layer1 = Some(String::from(
        "In a Phase III study of 400 patients, outcomes reached 42% vs 18% on standard chemotherapy (HR 0.72).",
    ));
    let unpaired_res = validate_draft(&unpaired_comp, &source_base);
    assert!(!unpaired_res.valid);
    assert!(
        unpaired_res
            .errors
            .iter()
            .any(|e| e.contains("unpaired_comparator_numbers:42_vs_18")),
        "Expected unpaired_comparator_numbers, got {:?}",
        unpaired_res.errors
    );

    // 4) "Half-life was 14 hours" must NOT ground "50% of patients"
    let mut half_life_draft = base_draft.clone();
    half_life_draft.layer2 = Some(String::from(
        "Half of patients (50%) tolerated the daily tablet schedule well over 14 hours.",
    ));
    let half_life_res = validate_draft(&half_life_draft, &source_base);
    assert!(!half_life_res.valid);
    assert!(
        half_life_res
            .errors
            .iter()
            .any(|e| e.contains("ungrounded_percentage:50") || e.contains("ungrounded_number:50")),
        "Expected ungrounded 50, got {:?}",
        half_life_res.errors
    );

    // 5) ISO timestamp hour/minute (14:49) must NOT ground 49 patients
    let mut ts_digits = base_draft.clone();
    ts_digits.layer1 = Some(String::from(
        "In a Phase III study of 49 patients in 2026, median overall survival was 24.8 months vs 17.4 months (HR 0.72).",
    ));
    let ts_res = validate_draft(&ts_digits, &source_base);
    assert!(!ts_res.valid);
    assert!(
        ts_res
            .errors
            .iter()
            .any(|e| e.contains("ungrounded_number:49")),
        "Expected ungrounded_number:49, got {:?}",
        ts_res.errors
    );

    // 6) Publication year 2026 is allowed as a calendar year, but rejected as a clinical quantity ("2026 patients")
    let mut year_as_qty = base_draft;
    year_as_qty.layer1 = Some(String::from(
        "In a Phase III study of 2026 patients, median overall survival was 24.8 months vs 17.4 months (HR 0.72).",
    ));
    let year_qty_res = validate_draft(&year_as_qty, &source_base);
    assert!(!year_qty_res.valid);
    assert!(
        year_qty_res
            .errors
            .contains(&String::from("layer1:ungrounded_number:2026")),
        "Expected layer1:ungrounded_number:2026, got {:?}",
        year_qty_res.errors
    );
}

#[test]
fn confidence_interval_95_percent_masked_from_grounding_clinical_rates() {
    let url = "https://pubmed.ncbi.nlm.nih.gov/49000999/";
    let grounding = GroundingContext::new(
        url,
        "Phase III trial in 400 patients. Median overall survival was 24.0 vs 16.0 months (HR 0.68, 95% CI 0.54 to 0.85).",
    );
    let mut draft = make_base_draft(url);
    draft.layer2 = Some(String::from(
        "Patients took daily oral tablets and achieved a 95% response rate.",
    ));
    let res = validate_draft(&draft, &grounding);
    assert!(!res.valid);
    assert!(
        res.errors
            .contains(&String::from("layer2:ungrounded_percentage:95")),
        "95% CI must not ground 95% response rate: {:?}",
        res.errors
    );
}

#[test]
fn number_words_and_rounded_decimals_expand_without_sub_ten_integer_leak() {
    let expanded = extract_phases_and_numbers(
        "Single dose once daily, twice weekly, double blind, triple therapy, quadruple regimen, half of patients, twenty-one to twenty-eight day cycle, hundred participants; 31.48% and 0.628.",
        ExtractNumbersOptions {
            expand_sub_labels: true,
            expand_number_words: true,
            expand_rounded_decimals: true,
        },
    );
    for tok in [
        "1", "2", "3", "4", "21", "28", "100", "0.5", "50", "31.48", "31.5", "31", "0.628", "0.63",
        "0.6",
    ] {
        assert!(
            expanded.numbers.contains(tok),
            "Expected expanded token {tok} in {:?}",
            expanded.numbers
        );
    }
    assert!(!expanded.numbers.contains("20"));

    let valid_draft = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 3 Trial \u{00B7} Melanoma")),
            headline: Some(String::from(
                "Targeted regimen tested in advanced melanoma in 2026",
            )),
            layer1: Some(String::from(
                "Sentence one covers 31.5% tumor shrinkage compared with 15.2% on placebo (rounded from 31.48%). Sentence two notes half (50%) needed 1 daily pill or 2 doses per week. Sentence three explains HR 0.63 (from 0.628) over a 21-to-28 day cycle. Sentence four stays within the four-sentence cap.",
            )),
            layer2: Some(String::from(
                "First sentence explains mechanism. Second covers oral dosing 1 time daily and 2 times weekly. Third notes 3 supportive drugs and 4-drug regimen. Fourth lists 24-hour monitoring. Fifth lists 100 patients evaluated in safety. Sixth stays within six sentences.",
            )),
            study_context: Some(String::from(
                "Study context and limits: Published in 2026. Second sentence gives 31% vs 15.2% response rate. Third notes HR 0.6. Fourth covers follow-up. Fifth notes limits.",
            )),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/41000999/")),
            cancer_tag: Some(String::from("Melanoma")),
            evidence_stage: Some(String::from("phase_3_trial")),
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            approval_pathway: Some(String::from("not_applicable")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Phase III trial in advanced melanoma")),
            raw_source_text: Some(String::from(
                "Single daily dose or twice weekly schedule with triple or quadruple combination across a twenty-one to twenty-eight day cycle and twenty-four hour observation in one hundred patients. Response occurred in half of patients (31.48% vs 15.2%; HR 0.628).",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/41000999/"),
            published_at: Some(String::from("2026-12-04T00:00:00.000Z")),
            ..GroundingContext::default()
        },
    );
    assert!(valid_draft.valid, "Errors: {:?}", valid_draft.errors);

    // Source 0.628 (< 10) must NOT round to integer "1"
    let no_sub_ten = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Phase 3 Trial \u{00B7} Melanoma")),
            headline: Some(String::from("Targeted regimen tested in melanoma")),
            layer1: Some(String::from("Response rate was 1% across the cohort.")),
            layer2: Some(String::from("Oral tablet taken daily.")),
            study_context: Some(String::from("Study context and limits: Phase 3 trial.")),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/41000999/")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from("Phase III melanoma study")),
            raw_source_text: Some(String::from(
                "Hazard ratio was 0.628 in the melanoma study.",
            )),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/41000999/"),
            ..GroundingContext::default()
        },
    );
    assert!(!no_sub_ten.valid);
    assert!(
        no_sub_ten
            .errors
            .contains(&String::from("layer1:ungrounded_number:1"))
    );
}

#[test]
fn manual_draft_placeholders_and_typography_normalization() {
    let placeholder_res = validate_draft(
        &StoryDraftInput {
            badge: Some(String::from("Manual Draft Required \u{00B7} Breast")),
            headline: Some(String::from(
                "Phase III trial of adjuvant therapy in triple-negative breast cancer",
            )),
            layer1: Some(String::from(
                "[Manual draft required] Closed-access citation held by the free-tier license guard.",
            )),
            layer2: Some(String::from(
                "[TBD] Summarize treatment delivery and side effects from the primary publication.",
            )),
            study_context: Some(String::from(
                "Study context and limits: [insert enrollment count] patients in multicenter trial.",
            )),
            primary_source_url: Some(String::from("https://pubmed.ncbi.nlm.nih.gov/40998877/")),
            cancer_tag: Some(String::from("Breast")),
            evidence_stage: Some(String::from("phase_3_trial")),
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            approval_pathway: Some(String::from("not_applicable")),
            ..StoryDraftInput::default()
        },
        &GroundingContext {
            title: Some(String::from(
                "Phase III trial of adjuvant therapy in triple-negative breast cancer",
            )),
            raw_source_text: Some(String::from("Phase III trial in breast cancer patients.")),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/40998877/"),
            ..GroundingContext::default()
        },
    );
    assert!(!placeholder_res.valid);
    for expected in [
        "badge:unreplaced_manual_draft_placeholder",
        "layer1:unreplaced_manual_draft_placeholder",
        "layer2:unreplaced_manual_draft_placeholder",
        "study_context:unreplaced_manual_draft_placeholder",
    ] {
        assert!(placeholder_res.errors.contains(&String::from(expected)));
    }

    let normalized = normalize_llm_draft_typography(&ScienceEditorOutput {
        headline: String::from(
            "Oral therapy\u{2014}tested in 2026\u{2014}slowed lung cancer\u{2019}s growth!",
        ),
        badge: String::from("Phase\u{00A0}III Trial \u{00B7} Lung\u{2013}Cancer"),
        layer1: String::from(
            "\u{201C}Patients lived longer,\u{201D} researchers noted! Survival reached 24.5\u{2013}26.0 months.",
        ),
        layer2: String::from(
            "Taken once\u{2032} daily\u{2033} with \u{2212}2 grade toxicity.! Follow-up continued.",
        ),
        study_context: String::from("Study context and limits: Published in 2026.! HR 0.68."),
        primary_source_url: String::from("https://pubmed.ncbi.nlm.nih.gov/45000001/"),
        cancer_tag: CancerTag::Lung,
        evidence_stage: EvidenceStage::Phase3Trial,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: false,
        evidence_stage_score: 22,
        human_relevance_score: 21,
        readability_score: 21,
        constructive_hope_score: 21,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from("Strong trial."),
    });
    assert_eq!(
        normalized.headline,
        "Oral therapy - tested in 2026 - slowed lung cancer's growth."
    );
    assert_eq!(normalized.badge, "Phase III Trial \u{00B7} Lung-Cancer");
    assert_eq!(
        normalized.layer1,
        "\"Patients lived longer,\" researchers noted. Survival reached 24.5-26.0 months."
    );
    assert_eq!(
        normalized.layer2,
        "Taken once' daily\" with -2 grade toxicity. Follow-up continued."
    );
    assert_eq!(
        normalized.study_context,
        "Study context and limits: Published in 2026. HR 0.68."
    );
}

#[test]
fn prompt_clipping_16k_window_excludes_clipped_middle_numbers() {
    let head = format!(
        "Phase 3 randomized study enrolled 400 adults with breast cancer. {}",
        "Patients received oral tablets or placebo daily across multicenter clinics. ".repeat(145)
    );
    let clipped_middle_only = " Isolated subgroup analysis showed 73.4% objective response rate in exploratory biomarker cohort. ";
    let tail = "Median overall survival reached 28.0 months compared with 19.0 months on placebo (HR 0.64). Common side effects were fatigue and mild nausea. "
        .repeat(85);
    let long_text = format!("{head}{clipped_middle_only}{tail}");
    assert!(long_text.len() > 20_000);

    let clipped = clip_raw_text_for_prompt(&long_text, 16_000);
    assert!(clipped.chars().count() <= 16_000);
    assert!(!clipped.contains("73.4"));
    assert!(clipped.contains("28.0 months compared with 19.0 months"));

    let url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC4920001/";
    let draft = StoryDraftInput {
        badge: Some(String::from("Phase III Trial \u{00B7} Breast Cancer")),
        headline: Some(String::from(
            "Oral therapy improved breast cancer survival in Phase 3 study",
        )),
        layer1: Some(String::from(
            "In 400 patients with breast cancer, 73.4% had objective tumor responses and overall survival reached 28.0 months vs 19.0 months (HR 0.64).",
        )),
        layer2: Some(String::from(
            "Patients took oral tablets daily; fatigue and mild nausea were common.",
        )),
        study_context: Some(String::from(
            "Study context and limits: Phase 3 trial in 400 patients.",
        )),
        primary_source_url: Some(String::from(url)),
        ..StoryDraftInput::default()
    };
    let grounding = GroundingContext::new(url, long_text);
    let res = validate_draft(&draft, &grounding);
    assert!(!res.valid);
    assert!(
        res.errors.iter().any(|e| e.contains("73.4")),
        "Validator must reject 73.4 from clipped middle: {:?}",
        res.errors
    );
}
