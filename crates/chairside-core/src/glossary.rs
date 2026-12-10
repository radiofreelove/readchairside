//! Module 3 (`ClinicalGlossary`): 100% offline Plain-English Clinical Glossary with
//! `assets/clinical/clinical_terms.json` embedded at compile time, case-insensitive
//! word-boundary + plural + clinical-pattern matching, longest-match non-overlapping
//! span annotation (`annotate_clinical_terms`), and Layer 2 story glossary summarization.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::OnceLock;

use chairside_types::ClinicalTermsCatalog;
use serde::{Deserialize, Serialize};

use crate::feed_engine::ReaderStory;

/// Compile-time embedded clinical glossary JSON (`assets/clinical/clinical_terms.json`).
pub const EMBEDDED_CLINICAL_TERMS_JSON: &str =
    include_str!("../../../assets/clinical/clinical_terms.json");

/// Default initial visible term count in `PlainEnglishGlossaryDrawer` before `"Show all N terms"`.
pub const DEFAULT_VISIBLE_GLOSSARY_TERMS: u32 = 4;

/// Curated plain-English oncology term definition exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct GlossaryTerm {
    pub term: String,
    pub priority: u8,
    pub aliases: Vec<String>,
    pub patterns: Vec<String>,
    pub definition: String,
}

/// Contiguous non-overlapping UTF-8 text span produced by [`annotate_clinical_terms`].
///
/// Concatenating `span.text` across the returned vector always reconstructs the original
/// input string verbatim so SwiftUI never needs error-prone UTF-8 byte-to-`String.Index` slicing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct GlossaryTextSpan {
    pub text: String,
    pub start_byte: u32,
    pub end_byte: u32,
    pub is_clinical_term: bool,
    pub matched_term: Option<String>,
    pub definition: Option<String>,
    pub priority: Option<u8>,
}

/// Ready-to-render Layer 2 `PlainEnglishGlossaryDrawer` model for one [`ReaderStory`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct StoryGlossarySummary {
    pub story_id: String,
    pub header_label: String,
    pub total_matched: u32,
    pub default_visible_limit: u32,
    pub has_overflow: bool,
    pub show_all_button_label: Option<String>,
    pub show_fewer_button_label: String,
    pub terms: Vec<GlossaryTerm>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompiledClinicalPattern {
    /// Matches `\bhr\s*[=:]?\s*\d` extended through the full numeric value (e.g. `"HR 0.63"`).
    HrNumericValue,
    /// Matches `\b\d{2}%\s*ci\b` (e.g. `"95% CI"`, `"90% CI"`).
    TwoDigitPercentCi,
    /// Matches `\bp\s*[<>=]\s*0?\.\d` extended through the full decimal value (e.g. `"p < 0.0001"`).
    PValueComparison,
}

impl CompiledClinicalPattern {
    #[must_use]
    pub(crate) fn compile(pattern: &str) -> Option<Self> {
        match pattern.trim() {
            r"\bhr\s*[=:]?\s*\d" => Some(Self::HrNumericValue),
            r"\b\d{2}%\s*ci\b" => Some(Self::TwoDigitPercentCi),
            r"\bp\s*[<>=]\s*0?\.\d" => Some(Self::PValueComparison),
            _ => None,
        }
    }

