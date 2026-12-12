//! Shared clinical integrity verification clients (`_shared/crossref.ts`,
//! `_shared/clinical_trials.ts`, Europe PMC Annotations PMID-to-NCT lookup,
//! and public-domain ClinicalTrials.gov v2 `resultsSection` summary builder).

use std::collections::{BTreeMap, BTreeSet};

use chairside_validator::count_substantive_words;
use serde::Deserialize;
use serde_json::Value;

use crate::dedupe::{
    extract_all_nct_ids, is_permissive_open_access_license, strip_non_primary_sections,
};
use crate::http::{
    CHAIRSIDE_USER_AGENT, HttpRequest, HttpTransport, POLITE_POOL_MAILTO, SafeFetchOptions,
    safe_fetch,
};
use crate::regex_util::{CompiledRegex, define_regex, re_find_all, re_is_match, re_replace_all};
use crate::supabase::encode_uri_component;

define_regex!(
    COMPROMISED_UPDATE_TYPE_RE,
    r"(?i)retract|withdraw|expression.?of.?concern|removal"
);
define_regex!(
    BENIGN_NO_SAFETY_CONCERNS_RE,
    r"(?i)(?-u:\b)(?:no|without)\s+(?:new\s+)?safety\s+(?:concerns?|issues?|signals?)(?-u:\b)"
);
define_regex!(
    ADVERSE_OR_ABANDONED_WHY_STOPPED_RE,
    r"(?i)(?-u:\b)(?:lack\s+of\s+efficacy|no\s+efficacy|insufficient\s+efficacy|poor\s+efficacy|futility|futile|did\s+not\s+meet|failed\s+to\s+meet|unlikely\s+to\s+(?:meet|demonstrate|show)|inferior(?:ity)?|safety|toxicit(?:y|ies)|adverse|harm|clinical\s+hold|fda\s+hold|regulatory\s+hold|accrual|enrollment|enrolment|recruitment|funding|financial|business\s+decision|strategic\s+decision|sponsor\s+decision|discontinued\s+development|commercial|administrative|supply|shortage)(?-u:\b)"
);
define_regex!(
    POSITIVE_EFFICACY_WHY_STOPPED_RE,
    r"(?i)(?-u:\b)(?:overwhelming\s+(?:positive\s+)?(?:efficacy|benefit)|superior\s+efficacy|superiority\s+(?:boundary|achieved|demonstrated|met|established|crossed)|positive\s+(?:efficacy|interim\s+(?:analysis|results?))|met\s+(?:its\s+|the\s+)?primary\s+(?:efficacy\s+)?endpoint|primary\s+endpoint\s+(?:was\s+)?met|efficacy\s+(?:boundary|criterion|criteria|threshold|endpoint)\s+(?:was\s+)?(?:crossed|met|reached|exceeded)|stopped\s+early\s+(?:for|due\s+to)\s+(?:positive\s+|overwhelming\s+|superior\s+)?(?:efficacy|benefit)|(?:dsmb|idmc|dmc)\s+recommended\s+(?:early\s+)?(?:stopping|termination|closure)\s+(?:for|due\s+to)\s+(?:positive\s+|overwhelming\s+|superior\s+)?(?:efficacy|benefit|superiority))(?-u:\b)"
);
define_regex!(
    ALLOWED_EPMC_ANNOTATION_SECTION_RE,
    r"(?i)^(?:title|abstract|trial\s*registration|clinical\s*trial\s*registration|registry|metadata|article\s*metadata)$"
);
define_regex!(
    REGISTRATION_LINE_RE,
    r"(?im)^\s*(?:Trial\s+Registration|ClinicalTrials\.gov(?:\s+Identifier)?|Registry)\s*:\s*([^\r\n]+)"
);

/// Returns all static regexes declared in `integrity.rs` for compile-time unit test verification.
#[doc(hidden)]
#[must_use]
pub fn all_integrity_regexes() -> Vec<&'static CompiledRegex> {
    vec![
        &COMPROMISED_UPDATE_TYPE_RE,
        &BENIGN_NO_SAFETY_CONCERNS_RE,
        &ADVERSE_OR_ABANDONED_WHY_STOPPED_RE,
        &POSITIVE_EFFICACY_WHY_STOPPED_RE,
        &ALLOWED_EPMC_ANNOTATION_SECTION_RE,
        &REGISTRATION_LINE_RE,
    ]
}

/// Generic integrity verification verdict returned by Crossref and ClinicalTrials.gov checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrityCheckResult {
    pub compromised: bool,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CrossrefWorkEnvelope {
    #[serde(default)]
    message: Option<CrossrefWorkMessage>,
}

