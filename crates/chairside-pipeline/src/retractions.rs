//! Weekly published-story retraction, withdrawal, shortage-resolution, and HTTPS liveness sweep
//! (`check-retractions/index.ts` port + `0273c97` FDA Akamai HTTP 401 retry hardening).
//!
//! Sweeps published clear stories across all 4 verification channels:
//! 1. Primary source HTTPS liveness (plain `GET` for `.cfm` FDA shortage pages; `HEAD` -> ranged
//!    `GET` fallback on `405`/`403`/`501`; flagging `404`/`410`/`451`/HTTP downgrade/SSRF redirect).
//! 2. Crossref / Retraction Watch retraction & expression-of-concern check (`updated-by`,
//!    `update-to`, `relation.is-retracted-by`), plus DOI resolution & `raw_candidates` backfill.
//! 3. Batch PubMed `efetch` XML/JSON check (`Retracted Publication`, `Expression of Concern`,
//!    `Withdrawn`, `RetractionIn`, `ExpressionOfConcernIn`) + Europe PMC `isRetracted == "Y"`.
//! 4. FDA Withdrawn Cancer Accelerated Approvals HTML table scraper (`scraper` crate) with
//!    `0273c97` Akamai HTTP 401 retry + browser headers, openFDA Drug Shortages resolution check,
//!    and DSMB-aware ClinicalTrials.gov v2 trial status recheck.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chairside_validator::is_valid_https_url;
use chrono::{DateTime, Utc};
use quick_xml::Reader;
use quick_xml::events::Event;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use url::Url;

use crate::dedupe::{extract_all_nct_ids, extract_doi, extract_pmid};
use crate::error::PipelineError;
use crate::http::{
    CHAIRSIDE_USER_AGENT, DEFAULT_MAX_REDIRECTS, DEFAULT_REQUEST_TIMEOUT_MS,
    FDA_BROWSER_USER_AGENT, HttpRequest, HttpTransport, POLITE_POOL_MAILTO, SafeFetchOptions,
    Sleeper, is_public_https_url, is_trusted_fda_host, safe_fetch, validate_public_https_url,
};
use crate::ingest::{decode_html_entities, strip_html};
use crate::integrity::{check_clinical_trial_integrity, check_crossref_integrity};
use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_first, re_is_match, re_replace_all,
};
use crate::supabase::{InsertOptions, SupabaseStore, encode_uri_component, supabase_select};

/// Default batch size of published clear stories swept per `check-retractions` run.
pub const DEFAULT_RETRACTION_BATCH_SIZE: usize = 400;
/// Maximum batch size permitted per `check-retractions` run.
pub const MAX_RETRACTION_BATCH_SIZE: usize = 500;
/// Bounded concurrent story sweep workers (`8`).
pub const RETRACTION_CONCURRENCY: usize = 8;
/// Authoritative FDA Withdrawn Cancer Accelerated Approvals table URL.
pub const FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL: &str =
    "https://www.fda.gov/drugs/cancer-approvals/withdrawn-cancer-accelerated-approvals";
/// Diagnostic note recorded when openFDA marks an active drug shortage story as `Resolved`.
pub const FDA_SHORTAGE_RESOLVED_NOTE: &str = "FDA openFDA now lists this drug shortage as Resolved; review and add a resolution update or archive.";

const DRUG_NOISE_TOKENS: &[&str] = &[
    "tablets",
    "tablet",
    "capsules",
    "capsule",
    "injection",
    "injectable",
    "solution",
    "hydrochloride",
    "sodium",
    "maleate",
    "acetate",
    "phosphate",
    "sulfate",
    "besylate",
    "mesylate",
    "tartrate",
    "citrate",
    "accelerated",
    "approval",
    "withdrawn",
    "plus",
    "drug",
    "cancer",
];

const INDICATION_NOISE_TOKENS: &[&str] = &[
    "adult",
    "adults",
    "patient",
    "patients",
    "treatment",
    "indicated",
    "with",
    "from",
    "that",
    "have",
    "received",
    "prior",
    "line",
    "lines",
    "therapy",
    "therapies",
    "systemic",
    "relapsed",
    "refractory",
    "advanced",
    "metastatic",
    "locally",
    "unresectable",
    "cancer",
    "cancers",
    "carcinoma",
    "tumor",
    "tumors",
    "disease",
    "cell",
    "cells",
    "whose",
    "after",
    "following",
    "who",
    "are",
    "for",
    "and",
    "the",
];

define_regex!(
    PUBMED_RETRACTED_TYPE_RE,
    r"(?i)(?-u:\b)(?:retracted\s+publication|expression\s+of\s+concern|withdrawn)(?-u:\b)"
);
define_regex!(
    ARCHIVE_WRAPPER_URL_RE,
    r#"(?i)^https?://(?:wayback\.archive-it\.org/[^/]+/[^/]+|web\.archive\.org/web/[^/]+)/(https?:/{1,2}[^\s"'<>]+)$"#
);
define_regex!(SINGLE_SLASH_SCHEME_RE, r"(?i)^(https?):/([^/])");
define_regex!(
    DRUG_HEADER_ROW_RE,
    r"(?i)^(?:drug(?:\s+name)?|product(?:\s+name)?|brand(?:\s+name)?|established\s+name)$"
);
define_regex!(
    DRUG_SEGMENT_SPLIT_RE,
    r"(?i)[,/()\[\];]+|(?-u:\b)(?:and|plus)(?-u:\b)"
);
define_regex!(
    WITHDRAWN_DATE_CELL_RE,
    r"(?-u:\b)(?:[0-9]{1,2}/[0-9]{1,2}/[0-9]{2,4}|[0-9]{4}-[0-9]{2}-[0-9]{2})(?-u:\b)"
);
define_regex!(
    FDA_CHALLENGE_PAGE_RE,
    r"(?i)(?-u:\b)(?:abuse-detection-apology|Access\s+Denied|Request\s+Rejected|Please\s+enable\s+cookies)(?-u:\b)"
);
define_regex!(ACCELERATED_APPROVAL_TEXT_RE, r"(?i)accelerated\s+approval");
define_regex!(
    NSCLC_RE,
    r"(?i)(?-u:\b)(?:non[\s-]+small[\s-]+cell\s+lung|nsclc)(?-u:\b)"
);
define_regex!(
    NSCLC_PHRASE_MASK_RE,
    r"(?i)(?-u:\b)non[\s-]+small[\s-]+cell\s+lung"
);
define_regex!(
    SCLC_AFTER_MASK_RE,
    r"(?i)(?-u:\b)small[\s-]+cell\s+lung|(?-u:\b)sclc(?-u:\b)"
);
define_regex!(SCRIPT_STRIP_RE, r"(?is)<script(?-u:\b)[^>]*>.*?</script>");
define_regex!(STYLE_STRIP_RE, r"(?is)<style(?-u:\b)[^>]*>.*?</style>");

/// Returns all static regexes declared in `retractions.rs` for compile-time unit test verification.
#[doc(hidden)]
#[must_use]
pub fn all_retraction_regexes() -> Vec<&'static CompiledRegex> {
    vec![
        &PUBMED_RETRACTED_TYPE_RE,
        &ARCHIVE_WRAPPER_URL_RE,
        &SINGLE_SLASH_SCHEME_RE,
        &DRUG_HEADER_ROW_RE,
        &DRUG_SEGMENT_SPLIT_RE,
        &WITHDRAWN_DATE_CELL_RE,
        &FDA_CHALLENGE_PAGE_RE,
        &ACCELERATED_APPROVAL_TEXT_RE,
        &NSCLC_RE,
        &NSCLC_PHRASE_MASK_RE,
        &SCLC_AFTER_MASK_RE,
        &SCRIPT_STRIP_RE,
        &STYLE_STRIP_RE,
    ]
}

