//! Module 4 (`VisitPrep`): `280` Unicode extended-grapheme-cluster clamping for private
//! clinic appointment questions (`InlineClinicQuestionEditor`) and verbatim plain-text
//! care-team visit list export (`ClinicVisitFormatter.formatVisitList`).

use unicode_segmentation::UnicodeSegmentation;

use crate::feed_engine::{
    CLINICIAN_GUIDANCE, INACTIVE_SAVED_STORY_BANNER_TEXT, MEDICAL_DISCLAIMER_VERBATIM,
    SavedStoryEntry,
};

/// Maximum length of a private clinic question or general visit note in Unicode UAX #29 extended grapheme clusters.
pub const MAX_CLINIC_QUESTION_GRAPHEMES: usize = 280;

/// Default subject line used when sharing or printing the Clinic Visit Prep plain-text export.
pub const VISIT_PREP_SHARE_SUBJECT: &str = "Chairside Clinic Visit Prep";

const STARTER_CLINIC_QUESTIONS: [&str; 3] = [
    "Does this apply to my cancer type and stage?",
    "How do these side effects compare with my current plan?",
    "Is a related clinical trial open at our center?",
];

/// Trims leading/trailing whitespace and clamps strictly to `280` Unicode UAX #29 extended
/// grapheme clusters (`unicode_segmentation::UnicodeSegmentation::graphemes(trimmed, true).take(280)`),
/// never slicing mid-emoji, mid-ZWJ-sequence, or mid-combining-mark.
#[uniffi::export]
#[must_use]
pub fn clamp_clinic_question(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut graphemes = UnicodeSegmentation::graphemes(trimmed, true);
    let clamped: String = graphemes
        .by_ref()
        .take(MAX_CLINIC_QUESTION_GRAPHEMES)
        .collect();
    if graphemes.next().is_none() {
        String::from(trimmed)
    } else {
        String::from(clamped.trim_end())
    }
}

/// Counts Unicode UAX #29 extended grapheme clusters in `input` so SwiftUI's live `N/280`
/// counter matches [`clamp_clinic_question`] identically.
#[uniffi::export]
#[must_use]
pub fn clinic_question_grapheme_count(input: &str) -> u32 {
    let count = UnicodeSegmentation::graphemes(input, true).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Returns the 3 accessible 1-tap starter questions displayed in `InlineClinicQuestionEditor`.
#[uniffi::export]
#[must_use]
pub fn clinic_starter_questions() -> Vec<String> {
    STARTER_CLINIC_QUESTIONS
        .into_iter()
        .map(String::from)
        .collect()
}

/// Appends a starter question chip onto the reader's current draft (separated by a single space
/// when non-empty) and clamps to `280` extended grapheme clusters (`_applyStarterQuestion`).
#[uniffi::export]
#[must_use]
pub fn append_starter_clinic_question(current_draft: &str, starter_question: &str) -> String {
    let current = current_draft.trim();
    let suggestion = starter_question.trim();
    if suggestion.is_empty() {
        return clamp_clinic_question(current);
    }
    if current.is_empty() {
        clamp_clinic_question(suggestion)
    } else {
        let combined = format!("{current} {suggestion}");
        clamp_clinic_question(&combined)
    }
}

/// Produces the exact plain-text Clinic Visit Prep summary (`ClinicVisitFormatter.formatVisitList`
/// in `chairside/app`), including the general care-team question, each saved story's headline,
/// badge/source/date citation, explicit retraction/inactive status warning banner when
/// `entry.is_inactive == true`, per-story oncologist question, Layer 1 numbers, study context,
/// `https://` primary source URL, and verbatim medical disclaimers.
#[uniffi::export]
#[must_use]
pub fn format_visit_prep_export(
    saved_entries: &[SavedStoryEntry],
    general_visit_note: &str,
) -> String {
    let mut out = String::with_capacity(512 + saved_entries.len() * 512);
    out.push_str("Chairside - Clinic Visit Prep\n");
    out.push_str("Private appointment notes (saved locally on device)\n");

    let trimmed_general = clamp_clinic_question(general_visit_note);
    if !trimmed_general.is_empty() {
        out.push('\n');
        out.push_str("General question for my care team:\n");
        out.push_str(&trimmed_general);
        out.push('\n');
    }

    for (idx, entry) in saved_entries.iter().enumerate() {
        let story = &entry.story;
        let question = clamp_clinic_question(&entry.question);

        out.push('\n');
        out.push_str("----------------------------------------\n");
        out.push_str(&format!("{}. {}\n", idx + 1, story.headline));

        if let Some(date_label) = story.formatted_date.as_deref() {
            out.push_str(&format!(
                "{} | Source: {} ({date_label})\n",
                story.formatted_badge, story.resolved_source_name
            ));
        } else {
            out.push_str(&format!(
                "{} | Source: {}\n",
                story.formatted_badge, story.resolved_source_name
            ));
        }

        if entry.is_inactive {
            let banner = entry
                .inactive_banner_text
                .as_deref()
                .filter(|b| !b.trim().is_empty())
                .unwrap_or(INACTIVE_SAVED_STORY_BANNER_TEXT);
            out.push_str(&format!("Status note: {banner}\n"));
        }

        if !question.is_empty() {
            out.push_str(&format!("Question for my oncologist: {question}\n"));
        }

        out.push_str(&format!("Takeaway & numbers: {}\n", story.why_it_matters));
        out.push_str(&story.study_context);
        out.push('\n');
        out.push_str(&format!("Primary source: {}\n", story.primary_source_url));
    }

    out.push('\n');
    out.push_str("----------------------------------------\n");
    out.push_str(MEDICAL_DISCLAIMER_VERBATIM);
    out.push('\n');
    out.push_str(CLINICIAN_GUIDANCE);

    out
}