#[derive(Debug, Deserialize)]
struct CrossrefWorkMessage {
    #[serde(rename = "updated-by", default)]
    updated_by: Vec<CrossrefUpdateItem>,
    #[serde(rename = "update-to", default)]
    update_to: Vec<CrossrefUpdateItem>,
    #[serde(default)]
    relation: Option<CrossrefRelations>,
}

#[derive(Debug, Deserialize)]
struct CrossrefUpdateItem {
    #[serde(rename = "type", default)]
    update_type: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(rename = "DOI", default)]
    doi: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CrossrefRelations {
    #[serde(rename = "is-retracted-by", default)]
    is_retracted_by: Vec<CrossrefRetractionRelation>,
}

#[derive(Debug, Deserialize)]
struct CrossrefRetractionRelation {
    #[serde(default)]
    id: Option<String>,
}

/// Checks Crossref / Retraction Watch metadata (`updated-by`, `update-to`, `relation.is-retracted-by`)
/// via Crossref's polite pool (`mailto=editorial@readchairside.com`).
pub async fn check_crossref_integrity(
    transport: &dyn HttpTransport,
    doi: &str,
) -> IntegrityCheckResult {
    let clean_doi = doi.trim();
    if clean_doi.is_empty() {
        return IntegrityCheckResult::default();
    }

    let url = format!(
        "https://api.crossref.org/works/{}?mailto={}",
        encode_uri_component(clean_doi),
        encode_uri_component(POLITE_POOL_MAILTO)
    );
    let req = HttpRequest::get(url)
        .with_header("Accept", "application/json")
        .with_header("User-Agent", CHAIRSIDE_USER_AGENT);

    let res = match safe_fetch(transport, req, SafeFetchOptions::default()).await {
        Ok(r) => r,
        Err(err) => {
            return IntegrityCheckResult {
                compromised: false,
                reasons: Vec::new(),
                warnings: vec![format!("crossref_lookup_failed:{err}")],
            };
        }
    };

    if res.status == 404 {
        return IntegrityCheckResult {
            compromised: false,
            reasons: Vec::new(),
            warnings: vec![format!("crossref_doi_not_found:{clean_doi}")],
        };
    }
    if !res.is_success() {
        return IntegrityCheckResult {
            compromised: false,
            reasons: Vec::new(),
            warnings: vec![format!("crossref_http_{}:{clean_doi}", res.status)],
        };
    }

    let parsed: CrossrefWorkEnvelope = match serde_json::from_str(&res.body) {
        Ok(p) => p,
        Err(err) => {
            return IntegrityCheckResult {
                compromised: false,
                reasons: Vec::new(),
                warnings: vec![format!("crossref_lookup_failed:{err}")],
            };
        }
    };

    let mut reasons = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(msg) = parsed.message {
        for item in msg.updated_by.iter().chain(msg.update_to.iter()) {
            let combined = format!(
                "{} {}",
                item.update_type.as_deref().unwrap_or(""),
                item.label.as_deref().unwrap_or("")
            );
            if re_is_match(&COMPROMISED_UPDATE_TYPE_RE, combined.trim()) {
                let kind_slug = item
                    .update_type
                    .as_deref()
                    .unwrap_or("compromised")
                    .to_ascii_lowercase()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("_");
                let target_doi = item.doi.as_deref().unwrap_or(clean_doi);
                let reason = format!("crossref_{kind_slug}:{target_doi}");
                if seen.insert(reason.clone()) {
                    reasons.push(reason);
                }
            }
        }

        if let Some(rel) = msg.relation {
            for r in rel.is_retracted_by {
                let target = r.id.as_deref().unwrap_or(clean_doi);
                let reason = format!("crossref_retraction_relation:{target}");
                if seen.insert(reason.clone()) {
                    reasons.push(reason);
                }
            }
        }
    }

    IntegrityCheckResult {
        compromised: !reasons.is_empty(),
        reasons,
        warnings: Vec::new(),
    }
}

/// Evaluates whether a `TERMINATED` ClinicalTrials.gov `whyStopped` note reflects a DSMB / IDMC
/// early stop for overwhelming positive efficacy (`true`) vs adverse safety, futility, accrual,
/// funding, or sponsor termination (`false`).
#[must_use]
pub fn is_positive_efficacy_termination(why_stopped: Option<&str>) -> bool {
    let Some(raw) = why_stopped else {
        return false;
    };
    if raw.trim().is_empty() {
        return false;
    }
    let cleaned = re_replace_all(&BENIGN_NO_SAFETY_CONCERNS_RE, raw, " ");
    if re_is_match(&ADVERSE_OR_ABANDONED_WHY_STOPPED_RE, &cleaned) {
        return false;
    }
    re_is_match(&POSITIVE_EFFICACY_WHY_STOPPED_RE, &cleaned)
}

