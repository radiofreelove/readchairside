//! Comprehensive Rust domain test suite for `chairside-core`, porting every client domain test
//! from `chairside/app/test/chairside_test.dart` across `DesignTokens`, `FeedEngine`,
//! `PersistenceCodec`, `ClinicalGlossary`, and `VisitPrep`.

use chairside_core::{
    ALL_DIAGNOSIS_TAGS_COUNT, ALLOWED_TEXT_SCALES, CAUGHT_UP_MESSAGE, CLINICIAN_GUIDANCE,
    ChairsideCoreError, ComfortPreferences, DEFAULT_VISIBLE_GLOSSARY_TERMS,
    EMBEDDED_CLINICAL_TERMS_JSON, END_OF_FEED_DISCLAIMER, EmptyFeedKind, HEADER_SAFE_TOP_FRACTION,
    INACTIVE_SAVED_STORY_BANNER_TEXT, IOS_BUNDLE_ID, MAX_CLINIC_QUESTION_GRAPHEMES,
    MAX_EFFECTIVE_TEXT_SCALE, MEDICAL_DISCLAIMER_VERBATIM, MIN_BOTTOM_THUMB_HEIGHT_PT,
    MIN_PILL_HEIGHT_PT, OFFLINE_EDITION_CACHE_FILENAME, PUBLISHED_STORIES_FEED_PATH_AND_QUERY,
    PaletteVariant, ReaderCancerTag, ReaderStory, SAVED_END_OF_FEED_MESSAGE, SavedStoryEntry,
    SrgbColor, ThumbAlignment, USER_DEFAULTS_COMFORT_PREFS_KEY, USER_DEFAULTS_NODDED_IDS_KEY,
    USER_DEFAULTS_SAVED_IDS_KEY, USER_DEFAULTS_SAVED_SNAPSHOTS_KEY, USER_DEFAULTS_VISIT_NOTE_KEY,
    VERTICAL_PILL_STACK_SCALE_THRESHOLD, all_clinical_glossary_terms, all_companion_palettes,
    all_diagnosis_tags, all_reader_cancer_tags, annotate_clinical_terms,
    append_starter_clinic_question, build_issue_report_mailto_url,
    build_published_stories_feed_request, build_story_speech_script, clamp_clinic_question,
    clamp_effective_text_scale, clinic_question_grapheme_count, clinic_starter_questions,
    color_satisfies_warmth_ceiling, companion_palette_for_variant, decode_comfort_preferences,
    decode_saved_snapshots_json, decode_story_id_list, decode_visit_note, design_layout_tokens,
    encode_comfort_preferences, encode_edition_cache_json, encode_saved_snapshots_json,
    encode_story_id_list, encode_visit_note, filter_feed_calm_batch, filter_feed_session,
    format_edition_freshness_stamp, format_visit_prep_export, hydrate_local_reader_state,
    is_allowed_external_url, is_canonical_diagnosis_tag, is_edition_cache_stale,
    match_story_clinical_terms, normalize_filter_tag, normalize_supabase_base_url,
    parse_edition_cache_json, parse_postgrest_stories_json, persistence_keys,
    reader_copy_constants, reconcile_saved_stories, resolve_companion_palette,
    resolve_primary_source_name, scale_font_size_pt, set_saved_story_question,
    should_overwrite_edition_cache, summarize_story_clinical_glossary, toggle_saved_story,
    toggle_story_id_in_list, wcag_contrast_ratio,
};
use unicode_segmentation::UnicodeSegmentation;

const SAMPLE_EDITION_JSON: &str = include_str!("../../../assets/fixtures/sample_edition.json");

fn load_sample_stories() -> Vec<ReaderStory> {
    let parsed = parse_edition_cache_json(SAMPLE_EDITION_JSON);
    assert!(parsed.is_ok(), "sample_edition.json must parse cleanly");
    match parsed {
        Ok(edition) => edition.stories,
        Err(_) => Vec::new(),
    }
}

fn make_test_story(id: &str, cancer_tag: &str, headline: &str) -> ReaderStory {
    let payload = serde_json::json!({
        "edition_date": "2026-12-06",
        "stories": [
            {
                "id": id,
                "edition_date": "2026-12-06",
                "status": "published",
                "badge": format!("FDA Approval - {cancer_tag}"),
                "cancer_tag": cancer_tag,
                "headline": headline,
                "why_it_matters": "Plain-language takeaway for readers in the chair.",
                "layer_two_body": "Detailed explanation of how the medicine works.",
                "study_context": "Study context and limits: Randomized Phase III trial.",
                "primary_source_label": "Read the FDA approval summary",
                "primary_source_url": "https://www.fda.gov/drugs/example",
                "source_name": "U.S. FDA",
                "published_at": "2026-12-06T12:00:00Z",
                "evidence_stage": "fda_approval",
                "jurisdiction": "US_FDA",
                "approval_pathway": "regular",
                "is_supportive_care": cancer_tag == "Supportive Care",
                "nod_count": 0,
                "retraction_status": "clear"
            }
        ]
    });
    let parsed = parse_edition_cache_json(&payload.to_string());
    assert!(parsed.is_ok());
    match parsed {
        Ok(mut ed) => ed.stories.remove(0),
        Err(_) => unreachable!(),
    }
}