/// Extracted identifier map hydrated onto [`PublishedStorySweepRow`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryExtractedIds {
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub pmid: Option<String>,
    #[serde(default)]
    pub nct_id: Option<String>,
    #[serde(default)]
    pub nct_ids: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Published story row selected from `public.stories` by `check-retractions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedStorySweepRow {
    pub id: String,
    #[serde(default)]
    pub raw_candidate_id: Option<String>,
    pub headline: String,
    #[serde(default)]
    pub why_it_matters: Option<String>,
    #[serde(default)]
    pub layer_two_body: Option<String>,
    pub primary_source_url: String,
    #[serde(default)]
    pub study_context: Option<String>,
    #[serde(default)]
    pub jurisdiction: Option<String>,
    #[serde(default)]
    pub approval_pathway: Option<String>,
    pub retraction_status: String,
    #[serde(default)]
    pub extracted_ids: Option<StoryExtractedIds>,
}

/// Primary HTTPS URL liveness check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessResult {
    pub alive: bool,
    pub compromised: bool,
    pub status_code: Option<u16>,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}

/// Batch PubMed retraction / expression-of-concern / DOI lookup result per PMID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PubmedRetractionInfo {
    pub pmid: String,
    pub doi: Option<String>,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}

/// Parsed entry from the FDA Withdrawn Cancer Accelerated Approvals HTML table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawnFdaApproval {
    pub drug_raw: String,
    pub drug_tokens: Vec<String>,
    pub indication_raw: String,
    pub indication_tokens: Vec<String>,
    pub urls: Vec<String>,
    pub withdrawn_date: Option<String>,
}

/// Per-story retraction & withdrawal sweep outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetractionSweepOutcome {
    pub story_id: String,
    pub compromised: bool,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub diagnostic_notes: Vec<String>,
    pub resolved_doi: Option<String>,
    pub checked_at: String,
}

/// Parsed FDA Drug Shortages `.cfm` URL components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdaShortageUrlInfo {
    pub is_shortage_url: bool,
    pub generic_name: Option<String>,
    pub is_active: bool,
    pub status_code: Option<String>,
}

/// openFDA Drug Shortages resolution check result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdaShortageResolutionResult {
    pub checked: bool,
    pub resolved: bool,
    pub generic_name: Option<String>,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
    pub diagnostic_note: Option<String>,
}

fn unwrap_archive_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let Some(caps) = re_captures_first(&ARCHIVE_WRAPPER_URL_RE, trimmed) else {
        return trimmed.to_owned();
    };
    let Some(inner) = caps.get(1) else {
        return trimmed.to_owned();
    };
    re_replace_all(&SINGLE_SLASH_SCHEME_RE, inner.as_str(), "$1://$2").into_owned()
}

fn normalize_url_for_comparison(raw_url: &str) -> Option<String> {
    let unwrapped = unwrap_archive_url(raw_url);
    let base = Url::parse("https://www.fda.gov").ok()?;
    let mut parsed = base.join(&unwrapped).ok()?;
    if parsed.scheme() == "http"
        && parsed
            .host_str()
            .is_some_and(|h| h.to_ascii_lowercase().ends_with("fda.gov"))
    {
        let _ = parsed.set_scheme("https");
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let trimmed_path = parsed.path().trim_end_matches('/');
    let path = if trimmed_path.is_empty() {
        "/"
    } else {
        trimmed_path
    };
    Some(format!("{}://{host}{path}", parsed.scheme()))
}

/// Parses an `accessdata.fda.gov/scripts/drugshortages/` URL to detect active (`st=c`) shortages.
#[must_use]
pub fn parse_fda_shortage_url(raw_url: &str) -> FdaShortageUrlInfo {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return FdaShortageUrlInfo {
            is_shortage_url: false,
            generic_name: None,
            is_active: false,
            status_code: None,
        };
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let is_access_host = host == "accessdata.fda.gov"
        || host == "www.accessdata.fda.gov"
        || host.ends_with(".accessdata.fda.gov");
    let is_shortage_path = parsed
        .path()
        .to_ascii_lowercase()
        .contains("/scripts/drugshortages/");
    if !is_access_host || !is_shortage_path {
        return FdaShortageUrlInfo {
            is_shortage_url: false,
            generic_name: None,
            is_active: false,
            status_code: None,
        };
    }

    let mut ai_param: Option<String> = None;
    let mut st_param: Option<String> = None;
    for (k, v) in parsed.query_pairs() {
        if (k == "AI" || k == "ai") && ai_param.is_none() {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                ai_param = Some(trimmed.to_owned());
            }
        } else if k.eq_ignore_ascii_case("st") && st_param.is_none() {
            let trimmed = v.trim().to_ascii_lowercase();
            if !trimmed.is_empty() {
                st_param = Some(trimmed);
            }
        }
    }

    let is_active = st_param.as_deref() == Some("c");
    FdaShortageUrlInfo {
        is_shortage_url: true,
        generic_name: ai_param,
        is_active,
        status_code: st_param,
    }
}

/// Checks `openFDA` (`/drug/shortages.json`) to detect when a published active-shortage (`st=c`)
/// story has transitioned to `Resolved`.
pub async fn check_fda_shortage_resolution(
    transport: &dyn HttpTransport,
    raw_url: &str,
) -> FdaShortageResolutionResult {
    let parsed = parse_fda_shortage_url(raw_url);
    let Some(ref raw_drug) = parsed.generic_name else {
        return FdaShortageResolutionResult {
            checked: false,
            resolved: false,
            generic_name: None,
            reasons: Vec::new(),
            warnings: Vec::new(),
            diagnostic_note: None,
        };
    };
    if !parsed.is_shortage_url || !parsed.is_active {
        return FdaShortageResolutionResult {
            checked: false,
            resolved: false,
            generic_name: Some(raw_drug.clone()),
            reasons: Vec::new(),
            warnings: Vec::new(),
            diagnostic_note: None,
        };
    }

    let clean_drug: String = raw_drug
        .replace(['"', '\\'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if clean_drug.is_empty() {
        return FdaShortageResolutionResult {
            checked: false,
            resolved: false,
            generic_name: None,
            reasons: Vec::new(),
            warnings: Vec::new(),
            diagnostic_note: None,
        };
    }

    let quoted_drug = format!("\"{clean_drug}\"");
    let api_url = format!(
        "https://api.fda.gov/drug/shortages.json?search=generic_name:{}&sort=update_date:desc&limit=5",
        encode_uri_component(&quoted_drug)
    );
    let req = HttpRequest::get(api_url)
        .with_header("Accept", "application/json")
        .with_header("User-Agent", CHAIRSIDE_USER_AGENT);

    let res = match safe_fetch(transport, req, SafeFetchOptions::default()).await {
        Ok(r) => r,
        Err(err) => {
            return FdaShortageResolutionResult {
                checked: true,
                resolved: false,
                generic_name: Some(clean_drug),
                reasons: Vec::new(),
                warnings: vec![format!("openfda_shortage_lookup_failed:{err}")],
                diagnostic_note: None,
            };
        }
    };

    if !res.is_success() {
        return FdaShortageResolutionResult {
            checked: true,
            resolved: false,
            generic_name: Some(clean_drug.clone()),
            reasons: Vec::new(),
            warnings: vec![format!("openfda_shortage_http_{}:{clean_drug}", res.status)],
            diagnostic_note: None,
        };
    }

    #[derive(Deserialize)]
    struct ShortageEnv {
        #[serde(default)]
        results: Vec<ShortageItem>,
    }
    #[derive(Deserialize)]
    struct ShortageOpenFda {
        #[serde(default)]
        generic_name: Vec<String>,
    }
    #[derive(Deserialize)]
    struct ShortageItem {
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        generic_name: Option<String>,
        #[serde(default)]
        openfda: Option<ShortageOpenFda>,
    }

    let env: ShortageEnv = match serde_json::from_str(&res.body) {
        Ok(p) => p,
        Err(err) => {
            return FdaShortageResolutionResult {
                checked: true,
                resolved: false,
                generic_name: Some(clean_drug),
                reasons: Vec::new(),
                warnings: vec![format!("openfda_shortage_lookup_failed:{err}")],
                diagnostic_note: None,
            };
        }
    };

    let all_with_status: Vec<&ShortageItem> = env
        .results
        .iter()
        .filter(|r| r.status.as_deref().is_some_and(|s| !s.trim().is_empty()))
        .collect();
    if all_with_status.is_empty() {
        return FdaShortageResolutionResult {
            checked: true,
            resolved: false,
            generic_name: Some(clean_drug),
            reasons: Vec::new(),
            warnings: Vec::new(),
            diagnostic_note: None,
        };
    }

    let target_lower = clean_drug.to_ascii_lowercase();
    let exact_rows: Vec<&ShortageItem> = all_with_status
        .iter()
        .copied()
        .filter(|row| {
            let mut names = Vec::new();
            if let Some(ref gn) = row.generic_name {
                names.push(gn.trim().to_ascii_lowercase());
            }
            if let Some(ref ofda) = row.openfda {
                for gn in &ofda.generic_name {
                    names.push(gn.trim().to_ascii_lowercase());
                }
            }
            names
                .into_iter()
                .filter(|n| !n.is_empty())
                .any(|n| n == target_lower || n.contains(&target_lower))
        })
        .collect();

    let rows_to_eval = if exact_rows.is_empty() {
        all_with_status
    } else {
        exact_rows
    };

    let all_resolved = rows_to_eval
        .iter()
        .all(|r| r.status.as_deref().map(str::trim) == Some("Resolved"));
    if all_resolved {
        return FdaShortageResolutionResult {
            checked: true,
            resolved: true,
            generic_name: Some(clean_drug.clone()),
            reasons: vec![format!(
                "fda_shortage_resolved:{clean_drug}: {FDA_SHORTAGE_RESOLVED_NOTE}"
            )],
            warnings: vec![String::from(FDA_SHORTAGE_RESOLVED_NOTE)],
            diagnostic_note: Some(String::from(FDA_SHORTAGE_RESOLVED_NOTE)),
        };
    }

    FdaShortageResolutionResult {
        checked: true,
        resolved: false,
        generic_name: Some(clean_drug),
        reasons: Vec::new(),
        warnings: Vec::new(),
        diagnostic_note: None,
    }
}

/// Probes `raw_url` over SSRF-guarded HTTPS (`GET` directly for `.cfm` FDA shortage URLs;
/// `HEAD` -> ranged `GET` fallback on `405`/`403`/`501` otherwise).
pub async fn check_url_https_liveness(
    transport: &dyn HttpTransport,
    raw_url: &str,
) -> LivenessResult {
    if !is_valid_https_url(raw_url) {
        return LivenessResult {
            alive: false,
            compromised: true,
            status_code: None,
            reasons: vec![String::from("primary_source_url_not_https")],
            warnings: Vec::new(),
        };
    }
    if !is_public_https_url(raw_url) {
        return LivenessResult {
            alive: false,
            compromised: true,
            status_code: None,
            reasons: vec![String::from("primary_source_url_unsafe_url")],
            warnings: Vec::new(),
        };
    }

    let shortage_info = parse_fda_shortage_url(raw_url);
    let build_probe = |use_head: bool, omit_range: bool| -> HttpRequest {
        let mut req = if use_head {
            HttpRequest::head(raw_url)
        } else {
            HttpRequest::get(raw_url)
        };
        if !use_head && !omit_range {
            req = req.with_header("Range", "bytes=0-1023");
        }
        if shortage_info.is_shortage_url {
            req = req
                .with_header("Accept", "text/html,application/xhtml+xml")
                .with_header("User-Agent", CHAIRSIDE_USER_AGENT);
        }
        req
    };

    let probe_res = if shortage_info.is_shortage_url {
        safe_fetch(
            transport,
            build_probe(false, true),
            SafeFetchOptions::default(),
        )
        .await
    } else {
        match safe_fetch(
            transport,
            build_probe(true, false),
            SafeFetchOptions::default(),
        )
        .await
        {
            Ok(res) if matches!(res.status, 405 | 403 | 501) => {
                safe_fetch(
                    transport,
                    build_probe(false, false),
                    SafeFetchOptions::default(),
                )
                .await
            }
            other => other,
        }
    };

    match probe_res {
        Ok(res) => {
            if !res.final_url.is_empty()
                && !res.final_url.to_ascii_lowercase().starts_with("https://")
            {
                return LivenessResult {
                    alive: false,
                    compromised: true,
                    status_code: Some(res.status),
                    reasons: vec![String::from("primary_source_url_non_https_redirect")],
                    warnings: Vec::new(),
                };
            }
            if matches!(res.status, 404 | 410 | 451) {
                return LivenessResult {
                    alive: false,
                    compromised: true,
                    status_code: Some(res.status),
                    reasons: vec![format!("primary_source_url_dead:{}", res.status)],
                    warnings: Vec::new(),
                };
            }
            if res.status >= 400 {
                return LivenessResult {
                    alive: true,
                    compromised: false,
                    status_code: Some(res.status),
                    reasons: Vec::new(),
                    warnings: vec![format!("primary_source_url_ambiguous_http_{}", res.status)],
                };
            }
            LivenessResult {
                alive: true,
                compromised: false,
                status_code: Some(res.status),
                reasons: Vec::new(),
                warnings: Vec::new(),
            }
        }
        Err(PipelineError::UnsafeUrl(unsafe_err)) => {
            let reason = if unsafe_err.message().to_ascii_lowercase().contains("https") {
                String::from("primary_source_url_non_https_redirect")
            } else {
                format!("primary_source_url_unsafe_redirect:{unsafe_err}")
            };
            LivenessResult {
                alive: false,
                compromised: true,
                status_code: None,
                reasons: vec![reason],
                warnings: Vec::new(),
            }
        }
        Err(err) => LivenessResult {
            alive: true,
            compromised: false,
            status_code: None,
            reasons: Vec::new(),
            warnings: vec![format!("primary_source_url_probe_error:{err}")],
        },
    }
}

fn slugify_pubmed_type(pt: &str) -> String {
    pt.trim()
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

#[allow(clippy::too_many_lines)]
fn parse_pubmed_retraction_xml_into(
    xml: &str,
    result_map: &mut BTreeMap<String, PubmedRetractionInfo>,
) {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    reader.config_mut().check_comments = false;

    let mut in_article = false;
    let mut in_medline = false;
    let mut in_ref_list = 0usize;

    let mut current_pmid = String::new();
    let mut current_doi: Option<String> = None;
    let mut current_reasons: BTreeSet<String> = BTreeSet::new();

    let mut capture_tag: Option<(&'static str, bool)> = None;
    let mut capture_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                match name.as_str() {
                    "pubmedarticle" => {
                        in_article = true;
                        in_medline = false;
                        in_ref_list = 0;
                        current_pmid.clear();
                        current_doi = None;
                        current_reasons.clear();
                        capture_tag = None;
                    }
                    "medlinecitation" if in_article => {
                        in_medline = true;
                    }
                    "referencelist" if in_article => {
                        in_ref_list += 1;
                    }
                    "pmid" if in_medline && current_pmid.is_empty() && in_ref_list == 0 => {
                        capture_tag = Some(("pmid", false));
                        capture_buf.clear();
                    }
                    "publicationtype" if in_medline && in_ref_list == 0 => {
                        capture_tag = Some(("publicationtype", false));
                        capture_buf.clear();
                    }
                    "commentscorrections" if in_medline && in_ref_list == 0 => {
                        for attr in e.attributes().with_checks(false).flatten() {
                            if String::from_utf8_lossy(attr.key.as_ref())
                                .eq_ignore_ascii_case("reftype")
                            {
                                let rt = String::from_utf8_lossy(&attr.value).trim().to_owned();
                                if rt.eq_ignore_ascii_case("RetractionIn")
                                    || rt.eq_ignore_ascii_case("ExpressionOfConcernIn")
                                {
                                    current_reasons.insert(format!(
                                        "__pending_cc__:{}",
                                        rt.to_ascii_lowercase()
                                    ));
                                }
                            }
                        }
                    }
                    "articleid" if in_article && in_ref_list == 0 && current_doi.is_none() => {
                        let is_doi = e.attributes().with_checks(false).flatten().any(|a| {
                            String::from_utf8_lossy(a.key.as_ref()).eq_ignore_ascii_case("idtype")
                                && String::from_utf8_lossy(&a.value).eq_ignore_ascii_case("doi")
                        });
                        if is_doi {
                            capture_tag = Some(("doi", true));
                            capture_buf.clear();
                        }
                    }
                    "elocationid" if in_article && in_ref_list == 0 && current_doi.is_none() => {
                        let is_doi = e.attributes().with_checks(false).flatten().any(|a| {
                            String::from_utf8_lossy(a.key.as_ref()).eq_ignore_ascii_case("eidtype")
                                && String::from_utf8_lossy(&a.value).eq_ignore_ascii_case("doi")
                        });
                        if is_doi {
                            capture_tag = Some(("eloc_doi", true));
                            capture_buf.clear();
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name == "commentscorrections" && in_medline && in_ref_list == 0 {
                    for attr in e.attributes().with_checks(false).flatten() {
                        if String::from_utf8_lossy(attr.key.as_ref())
                            .eq_ignore_ascii_case("reftype")
                        {
                            let rt = String::from_utf8_lossy(&attr.value).trim().to_owned();
                            if rt.eq_ignore_ascii_case("RetractionIn")
                                || rt.eq_ignore_ascii_case("ExpressionOfConcernIn")
                            {
                                current_reasons
                                    .insert(format!("__pending_cc__:{}", rt.to_ascii_lowercase()));
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if capture_tag.is_some() {
                    capture_buf.push_str(&String::from_utf8_lossy(t.as_ref()));
                }
            }
            Ok(Event::CData(c)) => {
                if capture_tag.is_some() {
                    capture_buf.push_str(&String::from_utf8_lossy(c.as_ref()));
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                match name.as_str() {
                    "pmid" if capture_tag == Some(("pmid", false)) => {
                        let cleaned = decode_html_entities(&capture_buf).trim().to_owned();
                        if !cleaned.is_empty() && cleaned.bytes().all(|b| b.is_ascii_digit()) {
                            current_pmid = cleaned;
                        }
                        capture_tag = None;
                    }
                    "publicationtype" if capture_tag == Some(("publicationtype", false)) => {
                        let pt = strip_html(&capture_buf);
                        if re_is_match(&PUBMED_RETRACTED_TYPE_RE, &pt) {
                            current_reasons
                                .insert(format!("__pending_pt__:{}", slugify_pubmed_type(&pt)));
                        }
                        capture_tag = None;
                    }
                    "articleid" if capture_tag == Some(("doi", true)) => {
                        let d = decode_html_entities(&capture_buf)
                            .trim()
                            .to_ascii_lowercase();
                        if !d.is_empty() {
                            current_doi = Some(d);
                        }
                        capture_tag = None;
                    }
                    "elocationid" if capture_tag == Some(("eloc_doi", true)) => {
                        let d = decode_html_entities(&capture_buf)
                            .trim()
                            .to_ascii_lowercase();
                        if !d.is_empty() {
                            current_doi = Some(d);
                        }
                        capture_tag = None;
                    }
                    "referencelist" if in_article && in_ref_list > 0 => {
                        in_ref_list -= 1;
                    }
                    "medlinecitation" if in_article => {
                        in_medline = false;
                    }
                    "pubmedarticle" if in_article => {
                        in_article = false;
                        if !current_pmid.is_empty() {
                            let entry =
                                result_map.entry(current_pmid.clone()).or_insert_with(|| {
                                    PubmedRetractionInfo {
                                        pmid: current_pmid.clone(),
                                        ..PubmedRetractionInfo::default()
                                    }
                                });
                            if entry.doi.is_none() {
                                entry.doi = current_doi.take();
                            }
                            for pending in &current_reasons {
                                let code = if let Some(slug) =
                                    pending.strip_prefix("__pending_pt__:")
                                {
                                    format!("pubmed_{slug}:{current_pmid}")
                                } else if let Some(cc) = pending.strip_prefix("__pending_cc__:") {
                                    format!("pubmed_{cc}:{current_pmid}")
                                } else {
                                    pending.clone()
                                };
                                if !entry.reasons.contains(&code) {
                                    entry.reasons.push(code);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
}

/// Batch-checks PubMed `efetch` (100 PMIDs per request) for `Retracted Publication`,
/// `Expression of Concern`, `Withdrawn`, `RetractionIn`, `ExpressionOfConcernIn`, and DOI metadata.
pub async fn fetch_pubmed_retraction_statuses(
    transport: &dyn HttpTransport,
    pmids: &[String],
    ncbi_api_key: Option<&str>,
) -> BTreeMap<String, PubmedRetractionInfo> {
    let mut result_map: BTreeMap<String, PubmedRetractionInfo> = BTreeMap::new();
    let unique_pmids: Vec<String> = pmids
        .iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| (4..=10).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if unique_pmids.is_empty() {
        return result_map;
    }

    let email = encode_uri_component(POLITE_POOL_MAILTO);
    let key_suffix = ncbi_api_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(String::new, |k| {
            format!("&api_key={}", encode_uri_component(k))
        });

    for chunk in unique_pmids.chunks(100) {
        let url = format!(
            "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi?db=pubmed&id={}&retmode=xml&tool=chairside&email={email}{key_suffix}",
            encode_uri_component(&chunk.join(","))
        );
        let req = HttpRequest::get(url)
            .with_header("Accept", "application/xml, text/xml, application/json");

        let res = match safe_fetch(transport, req, SafeFetchOptions::default()).await {
            Ok(r) => r,
            Err(err) => {
                for pmid in chunk {
                    result_map
                        .entry(pmid.clone())
                        .or_insert_with(|| PubmedRetractionInfo {
                            pmid: pmid.clone(),
                            ..PubmedRetractionInfo::default()
                        })
                        .warnings
                        .push(format!("pubmed_lookup_failed:{err}"));
                }
                continue;
            }
        };

        if !res.is_success() {
            for pmid in chunk {
                result_map
                    .entry(pmid.clone())
                    .or_insert_with(|| PubmedRetractionInfo {
                        pmid: pmid.clone(),
                        ..PubmedRetractionInfo::default()
                    })
                    .warnings
                    .push(format!("pubmed_http_{}:{pmid}", res.status));
            }
            continue;
        }

        let trimmed = res.body.trim_start();
        if trimmed.starts_with('{') {
            if let Ok(json_val) = serde_json::from_str::<Value>(trimmed)
                && let Some(res_obj) = json_val.get("result").and_then(Value::as_object)
            {
                for pmid in chunk {
                    let Some(item) = res_obj.get(pmid) else {
                        continue;
                    };
                    let entry =
                        result_map
                            .entry(pmid.clone())
                            .or_insert_with(|| PubmedRetractionInfo {
                                pmid: pmid.clone(),
                                ..PubmedRetractionInfo::default()
                            });
                    if let Some(pts) = item.get("pubtype").and_then(Value::as_array) {
                        for pt in pts.iter().filter_map(Value::as_str) {
                            if re_is_match(&PUBMED_RETRACTED_TYPE_RE, pt) {
                                let code = format!("pubmed_{}:{pmid}", slugify_pubmed_type(pt));
                                if !entry.reasons.contains(&code) {
                                    entry.reasons.push(code);
                                }
                            }
                        }
                    }
                    if let Some(aids) = item.get("articleids").and_then(Value::as_array) {
                        for aid in aids {
                            let is_doi = aid
                                .get("idtype")
                                .and_then(Value::as_str)
                                .is_some_and(|t| t.eq_ignore_ascii_case("doi"));
                            if is_doi
                                && let Some(val) = aid
                                    .get("value")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            {
                                entry.doi = Some(val.to_ascii_lowercase());
                                break;
                            }
                        }
                    }
                }
            }
            continue;
        }

        parse_pubmed_retraction_xml_into(&res.body, &mut result_map);
    }

    result_map
}

/// Fallback DOI & retraction lookup via Europe PMC REST Search (`EXT_ID:{pmid} AND SRC:MED`).
pub async fn resolve_doi_and_status_from_europe_pmc(
    transport: &dyn HttpTransport,
    pmid: &str,
) -> (Option<String>, Vec<String>, Vec<String>) {
    let url = format!(
        "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=EXT_ID:{}%20AND%20SRC:MED&format=json&resultType=core",
        encode_uri_component(pmid)
    );
    let req = HttpRequest::get(url).with_header("Accept", "application/json");

    let res = match safe_fetch(transport, req, SafeFetchOptions::default()).await {
        Ok(r) => r,
        Err(err) => {
            return (
                None,
                Vec::new(),
                vec![format!("europepmc_lookup_failed:{err}")],
            );
        }
    };
    if !res.is_success() {
        return (
            None,
            Vec::new(),
            vec![format!("europepmc_http_{}:{pmid}", res.status)],
        );
    }

    let Ok(val) = serde_json::from_str::<Value>(&res.body) else {
        return (
            None,
            Vec::new(),
            vec![String::from("europepmc_lookup_failed:invalid_json")],
        );
    };
    let Some(records) = val
        .get("resultList")
        .and_then(|rl| rl.get("result"))
        .and_then(Value::as_array)
    else {
        return (None, Vec::new(), Vec::new());
    };

    let rec_opt = records
        .iter()
        .find(|r| r.get("pmid").and_then(Value::as_str) == Some(pmid))
        .or_else(|| records.first());
    let Some(rec) = rec_opt else {
        return (None, Vec::new(), Vec::new());
    };

    let doi = rec
        .get("doi")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let mut reasons = Vec::new();
    if rec.get("isRetracted").and_then(Value::as_str) == Some("Y") {
        reasons.push(format!("europepmc_retracted:{pmid}"));
    }
    if let Some(pts) = rec
        .get("pubTypeList")
        .and_then(|p| p.get("pubType"))
        .and_then(Value::as_array)
    {
        for pt in pts.iter().filter_map(Value::as_str) {
            if re_is_match(&PUBMED_RETRACTED_TYPE_RE, pt) {
                let code = format!("europepmc_{}:{pmid}", slugify_pubmed_type(pt));
                if !reasons.contains(&code) {
                    reasons.push(code);
                }
            }
        }
    }

    (doi, reasons, Vec::new())
}

/// Parses the FDA Withdrawn Cancer Accelerated Approvals HTML table using the `scraper` crate.
#[must_use]
pub fn parse_fda_withdrawn_approvals_html(html: &str) -> Vec<WithdrawnFdaApproval> {
    if html.is_empty() || !html.to_ascii_lowercase().contains("<tr") {
        return Vec::new();
    }

    let cleaned_html = {
        let s1 = re_replace_all(&SCRIPT_STRIP_RE, html, " ");
        re_replace_all(&STYLE_STRIP_RE, &s1, " ").into_owned()
    };
    let doc = Html::parse_document(&cleaned_html);
    let (Ok(tr_sel), Ok(th_sel), Ok(td_sel), Ok(a_sel)) = (
        Selector::parse("tr"),
        Selector::parse("th"),
        Selector::parse("td"),
        Selector::parse("a[href]"),
    ) else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    for tr in doc.select(&tr_sel) {
        if tr.select(&th_sel).next().is_some() {
            continue;
        }
        let cells: Vec<String> = tr
            .select(&td_sel)
            .map(|td| strip_html(&td.inner_html()))
            .collect();
        if cells.len() < 2 {
            continue;
        }

        let drug_raw = cells[0].clone();
        let indication_raw = cells[1].clone();
        if drug_raw.is_empty() || re_is_match(&DRUG_HEADER_ROW_RE, &drug_raw) {
            continue;
        }

        let mut drug_tokens_set = Vec::new();
        let mut add_drug_tok = |tok: String| {
            if tok.len() >= 4
                && !DRUG_NOISE_TOKENS.contains(&tok.as_str())
                && !drug_tokens_set.contains(&tok)
            {
                drug_tokens_set.push(tok);
            }
        };

        let segs: Vec<&str> = match DRUG_SEGMENT_SPLIT_RE.as_ref() {
            Some(re) => re.split(&drug_raw).collect(),
            None => vec![drug_raw.as_str()],
        };
        for seg in segs {
            let cleaned_seg = seg.trim().to_ascii_lowercase();
            add_drug_tok(cleaned_seg.clone());
            for word in cleaned_seg.split_whitespace() {
                let clean_word: String = word
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                add_drug_tok(clean_word);
            }
        }

        let mut indication_tokens = Vec::new();
        for word in indication_raw
            .to_ascii_lowercase()
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        {
            if word.len() >= 4
                && !INDICATION_NOISE_TOKENS.contains(&word)
                && !indication_tokens.iter().any(|w| w == word)
            {
                indication_tokens.push(word.to_owned());
            }
        }

        let mut urls = Vec::new();
        for anchor in tr.select(&a_sel) {
            if let Some(href) = anchor.value().attr("href")
                && let Some(norm) = normalize_url_for_comparison(href)
                && !urls.contains(&norm)
            {
                urls.push(norm);
            }
        }

        let withdrawn_date = cells
            .iter()
            .skip(2)
            .rfind(|t| re_is_match(&WITHDRAWN_DATE_CELL_RE, t))
            .cloned();

        if drug_tokens_set.is_empty() && urls.is_empty() {
            continue;
        }

        entries.push(WithdrawnFdaApproval {
            drug_raw,
            drug_tokens: drug_tokens_set,
            indication_raw,
            indication_tokens,
            urls,
            withdrawn_date,
        });
    }

    entries
}

/// Result of fetching and scraping [`FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdaWithdrawnFetchResult {
    pub ok: bool,
    pub error: Option<String>,
    pub entries: Vec<WithdrawnFdaApproval>,
    pub warnings: Vec<String>,
}