    fn find_matches(self, text: &str, out: &mut Vec<(usize, usize)>) {
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            if !text.is_char_boundary(i) {
                i += 1;
                continue;
            }
            if is_word_start(text, i)
                && let Some(end) = self.match_at(text, bytes, i)
            {
                out.push((i, end));
                i = end;
                continue;
            }
            i += 1;
        }
    }

    fn match_at(self, text: &str, bytes: &[u8], start: usize) -> Option<usize> {
        match self {
            Self::HrNumericValue => {
                let prefix = bytes.get(start..start + 2)?;
                if !prefix.eq_ignore_ascii_case(b"hr") || !is_word_end(text, start + 2) {
                    return None;
                }
                let mut idx = skip_ascii_inline_ws(bytes, start + 2);
                if matches!(bytes.get(idx), Some(b'=' | b':')) {
                    idx = skip_ascii_inline_ws(bytes, idx + 1);
                }
                let end = consume_decimal_number(bytes, idx, false)?;
                if is_word_end(text, end) {
                    Some(end)
                } else {
                    None
                }
            }
            Self::TwoDigitPercentCi => {
                let d0 = *bytes.get(start)?;
                let d1 = *bytes.get(start + 1)?;
                let pct = *bytes.get(start + 2)?;
                if !d0.is_ascii_digit() || !d1.is_ascii_digit() || pct != b'%' {
                    return None;
                }
                let idx = skip_ascii_inline_ws(bytes, start + 3);
                let ci = bytes.get(idx..idx + 2)?;
                if !ci.eq_ignore_ascii_case(b"ci") {
                    return None;
                }
                let end = idx + 2;
                if is_word_end(text, end) {
                    Some(end)
                } else {
                    None
                }
            }
            Self::PValueComparison => {
                let p = *bytes.get(start)?;
                if (p != b'p' && p != b'P') || !is_word_end(text, start + 1) {
                    return None;
                }
                let mut idx = skip_ascii_inline_ws(bytes, start + 1);
                let op = *bytes.get(idx)?;
                if !matches!(op, b'<' | b'>' | b'=') {
                    return None;
                }
                idx += 1;
                if matches!(op, b'<' | b'>') && bytes.get(idx) == Some(&b'=') {
                    idx += 1;
                }
                idx = skip_ascii_inline_ws(bytes, idx);
                if bytes.get(idx) == Some(&b'0') {
                    idx += 1;
                }
                if bytes.get(idx) != Some(&b'.') {
                    return None;
                }
                idx += 1;
                let digits_start = idx;
                while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                    idx += 1;
                }
                if idx == digits_start || !is_word_end(text, idx) {
                    return None;
                }
                Some(idx)
            }
        }
    }
}

fn skip_ascii_inline_ws(bytes: &[u8], mut idx: usize) -> usize {
    while matches!(bytes.get(idx), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        idx += 1;
    }
    idx
}

fn consume_decimal_number(bytes: &[u8], start: usize, allow_leading_dot: bool) -> Option<usize> {
    let mut idx = start;
    if bytes.get(idx).is_some_and(u8::is_ascii_digit) {
        while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
            idx += 1;
        }
        if bytes.get(idx) == Some(&b'.') && bytes.get(idx + 1).is_some_and(u8::is_ascii_digit) {
            idx += 1;
            while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                idx += 1;
            }
        }
        Some(idx)
    } else if allow_leading_dot
        && bytes.get(idx) == Some(&b'.')
        && bytes.get(idx + 1).is_some_and(u8::is_ascii_digit)
    {
        idx += 1;
        while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
            idx += 1;
        }
        Some(idx)
    } else {
        None
    }
}

fn is_word_start(text: &str, byte_idx: usize) -> bool {
    if byte_idx == 0 {
        return true;
    }
    text.get(..byte_idx)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(|ch| !ch.is_alphanumeric())
}

fn is_word_end(text: &str, byte_idx: usize) -> bool {
    if byte_idx >= text.len() {
        return true;
    }
    text.get(byte_idx..)
        .and_then(|suffix| suffix.chars().next())
        .is_none_or(|ch| !ch.is_alphanumeric())
}

fn is_ascii_vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')
}

fn expand_alias_with_plurals(alias: &str) -> Vec<String> {
    let lower = alias.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return Vec::new();
    }
    let mut forms = vec![lower.clone()];

    let last_token = lower.rsplit([' ', '-']).next().unwrap_or(lower.as_str());

    if last_token.len() >= 4
        && last_token.bytes().all(|b| b.is_ascii_lowercase())
        && !last_token.ends_with('s')
    {
        let bytes = lower.as_bytes();
        if lower.ends_with('y')
            && bytes.len() >= 2
            && !is_ascii_vowel(bytes[bytes.len() - 2])
            && let Some(stem) = lower.strip_suffix('y')
        {
            forms.push(format!("{stem}ies"));
        } else {
            forms.push(format!("{lower}s"));
        }
    }

    forms
}

struct CompiledGlossaryEntry {
    term: GlossaryTerm,
    alias_forms_lower: Vec<String>,
    compiled_patterns: Vec<CompiledClinicalPattern>,
}

impl CompiledGlossaryEntry {
    fn collect_matches(&self, text: &str, out: &mut Vec<(usize, usize)>) {
        if text.is_empty() {
            return;
        }
        let text_bytes = text.as_bytes();
        let text_len = text_bytes.len();

        for alias in &self.alias_forms_lower {
            let alias_bytes = alias.as_bytes();
            let alias_len = alias_bytes.len();
            if alias_len == 0 || alias_len > text_len {
                continue;
            }
            let first_b = alias_bytes[0];
            let first_upper = first_b.to_ascii_uppercase();
            let max_start = text_len - alias_len;
            let mut pos = 0;

            while pos <= max_start {
                let b = text_bytes[pos];
                if (b == first_b || b == first_upper)
                    && text.is_char_boundary(pos)
                    && text.is_char_boundary(pos + alias_len)
                    && is_word_start(text, pos)
                    && is_word_end(text, pos + alias_len)
                    && text_bytes
                        .get(pos..pos + alias_len)
                        .is_some_and(|slice| slice.eq_ignore_ascii_case(alias_bytes))
                {
                    out.push((pos, pos + alias_len));
                    pos += alias_len;
                    continue;
                }
                pos += 1;
            }
        }

        for pat in &self.compiled_patterns {
            pat.find_matches(text, out);
        }
    }