#[test]
fn all_four_palettes_meet_wcag_contrast_zero_white_and_warm_blue_ceiling() {
    let palettes = all_companion_palettes();
    assert_eq!(palettes.len(), 4);

    let warm_dark = resolve_companion_palette(false, false);
    assert_eq!(warm_dark.variant, PaletteVariant::WarmDark);
    assert_eq!(warm_dark.canvas.hex, "#1A1715");
    assert_eq!(warm_dark.card.hex, "#24201D");
    assert_eq!(warm_dark.well.hex, "#2E2925");

    let warm_paper = resolve_companion_palette(true, false);
    assert_eq!(warm_paper.variant, PaletteVariant::WarmPaper);
    assert_eq!(warm_paper.canvas.hex, "#EFE8DC");
    assert_eq!(warm_paper.card.hex, "#F8F3EB");
    assert_eq!(warm_paper.well.hex, "#E6DEC9");

    let warm_dark_hc = resolve_companion_palette(false, true);
    assert_eq!(warm_dark_hc.variant, PaletteVariant::WarmDarkHighContrast);
    assert!(warm_dark_hc.is_high_contrast);

    let warm_paper_hc = resolve_companion_palette(true, true);
    assert_eq!(warm_paper_hc.variant, PaletteVariant::WarmPaperHighContrast);
    assert!(warm_paper_hc.is_paper && warm_paper_hc.is_high_contrast);

    for palette in &palettes {
        for surface in [&palette.canvas, &palette.card, &palette.well] {
            let primary_cr = wcag_contrast_ratio(&palette.primary_text, surface);
            assert!(
                primary_cr >= 7.0,
                "{}: primaryText contrast {primary_cr:.2} < 7.0 against {}",
                palette.name,
                surface.hex
            );

            let border_cr = wcag_contrast_ratio(&palette.control_border, surface);
            assert!(
                border_cr >= 3.0,
                "{}: controlBorder contrast {border_cr:.2} < 3.0 against {}",
                palette.name,
                surface.hex
            );

            if palette.is_high_contrast {
                assert!(
                    border_cr >= 4.5,
                    "{}: high-contrast controlBorder {border_cr:.2} < 4.5",
                    palette.name
                );
                assert!(
                    wcag_contrast_ratio(&palette.secondary_text, surface) >= 7.0,
                    "{}: high-contrast secondaryText < 7.0",
                    palette.name
                );
                assert!(
                    wcag_contrast_ratio(&palette.sage, surface) >= 7.0,
                    "{}: high-contrast sage < 7.0",
                    palette.name
                );
                assert!(
                    wcag_contrast_ratio(&palette.amber, surface) >= 7.0,
                    "{}: high-contrast amber < 7.0",
                    palette.name
                );
            }
        }

        let secondary_canvas_cr = wcag_contrast_ratio(&palette.secondary_text, &palette.canvas);
        assert!(
            secondary_canvas_cr >= 6.5,
            "{}: secondaryText on canvas {secondary_canvas_cr:.2} < 6.5",
            palette.name
        );

        for color in palette.all_colors() {
            assert_ne!(
                color.hex, "#FFFFFF",
                "{} contains pure white #FFFFFF",
                palette.name
            );
            assert!(
                color_satisfies_warmth_ceiling(color),
                "{} color {} violates warm blue-channel ceiling",
                palette.name,
                color.hex
            );
        }
    }

    // Verify negative checks on pure white and sterile hospital blue.
    assert!(!color_satisfies_warmth_ceiling(&SrgbColor::opaque(
        0xFF, 0xFF, 0xFF
    )));
    assert!(!color_satisfies_warmth_ceiling(&SrgbColor::opaque(
        0x20, 0x50, 0xE0
    )));
    assert_eq!(
        companion_palette_for_variant(PaletteVariant::WarmDark),
        warm_dark
    );
}

#[test]
fn layout_tokens_and_comfort_text_scaler_match_reference_app() {
    let tokens = design_layout_tokens();
    assert_eq!(tokens.allowed_text_scales, ALLOWED_TEXT_SCALES.to_vec());
    assert!((tokens.min_pill_height_pt - MIN_PILL_HEIGHT_PT).abs() < f64::EPSILON);
    assert!((tokens.min_pill_height_pt - 52.0).abs() < f64::EPSILON);
    assert!((tokens.min_bottom_thumb_height_pt - MIN_BOTTOM_THUMB_HEIGHT_PT).abs() < f64::EPSILON);
    assert!((tokens.min_bottom_thumb_height_pt - 56.0).abs() < f64::EPSILON);
    assert!((tokens.header_safe_top_fraction - HEADER_SAFE_TOP_FRACTION).abs() < f64::EPSILON);
    assert!((tokens.header_safe_top_fraction - 0.25).abs() < f64::EPSILON);
    assert!(
        (tokens.vertical_pill_stack_scale_threshold - VERTICAL_PILL_STACK_SCALE_THRESHOLD).abs()
            < f64::EPSILON
    );
    assert!((tokens.vertical_pill_stack_scale_threshold - 1.5).abs() < f64::EPSILON);
    assert!((tokens.max_effective_text_scale - MAX_EFFECTIVE_TEXT_SCALE).abs() < f64::EPSILON);
    assert_eq!(tokens.serif_font_family, "SourceSerif4");
    assert_eq!(tokens.body_font_family, "AtkinsonHyperlegibleNext");
    assert_eq!(tokens.mono_font_family, "AtkinsonHyperlegibleMono");

    // Non-linear system curve preservation + 3.1x ceiling (ported from chairside_test.dart:1491).
    assert!((scale_font_size_pt(14.0, 14.0 * 2.0, 1.2) - 33.6).abs() < 0.001);
    assert!((scale_font_size_pt(32.0, 32.0 * 1.4, 1.2) - 53.76).abs() < 0.001);
    assert!((scale_font_size_pt(16.0, 16.0 * 2.8, 1.4) - (16.0 * 3.1)).abs() < 0.001);
    assert!((clamp_effective_text_scale(2.8, 1.4) - 3.1).abs() < 0.001);
    assert!((clamp_effective_text_scale(0.5, 1.0) - 0.85).abs() < 0.001);
}