async fn fetch_trusted_fda_single_attempt(
    transport: &dyn HttpTransport,
    initial_url: &str,
) -> Result<crate::http::HttpResponse, PipelineError> {
    let mut current_url = initial_url.to_owned();
    let max_redirects = 5usize;

    for hop in 0..=max_redirects {
        let validated = validate_public_https_url(&current_url)?;
        let host = validated.host_str().unwrap_or("");
        if !is_trusted_fda_host(host) {
            return Err(PipelineError::UnsafeUrl(crate::error::UnsafeUrlError::new(
                format!("FDA withdrawn approvals fetch left fda.gov host: {host}"),
            )));
        }

        let req = HttpRequest::get(validated.to_string())
            .with_timeout_ms(DEFAULT_REQUEST_TIMEOUT_MS)
            .with_header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .with_header("Accept-Language", "en-US,en;q=0.9")
            .with_header("Cache-Control", "no-cache")
            .with_header("User-Agent", FDA_BROWSER_USER_AGENT);

        let res = transport.send_single_hop(req).await?;
        if (300..400).contains(&res.status) {
            let Some(location) = res.header("location").map(str::to_owned) else {
                return Err(PipelineError::Network {
                    url: validated.to_string(),
                    is_timeout: false,
                    message: format!("Redirect ({}) missing Location header", res.status),
                });
            };
            if hop >= max_redirects {
                return Err(PipelineError::UnsafeUrl(crate::error::UnsafeUrlError::new(
                    format!("Too many redirects fetching {initial_url}"),
                )));
            }
            let mut next_url = validated.join(location.trim()).map_err(|_| {
                PipelineError::UnsafeUrl(crate::error::UnsafeUrlError::new(format!(
                    "Invalid redirect Location header: {location}"
                )))
            })?;
            if next_url.scheme() == "http" && next_url.host_str().is_some_and(is_trusted_fda_host) {
                let _ = next_url.set_scheme("https");
            }
            current_url = next_url.to_string();
            continue;
        }
        return Ok(res);
    }

    let _ = DEFAULT_MAX_REDIRECTS;
    Err(PipelineError::UnsafeUrl(crate::error::UnsafeUrlError::new(
        format!("Too many redirects fetching {initial_url}"),
    )))
}