/// Sanitizes Unicode dashes/quotes and exclamation marks into clean ASCII prose
/// (`vet-candidates/index.ts` `sanitizeAsciiProse`).
#[must_use]
pub fn sanitize_ascii_prose(text: &str) -> String {
    let mut mapped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{2018}' | '\u{2019}' => mapped.push('\''),
            '\u{201C}' | '\u{201D}' => mapped.push('"'),
            '\u{2013}' | '\u{2014}' => mapped.push('-'),
            '!' => mapped.push('.'),
            _ => mapped.push(ch),
        }
    }
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    input.chars().take(max_chars).collect()
}

/// ClinicalTrials.gov v2 study JSON payload subset used for integrity checks, `resultsSection`
/// ingestion, and free-tier public-domain grounding summaries.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalTrialsStudyPayload {
    #[serde(default)]
    pub has_results: Option<bool>,
    #[serde(default)]
    pub protocol_section: Option<CtProtocolSection>,
    #[serde(default)]
    pub results_section: Option<CtResultsSection>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtProtocolSection {
    #[serde(default)]
    pub identification_module: Option<CtIdentificationModule>,
    #[serde(default)]
    pub status_module: Option<CtStatusModule>,
    #[serde(default)]
    pub description_module: Option<CtDescriptionModule>,
    #[serde(default)]
    pub conditions_module: Option<CtConditionsModule>,
    #[serde(default)]
    pub design_module: Option<CtDesignModule>,
    #[serde(default)]
    pub arms_interventions_module: Option<CtArmsInterventionsModule>,
    #[serde(default)]
    pub outcomes_module: Option<CtOutcomesModule>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtIdentificationModule {
    #[serde(default)]
    pub nct_id: Option<String>,
    #[serde(default)]
    pub brief_title: Option<String>,
    #[serde(default)]
    pub official_title: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtDateStruct {
    #[serde(default)]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtStatusModule {
    #[serde(default)]
    pub overall_status: Option<String>,
    #[serde(default)]
    pub why_stopped: Option<String>,
    #[serde(default)]
    pub results_first_post_date_struct: Option<CtDateStruct>,
    #[serde(default)]
    pub last_update_post_date_struct: Option<CtDateStruct>,
    #[serde(default)]
    pub completion_date_struct: Option<CtDateStruct>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtDescriptionModule {
    #[serde(default)]
    pub brief_summary: Option<String>,
    #[serde(default)]
    pub detailed_description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtConditionsModule {
    #[serde(default)]
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtEnrollmentInfo {
    #[serde(default)]
    pub count: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtDesignModule {
    #[serde(default)]
    pub study_type: Option<String>,
    #[serde(default)]
    pub phases: Vec<String>,
    #[serde(default)]
    pub enrollment_info: Option<CtEnrollmentInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtIntervention {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtArmsInterventionsModule {
    #[serde(default)]
    pub interventions: Vec<CtIntervention>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtPrimaryOutcome {
    #[serde(default)]
    pub measure: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub time_frame: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomesModule {
    #[serde(default)]
    pub primary_outcomes: Vec<CtPrimaryOutcome>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtResultsSection {
    #[serde(default)]
    pub participant_flow_module: Option<CtParticipantFlowModule>,
    #[serde(default)]
    pub outcome_measures_module: Option<CtOutcomeMeasuresModule>,
    #[serde(default)]
    pub adverse_events_module: Option<CtAdverseEventsModule>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtParticipantFlowModule {
    #[serde(default)]
    pub pre_assignment_details: Option<String>,
    #[serde(default)]
    pub recruitment_details: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeMeasuresModule {
    #[serde(default)]
    pub outcome_measures: Vec<CtOutcomeMeasure>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeMeasure {
    #[serde(rename = "type", default)]
    pub measure_type: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub time_frame: Option<String>,
    #[serde(default)]
    pub unit_of_measure: Option<String>,
    #[serde(default)]
    pub groups: Vec<CtOutcomeGroup>,
    #[serde(default)]
    pub classes: Vec<CtOutcomeClass>,
    #[serde(default)]
    pub analyses: Vec<CtOutcomeAnalysis>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeGroup {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeClass {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub categories: Vec<CtOutcomeCategory>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeCategory {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub measurements: Vec<CtOutcomeMeasurement>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeMeasurement {
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub lower_limit: Option<String>,
    #[serde(default)]
    pub upper_limit: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtOutcomeAnalysis {
    #[serde(default)]
    pub param_type: Option<String>,
    #[serde(default)]
    pub param_value: Option<String>,
    #[serde(default)]
    pub ci_pct_value: Option<String>,
    #[serde(default)]
    pub ci_lower_limit: Option<String>,
    #[serde(default)]
    pub ci_upper_limit: Option<String>,
    #[serde(default)]
    pub p_value: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtAdverseEventItem {
    #[serde(default)]
    pub term: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CtAdverseEventsModule {
    #[serde(default)]
    pub serious_events: Vec<CtAdverseEventItem>,
    #[serde(default)]
    pub other_events: Vec<CtAdverseEventItem>,
}

/// Public-domain ClinicalTrials.gov summary used by the `$0` free-tier closed-access guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClinicalTrialPublicSummary {
    pub nct_id: String,
    pub text: String,
    pub has_posted_outcomes: bool,
    pub substantive_word_count: usize,
}

/// Builds a clean public-domain grounding summary from a ClinicalTrials.gov v2 study record
/// (`vet-candidates/index.ts` `buildClinicalTrialsPublicDomainSummary`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn build_clinical_trials_public_domain_summary(
    nct_id: &str,
    study: &ClinicalTrialsStudyPayload,
) -> ClinicalTrialPublicSummary {
    let proto = study.protocol_section.as_ref();
    let results = study.results_section.as_ref();

    let outcome_measures = results
        .and_then(|r| r.outcome_measures_module.as_ref())
        .map_or(&[][..], |m| m.outcome_measures.as_slice());

    let has_posted_outcomes = study.has_results == Some(true)
        || !outcome_measures.is_empty()
        || results
            .and_then(|r| r.adverse_events_module.as_ref())
            .is_some_and(|ae| !ae.serious_events.is_empty() || !ae.other_events.is_empty())
        || results
            .and_then(|r| r.participant_flow_module.as_ref())
            .is_some_and(|pf| {
                pf.recruitment_details
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                    || pf
                        .pre_assignment_details
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
            });

    let mut parts: Vec<String> = Vec::new();
    let brief_title = proto
        .and_then(|p| p.identification_module.as_ref())
        .and_then(|id| id.brief_title.as_deref())
        .map(sanitize_ascii_prose)
        .unwrap_or_default();
    let official_title = proto
        .and_then(|p| p.identification_module.as_ref())
        .and_then(|id| id.official_title.as_deref())
        .map(sanitize_ascii_prose)
        .unwrap_or_default();

    if !brief_title.is_empty() {
        parts.push(format!(
            "ClinicalTrials.gov record {nct_id}: {brief_title}."
        ));
    } else if !official_title.is_empty() {
        parts.push(format!(
            "ClinicalTrials.gov record {nct_id}: {official_title}."
        ));
    }
    if !official_title.is_empty() && official_title != brief_title {
        parts.push(format!("Official title: {official_title}."));
    }

    if let Some(design) = proto.and_then(|p| p.design_module.as_ref()) {
        let phases: Vec<String> = design
            .phases
            .iter()
            .map(|p| sanitize_ascii_prose(p))
            .filter(|p| !p.is_empty())
            .collect();
        if !phases.is_empty() {
            parts.push(format!("Phase: {}.", phases.join(", ")));
        }
        if let Some(count) = design.enrollment_info.as_ref().and_then(|e| e.count) {
            parts.push(format!("Enrollment: {count} participants."));
        }
    }

    if let Some(status_mod) = proto.and_then(|p| p.status_module.as_ref()) {
        if let Some(status) = status_mod.overall_status.as_deref() {
            let clean_status = sanitize_ascii_prose(status);
            if !clean_status.is_empty() {
                parts.push(format!("Overall status: {clean_status}."));
            }
        }
        if let Some(date) = status_mod
            .results_first_post_date_struct
            .as_ref()
            .and_then(|d| d.date.as_deref())
        {
            let clean_date = sanitize_ascii_prose(date);
            if !clean_date.is_empty() {
                parts.push(format!("Results first posted: {clean_date}."));
            }
        }
    }

    if let Some(cond_mod) = proto.and_then(|p| p.conditions_module.as_ref()) {
        let conditions: Vec<String> = cond_mod
            .conditions
            .iter()
            .map(|c| sanitize_ascii_prose(c))
            .filter(|c| !c.is_empty())
            .collect();
        if !conditions.is_empty() {
            parts.push(format!("Conditions: {}.", conditions.join(", ")));
        }
    }

    if let Some(arms_mod) = proto.and_then(|p| p.arms_interventions_module.as_ref()) {
        let interventions: Vec<String> = arms_mod
            .interventions
            .iter()
            .filter_map(|i| {
                let name = sanitize_ascii_prose(i.name.as_deref().unwrap_or(""));
                if name.is_empty() {
                    return None;
                }
                let desc = sanitize_ascii_prose(i.description.as_deref().unwrap_or(""));
                if desc.is_empty() {
                    Some(name)
                } else {
                    Some(format!("{name} ({})", truncate_chars(&desc, 240)))
                }
            })
            .take(6)
            .collect();
        if !interventions.is_empty() {
            parts.push(format!("Interventions: {}.", interventions.join("; ")));
        }
    }

    if let Some(brief_summary) = proto
        .and_then(|p| p.description_module.as_ref())
        .and_then(|d| d.brief_summary.as_deref())
    {
        let clean_summary = sanitize_ascii_prose(brief_summary);
        if !clean_summary.is_empty() {
            parts.push(format!(
                "Study summary: {}",
                truncate_chars(&clean_summary, 1200)
            ));
        }
    }

    if let Some(outcomes_mod) = proto.and_then(|p| p.outcomes_module.as_ref()) {
        let registered: Vec<String> = outcomes_mod
            .primary_outcomes
            .iter()
            .filter_map(|o| {
                let measure = sanitize_ascii_prose(o.measure.as_deref().unwrap_or(""));
                let tf = o
                    .time_frame
                    .as_deref()
                    .map(sanitize_ascii_prose)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("Time frame: {s}"))
                    .unwrap_or_default();
                let desc = truncate_chars(
                    &sanitize_ascii_prose(o.description.as_deref().unwrap_or("")),
                    240,
                );
                let pieces: Vec<&str> = [measure.as_str(), tf.as_str(), desc.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if pieces.is_empty() {
                    None
                } else {
                    Some(pieces.join(". "))
                }
            })
            .take(4)
            .collect();
        if !registered.is_empty() {
            parts.push(format!(
                "Registered primary outcomes: {}.",
                registered.join(" | ")
            ));
        }
    }

    for measure in outcome_measures.iter().take(5) {
        let m_title = sanitize_ascii_prose(measure.title.as_deref().unwrap_or(""));
        if m_title.is_empty() {
            continue;
        }
        let m_type = sanitize_ascii_prose(measure.measure_type.as_deref().unwrap_or(""));
        let m_tf = sanitize_ascii_prose(measure.time_frame.as_deref().unwrap_or(""));
        let m_unit = sanitize_ascii_prose(measure.unit_of_measure.as_deref().unwrap_or(""));
        let m_desc = truncate_chars(
            &sanitize_ascii_prose(measure.description.as_deref().unwrap_or("")),
            300,
        );

        let mut group_map: BTreeMap<String, String> = BTreeMap::new();
        for g in &measure.groups {
            if let (Some(id), Some(title)) = (g.id.as_deref(), g.title.as_deref()) {
                let clean_title = sanitize_ascii_prose(title);
                if !id.is_empty() && !clean_title.is_empty() {
                    group_map.insert(id.to_owned(), clean_title);
                }
            }
        }

        let mut measurements: Vec<String> = Vec::new();
        for cls in &measure.classes {
            for cat in &cls.categories {
                let cat_title = sanitize_ascii_prose(cat.title.as_deref().unwrap_or(""));
                for meas in &cat.measurements {
                    let Some(raw_val) = meas.value.as_deref() else {
                        continue;
                    };
                    let clean_val = sanitize_ascii_prose(raw_val);
                    if clean_val.is_empty() {
                        continue;
                    }
                    let g_name = meas
                        .group_id
                        .as_deref()
                        .and_then(|gid| group_map.get(gid).map(String::as_str).or(Some(gid)))
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Arm");

                    let mut val_parts = vec![clean_val];
                    if !m_unit.is_empty() {
                        val_parts.push(m_unit.clone());
                    }
                    if let (Some(lo), Some(hi)) =
                        (meas.lower_limit.as_deref(), meas.upper_limit.as_deref())
                    {
                        let clo = sanitize_ascii_prose(lo);
                        let chi = sanitize_ascii_prose(hi);
                        if !clo.is_empty() && !chi.is_empty() {
                            val_parts.push(format!("(range {clo} to {chi})"));
                        }
                    }

                    let prefix = if cat_title.is_empty() {
                        g_name.to_owned()
                    } else {
                        format!("{g_name} [{cat_title}]")
                    };
                    measurements.push(format!("{prefix}: {}", val_parts.join(" ")));
                }
            }
        }

        let mut stats: Vec<String> = Vec::new();
        for analysis in &measure.analyses {
            let mut stat_parts: Vec<String> = Vec::new();
            if let (Some(pt), Some(pv)) = (
                analysis.param_type.as_deref(),
                analysis.param_value.as_deref(),
            ) {
                let cpt = sanitize_ascii_prose(pt);
                let cpv = sanitize_ascii_prose(pv);
                if !cpt.is_empty() && !cpv.is_empty() {
                    stat_parts.push(format!("{cpt} {cpv}"));
                }
            }
            if let (Some(lo), Some(hi)) = (
                analysis.ci_lower_limit.as_deref(),
                analysis.ci_upper_limit.as_deref(),
            ) {
                let clo = sanitize_ascii_prose(lo);
                let chi = sanitize_ascii_prose(hi);
                if !clo.is_empty() && !chi.is_empty() {
                    let pct =
                        sanitize_ascii_prose(analysis.ci_pct_value.as_deref().unwrap_or("95"));
                    stat_parts.push(format!("{pct}% CI {clo} to {chi}"));
                }
            }
            if let Some(pval) = analysis.p_value.as_deref() {
                let cp = sanitize_ascii_prose(pval);
                if !cp.is_empty() {
                    stat_parts.push(format!("p = {cp}"));
                }
            }
            if !stat_parts.is_empty() {
                stats.push(stat_parts.join(", "));
            }
        }

        let header = format!(
            "{}Outcome: {m_title}{}",
            if m_type.is_empty() {
                String::new()
            } else {
                format!("{m_type} ")
            },
            if m_tf.is_empty() {
                String::new()
            } else {
                format!(" ({m_tf})")
            }
        );

        let mut line_segments = vec![header];
        if !m_desc.is_empty() {
            line_segments.push(m_desc);
        }
        if !measurements.is_empty() {
            let capped: Vec<&str> = measurements.iter().take(8).map(String::as_str).collect();
            line_segments.push(format!("Results: {}", capped.join(" vs ")));
        }
        if !stats.is_empty() {
            let capped: Vec<&str> = stats.iter().take(4).map(String::as_str).collect();
            line_segments.push(format!("Statistics: {}", capped.join("; ")));
        }
        parts.push(line_segments.join(". "));
    }

    if let Some(ae) = results.and_then(|r| r.adverse_events_module.as_ref()) {
        let serious_terms: Vec<String> = ae
            .serious_events
            .iter()
            .filter_map(|e| e.term.as_deref())
            .map(sanitize_ascii_prose)
            .filter(|s| !s.is_empty())
            .take(8)
            .collect();
        if !serious_terms.is_empty() {
            parts.push(format!(
                "Posted serious adverse events: {}.",
                serious_terms.join(", ")
            ));
        }

        let other_terms: Vec<String> = ae
            .other_events
            .iter()
            .filter_map(|e| e.term.as_deref())
            .map(sanitize_ascii_prose)
            .filter(|s| !s.is_empty())
            .take(8)
            .collect();
        if !other_terms.is_empty() {
            parts.push(format!(
                "Posted other adverse events: {}.",
                other_terms.join(", ")
            ));
        }
    }

    if let Some(pf) = results.and_then(|r| r.participant_flow_module.as_ref()) {
        let pre = sanitize_ascii_prose(pf.pre_assignment_details.as_deref().unwrap_or(""));
        let rec = sanitize_ascii_prose(pf.recruitment_details.as_deref().unwrap_or(""));
        let flow = [pre.as_str(), rec.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !flow.is_empty() {
            parts.push(format!("Participant flow: {}", truncate_chars(&flow, 400)));
        }
    }

    let text = parts.join("\n").trim().to_owned();
    let substantive_word_count = count_substantive_words(&text);
    ClinicalTrialPublicSummary {
        nct_id: nct_id.to_owned(),
        text,
        has_posted_outcomes,
        substantive_word_count,
    }
}

/// Complete ClinicalTrials.gov v2 study integrity + public-domain summary check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClinicalTrialCheckResult {
    pub nct_id: String,
    pub overall_status: Option<String>,
    pub why_stopped: Option<String>,
    pub primary_outcomes: Vec<String>,
    pub positive_efficacy_termination: bool,
    pub compromised: bool,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
    pub public_summary: Option<ClinicalTrialPublicSummary>,
}

/// Fetches `https://clinicaltrials.gov/api/v2/studies/{nct_id}` and evaluates trial status
/// (`WITHDRAWN`, `SUSPENDED`, DSMB-aware `TERMINATED`), registered `primaryOutcomes`, and
/// public-domain `resultsSection` summary.
pub async fn fetch_clinical_trial_study_and_integrity(
    transport: &dyn HttpTransport,
    nct_id: &str,
) -> ClinicalTrialCheckResult {
    let clean_nct = nct_id.trim().to_ascii_uppercase();
    let url = format!(
        "https://clinicaltrials.gov/api/v2/studies/{}",
        encode_uri_component(&clean_nct)
    );
    let req = HttpRequest::get(url).with_header("Accept", "application/json");

    let res = match safe_fetch(transport, req, SafeFetchOptions::default()).await {
        Ok(r) => r,
        Err(err) => {
            return ClinicalTrialCheckResult {
                nct_id: clean_nct,
                overall_status: None,
                why_stopped: None,
                primary_outcomes: Vec::new(),
                positive_efficacy_termination: false,
                compromised: false,
                reasons: Vec::new(),
                warnings: vec![format!("clinicaltrials_lookup_failed:{err}")],
                public_summary: None,
            };
        }
    };

    if !res.is_success() {
        return ClinicalTrialCheckResult {
            nct_id: clean_nct.clone(),
            overall_status: None,
            why_stopped: None,
            primary_outcomes: Vec::new(),
            positive_efficacy_termination: false,
            compromised: false,
            reasons: Vec::new(),
            warnings: vec![format!("clinicaltrials_http_{}:{clean_nct}", res.status)],
            public_summary: None,
        };
    }

    let payload: ClinicalTrialsStudyPayload = match serde_json::from_str(&res.body) {
        Ok(p) => p,
        Err(err) => {
            return ClinicalTrialCheckResult {
                nct_id: clean_nct,
                overall_status: None,
                why_stopped: None,
                primary_outcomes: Vec::new(),
                positive_efficacy_termination: false,
                compromised: false,
                reasons: Vec::new(),
                warnings: vec![format!("clinicaltrials_lookup_failed:{err}")],
                public_summary: None,
            };
        }
    };

    let status_mod = payload
        .protocol_section
        .as_ref()
        .and_then(|p| p.status_module.as_ref());
    let overall_status = status_mod.and_then(|s| s.overall_status.clone());
    let why_stopped = status_mod
        .and_then(|s| s.why_stopped.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let mut reasons = Vec::new();
    let mut warnings = Vec::new();
    let mut positive_efficacy_termination = false;

    match overall_status.as_deref() {
        Some("WITHDRAWN") => {
            let suffix = why_stopped
                .as_deref()
                .map_or_else(String::new, |w| format!(" ({w})"));
            reasons.push(format!("clinicaltrials_withdrawn:{clean_nct}{suffix}"));
        }
        Some("SUSPENDED") => {
            let suffix = why_stopped
                .as_deref()
                .map_or_else(String::new, |w| format!(" ({w})"));
            reasons.push(format!("clinicaltrials_suspended:{clean_nct}{suffix}"));
        }
        Some("TERMINATED") => {
            if is_positive_efficacy_termination(why_stopped.as_deref()) {
                positive_efficacy_termination = true;
                warnings.push(format!(
                    "clinicaltrials_terminated_positive_efficacy:{clean_nct} ({})",
                    why_stopped.as_deref().unwrap_or("")
                ));
            } else {
                let suffix = why_stopped
                    .as_deref()
                    .map_or_else(String::new, |w| format!(" ({w})"));
                reasons.push(format!("clinicaltrials_terminated:{clean_nct}{suffix}"));
            }
        }
        _ => {}
    }

    let mut primary_outcomes = Vec::new();
    if let Some(outcomes_mod) = payload
        .protocol_section
        .as_ref()
        .and_then(|p| p.outcomes_module.as_ref())
    {
        for outcome in &outcomes_mod.primary_outcomes {
            let measure = outcome.measure.as_deref().map_or("", str::trim);
            let tf = outcome
                .time_frame
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!("[Time Frame: {s}]"))
                .unwrap_or_default();
            let desc = outcome.description.as_deref().map_or("", str::trim);
            let line = [measure, tf.as_str(), desc]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if !line.is_empty() {
                primary_outcomes.push(line);
            }
        }
    }

    let public_summary = Some(build_clinical_trials_public_domain_summary(
        &clean_nct, &payload,
    ));

    ClinicalTrialCheckResult {
        nct_id: clean_nct,
        overall_status,
        why_stopped,
        primary_outcomes,
        positive_efficacy_termination,
        compromised: !reasons.is_empty(),
        reasons,
        warnings,
        public_summary,
    }
}

/// Convenience wrapper matching `_shared/clinical_trials.ts` `checkClinicalTrialIntegrity`.
pub async fn check_clinical_trial_integrity(
    transport: &dyn HttpTransport,
    nct_id: &str,
) -> ClinicalTrialCheckResult {
    fetch_clinical_trial_study_and_integrity(transport, nct_id).await
}

/// Extracts primary study text (URL, title, first 4,000 chars of primary prose, and explicit
/// `Trial Registration:` / `ClinicalTrials.gov:` lines) for NCT extraction without background citations.
#[must_use]
pub fn extract_primary_study_text_for_nct(
    title: &str,
    raw_text: &str,
    external_url: &str,
) -> String {
    let cleaned = strip_non_primary_sections(raw_text);
    let mut registration_lines = Vec::new();
    for m in re_find_all(&REGISTRATION_LINE_RE, &cleaned) {
        let trimmed = m.as_str().trim();
        if !trimmed.is_empty() {
            registration_lines.push(trimmed.to_owned());
        }
    }
    let abstract_slice: String = cleaned.chars().take(4000).collect();
    let mut segments = Vec::with_capacity(3 + registration_lines.len());
    if !external_url.is_empty() {
        segments.push(external_url);
    }
    if !title.is_empty() {
        segments.push(title);
    }
    if !abstract_slice.is_empty() {
        segments.push(abstract_slice.as_str());
    }
    for reg in &registration_lines {
        segments.push(reg.as_str());
    }
    segments.join(" ")
}

/// Confirms through the Europe PMC REST search API (`EXT_ID:{pmid} AND SRC:MED`,
/// `resultType=core`) that a PubMed article is open access under a permissive CC BY / CC BY-SA /
/// CC0 / public-domain license, using the same [`is_permissive_open_access_license`] rule as ingest
/// (any NC / ND modifier is rejected).
///
/// Returns the verified license string, or `None` when the lookup fails, the PMID is not found,
/// `isOpenAccess != "Y"`, or the license is missing or restrictive. Failure is always fail-closed:
/// callers keep the candidate `Restricted`.
pub async fn verify_europe_pmc_permissive_open_access(
    transport: &dyn HttpTransport,
    pmid: &str,
) -> Option<String> {
    let clean_pmid = pmid.trim();
    if clean_pmid.is_empty() || !clean_pmid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut url =
        url::Url::parse("https://www.ebi.ac.uk/europepmc/webservices/rest/search").ok()?;
    url.query_pairs_mut()
        .append_pair("query", &format!("EXT_ID:{clean_pmid} AND SRC:MED"))
        .append_pair("format", "json")
        .append_pair("resultType", "core")
        .append_pair("pageSize", "1");
    let req = HttpRequest::get(url.to_string()).with_header("Accept", "application/json");
    let res = safe_fetch(transport, req, SafeFetchOptions::default())
        .await
        .ok()?;
    if !res.is_success() {
        return None;
    }
    let body: Value = serde_json::from_str(&res.body).ok()?;
    let results = body
        .get("resultList")
        .and_then(|r| r.get("result"))
        .and_then(Value::as_array)?;
    results.iter().find_map(|row| {
        let row_pmid = row.get("pmid").and_then(Value::as_str).map(str::trim);
        let is_oa = row.get("isOpenAccess").and_then(Value::as_str) == Some("Y");
        let license = row.get("license").and_then(Value::as_str);
        (row_pmid == Some(clean_pmid) && is_oa && is_permissive_open_access_license(license)).then(
            || {
                license
                    .map(|l| l.trim().to_ascii_lowercase())
                    .unwrap_or_default()
            },
        )
    })
}

/// Resolves `NCT########` identifiers linked to a PubMed `pmid` via Europe PMC's Annotations API,
/// strictly filtering annotations to primary sections (`Title`, `Abstract`, `Trial Registration`,
/// `Metadata`) and ignoring `Ref` / `Discussion` citations (`vet-candidates/index.ts` `resolveNctIdsFromPmid`).
pub async fn resolve_nct_ids_from_pmid(transport: &dyn HttpTransport, pmid: &str) -> Vec<String> {
    let clean_pmid = pmid.trim();
    if clean_pmid.is_empty() {
        return Vec::new();
    }
    let url = format!(
        "https://www.ebi.ac.uk/europepmc/annotations_api/annotationsByArticleIds?articleIds=MED:{}&type=Accession%20Numbers&format=JSON",
        encode_uri_component(clean_pmid)
    );
    let req = HttpRequest::get(url).with_header("Accept", "application/json");
    let Ok(res) = safe_fetch(transport, req, SafeFetchOptions::default()).await else {
        return Vec::new();
    };
    if !res.is_success() {
        return Vec::new();
    }
    let Ok(Value::Array(articles)) = serde_json::from_str::<Value>(&res.body) else {
        return Vec::new();
    };

    let mut accepted_parts: Vec<String> = Vec::new();
    for article in articles {
        let Some(annotations) = article.get("annotations").and_then(Value::as_array) else {
            continue;
        };
        for ann in annotations {
            let section = ann
                .get("section")
                .and_then(Value::as_str)
                .map_or("", str::trim);
            if !section.is_empty() && !re_is_match(&ALLOWED_EPMC_ANNOTATION_SECTION_RE, section) {
                continue;
            }
            if let Some(exact) = ann.get("exact").and_then(Value::as_str) {
                accepted_parts.push(exact.to_owned());
            }
            if let Some(tags) = ann.get("tags").and_then(Value::as_array) {
                for tag in tags {
                    if let Some(name) = tag.get("name").and_then(Value::as_str) {
                        accepted_parts.push(name.to_owned());
                    }
                    if let Some(uri) = tag.get("uri").and_then(Value::as_str) {
                        accepted_parts.push(uri.to_owned());
                    }
                }
            }
        }
    }

    extract_all_nct_ids(&accepted_parts.join(" "))
}