#[test]
fn zero_pii_endpoint_release_fail_fast_and_safe_url_rules_hold() {
    assert_eq!(IOS_BUNDLE_ID, "com.readchairside.app");
    assert_eq!(
        normalize_supabase_base_url("https://example.supabase.co///"),
        "https://example.supabase.co"
    );
    assert_eq!(
        normalize_supabase_base_url("http://example.supabase.co"),
        ""
    );
    assert_eq!(
        normalize_supabase_base_url("https://user:pass@example.supabase.co"),
        ""
    );
    assert_eq!(
        normalize_supabase_base_url("https://example.supabase.co?foo=bar"),
        ""
    );
    assert_eq!(
        normalize_supabase_base_url("https://example.supabase.co#frag"),
        ""
    );

    let spec = build_published_stories_feed_request(
        "https://example.supabase.co///",
        " anon-key-123 ",
        true,
    );
    assert!(spec.is_ok());
    if let Ok(req) = spec {
        assert_eq!(
            req.url,
            "https://example.supabase.co/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360"
        );
        assert!(!req.url.contains("cancer_tag"));
        assert_eq!(req.apikey_header, "anon-key-123");
        assert_eq!(req.authorization_header, "Bearer anon-key-123");
        assert_eq!(req.timeout_seconds, 12);
    }

    // Legacy JWT anon keys keep `apikey` + `Authorization: Bearer`.
    let legacy_jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoiYW5vbiJ9.sig";
    let legacy =
        build_published_stories_feed_request("https://example.supabase.co", legacy_jwt, true);
    assert!(legacy.is_ok());
    if let Ok(req) = legacy {
        assert_eq!(req.apikey_header, legacy_jwt);
        assert_eq!(req.authorization_header, format!("Bearer {legacy_jwt}"));
    }

    // Opaque `sb_publishable_` / `sb_secret_` keys travel on `apikey` only (empty Authorization).
    for opaque_key in [
        "sb_publishable_reader_test_key",
        "SB_PUBLISHABLE_Mixed_Case_Key",
        "sb_secret_should_never_be_bearer",
    ] {
        let opaque = build_published_stories_feed_request(
            "https://example.supabase.co",
            &format!("  {opaque_key}\n"),
            true,
        );
        assert!(opaque.is_ok(), "{opaque_key} must build a valid spec");
        if let Ok(req) = opaque {
            assert_eq!(
                req.url,
                "https://example.supabase.co/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360"
            );
            assert_eq!(req.apikey_header, opaque_key);
            assert_eq!(req.authorization_header, "");
            assert!(!req.authorization_header.contains("Bearer"));
        }
    }

    assert!(matches!(
        build_published_stories_feed_request("", "", true),
        Err(ChairsideCoreError::InvalidReleaseConfig { .. })
    ));
    assert!(matches!(
        build_published_stories_feed_request("http://example.supabase.co", "anon-key", true),
        Err(ChairsideCoreError::InvalidReleaseConfig { .. })
    ));

    // SafeUrlLauncher parity (chairside_test.dart:379).
    assert!(is_allowed_external_url("https://readchairside.com/privacy"));
    assert!(is_allowed_external_url(
        "mailto:editorial@readchairside.com?subject=Hi"
    ));
    assert!(!is_allowed_external_url("http://readchairside.com/privacy"));
    assert!(!is_allowed_external_url("javascript:alert(1)"));
    assert!(!is_allowed_external_url("file:///etc/passwd"));
    assert!(!is_allowed_external_url("mailto:"));

    let story = make_test_story("story-42", "Breast", "FDA approves treatment A");
    let mailto = build_issue_report_mailto_url(&story);
    assert!(mailto.starts_with("mailto:editorial@readchairside.com?subject="));
    assert!(!mailto.contains('+'));
    assert!(mailto.contains("Chairside%20summary%20issue"));

    // Read-aloud speech script parity (chairside_test.dart:2635).
    let speech_collapsed = build_story_speech_script(&story, false);
    assert!(speech_collapsed.contains(&story.headline));
    assert!(speech_collapsed.contains(&story.why_it_matters));
    assert!(!speech_collapsed.contains(&story.layer_two_body));

    let speech_expanded = build_story_speech_script(&story, true);
    assert!(speech_expanded.contains(&story.layer_two_body));
    assert!(speech_expanded.contains(&story.study_context));
}