/// Fetches and parses [`FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL`] with `0273c97` Akamai HTTP 401
/// retry + browser headers and WAF challenge detection.
pub async fn fetch_fda_withdrawn_approvals(
    transport: &dyn HttpTransport,
    sleeper: &dyn Sleeper,
    retry_delay_ms: u64,
) -> FdaWithdrawnFetchResult {
    for attempt in 0..2usize {
        let res = match fetch_trusted_fda_single_attempt(
            transport,
            FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
        )
        .await
        {
            Ok(r) => r,
            Err(err) => {
                let code = format!("fda_withdrawn_table_failed:{err}");
                return FdaWithdrawnFetchResult {
                    ok: false,
                    error: Some(code.clone()),
                    entries: Vec::new(),
                    warnings: vec![code],
                };
            }
        };

        if !res.is_success() {
            let retryable =
                res.status == 401 || res.status == 403 || res.status == 429 || res.status >= 500;
            if attempt == 0 && retryable {
                if retry_delay_ms > 0 {
                    sleeper.sleep_ms(retry_delay_ms).await;
                }
                continue;
            }
            let code = format!("fda_withdrawn_table_http_{}", res.status);
            return FdaWithdrawnFetchResult {
                ok: false,
                error: Some(code.clone()),
                entries: Vec::new(),
                warnings: vec![code],
            };
        }

        if re_is_match(&FDA_CHALLENGE_PAGE_RE, &res.body)
            && !res.body.to_ascii_lowercase().contains("<table")
        {
            if attempt == 0 {
                if retry_delay_ms > 0 {
                    sleeper.sleep_ms(retry_delay_ms).await;
                }
                continue;
            }
            let code = String::from("fda_withdrawn_table_blocked_by_waf");
            return FdaWithdrawnFetchResult {
                ok: false,
                error: Some(code.clone()),
                entries: Vec::new(),
                warnings: vec![code],
            };
        }

        let entries = parse_fda_withdrawn_approvals_html(&res.body);
        if entries.is_empty() {
            let code = String::from("fda_withdrawn_table_zero_rows_parsed");
            return FdaWithdrawnFetchResult {
                ok: false,
                error: Some(code.clone()),
                entries: Vec::new(),
                warnings: vec![code],
            };
        }

        return FdaWithdrawnFetchResult {
            ok: true,
            error: None,
            entries,
            warnings: Vec::new(),
        };
    }

    let code = String::from("fda_withdrawn_table_failed:exhausted_retries");
    FdaWithdrawnFetchResult {
        ok: false,
        error: Some(code.clone()),
        entries: Vec::new(),
        warnings: vec![code],
    }
}