    fn first_match_index(&self, text: &str) -> Option<usize> {
        let mut matches = Vec::new();
        self.collect_matches(text, &mut matches);
        matches.into_iter().map(|(start, _)| start).min()
    }
}

struct CompiledGlossary {
    entries: Vec<CompiledGlossaryEntry>,
}

static COMPILED_GLOSSARY: OnceLock<CompiledGlossary> = OnceLock::new();

fn compiled_glossary() -> &'static CompiledGlossary {
    COMPILED_GLOSSARY.get_or_init(|| {
        let parsed = serde_json::from_str::<ClinicalTermsCatalog>(EMBEDDED_CLINICAL_TERMS_JSON);
        let Ok(catalog) = parsed else {
            return CompiledGlossary {
                entries: Vec::new(),
            };
        };

        let mut seen_terms = BTreeSet::new();
        let mut entries = Vec::with_capacity(catalog.terms.len());

        for item in catalog.terms {
            let trimmed_term = item.term.trim();
            let trimmed_def = item.definition.trim();
            if trimmed_term.is_empty() || trimmed_def.is_empty() {
                continue;
            }
            if !seen_terms.insert(trimmed_term.to_ascii_lowercase()) {
                continue;
            }

            let priority = item.priority.clamp(1, 99);
            let aliases: Vec<String> = item
                .aliases
                .into_iter()
                .map(|a| String::from(a.trim()))
                .filter(|a| !a.is_empty())
                .collect();
            let patterns: Vec<String> = item
                .patterns
                .into_iter()
                .map(|p| String::from(p.trim()))
                .filter(|p| !p.is_empty())
                .collect();

            let mut alias_set = BTreeSet::new();
            for alias in &aliases {
                for expanded in expand_alias_with_plurals(alias) {
                    alias_set.insert(expanded);
                }
            }
            // Sort longer alias forms first within each entry.
            let mut alias_forms_lower: Vec<String> = alias_set.into_iter().collect();
            alias_forms_lower.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

            let compiled_patterns: Vec<CompiledClinicalPattern> = patterns
                .iter()
                .filter_map(|p| CompiledClinicalPattern::compile(p))
                .collect();

            entries.push(CompiledGlossaryEntry {
                term: GlossaryTerm {
                    term: String::from(trimmed_term),
                    priority,
                    aliases,
                    patterns,
                    definition: String::from(trimmed_def),
                },
                alias_forms_lower,
                compiled_patterns,
            });
        }

        CompiledGlossary { entries }
    })
}