#[test]
fn sample_edition_round_trips_quarantines_malformed_rows_and_resolves_publishers() {
    let edition = match parse_edition_cache_json(SAMPLE_EDITION_JSON) {
        Ok(ed) => ed,
        Err(err) => panic!("sample_edition.json failed: {err}"),
    };
    assert_eq!(edition.edition_date, "2026-12-06");
    assert_eq!(
        edition.formatted_edition_date.as_deref(),
        Some("Dec 6, 2026")
    );
    assert_eq!(edition.stories.len(), 6);
    assert_eq!(edition.quarantined_row_count, 0);
    assert_eq!(
        edition.stories[0].formatted_date.as_deref(),
        Some("Jan 17, 2025")
    );
    assert_eq!(
        edition.stories[0].spoken_badge,
        "FDA Approval, Breast Cancer"
    );

    let encoded = match encode_edition_cache_json(&edition) {
        Ok(json) => json,
        Err(err) => panic!("encode_edition_cache_json failed: {err}"),
    };
    let reparsed = match parse_edition_cache_json(&encoded) {
        Ok(ed) => ed,
        Err(err) => panic!("reparse failed: {err}"),
    };
    assert_eq!(reparsed.stories, edition.stories);

    // Verify PostgREST array parsing + graceful quarantine of malformed/cleartext/retracted rows.
    let raw_postgrest = serde_json::json!([
        {
            "id": "valid-1",
            "edition_date": "2026-12-09",
            "status": "published",
            "badge": "FDA Approval - Sarcoma",
            "cancer_tag": "Sarcoma",
            "headline": "Valid sarcoma approval",
            "why_it_matters": "Takeaway.",
            "layer_two_body": "Details.",
            "study_context": "Phase III trial.",
            "primary_source_label": "Read FDA notice",
            "primary_source_url": "https://www.fda.gov/drugs/sarcoma",
            "evidence_stage": "fda_approval",
            "jurisdiction": "US_FDA",
            "approval_pathway": "accelerated",
            "is_supportive_care": false,
            "retraction_status": "clear",
            "correction_note": "Updated dosing interval wording."
        },
        "not-an-object",
        {
            "id": "broken-missing-fields"
        },
        {
            "id": "insecure-http-url",
            "badge": "Phase III Trial · Breast",
            "cancer_tag": "Breast",
            "headline": "Cleartext HTTP row must be quarantined",
            "why_it_matters": "Takeaway.",
            "layer_two_body": "Details.",
            "study_context": "Context.",
            "primary_source_label": "Read source",
            "primary_source_url": "http://www.fda.gov/drugs/cleartext"
        },
        {
            "id": "retracted-row",
            "status": "published",
            "retraction_status": "retracted",
            "badge": "Phase III Trial · Lung",
            "cancer_tag": "Lung",
            "headline": "Retracted row must be quarantined",
            "why_it_matters": "Takeaway.",
            "layer_two_body": "Details.",
            "study_context": "Context.",
            "primary_source_label": "Read source",
            "primary_source_url": "https://pubmed.ncbi.nlm.nih.gov/999/"
        }
    ]);

    let postgrest_ed = match parse_postgrest_stories_json(
        &raw_postgrest.to_string(),
        Some(String::from("2026-12-09T12:00:00Z")),
    ) {
        Ok(ed) => ed,
        Err(err) => panic!("parse_postgrest_stories_json failed: {err}"),
    };
    assert_eq!(postgrest_ed.stories.len(), 1);
    assert_eq!(postgrest_ed.quarantined_row_count, 4);
    assert_eq!(postgrest_ed.edition_date, "2026-12-09");
    assert_eq!(
        postgrest_ed.stories[0].formatted_badge,
        "FDA Approval \u{00B7} Sarcoma"
    );
    assert!(postgrest_ed.stories[0].is_accelerated_approval);
    assert!(postgrest_ed.stories[0].has_correction_note);

    // Empty [] server response must never overwrite an existing valid offline cache.
    let empty_ed = match parse_postgrest_stories_json("[]", None) {
        Ok(ed) => ed,
        Err(err) => panic!("empty array parse failed: {err}"),
    };
    assert!(!should_overwrite_edition_cache(&empty_ed, true));
    assert!(should_overwrite_edition_cache(&empty_ed, false));
    assert!(should_overwrite_edition_cache(&postgrest_ed, true));

    // > 7 days staleness boundary (chairside_test.dart:1289).
    assert!(!is_edition_cache_stale(
        Some(String::from("2026-12-08T12:00:00Z")),
        "2026-12-15T12:00:00Z"
    ));
    assert!(is_edition_cache_stale(
        Some(String::from("2026-12-08T12:00:00Z")),
        "2026-12-15T12:01:00Z"
    ));

    // Hostname attribution parity (chairside_test.dart:1161).
    let host_expectations = [
        ("https://www.fda.gov/drugs/news", "U.S. FDA"),
        ("https://www.nejm.org/doi/full/10.1056/example", "NEJM"),
        (
            "https://www.thelancet.com/journals/lanonc/article",
            "The Lancet",
        ),
        (
            "https://jamanetwork.com/journals/jamaoncology/article",
            "JAMA Oncology",
        ),
        ("https://pubmed.ncbi.nlm.nih.gov/31838011/", "PubMed"),
        (
            "https://www.ema.europa.eu/en/medicines",
            "European Medicines Agency",
        ),
        (
            "https://www.gov.uk/government/organisations/mhra",
            "UK MHRA",
        ),
        (
            "https://www.canada.ca/en/health-canada.html",
            "Health Canada",
        ),
    ];
    for (url, expected) in host_expectations {
        for raw_name in [
            None,
            Some("   "),
            Some("Primary Source"),
            Some("primary source"),
        ] {
            assert_eq!(resolve_primary_source_name(raw_name, url), expected);
        }
    }
}