fn contains_ascii_word_boundary_ci(haystack_lower: &str, token_lower: &str) -> bool {
    if token_lower.is_empty() {
        return false;
    }
    let bytes = haystack_lower.as_bytes();
    let is_word_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    let mut start = 0usize;
    while let Some(rel) = haystack_lower[start..].find(token_lower) {
        let idx = start + rel;
        let end = idx + token_lower.len();
        let left_ok = idx == 0 || !is_word_byte(bytes[idx - 1]);
        let right_ok = end == bytes.len() || !is_word_byte(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn has_sclc_mention(text: &str) -> bool {
    let masked = re_replace_all(&NSCLC_PHRASE_MASK_RE, text, " ");
    re_is_match(&SCLC_AFTER_MASK_RE, &masked)
}

/// Matches a published `US_FDA` accelerated-approval story against parsed [`WithdrawnFdaApproval`]
/// table entries (by exact normalized URL or drug + indication token match with NSCLC/SCLC disambiguation).
#[must_use]
pub fn match_fda_withdrawn_approval<'a>(
    story: &PublishedStorySweepRow,
    entries: &'a [WithdrawnFdaApproval],
) -> Option<&'a WithdrawnFdaApproval> {
    if entries.is_empty() {
        return None;
    }
    if let Some(ref jur) = story.jurisdiction
        && !jur.is_empty()
        && jur != "US_FDA"
    {
        return None;
    }

    let story_text = [
        story.headline.as_str(),
        story.why_it_matters.as_deref().unwrap_or(""),
        story.layer_two_body.as_deref().unwrap_or(""),
        story.study_context.as_deref().unwrap_or(""),
    ]
    .join(" ");

    if let Some(ref pathway) = story.approval_pathway
        && !pathway.is_empty()
    {
        if pathway != "accelerated" {
            return None;
        }
    } else if !re_is_match(&ACCELERATED_APPROVAL_TEXT_RE, &story_text) {
        return None;
    }

    let story_url_norm = normalize_url_for_comparison(&story.primary_source_url);
    let story_lower = story_text.to_ascii_lowercase();
    let story_has_nsclc = re_is_match(&NSCLC_RE, &story_text);
    let story_has_sclc = has_sclc_mention(&story_text);

    for entry in entries {
        if let Some(ref s_url) = story_url_norm
            && entry.urls.contains(s_url)
        {
            return Some(entry);
        }

        let drug_matched = entry
            .drug_tokens
            .iter()
            .any(|tok| contains_ascii_word_boundary_ci(&story_lower, tok));
        if !drug_matched {
            continue;
        }

        let entry_has_nsclc = re_is_match(&NSCLC_RE, &entry.indication_raw);
        let entry_has_sclc = has_sclc_mention(&entry.indication_raw);
        if entry_has_sclc && !entry_has_nsclc && !story_has_sclc {
            continue;
        }
        if entry_has_nsclc && !entry_has_sclc && !story_has_nsclc {
            continue;
        }

        if !entry.indication_tokens.is_empty() {
            let ind_matched = entry
                .indication_tokens
                .iter()
                .any(|tok| contains_ascii_word_boundary_ci(&story_lower, tok));
            if !ind_matched {
                continue;
            }
        }

        return Some(entry);
    }

    None
}

/// Shared per-run context passed into [`sweep_published_story`].
#[derive(Debug, Clone, Default)]
pub struct SweepStoryContext {
    pub pubmed_by_pmid: Option<BTreeMap<String, PubmedRetractionInfo>>,
    pub fda_withdrawn: Vec<WithdrawnFdaApproval>,
    pub fda_warnings: Vec<String>,
    pub ncbi_api_key: Option<String>,
}

/// Sweeps a single published clear story across all 4 retraction, withdrawal, shortage-resolution,
/// and HTTPS liveness channels.
pub async fn sweep_published_story(
    transport: &dyn HttpTransport,
    story: &PublishedStorySweepRow,
    now: DateTime<Utc>,
    context: &SweepStoryContext,
) -> RetractionSweepOutcome {
    let mut reasons: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = context.fda_warnings.clone();
    let mut diagnostic_notes: Vec<String> = Vec::new();

    let text_context = format!(
        "{} {}",
        story.primary_source_url,
        story.study_context.as_deref().unwrap_or("")
    );
    let mut doi = story
        .extracted_ids
        .as_ref()
        .and_then(|e| e.doi.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| extract_doi(&text_context));
    let pmid = story
        .extracted_ids
        .as_ref()
        .and_then(|e| e.pmid.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| extract_pmid(&text_context));
    let mut resolved_doi: Option<String> = None;

    // Channel (a): Primary source HTTPS liveness
    let liveness = check_url_https_liveness(transport, &story.primary_source_url).await;
    reasons.extend(liveness.reasons);
    warnings.extend(liveness.warnings);

    // Channel (c): PubMed retraction check + DOI resolution for DOI-less PMID stories
    if let Some(ref pmid_val) = pmid {
        let owned_single_map;
        let pm_info = if let Some(ref batch_map) = context.pubmed_by_pmid {
            batch_map.get(pmid_val)
        } else {
            owned_single_map = fetch_pubmed_retraction_statuses(
                transport,
                std::slice::from_ref(pmid_val),
                context.ncbi_api_key.as_deref(),
            )
            .await;
            owned_single_map.get(pmid_val)
        };

        if let Some(info) = pm_info {
            reasons.extend(info.reasons.clone());
            warnings.extend(info.warnings.clone());
            if doi.is_none()
                && let Some(ref found_doi) = info.doi
            {
                doi = Some(found_doi.clone());
                resolved_doi = Some(found_doi.clone());
            }
        }

        if doi.is_none() {
            let (epmc_doi, epmc_reasons, epmc_warnings) =
                resolve_doi_and_status_from_europe_pmc(transport, pmid_val).await;
            reasons.extend(epmc_reasons);
            warnings.extend(epmc_warnings);
            if let Some(found_doi) = epmc_doi {
                doi = Some(found_doi.clone());
                resolved_doi = Some(found_doi);
            }
        }
    }

    // Channel (b): Crossref / Retraction Watch DOI check
    if let Some(ref doi_val) = doi {
        let crossref = check_crossref_integrity(transport, doi_val).await;
        reasons.extend(crossref.reasons);
        warnings.extend(crossref.warnings);
    }

    // Channel (d): FDA Withdrawn Accelerated Approvals + openFDA Drug Shortages + ClinicalTrials.gov v2
    if !context.fda_withdrawn.is_empty()
        && let Some(matched) = match_fda_withdrawn_approval(story, &context.fda_withdrawn)
    {
        reasons.push(format!(
            "fda_accelerated_approval_withdrawn:{}",
            matched.drug_raw
        ));
    }

    let shortage_check = check_fda_shortage_resolution(transport, &story.primary_source_url).await;
    reasons.extend(shortage_check.reasons);
    warnings.extend(shortage_check.warnings);
    if let Some(note) = shortage_check.diagnostic_note {
        diagnostic_notes.push(note);
    }

    let mut nct_set = BTreeSet::new();
    if let Some(ref ext) = story.extracted_ids {
        if let Some(ref ncts) = ext.nct_ids {
            for n in ncts {
                let clean = n.trim().to_ascii_uppercase();
                if !clean.is_empty() {
                    nct_set.insert(clean);
                }
            }
        }
        if let Some(ref single) = ext.nct_id {
            let clean = single.trim().to_ascii_uppercase();
            if !clean.is_empty() {
                nct_set.insert(clean);
            }
        }
    }
    for n in extract_all_nct_ids(&text_context) {
        nct_set.insert(n);
    }

    for nct_id in nct_set {
        let trial = check_clinical_trial_integrity(transport, &nct_id).await;
        reasons.extend(trial.reasons);
        warnings.extend(trial.warnings);
    }

    let dedup_vec = |items: Vec<String>| -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for item in items {
            if seen.insert(item.clone()) {
                out.push(item);
            }
        }
        out
    };

    let deduped_reasons = dedup_vec(reasons);
    let deduped_warnings = dedup_vec(warnings);
    let deduped_notes = dedup_vec(diagnostic_notes);

    RetractionSweepOutcome {
        story_id: story.id.clone(),
        compromised: !deduped_reasons.is_empty(),
        reasons: deduped_reasons,
        warnings: deduped_warnings,
        diagnostic_notes: deduped_notes,
        resolved_doi,
        checked_at: now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    }
}