/// Returns all 30 compile-time embedded clinical glossary terms (`assets/clinical/clinical_terms.json`).
#[uniffi::export]
#[must_use]
pub fn all_clinical_glossary_terms() -> Vec<GlossaryTerm> {
    compiled_glossary()
        .entries
        .iter()
        .map(|e| e.term.clone())
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct CandidateSpan {
    start: usize,
    end: usize,
    entry_idx: usize,
    priority: u8,
}

impl CandidateSpan {
    const fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// Partitions `text` into contiguous, non-overlapping [`GlossaryTextSpan`] segments using
/// case-insensitive, word-boundary, plural-aware, longest-match clinical term resolution.
#[uniffi::export]
#[must_use]
pub fn annotate_clinical_terms(text: &str) -> Vec<GlossaryTextSpan> {
    if text.is_empty() {
        return Vec::new();
    }

    let glossary = compiled_glossary();
    let mut candidates = Vec::new();
    let mut raw_spans = Vec::new();

    for (entry_idx, entry) in glossary.entries.iter().enumerate() {
        raw_spans.clear();
        entry.collect_matches(text, &mut raw_spans);
        for &(start, end) in &raw_spans {
            if start < end {
                candidates.push(CandidateSpan {
                    start,
                    end,
                    entry_idx,
                    priority: entry.term.priority,
                });
            }
        }
    }

    if candidates.is_empty() {
        return vec![GlossaryTextSpan {
            text: String::from(text),
            start_byte: 0,
            end_byte: u32::try_from(text.len()).unwrap_or(u32::MAX),
            is_clinical_term: false,
            matched_term: None,
            definition: None,
            priority: None,
        }];
    }

    // Longest-match first, tie-breaking by earliest start byte, then highest priority (1 before 2), then catalog order.
    candidates.sort_by(|a, b| {
        b.len()
            .cmp(&a.len())
            .then_with(|| a.start.cmp(&b.start))
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| a.entry_idx.cmp(&b.entry_idx))
    });

    let mut chosen: Vec<CandidateSpan> = Vec::new();
    for cand in candidates {
        if !chosen.iter().any(|existing| cand.overlaps(*existing)) {
            chosen.push(cand);
        }
    }

    chosen.sort_by_key(|c| c.start);

    let mut output = Vec::with_capacity(chosen.len() * 2 + 1);
    let mut cursor = 0;

    for span in chosen {
        if cursor < span.start
            && let Some(plain_slice) = text.get(cursor..span.start)
        {
            output.push(GlossaryTextSpan {
                text: String::from(plain_slice),
                start_byte: u32::try_from(cursor).unwrap_or(u32::MAX),
                end_byte: u32::try_from(span.start).unwrap_or(u32::MAX),
                is_clinical_term: false,
                matched_term: None,
                definition: None,
                priority: None,
            });
        }

        if let (Some(matched_slice), Some(entry)) = (
            text.get(span.start..span.end),
            glossary.entries.get(span.entry_idx),
        ) {
            output.push(GlossaryTextSpan {
                text: String::from(matched_slice),
                start_byte: u32::try_from(span.start).unwrap_or(u32::MAX),
                end_byte: u32::try_from(span.end).unwrap_or(u32::MAX),
                is_clinical_term: true,
                matched_term: Some(entry.term.term.clone()),
                definition: Some(entry.term.definition.clone()),
                priority: Some(entry.term.priority),
            });
        }

        cursor = span.end;
    }

    if cursor < text.len()
        && let Some(trailing) = text.get(cursor..)
    {
        output.push(GlossaryTextSpan {
            text: String::from(trailing),
            start_byte: u32::try_from(cursor).unwrap_or(u32::MAX),
            end_byte: u32::try_from(text.len()).unwrap_or(u32::MAX),
            is_clinical_term: false,
            matched_term: None,
            definition: None,
            priority: None,
        });
    }

    output
}

/// Matches curated glossary terms across a single [`ReaderStory`]'s headline, Layer 1 takeaway,
/// Layer 2 body, and study context, sorted by `priority` ascending (specific oncology terms first)
/// then by earliest appearance (`ClinicalGlossary.matchStory` in `chairside/app`).
#[uniffi::export]
#[must_use]
pub fn match_story_clinical_terms(story: &ReaderStory) -> Vec<GlossaryTerm> {
    let glossary = compiled_glossary();
    if glossary.entries.is_empty() {
        return Vec::new();
    }

    let corpus = format!(
        "{}\n{}\n{}\n{}",
        story.headline, story.why_it_matters, story.layer_two_body, story.study_context
    );

    let mut matched: Vec<(&GlossaryTerm, usize)> = Vec::new();
    for entry in &glossary.entries {
        if let Some(first_idx) = entry.first_match_index(&corpus) {
            matched.push((&entry.term, first_idx));
        }
    }

    matched.sort_by(|(term_a, idx_a), (term_b, idx_b)| -> Ordering {
        term_a
            .priority
            .cmp(&term_b.priority)
            .then_with(|| idx_a.cmp(idx_b))
    });

    matched.into_iter().map(|(term, _)| term.clone()).collect()
}

/// Builds the complete `PlainEnglishGlossaryDrawer` presentation model (top 4 visible limit +
/// `"Show all N terms"` overflow copy) for Layer 2 of a story card.
#[uniffi::export]
#[must_use]
pub fn summarize_story_clinical_glossary(story: &ReaderStory) -> StoryGlossarySummary {
    let terms = match_story_clinical_terms(story);
    let total_matched = u32::try_from(terms.len()).unwrap_or(u32::MAX);
    let has_overflow = total_matched > DEFAULT_VISIBLE_GLOSSARY_TERMS;
    let show_all_button_label = if has_overflow {
        Some(format!("Show all {total_matched} terms"))
    } else {
        None
    };

    StoryGlossarySummary {
        story_id: story.id.clone(),
        header_label: format!("Plain-English terms in this study ({total_matched})"),
        total_matched,
        default_visible_limit: DEFAULT_VISIBLE_GLOSSARY_TERMS,
        has_overflow,
        show_all_button_label,
        show_fewer_button_label: String::from("Show fewer terms"),
        terms,
    }
}