#[test]
fn v1_user_defaults_codecs_and_legacy_flutter_upgrade_migration_preserve_all_user_data() {
    let keys = persistence_keys();
    assert_eq!(
        keys.comfort_preferences_key,
        USER_DEFAULTS_COMFORT_PREFS_KEY
    );
    assert_eq!(keys.nodded_ids_key, USER_DEFAULTS_NODDED_IDS_KEY);
    assert_eq!(keys.saved_ids_key, USER_DEFAULTS_SAVED_IDS_KEY);
    assert_eq!(keys.saved_snapshots_key, USER_DEFAULTS_SAVED_SNAPSHOTS_KEY);
    assert_eq!(keys.visit_note_key, USER_DEFAULTS_VISIT_NOTE_KEY);
    assert_eq!(
        keys.offline_edition_cache_filename,
        OFFLINE_EDITION_CACHE_FILENAME
    );
    assert_eq!(ALL_DIAGNOSIS_TAGS_COUNT, 13);
    assert_eq!(all_diagnosis_tags().len(), 13);
    assert_eq!(all_reader_cancer_tags().len(), 13);
    assert_eq!(all_reader_cancer_tags()[0], ReaderCancerTag::Breast);
    assert_eq!(
        all_reader_cancer_tags()[12],
        ReaderCancerTag::SupportiveCare
    );
    assert!(is_canonical_diagnosis_tag("Breast"));
    assert!(!is_canonical_diagnosis_tag("Saved"));

    // Valid ComfortPreferences JSON round-trip.
    let prefs = ComfortPreferences {
        paper_mode: true,
        text_scale: 1.4,
        thumb_alignment: ThumbAlignment::Left,
        cancer_tag: String::from("Colorectal & GI"),
    };
    let encoded_prefs = encode_comfort_preferences(&prefs);
    assert_eq!(
        encoded_prefs,
        r#"{"paperMode":true,"textScale":1.4,"thumbAlignment":"left","cancerTag":"Colorectal & GI"}"#
    );
    assert_eq!(decode_comfort_preferences(Some(encoded_prefs)), prefs);

    // Corrupt field values recover safely (chairside_test.dart:356).
    let fallback = decode_comfort_preferences(Some(String::from(
        r#"{"paperMode":"bad","textScale":9.9,"cancerTag":"InvalidTag"}"#,
    )));
    assert!(!fallback.paper_mode);
    assert!((fallback.text_scale - 1.0).abs() < f64::EPSILON);
    assert_eq!(fallback.thumb_alignment, ThumbAlignment::Right);
    assert_eq!(fallback.cancer_tag, "All Cancer Advances");

    // Legacy pipe-delimited GI and Blood aliases migrate cleanly (chairside_test.dart:368).
    let migrated_gi = decode_comfort_preferences(Some(String::from("paper|1.2|left|GI")));
    assert!(migrated_gi.paper_mode);
    assert!((migrated_gi.text_scale - 1.2).abs() < f64::EPSILON);
    assert_eq!(migrated_gi.thumb_alignment, ThumbAlignment::Left);
    assert_eq!(migrated_gi.cancer_tag, "Colorectal & GI");
    assert_eq!(
        normalize_filter_tag(Some(String::from("Blood"))),
        "Blood & Marrow"
    );

    // Nodded/Saved ID sets & toggling.
    let ids = toggle_story_id_in_list(vec![String::from("s2"), String::from("s1")], "s3");
    assert_eq!(ids, vec!["s1", "s2", "s3"]);
    let ids_after_un_nod = toggle_story_id_in_list(ids.clone(), "s2");
    assert_eq!(ids_after_un_nod, vec!["s1", "s3"]);
    let encoded_ids = encode_story_id_list(ids_after_un_nod.clone());
    assert_eq!(decode_story_id_list(Some(encoded_ids)), ids_after_un_nod);

    // Saved snapshots wire compatibility with Flutter `Map<String, SavedStoryEntry>`.
    let sample = load_sample_stories();
    let flutter_snapshot_blob = serde_json::json!({
        sample[0].id.clone(): {
            "story": {
                "id": sample[0].id,
                "badge": sample[0].badge,
                "cancer_tag": "Breast",
                "headline": sample[0].headline,
                "why_it_matters": sample[0].why_it_matters,
                "layer_two_body": sample[0].layer_two_body,
                "study_context": sample[0].study_context,
                "primary_source_label": sample[0].primary_source_label,
                "primary_source_url": sample[0].primary_source_url,
                "nod_count": 0,
                "source_name": "U.S. FDA",
                "published_at": "2026-12-06T12:00:00.000Z",
                "source_published_at": "2025-01-17T00:00:00.000Z",
                "is_supportive_care": false
            },
            "question": "Ask Dr. Patel about corneal monitoring schedule.",
            "saved_at": "2026-12-06T14:00:00Z"
        },
        "corrupt-entry": {
            "story": { "id": "missing-fields" }
        }
    });

    let decoded_snapshots = decode_saved_snapshots_json(Some(flutter_snapshot_blob.to_string()));
    assert_eq!(decoded_snapshots.len(), 1);
    assert_eq!(decoded_snapshots[0].story.id, sample[0].id);
    assert_eq!(
        decoded_snapshots[0].question,
        "Ask Dr. Patel about corneal monitoring schedule."
    );
    let reencoded_snapshots = encode_saved_snapshots_json(&decoded_snapshots);
    assert_eq!(
        decode_saved_snapshots_json(Some(reencoded_snapshots)),
        decoded_snapshots
    );

    // Visit note key deletion on empty string.
    assert_eq!(encode_visit_note("   "), None);
    assert_eq!(
        encode_visit_note("  Bring current medication list  "),
        Some(String::from("Bring current medication list"))
    );
    assert_eq!(
        decode_visit_note(Some(String::from("  Bring current medication list  "))),
        "Bring current medication list"
    );

    // Full upgrade hydration from `flutter.`-prefixed NSUserDefaults keys.
    let hydrated = hydrate_local_reader_state(
        None,
        Some(String::from("paper|1.4|left|Blood")),
        Vec::new(),
        vec![sample[1].id.clone()],
        Vec::new(),
        vec![sample[0].id.clone()],
        None,
        Some(flutter_snapshot_blob.to_string()),
        None,
        Some(String::from("Bring lab results")),
    );
    assert!(hydrated.comfort_preferences.paper_mode);
    assert_eq!(hydrated.comfort_preferences.cancer_tag, "Blood & Marrow");
    assert_eq!(hydrated.nodded_ids, vec![sample[1].id.clone()]);
    assert_eq!(hydrated.saved_ids, vec![sample[0].id.clone()]);
    assert_eq!(hydrated.saved_snapshots.len(), 1);
    assert_eq!(hydrated.general_visit_note, "Bring lab results");
}