/// Structured JSON report emitted by `chairside-pipeline check-retractions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetractionRunReport {
    pub status: String,
    pub degraded: bool,
    pub channel_failures: Vec<String>,
    pub fda_withdrawn_count: usize,
    pub fda_warnings: Vec<String>,
    pub dry_run: bool,
    pub swept: usize,
    pub flagged: usize,
    pub clear: usize,
    pub skipped_unchecked: usize,
    pub backfilled_dois: usize,
    pub outcomes: Vec<RetractionSweepOutcome>,
}

impl RetractionRunReport {
    /// Returns `true` when the FDA Withdrawn Accelerated Approvals channel degraded (`0273c97` parity).
    #[must_use]
    pub fn should_fail_exit(&self) -> bool {
        self.degraded || !self.fda_warnings.is_empty() || self.fda_withdrawn_count == 0
    }
}

/// Options controlling [`run_check_retractions`].
#[derive(Debug, Clone)]
pub struct RetractionOptions {
    pub batch_size: usize,
    pub dry_run: bool,
    pub fda_retry_delay_ms: u64,
    pub ncbi_api_key: Option<String>,
    pub now: DateTime<Utc>,
}

impl Default for RetractionOptions {
    fn default() -> Self {
        let ncbi_api_key = std::env::var("NCBI_API_KEY")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Self {
            batch_size: DEFAULT_RETRACTION_BATCH_SIZE,
            dry_run: false,
            fda_retry_delay_ms: 1_500,
            ncbi_api_key,
            now: Utc::now(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CandidateHydrateRow {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    extracted_ids: Option<StoryExtractedIds>,
}

/// Executes the complete `chairside-pipeline check-retractions` subcommand across published clear stories.
#[allow(clippy::too_many_lines)]
pub async fn run_check_retractions(
    store: &dyn SupabaseStore,
    transport: Arc<dyn HttpTransport>,
    sleeper: &dyn Sleeper,
    options: &RetractionOptions,
) -> Result<RetractionRunReport, PipelineError> {
    let is_dry_run = options.dry_run || store.is_dry_run();
    let batch_size = options.batch_size.clamp(1, MAX_RETRACTION_BATCH_SIZE);

    let select_query = format!(
        "status=eq.published&retraction_status=eq.clear&order=retraction_checked_at.asc.nullsfirst&limit={batch_size}"
    );
    let mut stories: Vec<PublishedStorySweepRow> =
        supabase_select(store, "stories", &select_query).await?;

    // Batch-hydrate `extracted_ids` from `raw_candidates` for stories missing inline `extracted_ids`.
    let candidate_ids: Vec<String> = stories
        .iter()
        .filter(|s| s.extracted_ids.is_none())
        .filter_map(|s| s.raw_candidate_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut hydrated_map: BTreeMap<String, StoryExtractedIds> = BTreeMap::new();
    for chunk in candidate_ids.chunks(100) {
        let encoded_list = chunk
            .iter()
            .map(|id| encode_uri_component(id))
            .collect::<Vec<_>>()
            .join(",");
        let q = format!("select=id,extracted_ids&id=in.({encoded_list})");
        if let Ok(rows) = supabase_select::<CandidateHydrateRow>(store, "raw_candidates", &q).await
        {
            let row_count = rows.len();
            for row in rows {
                if let Some(ext) = row.extracted_ids {
                    if let Some(id) = row.id {
                        hydrated_map.insert(id, ext);
                    } else if row_count == 1 && chunk.len() == 1 {
                        hydrated_map.insert(chunk[0].clone(), ext);
                    }
                }
            }
        }
    }

    for story in &mut stories {
        if story.extracted_ids.is_none()
            && let Some(ref rcid) = story.raw_candidate_id
            && let Some(ext) = hydrated_map.get(rcid)
        {
            story.extracted_ids = Some(ext.clone());
        }
    }

    // Batch PubMed retraction & DOI lookup across all discovered PMIDs
    let all_pmids: Vec<String> = stories
        .iter()
        .filter_map(|s| {
            s.extracted_ids
                .as_ref()
                .and_then(|e| e.pmid.as_deref())
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    extract_pmid(&format!(
                        "{} {}",
                        s.primary_source_url,
                        s.study_context.as_deref().unwrap_or("")
                    ))
                })
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let pubmed_by_pmid = fetch_pubmed_retraction_statuses(
        transport.as_ref(),
        &all_pmids,
        options.ncbi_api_key.as_deref(),
    )
    .await;

    // Scrape FDA Withdrawn Cancer Accelerated Approvals table once per run
    let fda_result =
        fetch_fda_withdrawn_approvals(transport.as_ref(), sleeper, options.fda_retry_delay_ms)
            .await;
    let mut channel_failures = Vec::new();
    if !fda_result.ok {
        channel_failures.push(
            fda_result
                .error
                .clone()
                .unwrap_or_else(|| String::from("fda_withdrawn_approvals_unavailable")),
        );
    }

    let shared_ctx = Arc::new(SweepStoryContext {
        pubmed_by_pmid: Some(pubmed_by_pmid),
        fda_withdrawn: fda_result.entries.clone(),
        fda_warnings: fda_result.warnings.clone(),
        ncbi_api_key: options.ncbi_api_key.clone(),
    });

    let semaphore = Arc::new(Semaphore::new(RETRACTION_CONCURRENCY));
    let mut handles = Vec::with_capacity(stories.len());
    for story in &stories {
        let sem = Arc::clone(&semaphore);
        let tr = Arc::clone(&transport);
        let st = story.clone();
        let ctx_ref = Arc::clone(&shared_ctx);
        let now_dt = options.now;
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            sweep_published_story(tr.as_ref(), &st, now_dt, ctx_ref.as_ref()).await
        }));
    }

    let now_iso = options
        .now
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut outcomes = Vec::with_capacity(stories.len());
    for (idx, handle) in handles.into_iter().enumerate() {
        match handle.await {
            Ok(outcome) => outcomes.push(outcome),
            Err(join_err) => outcomes.push(RetractionSweepOutcome {
                story_id: stories[idx].id.clone(),
                compromised: false,
                reasons: Vec::new(),
                warnings: vec![format!("sweep_error:{join_err}")],
                diagnostic_notes: Vec::new(),
                resolved_doi: None,
                checked_at: now_iso.clone(),
            }),
        }
    }

    let mut flagged = 0usize;
    let mut clear = 0usize;
    let mut skipped_unchecked = 0usize;
    let mut backfilled_dois = 0usize;

    for (story, outcome) in stories.iter().zip(outcomes.iter()) {
        if !is_dry_run
            && let (Some(resolved_doi), Some(rcid)) = (
                outcome.resolved_doi.as_deref(),
                story.raw_candidate_id.as_deref(),
            )
        {
            let mut merged_ids = story
                .extracted_ids
                .as_ref()
                .and_then(|e| serde_json::to_value(e).ok())
                .unwrap_or_else(|| json!({}));
            if let Some(obj) = merged_ids.as_object_mut() {
                obj.insert(String::from("doi"), Value::String(resolved_doi.to_owned()));
            }
            let rcid_query = format!("id=eq.{}", encode_uri_component(rcid));
            if store
                .update_raw(
                    "raw_candidates",
                    &rcid_query,
                    json!({ "extracted_ids": merged_ids }),
                )
                .await
                .is_ok()
            {
                backfilled_dois += 1;
            }
        }

        if outcome.compromised {
            flagged += 1;
            if !is_dry_run {
                let story_query = format!("id=eq.{}", encode_uri_component(&story.id));
                store
                    .update_raw(
                        "stories",
                        &story_query,
                        json!({
                            "retraction_status": "flagged",
                            "retraction_checked_at": outcome.checked_at,
                        }),
                    )
                    .await?;

                let mut raw_llm_json = json!({
                    "sweep": "check-retractions",
                    "checked_at": outcome.checked_at,
                    "reasons": outcome.reasons,
                    "resolved_doi": outcome.resolved_doi,
                });
                if !outcome.diagnostic_notes.is_empty()
                    && let Some(obj) = raw_llm_json.as_object_mut()
                {
                    obj.insert(
                        String::from("diagnostic_notes"),
                        serde_json::to_value(&outcome.diagnostic_notes)?,
                    );
                    obj.insert(
                        String::from("reasoning"),
                        Value::String(outcome.diagnostic_notes.join(" ")),
                    );
                }

                store
                    .insert_raw(
                        "curation_audit_logs",
                        json!({
                            "raw_candidate_id": story.raw_candidate_id,
                            "story_id": story.id,
                            "evidence_stage_score": 0,
                            "human_relevance_score": 0,
                            "readability_score": 0,
                            "constructive_hope_score": 0,
                            "hard_fail_triggered": true,
                            "hard_fail_reasons": outcome.reasons,
                            "validator_warnings": outcome.warnings,
                            "raw_llm_json": raw_llm_json,
                        }),
                        InsertOptions {
                            returning: false,
                            on_conflict: None,
                            ignore_duplicates: false,
                        },
                    )
                    .await?;
            }
        } else {
            let story_requires_fda_channel = story.approval_pathway.as_deref()
                == Some("accelerated")
                || ((story.jurisdiction.as_deref() == Some("US_FDA")
                    || story
                        .primary_source_url
                        .to_ascii_lowercase()
                        .contains("fda.gov"))
                    && (story
                        .approval_pathway
                        .as_deref()
                        .is_none_or(|p| p.is_empty() || p == "accelerated")));

            if !fda_result.ok && story_requires_fda_channel {
                skipped_unchecked += 1;
            } else {
                clear += 1;
                if !is_dry_run {
                    let story_query = format!("id=eq.{}", encode_uri_component(&story.id));
                    store
                        .update_raw(
                            "stories",
                            &story_query,
                            json!({ "retraction_checked_at": outcome.checked_at }),
                        )
                        .await?;
                }
            }
        }
    }

    let degraded = !channel_failures.is_empty();
    Ok(RetractionRunReport {
        status: String::from(if degraded { "degraded" } else { "ok" }),
        degraded,
        channel_failures,
        fda_withdrawn_count: fda_result.entries.len(),
        fda_warnings: fda_result.warnings,
        dry_run: is_dry_run,
        swept: stories.len(),
        flagged,
        clear,
        skipped_unchecked,
        backfilled_dois,
        outcomes,
    })
}