#[test]
fn session_cap_calm_batching_empty_states_and_offline_vs_online_retraction_reconciliation() {
    let mut stories = load_sample_stories();
    for idx in 7..=14 {
        stories.push(make_test_story(
            &format!("extra-{idx:02}"),
            "Breast",
            &format!("Breast cancer advance {idx}"),
        ));
    }
    assert_eq!(stories.len(), 14);

    // Default session enforces SESSION_CAP = 6 and flags next calm batch.
    let all_session = filter_feed_session(&stories, "All Cancer Advances", Vec::new(), &[], true);
    assert_eq!(all_session.visible_stories.len(), 6);
    assert_eq!(all_session.total_matching_stories, 14);
    assert_eq!(all_session.session_cap, 6);
    assert!(all_session.has_next_calm_batch);
    assert_eq!(all_session.next_batch_index, Some(1));
    assert!(!all_session.has_active_filter);
    assert_eq!(
        all_session
            .end_of_feed_card
            .as_ref()
            .map(|c| c.heading.as_str()),
        Some(CAUGHT_UP_MESSAGE)
    );
    assert_eq!(
        all_session
            .end_of_feed_card
            .as_ref()
            .map(|c| c.disclaimer.as_str()),
        Some(END_OF_FEED_DISCLAIMER)
    );

    // Calm batch 1 & batch 2 paginate cleanly without exceeding 6 per batch.
    let batch_1 = filter_feed_calm_batch(&stories, "All Cancer Advances", 1, Vec::new(), &[], true);
    assert_eq!(batch_1.visible_stories.len(), 6);
    assert_eq!(batch_1.batch_index, 1);
    assert_eq!(batch_1.next_batch_index, Some(2));

    let batch_2 = filter_feed_calm_batch(&stories, "All Cancer Advances", 2, Vec::new(), &[], true);
    assert_eq!(batch_2.visible_stories.len(), 2);
    assert!(!batch_2.has_next_calm_batch);
    assert_eq!(batch_2.next_batch_index, None);

    // Empty diagnosis filter vs server empty vs saved empty (chairside_test.dart:2001).
    let empty_melanoma = filter_feed_session(&stories, "Melanoma", Vec::new(), &[], true);
    assert!(empty_melanoma.visible_stories.is_empty());
    assert!(empty_melanoma.end_of_feed_card.is_none());
    assert_eq!(
        empty_melanoma.empty_state.as_ref().map(|e| e.kind),
        Some(EmptyFeedKind::DiagnosisEmpty)
    );
    assert_eq!(
        empty_melanoma
            .empty_state
            .as_ref()
            .map(|e| e.headline.as_str()),
        Some("No Melanoma stories in this edition yet")
    );

    let empty_server = filter_feed_session(&[], "All Cancer Advances", Vec::new(), &[], true);
    assert_eq!(
        empty_server.empty_state.as_ref().map(|e| e.kind),
        Some(EmptyFeedKind::ServerEmpty)
    );
    assert_eq!(
        empty_server
            .empty_state
            .as_ref()
            .map(|e| e.action_label.as_str()),
        Some("Refresh edition")
    );

    let empty_saved = filter_feed_session(&stories, "Saved", Vec::new(), &[], true);
    assert_eq!(
        empty_saved.empty_state.as_ref().map(|e| e.kind),
        Some(EmptyFeedKind::SavedEmpty)
    );

    // Save 7 stories + attach a custom question to story 0.
    let mut saved_ids = Vec::new();
    let mut snapshots: Vec<SavedStoryEntry> = Vec::new();
    for s in stories.iter().take(7) {
        let toggled = toggle_saved_story(
            &s.id,
            &stories,
            true,
            saved_ids,
            &snapshots,
            Some(String::from("2026-12-06T12:00:00Z")),
        );
        saved_ids = toggled.saved_ids;
        snapshots = toggled.saved_entries;
    }
    let with_q = set_saved_story_question(
        &stories[0],
        "Does this apply to my cancer type and stage?",
        &stories,
        true,
        saved_ids,
        &snapshots,
        Some(String::from("2026-12-06T12:00:00Z")),
    );
    saved_ids = with_q.saved_ids;
    snapshots = with_q.saved_entries;

    // Saved tab shows ALL 7 saved stories (never truncated to 6!) and uses Saved end-of-feed heading.
    let saved_view = filter_feed_session(&stories, "Saved", saved_ids.clone(), &snapshots, true);
    assert_eq!(saved_view.visible_stories.len(), 7);
    assert_eq!(saved_view.saved_count, 7);
    assert_eq!(
        saved_view.active_filter_strip_text.as_deref(),
        Some("Showing: Saved (7)")
    );
    assert_eq!(
        saved_view
            .end_of_feed_card
            .as_ref()
            .map(|c| c.heading.as_str()),
        Some(SAVED_END_OF_FEED_MESSAGE)
    );

    // Simulate story 0 missing from edition corpus:
    // 1) OFFLINE (`live_network_fetch_succeeded == false`): MUST NOT falsely mark story 0 retracted!
    let remaining_live: Vec<ReaderStory> = stories.iter().skip(1).cloned().collect();
    let offline_reconciled =
        reconcile_saved_stories(&remaining_live, false, saved_ids.clone(), &snapshots);
    assert!(offline_reconciled.inactive_saved_ids.is_empty());
    let offline_story_0 = offline_reconciled
        .saved_entries
        .iter()
        .find(|e| e.story.id == stories[0].id);
    assert!(offline_story_0.is_some_and(|e| !e.is_inactive && e.inactive_banner_text.is_none()));

    // 2) LIVE NETWORK FETCH (`live_network_fetch_succeeded == true`): MUST flag story 0 inactive
    //    with exact `inactiveSavedStoryBannerText` while keeping snapshot & custom question intact!
    let online_reconciled = reconcile_saved_stories(&remaining_live, true, saved_ids, &snapshots);
    assert_eq!(
        online_reconciled.inactive_saved_ids,
        vec![stories[0].id.clone()]
    );
    let online_story_0 = online_reconciled
        .saved_entries
        .iter()
        .find(|e| e.story.id == stories[0].id);
    assert!(online_story_0.is_some());
    if let Some(entry) = online_story_0 {
        assert!(entry.is_inactive);
        assert_eq!(
            entry.inactive_banner_text.as_deref(),
            Some(INACTIVE_SAVED_STORY_BANNER_TEXT)
        );
        assert_eq!(
            entry.question,
            "Does this apply to my cancer type and stage?"
        );
        assert_eq!(entry.story.headline, stories[0].headline);
    }

    // Freshness stamp parity (chairside_test.dart:2700 & 2725).
    let live_stamp = format_edition_freshness_stamp(
        "2026-12-06",
        &stories,
        None,
        None,
        false,
        false,
        "Breast",
        7,
    );
    assert_eq!(
        live_stamp.visible_text,
        "Edition: Dec 6, 2026 \u{00B7} Breast"
    );

    let offline_stamp = format_edition_freshness_stamp(
        "2026-12-06",
        &stories,
        Some(String::from("2026-12-06T15:00:00Z")),
        Some(String::from("2026-12-07T15:00:00Z")),
        true,
        false,
        "Breast",
        7,
    );
    assert_eq!(
        offline_stamp.visible_text,
        "Offline edition \u{00B7} saved Dec 6, 2026 \u{00B7} Breast"
    );
    assert!(!offline_stamp.is_stale_cache);
}

#[test]
fn clinical_glossary_matches_prioritized_story_terms_and_annotates_non_overlapping_spans() {
    let terms = all_clinical_glossary_terms();
    assert_eq!(terms.len(), 30);

    // Editorial hygiene on embedded clinical_terms.json (chairside_test.dart:2442).
    let lower_catalog = EMBEDDED_CLINICAL_TERMS_JSON.to_ascii_lowercase();
    for banned in [
        "breakthrough",
        "miracle",
        "cure",
        "cured",
        "cures",
        "game-changer",
        "revolutionary",
        "battle",
        "fight",
        "warrior",
        "fighter",
    ] {
        assert!(
            !lower_catalog.contains(banned),
            "clinical_terms.json contains banned word {banned}"
        );
    }
    assert!(!EMBEDDED_CLINICAL_TERMS_JSON.contains('!'));
    assert!(!EMBEDDED_CLINICAL_TERMS_JSON.contains('\u{2014}'));
    assert!(!EMBEDDED_CLINICAL_TERMS_JSON.contains('\u{2013}'));

    // Exact story priority ordering test from chairside_test.dart:2476-2505.
    let story_json = serde_json::json!({
        "edition_date": "2026-12-06",
        "stories": [{
            "id": "glossary-story-2",
            "badge": "Phase III Trial · Breast Cancer",
            "cancer_tag": "Breast",
            "headline": "RANDOMIZED trial evaluates ANTIBODY-DRUG CONJUGATE",
            "why_it_matters": "Median PROGRESSION-FREE SURVIVAL reached 8.2 months (HR 0.65).",
            "layer_two_body": "Patients were followed for OVERALL SURVIVAL and peripheral neuropathy.",
            "study_context": "Study context and limits: DOUBLE-BLIND trial (p = 0.001).",
            "primary_source_label": "Read study",
            "primary_source_url": "https://pubmed.ncbi.nlm.nih.gov/123456/"
        }]
    });
    let detailed_story = match parse_edition_cache_json(&story_json.to_string()) {
        Ok(mut ed) => ed.stories.remove(0),
        Err(err) => panic!("detailed story failed: {err}"),
    };

    let matched = match_story_clinical_terms(&detailed_story);
    assert!(matched.len() > 4);
    let top_5: Vec<&str> = matched.iter().take(5).map(|t| t.term.as_str()).collect();
    assert_eq!(
        top_5,
        vec![
            "Antibody-drug conjugate (ADC)",
            "Progression-free survival (PFS)",
            "Hazard ratio (HR)",
            "Overall survival (OS)",
            "Neuropathy",
        ]
    );
    assert!(matched.iter().any(|t| t.term == "Double-blind"));
    assert!(!matched.iter().any(|t| t.term == "Biosimilar"));

    let summary = summarize_story_clinical_glossary(&detailed_story);
    assert_eq!(
        summary.default_visible_limit,
        DEFAULT_VISIBLE_GLOSSARY_TERMS
    );
    assert!(summary.has_overflow);
    assert_eq!(
        summary.header_label,
        format!("Plain-English terms in this study ({})", matched.len())
    );
    assert_eq!(
        summary.show_all_button_label.as_deref(),
        Some(format!("Show all {} terms", matched.len()).as_str())
    );

    // Inline span annotation: word boundaries, case-insensitivity, plurals, longest-match, Unicode safety.
    let sample_text = "Dr. Götz · In a RANDOMIZED CONTROLLED TRIAL, immune checkpoint inhibitors improved PFS (HR 0.63; 95% CI 0.48-0.82; p < 0.0001), while Grade 3-4 peripheral neuropathies were rare (endorse broadcast pfizer).";
    let spans = annotate_clinical_terms(sample_text);

    // Lossless contiguous partition invariant.
    let reconstructed: String = spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(reconstructed, sample_text);
    for pair in spans.windows(2) {
        assert_eq!(pair[0].end_byte, pair[1].start_byte);
    }

    let matched_spans: Vec<(&str, &str)> = spans
        .iter()
        .filter(|s| s.is_clinical_term)
        .map(|s| (s.text.as_str(), s.matched_term.as_deref().unwrap_or("")))
        .collect();

    assert_eq!(
        matched_spans,
        vec![
            (
                "RANDOMIZED CONTROLLED TRIAL",
                "Randomized controlled trial (RCT)"
            ),
            (
                "immune checkpoint inhibitors",
                "Immune checkpoint inhibitor"
            ),
            ("PFS", "Progression-free survival (PFS)"),
            ("HR 0.63", "Hazard ratio (HR)"),
            ("95% CI", "Confidence interval (CI)"),
            ("p < 0.0001", "P-value"),
            ("Grade 3-4", "Grade 3-4 adverse event"),
            ("peripheral neuropathies", "Neuropathy"),
        ]
    );

    assert!(annotate_clinical_terms("").is_empty());
}

#[test]
fn visit_prep_clamps_280_grapheme_clusters_and_formats_plain_text_export_verbatim() {
    assert_eq!(MAX_CLINIC_QUESTION_GRAPHEMES, 280);
    let starters = clinic_starter_questions();
    assert_eq!(starters.len(), 3);

    let step1 = append_starter_clinic_question("", &starters[0]);
    assert_eq!(step1, starters[0]);
    let step2 = append_starter_clinic_question(&step1, &starters[2]);
    assert_eq!(step2, format!("{} {}", starters[0], starters[2]));

    // Multi-codepoint ZWJ family emoji + skin-tone clinician emoji + combining acute accent:
    // Each complex cluster counts as 1 extended grapheme cluster and must NEVER be sliced mid-cluster!
    let complex_unit = "👩🏽‍⚕️👨‍👩‍👧‍👦e\u{0301}🇺🇸"; // 4 extended grapheme clusters, 51 UTF-8 bytes
    assert_eq!(clinic_question_grapheme_count(complex_unit), 4);
    let repeated_300_graphemes = complex_unit.repeat(75); // 300 graphemes
    assert_eq!(clinic_question_grapheme_count(&repeated_300_graphemes), 300);

    let clamped = clamp_clinic_question(&repeated_300_graphemes);
    assert_eq!(
        UnicodeSegmentation::graphemes(clamped.as_str(), true).count(),
        280
    );
    assert!(clamped.ends_with("🇺🇸"));

    // Plain-text export including general question, per-story question, and inactive retraction banner
    // (ported from chairside_test.dart:2408-2419).
    let stories = load_sample_stories();
    let entry_inactive = SavedStoryEntry {
        story: stories[0].clone(),
        question: String::from("Ask Dr. Patel about corneal monitoring schedule."),
        saved_at: Some(String::from("2026-12-06T12:00:00Z")),
        is_inactive: true,
        inactive_banner_text: Some(String::from(INACTIVE_SAVED_STORY_BANNER_TEXT)),
    };
    let entry_active = SavedStoryEntry {
        story: stories[5].clone(),
        question: String::new(),
        saved_at: Some(String::from("2026-12-06T12:05:00Z")),
        is_inactive: false,
        inactive_banner_text: None,
    };

    let exported = format_visit_prep_export(
        &[entry_inactive, entry_active],
        "Bring list of current medications",
    );

    assert!(exported.starts_with(
        "Chairside - Clinic Visit Prep\nPrivate appointment notes (saved locally on device)\n"
    ));
    assert!(
        exported
            .contains("General question for my care team:\nBring list of current medications\n")
    );
    assert!(exported.contains(&format!("1. {}\n", stories[0].headline)));
    assert!(
        exported.contains("FDA Approval \u{00B7} Breast Cancer | Source: U.S. FDA (Jan 17, 2025)")
    );
    assert!(exported.contains(&format!(
        "Status note: {INACTIVE_SAVED_STORY_BANNER_TEXT}\n"
    )));
    assert!(exported.contains(
        "Question for my oncologist: Ask Dr. Patel about corneal monitoring schedule.\n"
    ));
    assert!(exported.contains(&format!(
        "Takeaway & numbers: {}\n",
        stories[0].why_it_matters
    )));
    assert!(exported.contains(&stories[0].study_context));
    assert!(exported.contains(&format!(
        "Primary source: {}\n",
        stories[0].primary_source_url
    )));
    assert!(exported.contains(&format!("2. {}\n", stories[5].headline)));
    assert!(exported.contains(MEDICAL_DISCLAIMER_VERBATIM));
    assert!(exported.ends_with(CLINICIAN_GUIDANCE));

    let copy = reader_copy_constants();
    assert_eq!(
        copy.published_stories_path_and_query,
        PUBLISHED_STORIES_FEED_PATH_AND_QUERY
    );
    assert_eq!(
        copy.inactive_saved_story_banner_text,
        INACTIVE_SAVED_STORY_BANNER_TEXT
    );
}
