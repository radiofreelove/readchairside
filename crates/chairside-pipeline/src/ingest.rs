//! Multi-lane clinical feed ingestion (`ingest-feeds/index.ts` port + `0273c97` hardenings).
//!
//! Implements all 4 verified oncology & supportive-care lanes:
//! 1. Regulatory & Safety: `openFDA` Drug Approvals + Drug Label enrichment, `openFDA` Drug
//!    Shortages, `FDA` Oncology HTML approvals (`0273c97` Akamai HTTP 401 retry + `300 ms` detail
//!    spacing), `FDA` RSS feeds, `EMA` RSS & EPAR authorization date extraction, `Health Canada`
//!    NOC & Alerts RSS, `UK MHRA` Atom & GOV.UK Search API, `NICE` Technology Appraisals HTML.
//! 2. Peer-Reviewed Literature: `PubMed` E-utilities (`esearch` -> `efetch` XML + batch Europe PMC
//!    OA license lookup + automatic Europe PMC fallback on 429/5xx), `NCBI PMC` Open-Access XML,
//!    `Europe PMC` REST JSON (22s timeout + 1 retry), and `Crossref` Works JSON.
//! 3. Clinical Trial Registry: `ClinicalTrials.gov` v2 Phase 3 posted results API.
//! 4. Public-Health & Societies: `NCI` RSS feeds + `ESMO` / `MASCC` copyright-safe primary-DOI
//!    metadata discovery.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use chairside_types::{AuthorityTier, CancerTag, ExtractedStudyIds, LicenseTier};
use chairside_validator::prefilter::ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE;
use chairside_validator::{
    PrefilterInput, count_substantive_words, is_general_feed_item, prefilter,
};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, TimeZone, Utc};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, Semaphore};
use url::Url;

use crate::dedupe::{
    ClusterWinnerDecision, DedupeResult, ResolveClusterWinnerOptions, classify_source_authority,
    compute_license_tier, compute_raw_text_purge_after, dedupe_for_candidate,
    extract_primary_study_ids, extract_study_ids, is_permissive_open_access_license,
    is_public_domain_url, preclassify_cancer_tag, resolve_cluster_winner,
    strip_non_primary_sections, titles_represent_same_story,
};
use crate::error::PipelineError;
use crate::http::{
    CHAIRSIDE_USER_AGENT, DEFAULT_REQUEST_TIMEOUT_MS, HttpRequest, HttpTransport,
    POLITE_POOL_MAILTO, SafeFetchOptions, Sleeper, fetch_fda_with_akamai_retry, is_www_fda_gov_url,
    safe_fetch,
};
use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_first, re_is_match, re_replace_all,
    re_replace_all_with,
};
use crate::sources::{SourceRecord, default_verified_source_registry};
use crate::supabase::{
    InsertOptions, SupabaseStore, build_postgrest_in_filter, encode_uri_component, supabase_select,
};

/// Maximum wall-clock budget (`105s`) for batch persistence in a single ingestion run.
pub const MAX_INGEST_WALL_CLOCK_MS: u64 = 105_000;
/// PostgREST `IN (...)` lookup chunk size.
pub const INGEST_QUERY_CHUNK_SIZE: usize = 80;
/// PostgREST `raw_candidates` batch `INSERT` chunk size.
pub const INGEST_INSERT_BATCH_SIZE: usize = 50;
/// Minimum spacing between NCBI E-utilities requests without `NCBI_API_KEY` (`380 ms`).
pub const NCBI_MIN_SPACING_NO_KEY_MS: u64 = 380;
/// Minimum spacing between NCBI E-utilities requests with `NCBI_API_KEY` (`125 ms`).
pub const NCBI_MIN_SPACING_WITH_KEY_MS: u64 = 125;
/// Spacing between `www.fda.gov` detail-page HTML fetches (`300 ms`, `0273c97`).
pub const FDA_DETAIL_FETCH_SPACING_MS: u64 = 300;
/// Retry delay on `www.fda.gov` Akamai HTTP 401/403/429/5xx (`1500 ms`, `0273c97`).
pub const FDA_AKAMAI_RETRY_DELAY_MS: u64 = 1_500;

/// Trusted regulatory, public-health, and society hosts whose legacy `http://` feed item links
/// are upgraded to `https://` (`ingest-feeds/index.ts` `HTTPS_UPGRADEABLE_HOSTS`).
pub const HTTPS_UPGRADEABLE_HOSTS: &[&str] = &[
    "www.fda.gov",
    "fda.gov",
    "www.accessdata.fda.gov",
    "www.cancer.gov",
    "cancer.gov",
    "www.ema.europa.eu",
    "ema.europa.eu",
    "www.gov.uk",
    "gov.uk",
    "recalls-rappels.canada.ca",
    "health-products.canada.ca",
    "www.canada.ca",
    "www.esmo.org",
    "esmo.org",
    "mascc.org",
    "www.mascc.org",
];

/// Trusted hosts eligible for bounded detail-page enrichment (`DETAIL_ENRICHABLE_HOSTS`).
pub const DETAIL_ENRICHABLE_HOSTS: &[&str] = &[
    "www.fda.gov",
    "fda.gov",
    "www.cancer.gov",
    "cancer.gov",
    "www.ema.europa.eu",
    "ema.europa.eu",
    "www.gov.uk",
    "gov.uk",
    "recalls-rappels.canada.ca",
    "www.esmo.org",
    "esmo.org",
    "mascc.org",
    "www.mascc.org",
];

define_regex!(CDATA_RE, r"(?s)<!\[CDATA\[(.*?)\]\]>");
define_regex!(HTML_ENTITY_RE, r"&(#x[0-9a-fA-F]+|#[0-9]+|[a-zA-Z0-9]+);");
define_regex!(SCRIPT_BLOCK_RE, r"(?is)<script(?-u:\b)[^>]*>.*?</script>");
define_regex!(STYLE_BLOCK_RE, r"(?is)<style(?-u:\b)[^>]*>.*?</style>");
define_regex!(
    NOSCRIPT_BLOCK_RE,
    r"(?is)<noscript(?-u:\b)[^>]*>.*?</noscript>"
);
define_regex!(SVG_BLOCK_RE, r"(?is)<svg(?-u:\b)[^>]*>.*?</svg>");
define_regex!(HTML_COMMENT_RE, r"(?s)<!--.*?-->");
define_regex!(HTML_TAG_RE, r"</?[a-zA-Z][^>]*>");
define_regex!(
    ENTITY_ENCODED_HTML_WRAPPER_RE,
    r"(?i)&lt;/?(?:p|div|span|br|ul|ol|li|strong|em|b|i|u|h[1-6]|table|thead|tbody|tr|td|th|img|blockquote|section|article|header|footer|hr)(?:\s+[^&<>]*)?\s*/?&gt;|&lt;a\s+href=[^&<>]*&gt;|&lt;/a&gt;"
);
define_regex!(
    BOT_WALL_MARKER_RE,
    r"(?i)(?:cf-browser-verification|cdn-cgi/challenge-platform|__cf_chl_|challenge-form|just a moment\.\.\.|attention required!|verify you are human|checking your browser before accessing|enable javascript and cookies to continue|<title[^>]*>\s*(?:just a moment|attention required|access denied|security check)(?-u:\b))"
);
define_regex!(
    HTML_ACCESS_DENIED_HEAD_RE,
    r"(?is)^(?:<!doctype\s+html|<html(?-u:\b)).{0,600}<title[^>]*>\s*access denied\s*</title>"
);
define_regex!(
    HTML_DOCTYPE_PREFIX_RE,
    r"(?is)^(?:<\?xml(?-u:\b).{0,300})?(?:<!doctype\s+html|<html(?-u:\b)|<head(?-u:\b))"
);
define_regex!(
    XHTML_NS_RE,
    r#"(?i)xmlns\s*=\s*["']http://www\.w3\.org/1999/xhtml["']"#
);
define_regex!(
    XML_FEED_ROOT_RE,
    r"(?i)^<(?:rss|feed|rdf:rdf|pubmedarticleset|pmc-articleset|esearchresult|esummaryresult)(?-u:\b)|^<!doctype\s+pmc-articleset(?-u:\b)"
);
define_regex!(
    XML_DECL_FEED_HEAD_RE,
    r"(?is)^<\?xml(?-u:\b).*?<(?:rss|feed|rdf:rdf|pubmedarticleset|pmc-articleset|esearchresult|esummaryresult)(?-u:\b)"
);
define_regex!(
    HTML_BODY_OR_DENIED_RE,
    r"(?i)<(?:html|body|head)(?-u:\b)|access denied"
);
define_regex!(
    EMA_EPAR_MARKER_RE,
    r"(?i)European\s+public\s+assessment\s+report\s*\(\s*EPAR\s*\)"
);
define_regex!(
    EMA_AUTH_DATE_RE,
    r"(?i)(?-u:\b)Date\s+of\s+authori[sz]ation\s*:\s*(?:([0-9]{1,2})/([0-9]{1,2})/([0-9]{4})|([0-9]{4})-([0-9]{2})-([0-9]{2}))(?-u:\b)"
);
define_regex!(
    ONCOLOGY_DRUG_OR_SHORTAGE_RE,
    r"(?i)(?-u:\b)(?:oncology|antineoplastic|cytotoxic|alkylating|platinum|vinca|taxane|anthracycline|antimetabolite|immunomodulat|cisplatin|carboplatin|oxaliplatin|methotrexate|fluorouracil|5-fu|cyclophosphamide|doxorubicin|paclitaxel|docetaxel|vinblastine|vincristine|etoposide|irinotecan|gemcitabine|capecitabine|temozolomide|fludarabine|azacitidine|decitabine|bortezomib|lenalidomide|filgrastim|pegfilgrastim|ondansetron|granisetron|aprepitant|leucovorin|mesna|dexrazoxane|bleomycin|dacarbazine|mitomycin|melphalan|busulfan|rituximab|trastuzumab|pembrolizumab|nivolumab|durvalumab|atezolizumab)(?-u:\b)"
);
define_regex!(
    RESTRICTIVE_CC_CHECK_RE,
    r"(?i)(?-u:\b)by[ -]?(?:nc|nd)(?-u:\b)|(?-u:\b)(?:nc|nd)(?-u:\b)|[-/](?:nc|nd)(?:(?-u:\b)|[-/]|\z)|(?-u:\b)non[ -]?commercial(?-u:\b)|(?-u:\b)no[ -]?deriv(?:ative)?s?(?-u:\b)"
);
define_regex!(
    PUBMED_SUBSET_AND_RIGHT_RE,
    r"(?i)\s*AND\s*\(\s*publisher\[sb\]\s+OR\s+inprocess\[sb\]\s*\)"
);
define_regex!(
    PUBMED_SUBSET_AND_LEFT_RE,
    r"(?i)\(\s*publisher\[sb\]\s+OR\s+inprocess\[sb\]\s*\)\s*AND\s*"
);
define_regex!(PUBMED_TA_RE, r#"(?i)("[^"]+"|[^\s()]+)\[ta\]"#);
define_regex!(
    PUBMED_QUOTED_MESH_RE,
    r#"(?i)"([^"/]+)(?:/[^"]+)?"\[MeSH\]"#
);
define_regex!(PUBMED_BARE_MESH_RE, r#"(?i)([^\s()"]+)\[MeSH\]"#);
define_regex!(PUBMED_PT_RE, r#"(?i)("[^"]+"|[^\s()]+)\[pt\]"#);
define_regex!(PUBMED_TI_RE, r#"(?i)("[^"]+"|[^\s()]+)\[ti\]"#);
define_regex!(PUBMED_TIAB_RE, r#"(?i)("[^"]+"|[^\s()]+)\[tiab\]"#);
define_regex!(
    FDA_HUB_EXCLUDED_PATH_RE,
    r"(?i)/drugs/(?:cancer-approvals|development-approval-process-drugs)/?$|/drugs/cancer-approvals/(?:oncology-cancerhematologic-malignancies-approval-notifications|ongoing-cancer-accelerated-approvals|verified-clinical-benefit-cancer-accelerated-approvals|withdrawn-cancer-accelerated-approvals|other-cancer-accelerated-approvals)/?$"
);
define_regex!(
    INLINE_DATE_EXTRACT_RE,
    r"(?i)(?-u:\b)([0-9]{4}-[0-9]{2}-[0-9]{2}|[0-9]{1,2}/[0-9]{1,2}/[0-9]{4}|(?:January|February|March|April|May|June|July|August|September|October|November|December|Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\.?\s+[0-9]{1,2},\s+[0-9]{4})(?-u:\b)"
);
define_regex!(
    DETAIL_VISIBLE_DATE_RE,
    r"(?i)(?-u:\b)(?:Published(?:\s+online)?|Date\s+of\s+issue|Content\s+current\s+as\s+of|Release\s+Date)\s*:?\s*([0-9]{1,2}\s+[A-Za-z]{3,9}\s+[0-9]{4}|[A-Za-z]{3,9}\s+[0-9]{1,2},\s*[0-9]{4}|[0-9]{4}-[0-9]{2}-[0-9]{2}|[0-9]{1,2}/[0-9]{1,2}/[0-9]{4})(?-u:\b)"
);
define_regex!(NICE_TA_ID_RE, r"(?i)/guidance/(ta[0-9]+)");

/// Returns all static regexes declared in `ingest.rs` for compile-time unit test verification.
#[doc(hidden)]
#[must_use]
pub fn all_ingest_regexes() -> Vec<&'static CompiledRegex> {
    vec![
        &CDATA_RE,
        &HTML_ENTITY_RE,
        &SCRIPT_BLOCK_RE,
        &STYLE_BLOCK_RE,
        &NOSCRIPT_BLOCK_RE,
        &SVG_BLOCK_RE,
        &HTML_COMMENT_RE,
        &HTML_TAG_RE,
        &ENTITY_ENCODED_HTML_WRAPPER_RE,
        &BOT_WALL_MARKER_RE,
        &HTML_ACCESS_DENIED_HEAD_RE,
        &HTML_DOCTYPE_PREFIX_RE,
        &XHTML_NS_RE,
        &XML_FEED_ROOT_RE,
        &XML_DECL_FEED_HEAD_RE,
        &HTML_BODY_OR_DENIED_RE,
        &EMA_EPAR_MARKER_RE,
        &EMA_AUTH_DATE_RE,
        &ONCOLOGY_DRUG_OR_SHORTAGE_RE,
        &RESTRICTIVE_CC_CHECK_RE,
        &PUBMED_SUBSET_AND_RIGHT_RE,
        &PUBMED_SUBSET_AND_LEFT_RE,
        &PUBMED_TA_RE,
        &PUBMED_QUOTED_MESH_RE,
        &PUBMED_BARE_MESH_RE,
        &PUBMED_PT_RE,
        &PUBMED_TI_RE,
        &PUBMED_TIAB_RE,
        &FDA_HUB_EXCLUDED_PATH_RE,
        &INLINE_DATE_EXTRACT_RE,
        &DETAIL_VISIBLE_DATE_RE,
        &NICE_TA_ID_RE,
    ]
}

/// Expected upstream payload format for [`is_html_bot_wall`] and [`fetch_with_timeout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedContentKind {
    Xml,
    Json,
    Html,
}

/// Normalized feed or API item before prefiltering and deduplication.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    pub title: String,
    pub url: String,
    pub text: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub external_id: Option<String>,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub source_name: Option<String>,
    #[serde(default)]
    pub feed_url: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub is_general_feed: Option<bool>,
    #[serde(default)]
    pub is_guideline: Option<bool>,
    #[serde(default)]
    pub jurisdiction: Option<String>,
    #[serde(default)]
    pub is_public_domain: Option<bool>,
    #[serde(default)]
    pub is_open_access: Option<bool>,
    #[serde(default)]
    pub license_tier: Option<LicenseTier>,
    #[serde(default)]
    pub extracted_ids: Option<ExtractedStudyIds>,
}

/// Prefilter-passing candidate enriched with dedupe key, cluster key, authority rank,
/// license tier, and topic pre-classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptCandidate {
    pub item: FeedItem,
    pub dedupe_key: String,
    pub story_cluster_key: String,
    pub extracted_ids: ExtractedStudyIds,
    pub authority_tier: AuthorityTier,
    pub authority_rank: u8,
    pub suppressed_by_cluster: bool,
    pub license_tier: LicenseTier,
    pub preclassified_cancer_tag: CancerTag,
}

/// Counts of fetched, kept, dropped, and cluster-suppressed items from [`plan_ingestion`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestSummary {
    pub fetched: usize,
    pub kept: usize,
    pub dropped: usize,
    pub suppressed_duplicates: usize,
    pub drop_reasons: BTreeMap<String, usize>,
}

/// Output of [`plan_ingestion`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedIngestion {
    pub kept: Vec<KeptCandidate>,
    pub summary: IngestSummary,
}

fn lookup_named_entity(name: &str) -> Option<&'static str> {
    match name {
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "nbsp" | "thinsp" | "ensp" | "emsp" => Some(" "),
        "ndash" | "mdash" | "minus" => Some("-"),
        "lsquo" | "rsquo" => Some("'"),
        "ldquo" | "rdquo" => Some("\""),
        "ge" => Some(">="),
        "le" => Some("<="),
        "plusmn" => Some("\u{00B1}"),
        "times" => Some("\u{00D7}"),
        "micro" => Some("\u{00B5}"),
        "alpha" => Some("\u{03B1}"),
        "beta" => Some("\u{03B2}"),
        "gamma" => Some("\u{03B3}"),
        "delta" => Some("\u{03B4}"),
        "deg" => Some("\u{00B0}"),
        "sup2" => Some("\u{00B2}"),
        "sup3" => Some("\u{00B3}"),
        "middot" => Some("\u{00B7}"),
        "hellip" => Some("..."),
        _ => None,
    }
}

/// Decodes named, decimal, and hexadecimal HTML/XML character entities in up to 2 passes
/// so double-escaped RSS entities (e.g. `&amp;ge;` -> `>=`) decode cleanly.
#[must_use]
pub fn decode_html_entities(input: &str) -> String {
    let mut current = input.to_owned();
    for _ in 0..2 {
        let next = re_replace_all_with(&HTML_ENTITY_RE, &current, |caps| {
            let Some(m) = caps.get(1) else {
                return caps
                    .get(0)
                    .map_or_else(String::new, |c| c.as_str().to_owned());
            };
            let entity = m.as_str();
            if let Some(hex_str) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                if let Ok(code) = u32::from_str_radix(hex_str, 16)
                    && code > 0
                    && let Some(ch) = char::from_u32(code)
                {
                    return ch.to_string();
                }
            } else if let Some(dec_str) = entity.strip_prefix('#') {
                if let Ok(code) = dec_str.parse::<u32>()
                    && code > 0
                    && let Some(ch) = char::from_u32(code)
                {
                    return ch.to_string();
                }
            } else if let Some(mapped) = lookup_named_entity(&entity.to_ascii_lowercase()) {
                return mapped.to_owned();
            }
            caps.get(0)
                .map_or_else(String::new, |c| c.as_str().to_owned())
        })
        .into_owned();

        if next == current {
            break;
        }
        current = next;
    }
    current
}

/// Unwraps `<![CDATA[...]]>` blocks.
#[must_use]
pub fn unwrap_cdata(input: &str) -> String {
    re_replace_all(&CDATA_RE, input, "$1").into_owned()
}

/// Strips `<script>`, `<style>`, comments, XML/HTML tags, and entity-encoded HTML wrappers
/// **before** decoding entities so clinical inequalities (`p < 0.0001`, `>= 65`) survive intact.
#[must_use]
pub fn strip_html(input: &str) -> String {
    let unwrapped = unwrap_cdata(input);
    let no_script = re_replace_all(&SCRIPT_BLOCK_RE, &unwrapped, " ");
    let no_style = re_replace_all(&STYLE_BLOCK_RE, &no_script, " ");
    let no_comments = re_replace_all(&HTML_COMMENT_RE, &no_style, " ");
    let no_tags = re_replace_all(&HTML_TAG_RE, &no_comments, " ");
    let no_encoded_wrappers = re_replace_all(&ENTITY_ENCODED_HTML_WRAPPER_RE, &no_tags, " ");
    let decoded = decode_html_entities(&no_encoded_wrappers);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_section(raw: &str, max_chars: usize) -> String {
    let cleaned = strip_html(raw);
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let prefix: String = cleaned.chars().take(max_chars).collect();
        format!("{prefix}...")
    }
}

fn month_name_to_number(raw: &str) -> Option<u32> {
    let prefix = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    match prefix.get(..3).unwrap_or(prefix.as_str()) {
        "jan" => Some(1),
        "feb" => Some(2),
        "mar" => Some(3),
        "apr" => Some(4),
        "may" => Some(5),
        "jun" => Some(6),
        "jul" => Some(7),
        "aug" => Some(8),
        "sep" => Some(9),
        "oct" => Some(10),
        "nov" => Some(11),
        "dec" => Some(12),
        _ => None,
    }
}

fn format_utc_millis(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Parses common RSS/Atom/ISO-8601/RFC-2822/regulatory date strings into canonical ISO-8601 UTC.
#[must_use]
pub fn parse_date_to_iso(raw: Option<&str>) -> Option<String> {
    let cleaned = strip_html(raw?);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(format_utc_millis(dt.with_timezone(&Utc)));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        return Some(format_utc_millis(dt.with_timezone(&Utc)));
    }
    // RFC-2822 variants without weekday or with "GMT"/"UTC"/"EDT"/"EST"
    let normalized_tz = trimmed
        .replace(" GMT", " +0000")
        .replace(" UTC", " +0000")
        .replace(" UT", " +0000")
        .replace(" EST", " -0500")
        .replace(" EDT", " -0400")
        .replace(" CST", " -0600")
        .replace(" CDT", " -0500")
        .replace(" PST", " -0800")
        .replace(" PDT", " -0700");
    if let Ok(dt) = DateTime::parse_from_rfc2822(&normalized_tz) {
        return Some(format_utc_millis(dt.with_timezone(&Utc)));
    }
    for fmt in [
        "%a, %d %b %Y %H:%M:%S %z",
        "%d %b %Y %H:%M:%S %z",
        "%Y-%m-%d %H:%M:%S %z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(&normalized_tz, fmt) {
            return Some(format_utc_millis(dt.with_timezone(&Utc)));
        }
    }

    // YYYY-MM-DD (or YYYY-MM-DD HH:MM:SS without offset)
    if let Some(date_prefix) = trimmed.get(..10)
        && let Ok(nd) = NaiveDate::parse_from_str(date_prefix, "%Y-%m-%d")
        && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
    {
        return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
    }

    // YYYYMMDD (8 digits)
    if trimmed.len() == 8
        && trimmed.bytes().all(|b| b.is_ascii_digit())
        && let Ok(nd) = NaiveDate::parse_from_str(trimmed, "%Y%m%d")
        && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
    {
        return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
    }

    // YYYY-MM (e.g. ClinicalTrials.gov partial month date)
    if trimmed.len() == 7
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && let (Ok(y), Ok(m)) = (trimmed[..4].parse::<i32>(), trimmed[5..7].parse::<u32>())
        && let Some(nd) = NaiveDate::from_ymd_opt(y, m, 1)
        && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
    {
        return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
    }

    // US MM/DD/YYYY
    let slash_parts: Vec<&str> = trimmed.split('/').collect();
    if slash_parts.len() == 3
        && let (Ok(m), Ok(d), Ok(y)) = (
            slash_parts[0].trim().parse::<u32>(),
            slash_parts[1].trim().parse::<u32>(),
            slash_parts[2].trim().parse::<i32>(),
        )
        && (1900..=2100).contains(&y)
        && let Some(nd) = NaiveDate::from_ymd_opt(y, m, d)
        && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
    {
        return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
    }

    // "January 17, 2025" / "Jan. 17, 2025" or "17 January 2025"
    let cleaned_tokens: Vec<&str> = trimmed
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();
    if cleaned_tokens.len() >= 3 {
        if let (Some(month), Ok(day), Ok(year)) = (
            month_name_to_number(cleaned_tokens[0]),
            cleaned_tokens[1].parse::<u32>(),
            cleaned_tokens[2].parse::<i32>(),
        ) && let Some(nd) = NaiveDate::from_ymd_opt(year, month, day)
            && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
        {
            return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
        }
        if let (Ok(day), Some(month), Ok(year)) = (
            cleaned_tokens[0].parse::<u32>(),
            month_name_to_number(cleaned_tokens[1]),
            cleaned_tokens[2].parse::<i32>(),
        ) && let Some(nd) = NaiveDate::from_ymd_opt(year, month, day)
            && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
        {
            return Some(format_utc_millis(Utc.from_utc_datetime(&ndt)));
        }
    }

    None
}

/// Detects HTTP-200 Cloudflare / Akamai / WAF HTML challenge walls masquerading as XML, JSON, or HTML.
#[must_use]
pub fn is_html_bot_wall(
    body: &str,
    content_type: Option<&str>,
    expected: ExpectedContentKind,
) -> bool {
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    let trimmed = body.trim();
    let head: String = trimmed.chars().take(4096).collect();
    let head_lower = head.to_ascii_lowercase();

    if re_is_match(&BOT_WALL_MARKER_RE, &head_lower) {
        return true;
    }

    match expected {
        ExpectedContentKind::Html => re_is_match(&HTML_ACCESS_DENIED_HEAD_RE, &head_lower),
        ExpectedContentKind::Json => {
            if ct.contains("text/html") || ct.contains("application/xhtml+xml") {
                return true;
            }
            if re_is_match(&HTML_DOCTYPE_PREFIX_RE, &head_lower) {
                return true;
            }
            if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
                return head_lower.contains("<html")
                    || head_lower.contains("cloudflare")
                    || head_lower.contains("access denied");
            }
            false
        }
        ExpectedContentKind::Xml => {
            if re_is_match(&HTML_DOCTYPE_PREFIX_RE, trimmed)
                || re_is_match(&XHTML_NS_RE, &head_lower)
            {
                return true;
            }
            let looks_like_xml = re_is_match(&XML_FEED_ROOT_RE, trimmed)
                || re_is_match(&XML_DECL_FEED_HEAD_RE, &head_lower);
            if (ct.contains("text/html") || ct.contains("application/xhtml+xml")) && !looks_like_xml
            {
                return true;
            }
            if !looks_like_xml && re_is_match(&HTML_BODY_OR_DENIED_RE, &head_lower) {
                return true;
            }
            false
        }
    }
}

/// Upgrades `http://` links to `https://` strictly for trusted regulatory/public-health/society hosts.
#[must_use]
pub fn normalize_trusted_feed_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut parsed) = Url::parse(trimmed) else {
        return trimmed.to_owned();
    };
    if parsed.scheme() == "http"
        && let Some(host) = parsed.host_str()
        && HTTPS_UPGRADEABLE_HOSTS
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        let _ = parsed.set_scheme("https");
        return parsed.to_string();
    }
    trimmed.to_owned()
}

fn is_https_url_string(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|u| u.scheme() == "https")
}

/// Extracts `Date of authorisation: DD/MM/YYYY` (European date format!) or `YYYY-MM-DD` from EMA
/// EPAR summaries so routine post-authorization updates to older medicines do not masquerade as new.
#[must_use]
pub fn resolve_ema_epar_authorization_date(url: &str, title: &str, text: &str) -> Option<String> {
    let is_ema_host = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "ema.europa.eu" || h.ends_with(".ema.europa.eu"));

    let combined = format!("{title} {text}");
    if !is_ema_host && !re_is_match(&EMA_EPAR_MARKER_RE, &combined) {
        return None;
    }

    let caps = re_captures_first(&EMA_AUTH_DATE_RE, &combined)?;
    let (year, month, day) =
        if let (Some(d), Some(m), Some(y)) = (caps.get(1), caps.get(2), caps.get(3)) {
            (
                y.as_str().parse::<i32>().ok()?,
                m.as_str().parse::<u32>().ok()?,
                d.as_str().parse::<u32>().ok()?,
            )
        } else if let (Some(y), Some(m), Some(d)) = (caps.get(4), caps.get(5), caps.get(6)) {
            (
                y.as_str().parse::<i32>().ok()?,
                m.as_str().parse::<u32>().ok()?,
                d.as_str().parse::<u32>().ok()?,
            )
        } else {
            return None;
        };

    let nd = NaiveDate::from_ymd_opt(year, month, day)?;
    let ndt = nd.and_hms_opt(0, 0, 0)?;
    Some(format_utc_millis(Utc.from_utc_datetime(&ndt)))
}

fn xml_tag_name_lower(e: &BytesStart<'_>) -> String {
    String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase()
}

fn xml_attr_map(e: &BytesStart<'_>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for attr in e.attributes().with_checks(false).flatten() {
        let key = String::from_utf8_lossy(attr.key.as_ref()).to_ascii_lowercase();
        let val = String::from_utf8_lossy(&attr.value).into_owned();
        map.insert(key, val);
    }
    map
}

#[derive(Debug, Default)]
struct ParsedXmlChild {
    attrs: BTreeMap<String, String>,
    raw_value: String,
}

type XmlAttrMap = BTreeMap<String, String>;
type XmlContainerChildren = BTreeMap<String, Vec<ParsedXmlChild>>;

fn collect_xml_container_items(
    xml: &str,
    container_tag: &str,
) -> Vec<(XmlAttrMap, XmlContainerChildren)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    reader.config_mut().check_comments = false;

    let target = container_tag.to_ascii_lowercase();
    let mut results = Vec::new();

    let mut in_container = false;
    let mut container_attrs = BTreeMap::new();
    let mut children: BTreeMap<String, Vec<ParsedXmlChild>> = BTreeMap::new();

    let mut active_child_tag: Option<String> = None;
    let mut active_child_attrs = BTreeMap::new();
    let mut active_child_depth = 0usize;
    let mut active_child_start_pos = 0usize;

    loop {
        let pos_before = usize::try_from(reader.buffer_position()).unwrap_or(0);
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = xml_tag_name_lower(&e);
                let pos_after = usize::try_from(reader.buffer_position()).unwrap_or(pos_before);
                if !in_container {
                    if name == target {
                        in_container = true;
                        container_attrs = xml_attr_map(&e);
                        children.clear();
                        active_child_tag = None;
                    }
                } else if let Some(ref child_name) = active_child_tag {
                    if &name == child_name {
                        active_child_depth += 1;
                    }
                } else {
                    active_child_tag = Some(name);
                    active_child_attrs = xml_attr_map(&e);
                    active_child_depth = 1;
                    active_child_start_pos = pos_after;
                }
            }
            Ok(Event::Empty(e)) => {
                if in_container && active_child_tag.is_none() {
                    let name = xml_tag_name_lower(&e);
                    let attrs = xml_attr_map(&e);
                    children.entry(name).or_default().push(ParsedXmlChild {
                        attrs,
                        raw_value: String::new(),
                    });
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if in_container {
                    if let Some(ref child_name) = active_child_tag {
                        if &name == child_name {
                            active_child_depth = active_child_depth.saturating_sub(1);
                            if active_child_depth == 0 {
                                let raw_slice = if pos_before >= active_child_start_pos
                                    && pos_before <= xml.len()
                                {
                                    xml[active_child_start_pos..pos_before].to_owned()
                                } else {
                                    String::new()
                                };
                                children.entry(name).or_default().push(ParsedXmlChild {
                                    attrs: std::mem::take(&mut active_child_attrs),
                                    raw_value: raw_slice,
                                });
                                active_child_tag = None;
                            }
                        } else if name == target {
                            active_child_tag = None;
                            in_container = false;
                            results.push((
                                std::mem::take(&mut container_attrs),
                                std::mem::take(&mut children),
                            ));
                        }
                    } else if name == target {
                        in_container = false;
                        results.push((
                            std::mem::take(&mut container_attrs),
                            std::mem::take(&mut children),
                        ));
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    results
}

fn first_non_empty_child_value(
    children: &BTreeMap<String, Vec<ParsedXmlChild>>,
    tag_names: &[&str],
) -> String {
    for tag in tag_names {
        let key = tag.to_ascii_lowercase();
        if let Some(list) = children.get(&key) {
            for item in list {
                if !unwrap_cdata(&item.raw_value).trim().is_empty() {
                    return item.raw_value.clone();
                }
            }
        }
    }
    String::new()
}

/// Parses RSS 2.0 `<item>` blocks using `quick-xml`.
#[must_use]
pub fn parse_rss_items(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    for (_item_attrs, children) in collect_xml_container_items(xml, "item") {
        let title = strip_html(&first_non_empty_child_value(&children, &["title"]));
        let link_raw = decode_html_entities(&unwrap_cdata(&first_non_empty_child_value(
            &children,
            &["link"],
        )));
        let link_val = normalize_trusted_feed_url(&link_raw);

        let (guid_raw, is_permalink) =
            children
                .get("guid")
                .and_then(|g| g.first())
                .map_or((String::new(), false), |g| {
                    let raw = decode_html_entities(&unwrap_cdata(&g.raw_value))
                        .trim()
                        .to_owned();
                    let perm = g
                        .attrs
                        .get("ispermalink")
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
                    (raw, perm)
                });
        let guid_url = normalize_trusted_feed_url(&guid_raw);

        let url = if !link_val.is_empty() && is_https_url_string(&link_val) {
            link_val
        } else if is_permalink && !guid_url.is_empty() && is_https_url_string(&guid_url) {
            guid_url
        } else {
            String::new()
        };

        if title.is_empty() || url.is_empty() {
            continue;
        }

        let desc = strip_html(&first_non_empty_child_value(
            &children,
            &["content:encoded", "description", "summary"],
        ));
        let pub_raw =
            first_non_empty_child_value(&children, &["pubdate", "dc:date", "published", "updated"]);
        let pub_date = parse_date_to_iso(Some(&pub_raw));
        let guid_clean = strip_html(&guid_raw);
        let external_id = if guid_clean.is_empty() {
            None
        } else {
            Some(guid_clean)
        };

        let item_text = if desc.is_empty() { title.clone() } else { desc };
        let published_at =
            resolve_ema_epar_authorization_date(&url, &title, &item_text).or(pub_date);

        items.push(FeedItem {
            title,
            url,
            text: item_text,
            published_at,
            external_id,
            ..FeedItem::default()
        });
    }
    items
}

/// Parses Atom 1.0 `<entry>` blocks using `quick-xml`.
#[must_use]
pub fn parse_atom_entries(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    for (_entry_attrs, children) in collect_xml_container_items(xml, "entry") {
        let title = strip_html(&first_non_empty_child_value(&children, &["title"]));
        let mut url = String::new();
        if let Some(links) = children.get("link") {
            for link in links {
                let rel = link
                    .attrs
                    .get("rel")
                    .map_or("alternate", String::as_str)
                    .to_ascii_lowercase();
                if let Some(href) = link.attrs.get("href") {
                    let candidate = normalize_trusted_feed_url(&decode_html_entities(href));
                    if !candidate.is_empty() && is_https_url_string(&candidate) {
                        if rel == "alternate" {
                            url = candidate;
                            break;
                        }
                        if url.is_empty() {
                            url = candidate;
                        }
                    }
                }
            }
        }
        if url.is_empty() {
            let tag_link = normalize_trusted_feed_url(&decode_html_entities(&unwrap_cdata(
                &first_non_empty_child_value(&children, &["link"]),
            )));
            if !tag_link.is_empty() && is_https_url_string(&tag_link) {
                url = tag_link;
            }
        }

        if title.is_empty() || url.is_empty() {
            continue;
        }

        let desc = strip_html(&first_non_empty_child_value(
            &children,
            &["content", "summary"],
        ));
        let pub_raw = first_non_empty_child_value(&children, &["published", "updated", "dc:date"]);
        let raw_published_at = parse_date_to_iso(Some(&pub_raw));
        let entry_id = strip_html(&first_non_empty_child_value(&children, &["id"]));
        let external_id = if entry_id.is_empty() {
            None
        } else {
            Some(entry_id)
        };

        let item_text = if desc.is_empty() { title.clone() } else { desc };
        let published_at =
            resolve_ema_epar_authorization_date(&url, &title, &item_text).or(raw_published_at);

        items.push(FeedItem {
            title,
            url,
            text: item_text,
            published_at,
            external_id,
            ..FeedItem::default()
        });
    }
    items
}

/// Parses RSS 1.0 / RDF `<item rdf:about="...">` blocks using `quick-xml`.
#[must_use]
pub fn parse_rdf_items(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    for (item_attrs, children) in collect_xml_container_items(xml, "item") {
        let title = strip_html(&first_non_empty_child_value(&children, &["title"]));
        let link_val = decode_html_entities(&unwrap_cdata(&first_non_empty_child_value(
            &children,
            &["link"],
        )))
        .trim()
        .to_owned();
        let rdf_about = item_attrs
            .get("rdf:about")
            .map(|v| decode_html_entities(v).trim().to_owned())
            .unwrap_or_default();
        let raw_url = if link_val.is_empty() {
            rdf_about
        } else {
            link_val
        };
        let candidate_url = normalize_trusted_feed_url(&raw_url);
        let url = if is_https_url_string(&candidate_url) {
            candidate_url
        } else {
            String::new()
        };

        if title.is_empty() || url.is_empty() {
            continue;
        }

        let description = strip_html(&first_non_empty_child_value(
            &children,
            &["description", "content:encoded"],
        ));
        let dc_identifier = strip_html(&first_non_empty_child_value(
            &children,
            &["dc:identifier", "prism:doi"],
        ));
        let combined_text = [description.as_str(), dc_identifier.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let pub_raw = first_non_empty_child_value(
            &children,
            &["dc:date", "prism:publicationdate", "pubdate"],
        );
        let raw_published_at = parse_date_to_iso(Some(&pub_raw));
        let item_text = if combined_text.is_empty() {
            title.clone()
        } else {
            combined_text
        };
        let published_at =
            resolve_ema_epar_authorization_date(&url, &title, &item_text).or(raw_published_at);
        let external_id = Some(if dc_identifier.is_empty() {
            url.clone()
        } else {
            dc_identifier
        });

        items.push(FeedItem {
            title,
            url,
            text: item_text,
            published_at,
            external_id,
            ..FeedItem::default()
        });
    }
    items
}

/// Auto-detects RDF 1.0, Atom 1.0, or RSS 2.0 XML and parses [`FeedItem`] entries.
#[must_use]
pub fn parse_feed_xml(xml: &str) -> Vec<FeedItem> {
    let head: String = xml
        .chars()
        .take(1500)
        .collect::<String>()
        .to_ascii_lowercase();
    let lower_xml = xml.to_ascii_lowercase();
    if head.contains("<rdf:rdf") || lower_xml.contains("rdf:about=") {
        parse_rdf_items(xml)
    } else if head.contains("<feed")
        && (lower_xml.contains("<entry>") || lower_xml.contains("<entry "))
    {
        parse_atom_entries(xml)
    } else {
        parse_rss_items(xml)
    }
}

fn parse_bounded_pubmed_date_children(
    children: &BTreeMap<String, Vec<ParsedXmlChild>>,
) -> Option<String> {
    let year_str = strip_html(&first_non_empty_child_value(children, &["year"]));
    let year = year_str.trim().parse::<i32>().ok()?;
    if !(1900..=2100).contains(&year) {
        return None;
    }

    let month_raw = strip_html(&first_non_empty_child_value(children, &["month"]));
    let month = if month_raw.trim().is_empty() {
        1
    } else if let Ok(num) = month_raw.trim().parse::<u32>() {
        num
    } else {
        month_name_to_number(&month_raw).unwrap_or(1)
    };

    let day_raw = strip_html(&first_non_empty_child_value(children, &["day"]));
    let day = if day_raw.trim().is_empty() {
        1
    } else {
        day_raw.trim().parse::<u32>().unwrap_or(1)
    };

    let nd = NaiveDate::from_ymd_opt(year, month, day)?;
    let ndt = nd.and_hms_opt(0, 0, 0)?;
    Some(format_utc_millis(Utc.from_utc_datetime(&ndt)))
}

/// Extracts an article publication date from a single `<PubmedArticle>` XML block, ignoring
/// `<ReferenceList>` dates (`ArticleDate[DateType=Electronic]` > `PubMedPubDate[PubStatus=epublish|pubmed|entrez|medline]` > `PubDate`).
#[must_use]
pub fn parse_pubmed_date(article_xml: &str) -> Option<String> {
    let no_refs = strip_xml_sections_by_tag(article_xml, "referencelist");

    let article_dates = collect_xml_container_items(&no_refs, "articledate");
    for (attrs, children) in &article_dates {
        if attrs
            .get("datetype")
            .is_some_and(|v| v.eq_ignore_ascii_case("electronic"))
            && let Some(iso) = parse_bounded_pubmed_date_children(children)
        {
            return Some(iso);
        }
    }
    for (_attrs, children) in &article_dates {
        if let Some(iso) = parse_bounded_pubmed_date_children(children) {
            return Some(iso);
        }
    }

    let pubmed_dates = collect_xml_container_items(&no_refs, "pubmedpubdate");
    for preferred in ["epublish", "pubmed", "entrez", "medline"] {
        for (attrs, children) in &pubmed_dates {
            if attrs
                .get("pubstatus")
                .is_some_and(|v| v.eq_ignore_ascii_case(preferred))
                && let Some(iso) = parse_bounded_pubmed_date_children(children)
            {
                return Some(iso);
            }
        }
    }
    for (_attrs, children) in &pubmed_dates {
        if let Some(iso) = parse_bounded_pubmed_date_children(children) {
            return Some(iso);
        }
    }

    for (_attrs, children) in collect_xml_container_items(&no_refs, "pubdate") {
        if let Some(iso) = parse_bounded_pubmed_date_children(&children) {
            return Some(iso);
        }
    }

    None
}

fn strip_xml_sections_by_tag(xml: &str, tag_lower: &str) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    reader.config_mut().check_comments = false;

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut depth = 0usize;
    let mut current_start = 0usize;

    loop {
        let pos_before = usize::try_from(reader.buffer_position()).unwrap_or(0);
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if xml_tag_name_lower(&e) == tag_lower {
                    if depth == 0 {
                        current_start = pos_before;
                    }
                    depth += 1;
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name == tag_lower && depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        let pos_after =
                            usize::try_from(reader.buffer_position()).unwrap_or(pos_before);
                        ranges.push((current_start, pos_after));
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    if ranges.is_empty() {
        return xml.to_owned();
    }

    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0usize;
    for (start, end) in ranges {
        if start >= cursor && start <= xml.len() {
            out.push_str(&xml[cursor..start]);
            out.push(' ');
        }
        cursor = end.min(xml.len());
    }
    if cursor < xml.len() {
        out.push_str(&xml[cursor..]);
    }
    out
}

fn collect_all_tag_elements(
    xml: &str,
    target_tag: &str,
) -> Vec<(BTreeMap<String, String>, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    reader.config_mut().check_comments = false;

    let target = target_tag.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start_pos = 0usize;
    let mut start_attrs = BTreeMap::new();

    loop {
        let pos_before = usize::try_from(reader.buffer_position()).unwrap_or(0);
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if xml_tag_name_lower(&e) == target {
                    let pos_after = usize::try_from(reader.buffer_position()).unwrap_or(pos_before);
                    if depth == 0 {
                        start_pos = pos_after;
                        start_attrs = xml_attr_map(&e);
                    }
                    depth += 1;
                }
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 && xml_tag_name_lower(&e) == target {
                    out.push((xml_attr_map(&e), String::new()));
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if name == target && depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        let inner = if pos_before >= start_pos && pos_before <= xml.len() {
                            xml[start_pos..pos_before].to_owned()
                        } else {
                            String::new()
                        };
                        out.push((std::mem::take(&mut start_attrs), inner));
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    out
}

fn extract_article_doi_from_pubmed(article_no_refs: &str) -> String {
    for (_attrs, pubmed_data_inner) in collect_all_tag_elements(article_no_refs, "pubmeddata") {
        for (_list_attrs, id_list_inner) in
            collect_all_tag_elements(&pubmed_data_inner, "articleidlist")
        {
            for (id_attrs, id_val) in collect_all_tag_elements(&id_list_inner, "articleid") {
                if id_attrs
                    .get("idtype")
                    .is_some_and(|v| v.eq_ignore_ascii_case("doi"))
                {
                    let cleaned = strip_html(&id_val);
                    if !cleaned.is_empty() {
                        return cleaned;
                    }
                }
            }
        }
    }

    for container in ["articleheader", "article"] {
        for (_attrs, inner) in collect_all_tag_elements(article_no_refs, container) {
            for (eloc_attrs, eloc_val) in collect_all_tag_elements(&inner, "elocationid") {
                if eloc_attrs
                    .get("eidtype")
                    .is_some_and(|v| v.eq_ignore_ascii_case("doi"))
                {
                    let cleaned = strip_html(&eloc_val);
                    if !cleaned.is_empty() {
                        return cleaned;
                    }
                }
            }
            for (id_attrs, id_val) in collect_all_tag_elements(&inner, "articleid") {
                if id_attrs
                    .get("idtype")
                    .is_some_and(|v| v.eq_ignore_ascii_case("doi"))
                {
                    let cleaned = strip_html(&id_val);
                    if !cleaned.is_empty() {
                        return cleaned;
                    }
                }
            }
        }
    }

    String::new()
}

/// Parses PubMed `efetch` `<PubmedArticleSet>` XML using `quick-xml`, stripping `<ReferenceList>`
/// citations before extracting the article's primary `PMID`, `DOI`, `AbstractText`, `PublicationType`,
/// and `NCT` accession numbers.
#[must_use]
pub fn parse_pubmed_efetch_xml(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    for (_attrs, raw_article) in collect_all_tag_elements(xml, "pubmedarticle") {
        let article_no_refs = strip_xml_sections_by_tag(&raw_article, "referencelist");
        let pmid = collect_all_tag_elements(&article_no_refs, "pmid")
            .into_iter()
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or_default();

        let title = collect_all_tag_elements(&article_no_refs, "articletitle")
            .into_iter()
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty())
            .unwrap_or_default();

        if pmid.is_empty() || title.is_empty() {
            continue;
        }

        let mut abstract_parts = Vec::new();
        for (abs_attrs, abs_val) in collect_all_tag_elements(&article_no_refs, "abstracttext") {
            let content = strip_html(&abs_val);
            if !content.is_empty() {
                if let Some(label) = abs_attrs.get("label").filter(|l| !l.trim().is_empty()) {
                    abstract_parts.push(format!("{}: {content}", label.trim()));
                } else {
                    abstract_parts.push(content);
                }
            }
        }

        let journal = collect_all_tag_elements(&article_no_refs, "isoabbreviation")
            .into_iter()
            .chain(collect_all_tag_elements(&article_no_refs, "title"))
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty())
            .unwrap_or_default();

        let doi = extract_article_doi_from_pubmed(&article_no_refs);
        let pub_types: Vec<String> = collect_all_tag_elements(&article_no_refs, "publicationtype")
            .into_iter()
            .map(|(_, v)| strip_html(&v))
            .filter(|v| !v.is_empty())
            .collect();
        let ncts: Vec<String> = collect_all_tag_elements(&article_no_refs, "accessionnumber")
            .into_iter()
            .map(|(_, v)| strip_html(&v).to_ascii_uppercase())
            .filter(|v| {
                v.len() == 11 && v.starts_with("NCT") && v[3..].bytes().all(|b| b.is_ascii_digit())
            })
            .collect();

        let mut segments = abstract_parts;
        if !journal.is_empty() {
            segments.push(format!("Journal: {journal}."));
        }
        if !pub_types.is_empty() {
            segments.push(format!("Publication type: {}.", pub_types.join(", ")));
        }
        segments.push(format!("PMID: {pmid}."));
        if !doi.is_empty() {
            segments.push(format!("DOI: {doi}."));
        }
        if !ncts.is_empty() {
            segments.push(format!("ClinicalTrials.gov: {}.", ncts.join(", ")));
        }

        let text = segments.join(" ").trim().to_owned();
        let is_guideline = pub_types
            .iter()
            .any(|pt| pt.to_ascii_lowercase().contains("guideline"));

        items.push(FeedItem {
            title: title.clone(),
            url: format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/"),
            text: if text.is_empty() { title } else { text },
            published_at: parse_pubmed_date(&article_no_refs),
            external_id: Some(pmid),
            is_guideline: Some(is_guideline),
            ..FeedItem::default()
        });
    }
    items
}

/// Evaluates `<permissions>` / `<license>` blocks inside a PMC `<article-meta>` block, promoting
/// to `LicenseTier::OpenAccess` strictly when an explicit permissive license (`CC BY`, `CC BY-SA`,
/// `CC0`, `Public Domain`) is present without `NC` or `ND` restrictions.
#[must_use]
pub fn extract_pmc_license_tier(article_meta: &str) -> (bool, LicenseTier) {
    let permissions: Vec<String> = collect_all_tag_elements(article_meta, "permissions")
        .into_iter()
        .map(|(_, inner)| inner)
        .collect();
    let regions: Vec<&str> = if permissions.is_empty() {
        vec![article_meta]
    } else {
        permissions.iter().map(String::as_str).collect()
    };

    let mut licenses = Vec::new();
    for region in regions {
        licenses.extend(collect_all_tag_elements(region, "license"));
    }
    if licenses.is_empty() {
        return (false, LicenseTier::Restricted);
    }

    let mut found_permissive = false;
    for (attrs, body) in licenses {
        let mut signal_parts = Vec::new();
        for (k, v) in &attrs {
            if k == "href" || k.ends_with(":href") {
                let decoded = decode_html_entities(v).trim().to_owned();
                if !decoded.is_empty() {
                    signal_parts.push(decoded);
                }
            }
        }
        for (inner_attrs, _) in collect_all_tag_elements(&body, "ext-link")
            .into_iter()
            .chain(collect_all_tag_elements(&body, "ali:license_ref"))
            .chain(collect_all_tag_elements(&body, "a"))
        {
            for (k, v) in &inner_attrs {
                if k == "href" || k.ends_with(":href") {
                    let decoded = decode_html_entities(v).trim().to_owned();
                    if !decoded.is_empty() {
                        signal_parts.push(decoded);
                    }
                }
            }
        }
        let body_text = strip_html(&body);
        if !body_text.is_empty() {
            signal_parts.push(body_text);
        }

        let signal = signal_parts.join(" ");
        let collapsed = signal.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            continue;
        }
        if re_is_match(&RESTRICTIVE_CC_CHECK_RE, &collapsed) {
            return (false, LicenseTier::Restricted);
        }
        if is_permissive_open_access_license(Some(&collapsed)) {
            found_permissive = true;
        }
    }

    if found_permissive {
        (true, LicenseTier::OpenAccess)
    } else {
        (false, LicenseTier::Restricted)
    }
}

fn parse_pmc_article_date(article_meta: &str) -> Option<String> {
    let blocks = collect_xml_container_items(article_meta, "pub-date");
    for preferred in ["epub", "electronic", "pub", "collection"] {
        for (attrs, children) in &blocks {
            let matches_pref =
                ["pub-type", "date-type", "publication-format"]
                    .iter()
                    .any(|attr_name| {
                        attrs
                            .get(*attr_name)
                            .is_some_and(|v| v.eq_ignore_ascii_case(preferred))
                    });
            if matches_pref && let Some(iso) = parse_bounded_pubmed_date_children(children) {
                return Some(iso);
            }
        }
    }
    for (_attrs, children) in &blocks {
        if let Some(iso) = parse_bounded_pubmed_date_children(children) {
            return Some(iso);
        }
    }
    None
}

/// Parses NCBI PMC JATS `<pmc-articleset>` XML using `quick-xml`, stripping `<back>` and `<ref-list>`.
#[must_use]
pub fn parse_pmc_efetch_xml(xml: &str) -> Vec<FeedItem> {
    let mut items = Vec::new();
    for (_attrs, raw_article) in collect_all_tag_elements(xml, "article") {
        let no_back = strip_xml_sections_by_tag(&raw_article, "back");
        let article_no_refs = strip_xml_sections_by_tag(&no_back, "ref-list");

        let front = collect_all_tag_elements(&article_no_refs, "front")
            .into_iter()
            .next()
            .map_or_else(|| article_no_refs.clone(), |(_, inner)| inner);
        let article_meta = collect_all_tag_elements(&front, "article-meta")
            .into_iter()
            .next()
            .map_or_else(|| front.clone(), |(_, inner)| inner);

        let mut pmcid = String::new();
        let mut pmid = String::new();
        let mut doi = String::new();
        for (id_attrs, id_val) in collect_all_tag_elements(&article_meta, "article-id") {
            let cleaned = strip_html(&id_val);
            if cleaned.is_empty() {
                continue;
            }
            match id_attrs
                .get("pub-id-type")
                .map(String::as_str)
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "pmc" | "pmcid" if pmcid.is_empty() => {
                    let digits = cleaned
                        .strip_prefix("PMC")
                        .or_else(|| cleaned.strip_prefix("pmc"))
                        .unwrap_or(&cleaned)
                        .trim();
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                        pmcid = format!("PMC{digits}");
                    }
                }
                "pmid" if pmid.is_empty() => {
                    if cleaned.bytes().all(|b| b.is_ascii_digit()) {
                        pmid = cleaned;
                    }
                }
                "doi" if doi.is_empty() => {
                    doi = cleaned;
                }
                _ => {}
            }
        }

        let title = collect_all_tag_elements(&article_meta, "article-title")
            .into_iter()
            .chain(collect_all_tag_elements(&article_meta, "title"))
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty())
            .unwrap_or_default();

        if title.is_empty() || (pmcid.is_empty() && pmid.is_empty() && doi.is_empty()) {
            continue;
        }

        let journal = collect_all_tag_elements(&front, "journal-title")
            .into_iter()
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty())
            .or_else(|| {
                collect_all_tag_elements(&front, "journal-id")
                    .into_iter()
                    .find(|(a, _)| {
                        a.get("journal-id-type")
                            .is_some_and(|v| v.eq_ignore_ascii_case("nlm-ta"))
                    })
                    .map(|(_, v)| strip_html(&v))
                    .filter(|v| !v.is_empty())
            })
            .unwrap_or_default();

        let abstract_text = collect_all_tag_elements(&article_meta, "abstract")
            .into_iter()
            .map(|(_, v)| strip_html(&v))
            .find(|v| !v.is_empty())
            .unwrap_or_default();

        let body_raw = collect_all_tag_elements(&article_no_refs, "body")
            .into_iter()
            .next()
            .map(|(_, v)| v.chars().take(6000).collect::<String>())
            .unwrap_or_default();
        let body_preview = strip_html(&body_raw);
        let body_nct_slice: String = body_preview.chars().take(3000).collect();
        let nct_ids = extract_study_ids(&format!("{article_meta} {body_nct_slice}")).nct_ids;

        let url = if !pmcid.is_empty() {
            format!("https://pmc.ncbi.nlm.nih.gov/articles/{pmcid}/")
        } else if !pmid.is_empty() {
            format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/")
        } else {
            format!("https://doi.org/{doi}")
        };

        let primary_body = if abstract_text.is_empty() {
            truncate_section(&body_preview, 2000)
        } else {
            abstract_text
        };

        let mut parts = Vec::new();
        if !primary_body.is_empty() {
            parts.push(primary_body);
        }
        if !journal.is_empty() {
            parts.push(format!("Journal: {journal}."));
        }
        if !pmcid.is_empty() {
            parts.push(format!("PMCID: {pmcid}."));
        }
        if !pmid.is_empty() {
            parts.push(format!("PMID: {pmid}."));
        }
        if !doi.is_empty() {
            parts.push(format!("DOI: {doi}."));
        }
        if !nct_ids.is_empty() {
            parts.push(format!("ClinicalTrials.gov: {}.", nct_ids.join(", ")));
        }
        let text = parts.join(" ").trim().to_owned();
        let (is_oa, license_tier) = extract_pmc_license_tier(&article_meta);
        let external_id = if !pmcid.is_empty() {
            Some(pmcid)
        } else if !pmid.is_empty() {
            Some(pmid)
        } else {
            Some(doi)
        };

        items.push(FeedItem {
            title: title.clone(),
            url,
            text: if text.is_empty() { title } else { text },
            published_at: parse_pmc_article_date(&article_meta),
            external_id,
            is_open_access: Some(is_oa),
            license_tier: Some(license_tier),
            ..FeedItem::default()
        });
    }
    items
}

/// Async mutex-serialized rate limiter for NCBI E-utilities (`380 ms` without key, `125 ms` with key).
pub struct NcbiRateLimiter {
    last_request_at: Mutex<Option<Instant>>,
}

impl Default for NcbiRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl NcbiRateLimiter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            last_request_at: Mutex::const_new(None),
        }
    }

    pub async fn wait_turn(&self, has_api_key: bool, sleeper: &dyn Sleeper) {
        let min_spacing_ms = if has_api_key {
            NCBI_MIN_SPACING_WITH_KEY_MS
        } else {
            NCBI_MIN_SPACING_NO_KEY_MS
        };
        let mut guard = self.last_request_at.lock().await;
        if let Some(prev) = *guard {
            let elapsed_ms = u64::try_from(prev.elapsed().as_millis()).unwrap_or(u64::MAX);
            if elapsed_ms < min_spacing_ms {
                sleeper.sleep_ms(min_spacing_ms - elapsed_ms).await;
            }
        }
        *guard = Some(Instant::now());
    }
}

/// Runtime dependencies passed into feed adapters.
#[derive(Clone)]
pub struct AdapterContext {
    pub transport: Arc<dyn HttpTransport>,
    pub sleeper: Arc<dyn Sleeper>,
    pub ncbi_rate_limiter: Arc<NcbiRateLimiter>,
    pub ncbi_api_key: Option<String>,
    pub ncbi_email: String,
    pub now: DateTime<Utc>,
    pub fda_akamai_retry_delay_ms: u64,
}

impl AdapterContext {
    #[must_use]
    pub fn new(transport: Arc<dyn HttpTransport>, sleeper: Arc<dyn Sleeper>) -> Self {
        let ncbi_api_key = std::env::var("NCBI_API_KEY")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let ncbi_email = std::env::var("NCBI_EMAIL")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| String::from(POLITE_POOL_MAILTO));
        Self {
            transport,
            sleeper,
            ncbi_rate_limiter: Arc::new(NcbiRateLimiter::new()),
            ncbi_api_key,
            ncbi_email,
            now: Utc::now(),
            fda_akamai_retry_delay_ms: FDA_AKAMAI_RETRY_DELAY_MS,
        }
    }
}

/// Fetches a public `https://` feed/API/HTML URL with SSRF validation, `0273c97` FDA Akamai
/// HTTP 401 retry + browser-compatible headers on `fda.gov` hosts, and HTTP-200 bot-wall detection.
pub async fn fetch_with_timeout(
    ctx: &AdapterContext,
    url: &str,
    expected: ExpectedContentKind,
    timeout_ms: u64,
) -> Result<String, PipelineError> {
    let accept_header = match expected {
        ExpectedContentKind::Json => "application/json, text/plain;q=0.9",
        ExpectedContentKind::Html => {
            "text/html, application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"
        }
        ExpectedContentKind::Xml => {
            "application/rss+xml, application/atom+xml, application/xml, text/xml;q=0.9"
        }
    };

    let res = if is_www_fda_gov_url(url) {
        fetch_fda_with_akamai_retry(
            ctx.transport.as_ref(),
            ctx.sleeper.as_ref(),
            url,
            accept_header,
            timeout_ms,
            ctx.fda_akamai_retry_delay_ms,
        )
        .await?
    } else {
        let req = HttpRequest::get(url)
            .with_header("Accept", accept_header)
            .with_header("User-Agent", CHAIRSIDE_USER_AGENT);
        safe_fetch(
            ctx.transport.as_ref(),
            req,
            SafeFetchOptions {
                max_redirects: 3,
                timeout_ms,
            },
        )
        .await?
    };

    if !res.is_success() {
        return Err(PipelineError::HttpStatus {
            url: url.to_owned(),
            status: res.status,
            body_snippet: res.body.chars().take(200).collect(),
        });
    }

    if is_html_bot_wall(&res.body, res.header("content-type"), expected) {
        return Err(PipelineError::BotWall {
            url: url.to_owned(),
            detail: String::from("Received HTML bot-wall/challenge payload"),
        });
    }

    Ok(res.body)
}

/// Translates a PubMed Entrez `term` query into Europe PMC Lucene syntax for automatic 429/5xx fallback.
#[must_use]
pub fn translate_pubmed_term_to_europe_pmc_query(term: &str) -> String {
    let s1 = re_replace_all(&PUBMED_SUBSET_AND_RIGHT_RE, term, "");
    let s2 = re_replace_all(&PUBMED_SUBSET_AND_LEFT_RE, &s1, "");
    let s3 = re_replace_all(&PUBMED_TA_RE, &s2, "JOURNAL:$1");
    let s4 = re_replace_all(&PUBMED_QUOTED_MESH_RE, &s3, r#"MESH:"$1""#);
    let s5 = re_replace_all(&PUBMED_BARE_MESH_RE, &s4, "MESH:$1");
    let s6 = re_replace_all(&PUBMED_PT_RE, &s5, "PUB_TYPE:$1");
    let s7 = re_replace_all(&PUBMED_TI_RE, &s6, "TITLE:$1");
    let s8 = re_replace_all(&PUBMED_TIAB_RE, &s7, "TITLE_ABS:$1");
    let collapsed = s8.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        String::from("Neoplasms")
    } else {
        collapsed
    }
}

fn apply_ncbi_esearch_config_params(
    esearch_url: &mut Url,
    config: Option<&Value>,
    default_retmax: &str,
) {
    let existing_keys: BTreeSet<String> = esearch_url
        .query_pairs()
        .map(|(k, _)| k.into_owned())
        .collect();

    let reldate_num = config
        .and_then(|c| c.get("reldate").or_else(|| c.get("reldate_days")))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .filter(|n| *n > 0);

    let mut has_reldate = existing_keys.contains("reldate");
    if !has_reldate && let Some(days) = reldate_num {
        esearch_url
            .query_pairs_mut()
            .append_pair("reldate", &days.to_string());
        has_reldate = true;
    }

    if !existing_keys.contains("datetype") {
        let cfg_dt = config
            .and_then(|c| c.get("datetype"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(dt) = cfg_dt {
            esearch_url.query_pairs_mut().append_pair("datetype", dt);
        } else if has_reldate {
            esearch_url
                .query_pairs_mut()
                .append_pair("datetype", "edat");
        }
    }

    if !existing_keys.contains("retmax") {
        let cfg_rm = config.and_then(|c| c.get("retmax")).and_then(|v| {
            v.as_i64()
                .filter(|n| *n > 0)
                .map(|n| n.to_string())
                .or_else(|| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                        .map(str::to_owned)
                })
        });
        let rm = cfg_rm.as_deref().unwrap_or(default_retmax);
        esearch_url.query_pairs_mut().append_pair("retmax", rm);
    }
}

/// Builds the default NCBI PMC Open-Access (`CC BY` / `CC0`) oncology search term.
#[must_use]
pub fn build_default_pmc_oa_term(config: Option<&Value>) -> String {
    let default_journals = [
        "Lancet Oncol",
        "J Clin Oncol",
        "JAMA Oncol",
        "Ann Oncol",
        "Nat Med",
        "NEJM Evid",
        "ESMO Open",
        "JCO Oncol Pract",
        "J Immunother Cancer",
        "Blood Adv",
        "Support Care Cancer",
        "J Pain Symptom Manage",
    ];
    let journals: Vec<String> = config
        .and_then(|c| c.get("journals"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default_journals.iter().map(|s| (*s).to_owned()).collect());

    let journal_clause = journals
        .iter()
        .map(|j| format!("\"{j}\"[Journal]"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let license_clause = config
        .and_then(|c| c.get("license_filter"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("(\"cc by license\"[Filter] OR \"cc0 license\"[Filter])");

    format!(
        "({journal_clause}) AND {license_clause} AND (\"randomized\"[Abstract] OR \"randomised\"[Abstract] OR \"phase 2\"[Abstract] OR \"phase II\"[Abstract] OR \"phase 3\"[Abstract] OR \"phase III\"[Abstract] OR \"clinical trial\"[Abstract] OR \"guideline\"[Title]) NOT (\"erratum\"[Title] OR \"correction\"[Title] OR \"protocol\"[Title])"
    )
}

#[derive(Debug, Deserialize)]
struct EsearchEnvelope {
    esearchresult: Option<EsearchResult>,
}

#[derive(Debug, Deserialize)]
struct EsearchResult {
    #[serde(default)]
    idlist: Vec<String>,
}

/// Fetches open-access `CC BY` / `CC0` full-text articles from NCBI PMC (`db=pmc`).
pub async fn fetch_pmc_oa_query(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let has_key = ctx.ncbi_api_key.is_some();
    let mut esearch_url = Url::parse(&source.feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid PMC feed_url: {err}")))?;

    let existing_keys: BTreeSet<String> = esearch_url
        .query_pairs()
        .map(|(k, _)| k.into_owned())
        .collect();
    {
        let mut qp = esearch_url.query_pairs_mut();
        if !existing_keys.contains("db") {
            qp.append_pair("db", "pmc");
        }
        if !existing_keys.contains("retmode") {
            qp.append_pair("retmode", "json");
        }
        if !existing_keys.contains("sort") {
            qp.append_pair("sort", "pub_date");
        }
        if !existing_keys.contains("term") {
            let term = source
                .config_str("term")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || build_default_pmc_oa_term(source.config.as_ref()),
                    str::to_owned,
                );
            qp.append_pair("term", &term);
        }
        qp.append_pair("tool", "chairside");
        qp.append_pair("email", &ctx.ncbi_email);
        if let Some(ref key) = ctx.ncbi_api_key {
            qp.append_pair("api_key", key);
        }
    }
    apply_ncbi_esearch_config_params(&mut esearch_url, source.config.as_ref(), "15");

    ctx.ncbi_rate_limiter
        .wait_turn(has_key, ctx.sleeper.as_ref())
        .await;
    let esearch_raw = fetch_with_timeout(
        ctx,
        esearch_url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;

    let parsed: EsearchEnvelope = serde_json::from_str(&esearch_raw)?;
    let ids: Vec<String> = parsed
        .esearchresult
        .map_or_else(Vec::new, |r| r.idlist)
        .into_iter()
        .map(|id| {
            id.strip_prefix("PMC")
                .or_else(|| id.strip_prefix("pmc"))
                .unwrap_or(&id)
                .trim()
                .to_owned()
        })
        .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .take(20)
        .collect();

    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut efetch_url = Url::parse("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi")
        .map_err(|err| PipelineError::Config(err.to_string()))?;
    {
        let mut qp = efetch_url.query_pairs_mut();
        qp.append_pair("db", "pmc");
        qp.append_pair("id", &ids.join(","));
        qp.append_pair("retmode", "xml");
        qp.append_pair("tool", "chairside");
        qp.append_pair("email", &ctx.ncbi_email);
        if let Some(ref key) = ctx.ncbi_api_key {
            qp.append_pair("api_key", key);
        }
    }

    ctx.ncbi_rate_limiter
        .wait_turn(has_key, ctx.sleeper.as_ref())
        .await;
    let xml = fetch_with_timeout(
        ctx,
        efetch_url.as_str(),
        ExpectedContentKind::Xml,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));
    let items = parse_pmc_efetch_xml(&xml)
        .into_iter()
        .map(|mut item| {
            item.source_id = Some(source.id.clone());
            item.source_name = Some(source.name.clone());
            item.feed_url = Some(source.feed_url.clone());
            item.source_kind = Some(String::from("pmc_oa_query"));
            item.is_general_feed = Some(false);
            item.jurisdiction = Some(jurisdiction.clone());
            item.is_public_domain = Some(false);
            item
        })
        .collect();
    Ok(items)
}

async fn lookup_permissive_open_access_pmids(
    pmids: &[String],
    ctx: &AdapterContext,
) -> BTreeSet<String> {
    let mut verified = BTreeSet::new();
    let unique: Vec<String> = pmids
        .iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if unique.is_empty() {
        return verified;
    }

    for chunk in unique.chunks(25) {
        let query = chunk
            .iter()
            .map(|id| format!("EXT_ID:{id}"))
            .collect::<Vec<_>>()
            .join(" OR ");
        let Ok(mut url) = Url::parse("https://www.ebi.ac.uk/europepmc/webservices/rest/search")
        else {
            continue;
        };
        url.query_pairs_mut()
            .append_pair("query", &format!("(SRC:MED) AND ({query})"))
            .append_pair("format", "json")
            .append_pair("resultType", "core")
            .append_pair("synonym", "FALSE")
            .append_pair("pageSize", &chunk.len().max(25).to_string())
            .append_pair("email", &ctx.ncbi_email);

        let Ok(raw) = fetch_with_timeout(ctx, url.as_str(), ExpectedContentKind::Json, 8_000).await
        else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(results) = val
            .get("resultList")
            .and_then(|r| r.get("result"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for row in results {
            let pmid = row
                .get("pmid")
                .and_then(Value::as_str)
                .map_or("", str::trim);
            let is_oa = row.get("isOpenAccess").and_then(Value::as_str) == Some("Y");
            let license = row.get("license").and_then(Value::as_str);
            if !pmid.is_empty() && is_oa && is_permissive_open_access_license(license) {
                verified.insert(pmid.to_owned());
            }
        }
    }

    verified
}

#[derive(Debug, Deserialize)]
struct EuropePmcEnvelope {
    #[serde(rename = "resultList", default)]
    result_list: Option<EuropePmcResultList>,
}

#[derive(Debug, Deserialize)]
struct EuropePmcResultList {
    #[serde(default)]
    result: Vec<EuropePmcArticle>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EuropePmcArticle {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    pmid: Option<String>,
    #[serde(default)]
    pmcid: Option<String>,
    #[serde(default)]
    doi: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    abstract_text: Option<String>,
    #[serde(default)]
    journal_title: Option<String>,
    #[serde(default)]
    first_publication_date: Option<String>,
    #[serde(default)]
    pub_year: Option<String>,
    #[serde(default)]
    is_open_access: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    is_retracted: Option<String>,
}

/// Fetches oncology literature from Europe PMC REST Search API (`synonym=FALSE`, `SRC:MED`,
/// `FIRST_PDATE`, `22s` timeout + 1 automatic retry on timeout/5xx).
pub async fn fetch_europe_pmc_query(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let mut url = Url::parse(&source.feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid Europe PMC feed_url: {err}")))?;

    let mut params: BTreeMap<String, String> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let mut query = params
        .get("query")
        .cloned()
        .or_else(|| source.config_str("query").map(str::to_owned))
        .unwrap_or_else(|| {
            String::from("(SRC:MED) AND (KW:\"Neoplasms\" OR TITLE_ABS:(cancer OR oncology OR tumor OR leukemia OR lymphoma OR myeloma))")
        });

    let upper_q = query.to_ascii_uppercase();
    if !upper_q.contains("SRC:") {
        query = format!("(SRC:MED) AND ({query})");
    }
    let open_access_only = source.config_bool("open_access_only") != Some(false);
    if open_access_only && !query.to_ascii_uppercase().contains("OPEN_ACCESS:Y") {
        query = format!("({query}) AND (OPEN_ACCESS:Y)");
    }
    if !query.to_ascii_uppercase().contains("FIRST_PDATE:") {
        let cutoff = ctx.now - ChronoDuration::days(90);
        let from_date = format!(
            "{:04}-{:02}-{:02}",
            cutoff.year(),
            cutoff.month(),
            cutoff.day()
        );
        let to_date = format!(
            "{:04}-{:02}-{:02}",
            ctx.now.year(),
            ctx.now.month(),
            ctx.now.day()
        );
        query = format!("({query}) AND (FIRST_PDATE:[{from_date} TO {to_date}])");
    }

    params.insert(String::from("query"), query);
    params.insert(String::from("format"), String::from("json"));
    params
        .entry(String::from("resultType"))
        .or_insert_with(|| String::from("core"));
    params.entry(String::from("synonym")).or_insert_with(|| {
        if source.config_bool("synonym") == Some(true) {
            String::from("TRUE")
        } else {
            String::from("FALSE")
        }
    });
    params.entry(String::from("pageSize")).or_insert_with(|| {
        source
            .config_i64("page_size")
            .filter(|n| *n > 0)
            .map_or_else(|| String::from("25"), |n| n.to_string())
    });
    params.insert(String::from("email"), ctx.ncbi_email.clone());

    url.query_pairs_mut().clear().extend_pairs(params);

    let mut raw = None;
    let mut last_err = None;
    for attempt in 0..2usize {
        match fetch_with_timeout(ctx, url.as_str(), ExpectedContentKind::Json, 22_000).await {
            Ok(body) => {
                raw = Some(body);
                break;
            }
            Err(err) => {
                if err.is_unsafe_url() || !err.is_retryable_timeout_or_5xx() || attempt == 1 {
                    return Err(err);
                }
                last_err = Some(err);
                ctx.sleeper.sleep_ms(300).await;
            }
        }
    }
    let Some(json_raw) = raw else {
        return Err(last_err.unwrap_or_else(|| PipelineError::Network {
            url: url.to_string(),
            message: String::from("Europe PMC fetch failed"),
            is_timeout: true,
        }));
    };

    let parsed: EuropePmcEnvelope = serde_json::from_str(&json_raw)?;
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));

    let mut items = Vec::new();
    for r in parsed.result_list.map_or_else(Vec::new, |rl| rl.result) {
        if r.is_retracted.as_deref() == Some("Y") {
            continue;
        }
        let title = strip_html(r.title.as_deref().unwrap_or(""));
        let abstract_clean = strip_html(r.abstract_text.as_deref().unwrap_or(""));
        if title.is_empty() || abstract_clean.is_empty() {
            continue;
        }

        let pmid = r.pmid.as_deref().map_or("", str::trim);
        let pmcid = r.pmcid.as_deref().map_or("", str::trim);
        let doi = r.doi.as_deref().map_or("", str::trim);
        let candidate_url = if !pmid.is_empty() {
            format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/")
        } else if !pmcid.is_empty() {
            format!("https://europepmc.org/article/PMC/{pmcid}")
        } else if !doi.is_empty() {
            format!("https://doi.org/{doi}")
        } else {
            continue;
        };

        let mut parts = vec![abstract_clean];
        if let Some(j) = r.journal_title.as_deref() {
            let cj = strip_html(j);
            if !cj.is_empty() {
                parts.push(format!("Journal: {cj}."));
            }
        }
        if !pmid.is_empty() {
            parts.push(format!("PMID: {pmid}."));
        }
        if !pmcid.is_empty() {
            parts.push(format!("PMCID: {pmcid}."));
        }
        if !doi.is_empty() {
            parts.push(format!("DOI: {doi}."));
        }

        let date_input = r
            .first_publication_date
            .clone()
            .or_else(|| r.pub_year.as_ref().map(|y| format!("{y}-01-01")));
        let published_at = parse_date_to_iso(date_input.as_deref());

        let permissive_oa = r.is_open_access.as_deref() == Some("Y")
            && is_permissive_open_access_license(r.license.as_deref());
        let ext_id = if !pmid.is_empty() {
            Some(pmid.to_owned())
        } else if !pmcid.is_empty() {
            Some(pmcid.to_owned())
        } else {
            r.id.or_else(|| (!doi.is_empty()).then(|| doi.to_owned()))
        };

        items.push(FeedItem {
            title,
            url: candidate_url,
            text: parts.join(" "),
            published_at,
            external_id: ext_id,
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(false),
            jurisdiction: Some(jurisdiction.clone()),
            is_open_access: Some(permissive_oa),
            license_tier: Some(if permissive_oa {
                LicenseTier::OpenAccess
            } else {
                LicenseTier::Restricted
            }),
            ..FeedItem::default()
        });
    }

    items.sort_by(|a, b| {
        b.published_at
            .as_deref()
            .unwrap_or("")
            .cmp(a.published_at.as_deref().unwrap_or(""))
    });
    Ok(items)
}

/// Fetches oncology & supportive-care studies from PubMed E-utilities (`esearch` -> `efetch`),
/// promoting verified `CC BY`/`CC0` articles to `OpenAccess` and automatically falling back to
/// Europe PMC on transient NCBI `429` or `5xx` errors.
pub async fn fetch_pubmed_query(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let has_key = ctx.ncbi_api_key.is_some();
    let mut esearch_url = Url::parse(&source.feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid PubMed feed_url: {err}")))?;

    let existing_keys: BTreeSet<String> = esearch_url
        .query_pairs()
        .map(|(k, _)| k.into_owned())
        .collect();
    let mut original_term = String::new();
    for (k, v) in esearch_url.query_pairs() {
        if k == "term" {
            original_term = v.into_owned();
        }
    }
    if original_term.is_empty()
        && let Some(t) = source.config_str("term")
    {
        original_term = t.to_owned();
    }

    {
        let mut qp = esearch_url.query_pairs_mut();
        if !existing_keys.contains("db") {
            qp.append_pair("db", "pubmed");
        }
        if !existing_keys.contains("retmode") {
            qp.append_pair("retmode", "json");
        }
        if !existing_keys.contains("term") && !original_term.is_empty() {
            qp.append_pair("term", &original_term);
        }
        qp.append_pair("tool", "chairside");
        qp.append_pair("email", &ctx.ncbi_email);
        if let Some(ref key) = ctx.ncbi_api_key {
            qp.append_pair("api_key", key);
        }
    }
    apply_ncbi_esearch_config_params(&mut esearch_url, source.config.as_ref(), "25");

    let run_fallback = |term: String| async move {
        let translated = translate_pubmed_term_to_europe_pmc_query(&term);
        let fallback_source = SourceRecord {
            feed_url: String::from("https://www.ebi.ac.uk/europepmc/webservices/rest/search"),
            source_kind: String::from("europe_pmc_query"),
            config: Some(json!({
                "query": format!("(SRC:MED) AND ({translated})"),
                "open_access_only": false,
                "page_size": 25
            })),
            ..source.clone()
        };
        fetch_europe_pmc_query(&fallback_source, ctx).await
    };

    ctx.ncbi_rate_limiter
        .wait_turn(has_key, ctx.sleeper.as_ref())
        .await;
    let esearch_raw = match fetch_with_timeout(
        ctx,
        esearch_url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await
    {
        Ok(raw) => raw,
        Err(err) => {
            if matches!(err.http_status(), Some(429) | Some(500..=599)) {
                return run_fallback(original_term).await;
            }
            return Err(err);
        }
    };

    let parsed: EsearchEnvelope = serde_json::from_str(&esearch_raw)?;
    let ids: Vec<String> = parsed
        .esearchresult
        .map_or_else(Vec::new, |r| r.idlist)
        .into_iter()
        .take(25)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut efetch_url = Url::parse("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi")
        .map_err(|err| PipelineError::Config(err.to_string()))?;
    {
        let mut qp = efetch_url.query_pairs_mut();
        qp.append_pair("db", "pubmed");
        qp.append_pair("id", &ids.join(","));
        qp.append_pair("retmode", "xml");
        qp.append_pair("tool", "chairside");
        qp.append_pair("email", &ctx.ncbi_email);
        if let Some(ref key) = ctx.ncbi_api_key {
            qp.append_pair("api_key", key);
        }
    }

    ctx.ncbi_rate_limiter
        .wait_turn(has_key, ctx.sleeper.as_ref())
        .await;
    let xml = match fetch_with_timeout(
        ctx,
        efetch_url.as_str(),
        ExpectedContentKind::Xml,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await
    {
        Ok(body) => body,
        Err(err) => {
            if matches!(err.http_status(), Some(429) | Some(500..=599)) {
                return run_fallback(original_term).await;
            }
            return Err(err);
        }
    };

    let parsed_items = parse_pubmed_efetch_xml(&xml);
    let pmids: Vec<String> = parsed_items
        .iter()
        .filter_map(|i| i.external_id.clone())
        .collect();
    let permissive_pmids = lookup_permissive_open_access_pmids(&pmids, ctx).await;
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));

    Ok(parsed_items
        .into_iter()
        .map(|mut item| {
            let oa = item
                .external_id
                .as_ref()
                .is_some_and(|id| permissive_pmids.contains(id));
            item.source_id = Some(source.id.clone());
            item.source_name = Some(source.name.clone());
            item.feed_url = Some(source.feed_url.clone());
            item.source_kind = Some(source.source_kind.clone());
            item.is_general_feed = Some(false);
            item.jurisdiction = Some(jurisdiction.clone());
            item.is_open_access = Some(oa);
            item.license_tier = Some(if oa {
                LicenseTier::OpenAccess
            } else {
                LicenseTier::Restricted
            });
            item
        })
        .collect())
}

/// Parses a Crossref `/works` JSON response (`message.items[]`) into [`FeedItem`] records.
pub fn parse_crossref_works_response(
    json_raw: &str,
    source: &SourceRecord,
) -> Result<Vec<FeedItem>, PipelineError> {
    let val: Value = serde_json::from_str(json_raw)?;
    let Some(rows) = val
        .get("message")
        .and_then(|m| m.get("items"))
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));
    let mut items = Vec::new();

    for row in rows {
        let doi = row
            .get("DOI")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let title_raw = row
            .get("title")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .unwrap_or("");
        let title = strip_html(title_raw);
        if doi.is_empty() || title.is_empty() {
            continue;
        }

        let abstract_clean = strip_html(row.get("abstract").and_then(Value::as_str).unwrap_or(""));
        let journal = row
            .get("container-title")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(Value::as_str)
            .map(strip_html)
            .unwrap_or_default();

        let published_at = ["published-online", "published-print", "issued"]
            .into_iter()
            .find_map(|field| {
                let parts = row
                    .get(field)?
                    .get("date-parts")?
                    .as_array()?
                    .first()?
                    .as_array()?;
                let y = i32::try_from(parts.first()?.as_i64()?).ok()?;
                let m = parts
                    .get(1)
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(1);
                let d = parts
                    .get(2)
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(1);
                let nd = NaiveDate::from_ymd_opt(y, m, d)?;
                let ndt = nd.and_hms_opt(0, 0, 0)?;
                Some(format_utc_millis(Utc.from_utc_datetime(&ndt)))
            });

        let permissive_oa = row
            .get("license")
            .and_then(Value::as_array)
            .is_some_and(|lics| {
                lics.iter().any(|l| {
                    is_permissive_open_access_license(l.get("URL").and_then(Value::as_str))
                })
            });

        let mut text_parts = Vec::new();
        if !abstract_clean.is_empty() {
            text_parts.push(abstract_clean);
        }
        if !journal.is_empty() {
            text_parts.push(format!("Journal: {journal}."));
        }
        text_parts.push(format!("DOI: {doi}."));

        items.push(FeedItem {
            title: title.clone(),
            url: format!("https://doi.org/{}", doi.to_ascii_lowercase()),
            text: text_parts.join(" "),
            published_at,
            external_id: Some(doi.to_ascii_lowercase()),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(source.is_general_feed),
            jurisdiction: Some(jurisdiction.clone()),
            is_open_access: Some(permissive_oa),
            license_tier: Some(if permissive_oa {
                LicenseTier::OpenAccess
            } else {
                LicenseTier::Restricted
            }),
            ..FeedItem::default()
        });
    }

    Ok(items)
}

/// Fetches Crossref `/works` JSON using Crossref's polite pool (`mailto=editorial@readchairside.com`).
pub async fn fetch_crossref_works(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let mut url = Url::parse(&source.feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid Crossref feed_url: {err}")))?;
    let has_mailto = url.query_pairs().any(|(k, _)| k == "mailto");
    if !has_mailto {
        url.query_pairs_mut()
            .append_pair("mailto", POLITE_POOL_MAILTO);
    }
    let raw = fetch_with_timeout(
        ctx,
        url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    parse_crossref_works_response(&raw, source)
}

#[derive(Debug, Default, Deserialize)]
struct OpenFdaDrugsResponse {
    #[serde(default)]
    results: Vec<OpenFdaDrugRow>,
}

#[derive(Debug, Default, Deserialize)]
struct OpenFdaDrugRow {
    #[serde(default)]
    application_number: Option<String>,
    #[serde(default)]
    sponsor_name: Option<String>,
    #[serde(default)]
    openfda: Option<OpenFdaMeta>,
    #[serde(default)]
    products: Vec<OpenFdaProduct>,
    #[serde(default)]
    submissions: Vec<OpenFdaSubmission>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct OpenFdaMeta {
    #[serde(default)]
    brand_name: Vec<String>,
    #[serde(default)]
    generic_name: Vec<String>,
    #[serde(default)]
    pharm_class_epc: Vec<String>,
    #[serde(default)]
    indication_and_usage: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct OpenFdaProduct {
    #[serde(default)]
    brand_name: Option<String>,
    #[serde(default)]
    active_ingredients: Vec<OpenFdaIngredient>,
}

#[derive(Debug, Default, Deserialize)]
struct OpenFdaIngredient {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct OpenFdaSubmission {
    #[serde(default)]
    submission_type: Option<String>,
    #[serde(default)]
    submission_number: Option<String>,
    #[serde(default)]
    submission_status: Option<String>,
    #[serde(default)]
    submission_status_date: Option<String>,
    #[serde(default)]
    submission_class_code: Option<String>,
    #[serde(default)]
    submission_class_code_description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct OpenFdaLabelRecord {
    #[serde(default)]
    indications_and_usage: Vec<String>,
    #[serde(default)]
    clinical_studies: Vec<String>,
    #[serde(default)]
    boxed_warning: Vec<String>,
    #[serde(default)]
    adverse_reactions: Vec<String>,
    #[serde(default)]
    openfda: Option<OpenFdaMeta>,
}

#[derive(Debug, Default, Deserialize)]
struct OpenFdaLabelEnvelope {
    #[serde(default)]
    results: Vec<OpenFdaLabelRecord>,
}

fn is_qualifying_efficacy_submission(
    sub: &OpenFdaSubmission,
    allowed_classes: &[String],
    excluded_codes: &[String],
) -> bool {
    if !sub
        .submission_status
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("AP"))
    {
        return false;
    }
    let sub_type = sub
        .submission_type
        .as_deref()
        .map_or("", str::trim)
        .to_ascii_uppercase();
    if sub_type != "ORIG" && sub_type != "SUPPL" {
        return false;
    }

    let code = sub
        .submission_class_code
        .as_deref()
        .map_or("", str::trim)
        .to_ascii_uppercase();
    let desc = sub
        .submission_class_code_description
        .as_deref()
        .map_or("", str::trim)
        .to_ascii_uppercase();
    let combined = format!("{code} {desc}");

    for excl in excluded_codes {
        let token = excl.to_ascii_uppercase();
        if code == token || (!token.is_empty() && desc.contains(&token)) {
            return false;
        }
    }
    let lower_combined = combined.to_ascii_lowercase();
    if ["manufacturing", "cmc", "labeling", "rems", "packaging"]
        .iter()
        .any(|bad| lower_combined.contains(bad))
    {
        return false;
    }

    if sub_type == "ORIG" {
        return true;
    }
    if code.is_empty() && desc.is_empty() {
        return false;
    }
    allowed_classes.iter().any(|allowed| {
        let token = allowed.to_ascii_uppercase();
        code == token || desc.contains(&token) || combined.contains("EFFICACY")
    })
}

/// Builds the `openFDA` `/drug/drugsfda.json` approvals request URL for a 45-day window ending
/// at `now`, preserving any `search` / `limit` parameters already present in `feed_url`.
///
/// The Lucene `search` value uses plain spaces (`" AND "`, `" TO "`) so that
/// `Url::query_pairs_mut` form-encodes them exactly once (as `+`). Writing literal `+` here
/// would be re-encoded to `%2B`, which `openFDA` rejects with HTTP 500 `parse_exception`.
///
/// # Errors
///
/// Returns [`PipelineError::Config`] when `feed_url` is not a valid absolute URL.
pub fn build_openfda_approvals_url(
    feed_url: &str,
    now: DateTime<Utc>,
) -> Result<Url, PipelineError> {
    let mut url = Url::parse(feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid openFDA feed_url: {err}")))?;
    let existing_keys: BTreeSet<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
    if !existing_keys.contains("search") {
        let cutoff = now - ChronoDuration::days(45);
        let from_ymd = format!(
            "{:04}{:02}{:02}",
            cutoff.year(),
            cutoff.month(),
            cutoff.day()
        );
        let to_ymd = format!("{:04}{:02}{:02}", now.year(), now.month(), now.day());
        url.query_pairs_mut().append_pair(
            "search",
            &format!(
                "submissions.submission_status:\"AP\" AND submissions.submission_status_date:[{from_ymd} TO {to_ymd}]"
            ),
        );
    }
    if !existing_keys.contains("limit") {
        url.query_pairs_mut().append_pair("limit", "40");
    }
    Ok(url)
}

/// Fetches recent NDA/BLA efficacy approvals from `openFDA` (`/drug/drugsfda.json`), enriching
/// each application with `/drug/label.json` indications, clinical studies, boxed warnings, and adverse reactions.
#[allow(clippy::too_many_lines)]
pub async fn fetch_openfda_approvals(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let url = build_openfda_approvals_url(&source.feed_url, ctx.now)?;

    let raw = fetch_with_timeout(
        ctx,
        url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    let parsed: OpenFdaDrugsResponse = serde_json::from_str(&raw)?;

    let allowed_prefixes: Vec<String> = source
        .config
        .as_ref()
        .and_then(|c| c.get("application_prefixes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_ascii_uppercase())
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec![String::from("NDA"), String::from("BLA")]);

    let allowed_classes: Vec<String> = source
        .config
        .as_ref()
        .and_then(|c| c.get("submission_class_codes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            [
                "EFFICACY",
                "NEW_INDICATION",
                "TYPE 1",
                "TYPE 1/4",
                "TYPE 3",
                "TYPE 4",
                "TYPE 5",
                "TYPE 6",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
        });

    let excluded_codes: Vec<String> = source
        .config
        .as_ref()
        .and_then(|c| c.get("exclude_submission_class_codes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            [
                "LABELING",
                "MANUFACTURING (CMC)",
                "REMS",
                "CMC",
                "PACKAGING",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
        });

    let label_endpoint = source
        .config_str("enrichment_endpoint")
        .unwrap_or("https://api.fda.gov/drug/label.json");
    let mut label_cache: BTreeMap<String, Option<OpenFdaLabelRecord>> = BTreeMap::new();
    let mut items = Vec::new();
    let mut seen_submission_keys = BTreeSet::new();
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("US_FDA"));

    for row in parsed.results {
        let app_no = row
            .application_number
            .as_deref()
            .map_or("", str::trim)
            .to_ascii_uppercase();
        if app_no.is_empty()
            || !allowed_prefixes
                .iter()
                .any(|prefix| app_no.starts_with(prefix))
        {
            continue;
        }

        let mut qualifying: Vec<OpenFdaSubmission> = row
            .submissions
            .into_iter()
            .filter(|s| is_qualifying_efficacy_submission(s, &allowed_classes, &excluded_codes))
            .collect();
        if qualifying.is_empty() {
            continue;
        }
        qualifying.sort_by(|a, b| {
            let dc = b
                .submission_status_date
                .as_deref()
                .unwrap_or("")
                .cmp(a.submission_status_date.as_deref().unwrap_or(""));
            if dc != std::cmp::Ordering::Equal {
                return dc;
            }
            let nb = b
                .submission_number
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let na = a
                .submission_number
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            nb.cmp(&na)
        });

        let recent_subs: Vec<OpenFdaSubmission> = qualifying
            .iter()
            .filter(|s| {
                let Some(iso) = parse_date_to_iso(s.submission_status_date.as_deref()) else {
                    return false;
                };
                let Ok(dt) = DateTime::parse_from_rfc3339(&iso) else {
                    return false;
                };
                (ctx.now - dt.with_timezone(&Utc)).num_days() <= 90
            })
            .cloned()
            .collect();
        let subs_to_emit = if recent_subs.is_empty() {
            vec![qualifying[0].clone()]
        } else {
            recent_subs
        };

        let label = if let Some(cached) = label_cache.get(&app_no) {
            cached.clone()
        } else {
            let mut l_url = Url::parse(label_endpoint)
                .map_err(|err| PipelineError::Config(format!("invalid label_endpoint: {err}")))?;
            l_url
                .query_pairs_mut()
                .append_pair(
                    "search",
                    &format!("openfda.application_number:\"{app_no}\""),
                )
                .append_pair("limit", "1");
            let fetched = match fetch_with_timeout(
                ctx,
                l_url.as_str(),
                ExpectedContentKind::Json,
                DEFAULT_REQUEST_TIMEOUT_MS,
            )
            .await
            {
                Ok(l_raw) => serde_json::from_str::<OpenFdaLabelEnvelope>(&l_raw)
                    .ok()
                    .and_then(|env| env.results.into_iter().next()),
                Err(err) => {
                    if err.is_unsafe_url() {
                        return Err(err);
                    }
                    None
                }
            };
            label_cache.insert(app_no.clone(), fetched.clone());
            fetched
        };

        let label_indications = label
            .as_ref()
            .map(|l| truncate_section(&l.indications_and_usage.join(" "), 3500))
            .unwrap_or_default();
        let label_studies = label
            .as_ref()
            .map(|l| truncate_section(&l.clinical_studies.join(" "), 4500))
            .unwrap_or_default();
        let label_boxed = label
            .as_ref()
            .map(|l| truncate_section(&l.boxed_warning.join(" "), 1500))
            .unwrap_or_default();
        let label_adverse = label
            .as_ref()
            .map(|l| truncate_section(&l.adverse_reactions.join(" "), 2000))
            .unwrap_or_default();

        let mut drug_names = Vec::new();
        let mut seen_names = BTreeSet::new();
        let mut push_name = |raw_name: &str| {
            let trimmed = raw_name.trim();
            if !trimmed.is_empty() && seen_names.insert(trimmed.to_owned()) {
                drug_names.push(trimmed.to_owned());
            }
        };
        if let Some(l_meta) = label.as_ref().and_then(|l| l.openfda.as_ref()) {
            for n in &l_meta.generic_name {
                push_name(n);
            }
            for n in &l_meta.brand_name {
                push_name(n);
            }
        }
        if let Some(ref r_meta) = row.openfda {
            for n in &r_meta.generic_name {
                push_name(n);
            }
            for n in &r_meta.brand_name {
                push_name(n);
            }
        }
        for p in &row.products {
            if let Some(ref bn) = p.brand_name {
                push_name(bn);
            }
            for ing in &p.active_ingredients {
                if let Some(ref iname) = ing.name {
                    push_name(iname);
                }
            }
        }
        let primary_drug = drug_names
            .first()
            .cloned()
            .unwrap_or_else(|| app_no.clone());

        let haystack = [
            drug_names.join(" "),
            label
                .as_ref()
                .and_then(|l| l.openfda.as_ref())
                .map(|m| m.pharm_class_epc.join(" "))
                .unwrap_or_default(),
            row.openfda
                .as_ref()
                .map(|m| {
                    format!(
                        "{} {}",
                        m.pharm_class_epc.join(" "),
                        m.indication_and_usage.join(" ")
                    )
                })
                .unwrap_or_default(),
            label_indications.clone(),
            label_studies.clone(),
        ]
        .join(" ");

        let is_oncology = ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&haystack))
            || re_is_match(&ONCOLOGY_DRUG_OR_SHORTAGE_RE, &haystack);
        if !is_oncology {
            continue;
        }

        let numeric_app = app_no.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let appl_param = if numeric_app.is_empty() {
            app_no.as_str()
        } else {
            numeric_app
        };

        for sub in subs_to_emit {
            let sub_type = sub
                .submission_type
                .as_deref()
                .unwrap_or("ORIG")
                .trim()
                .to_ascii_uppercase();
            let sub_num = sub
                .submission_number
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(sub.submission_status_date.as_deref())
                .unwrap_or("0")
                .to_owned();
            let sub_key = format!("{app_no}-{sub_type}-{sub_num}");
            if !seen_submission_keys.insert(sub_key.clone()) {
                continue;
            }

            let iso_date = parse_date_to_iso(sub.submission_status_date.as_deref());
            let candidate_url = format!(
                "https://www.accessdata.fda.gov/scripts/cder/daf/index.cfm?event=overview.process&ApplNo={}&SubmissionType={}&SubmissionNo={}",
                encode_uri_component(appl_param),
                encode_uri_component(&sub_type),
                encode_uri_component(&sub_num)
            );

            let drugs_display = if drug_names.is_empty() {
                primary_drug.clone()
            } else {
                drug_names.join(", ")
            };
            let mut text_parts = vec![format!(
                "FDA approval {app_no} ({sub_type} {sub_num}) for {drugs_display}."
            )];
            if let Some(sponsor) = row.sponsor_name.as_deref().filter(|s| !s.trim().is_empty()) {
                text_parts.push(format!("Sponsor: {}.", sponsor.trim()));
            }
            if let Some(desc) = sub
                .submission_class_code_description
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                text_parts.push(format!("Submission class: {}.", desc.trim()));
            } else if let Some(code) = sub
                .submission_class_code
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                text_parts.push(format!("Submission class: {}.", code.trim()));
            }
            if !label_indications.is_empty() {
                text_parts.push(format!("Indications and usage: {label_indications}"));
            }
            if !label_studies.is_empty() {
                text_parts.push(format!("Clinical studies: {label_studies}"));
            }
            if !label_boxed.is_empty() {
                text_parts.push(format!("Boxed warning: {label_boxed}"));
            }
            if !label_adverse.is_empty() {
                text_parts.push(format!("Adverse reactions: {label_adverse}"));
            }

            items.push(FeedItem {
                title: format!("FDA approves {primary_drug} ({app_no} {sub_type}-{sub_num})"),
                url: candidate_url,
                text: text_parts.join(" "),
                published_at: iso_date,
                external_id: Some(sub_key),
                source_id: Some(source.id.clone()),
                source_name: Some(source.name.clone()),
                feed_url: Some(source.feed_url.clone()),
                source_kind: Some(source.source_kind.clone()),
                is_general_feed: Some(label.is_none()),
                jurisdiction: Some(jurisdiction.clone()),
                is_public_domain: Some(true),
                license_tier: Some(LicenseTier::PublicDomain),
                ..FeedItem::default()
            });
        }
    }

    Ok(items)
}

/// Parses `openFDA` Drug Shortages JSON (`/drug/shortages.json`) into grouped oncology shortage items.
#[allow(clippy::too_many_lines)]
pub fn parse_openfda_shortages_response(
    json_raw: &str,
    source: &SourceRecord,
) -> Result<Vec<FeedItem>, PipelineError> {
    let val: Value = serde_json::from_str(json_raw)?;
    let Some(rows) = val.get("results").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };

    struct ShortageGroup {
        drug_name: String,
        status_label: &'static str,
        iso_day: String,
        categories: BTreeSet<String>,
        forms: BTreeSet<String>,
        reasons: BTreeSet<String>,
        availability: BTreeSet<String>,
        companies: BTreeSet<String>,
        latest_date: String,
    }

    let mut grouped_order: Vec<String> = Vec::new();
    let mut grouped: BTreeMap<String, ShortageGroup> = BTreeMap::new();

    for row in rows {
        let status_raw = strip_html(row.get("status").and_then(Value::as_str).unwrap_or(""));
        let status_label = if status_raw.eq_ignore_ascii_case("resolved") {
            "Resolved"
        } else if status_raw.eq_ignore_ascii_case("current") {
            "Current"
        } else {
            continue;
        };

        let openfda = row.get("openfda");
        let drug_name_raw = row
            .get("generic_name")
            .and_then(Value::as_str)
            .or_else(|| openfda?.get("generic_name")?.as_array()?.first()?.as_str())
            .or_else(|| row.get("brand_name").and_then(Value::as_str))
            .or_else(|| openfda?.get("brand_name")?.as_array()?.first()?.as_str())
            .unwrap_or("");
        let drug_name = strip_html(drug_name_raw);
        if drug_name.is_empty() {
            continue;
        }

        let categories: Vec<String> = match row.get("therapeutic_category") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .map(strip_html)
                .filter(|s| !s.is_empty())
                .collect(),
            Some(Value::String(s)) => {
                let c = strip_html(s);
                if c.is_empty() { Vec::new() } else { vec![c] }
            }
            _ => Vec::new(),
        };
        let pharm_classes: Vec<String> = openfda
            .and_then(|o| o.get("pharm_class_epc"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(strip_html)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let routes: Vec<String> = openfda
            .and_then(|o| o.get("route"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(strip_html)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let dosage_form = strip_html(row.get("dosage_form").and_then(Value::as_str).unwrap_or(""));
        let presentation = strip_html(
            row.get("presentation")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let reason = strip_html(
            row.get("shortage_reason")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let avail = strip_html(
            row.get("availability")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let company = strip_html(
            row.get("company_name")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let date_raw = strip_html(
            row.get("update_date")
                .or_else(|| row.get("initial_posting_date"))
                .and_then(Value::as_str)
                .unwrap_or(""),
        );

        let haystack = [
            drug_name.as_str(),
            &categories.join(" "),
            &pharm_classes.join(" "),
            dosage_form.as_str(),
            presentation.as_str(),
            reason.as_str(),
        ]
        .join(" ");

        let is_oncology = ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&haystack))
            || re_is_match(&ONCOLOGY_DRUG_OR_SHORTAGE_RE, &haystack);
        if !is_oncology {
            continue;
        }

        let iso_date = parse_date_to_iso(Some(&date_raw)).unwrap_or_default();
        let iso_day = if iso_date.len() >= 10 {
            iso_date[..10].to_owned()
        } else {
            String::from("unknown")
        };
        let slug: String = drug_name
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let key = format!("{slug}:{status_label}:{iso_day}");

        if !grouped.contains_key(&key) {
            grouped_order.push(key.clone());
            grouped.insert(
                key.clone(),
                ShortageGroup {
                    drug_name: drug_name.clone(),
                    status_label,
                    iso_day,
                    categories: BTreeSet::new(),
                    forms: BTreeSet::new(),
                    reasons: BTreeSet::new(),
                    availability: BTreeSet::new(),
                    companies: BTreeSet::new(),
                    latest_date: iso_date.clone(),
                },
            );
        }
        if let Some(entry) = grouped.get_mut(&key) {
            for c in categories.into_iter().chain(pharm_classes) {
                entry.categories.insert(c);
            }
            if !dosage_form.is_empty() {
                entry.forms.insert(dosage_form);
            }
            for r in routes {
                entry.forms.insert(r);
            }
            if !reason.is_empty() {
                entry.reasons.insert(reason);
            }
            if !avail.is_empty() {
                entry.availability.insert(avail);
            }
            if !company.is_empty() {
                entry.companies.insert(company);
            }
            if !iso_date.is_empty() && iso_date > entry.latest_date {
                entry.latest_date = iso_date;
            }
        }
    }

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("US_FDA"));
    let mut items = Vec::new();
    for key in grouped_order {
        let Some(entry) = grouped.remove(&key) else {
            continue;
        };
        let st_code = if entry.status_label == "Resolved" {
            "r"
        } else {
            "c"
        };
        let url = format!(
            "https://www.accessdata.fda.gov/scripts/drugshortages/dsp_ActiveIngredientDetails.cfm?AI={}&st={st_code}&tab=tabs-1",
            encode_uri_component(&entry.drug_name)
        );
        let forms_list = if entry.forms.is_empty() {
            String::from("injectable or oral oncology formulation")
        } else {
            entry.forms.into_iter().collect::<Vec<_>>().join(", ")
        };
        let cat_list = if entry.categories.is_empty() {
            String::from("Oncology")
        } else {
            entry.categories.into_iter().collect::<Vec<_>>().join(", ")
        };
        let reason_list = if entry.reasons.is_empty() {
            String::from("Supply and demand update")
        } else {
            entry.reasons.into_iter().collect::<Vec<_>>().join("; ")
        };
        let avail_list = if entry.availability.is_empty() {
            String::from("Check manufacturer allocation details")
        } else {
            entry
                .availability
                .into_iter()
                .collect::<Vec<_>>()
                .join("; ")
        };
        let company_list: String = entry
            .companies
            .into_iter()
            .take(5)
            .collect::<Vec<_>>()
            .join(", ");

        let title = if entry.status_label == "Resolved" {
            format!(
                "FDA drug shortage resolved for oncology drug {}",
                entry.drug_name
            )
        } else {
            format!(
                "FDA active drug shortage update for oncology drug {}",
                entry.drug_name
            )
        };

        let mut text_parts = vec![
            format!(
                "U.S. FDA Drug Shortages status: {} shortage update for oncology and supportive care medication {}.",
                entry.status_label, entry.drug_name
            ),
            format!("Therapeutic category: {cat_list}."),
            format!("Dosage form and route: {forms_list}."),
            format!("Reported reason: {reason_list}."),
            format!("Availability status: {avail_list}."),
        ];
        if !company_list.is_empty() {
            text_parts.push(format!("Reported manufacturers: {company_list}."));
        }
        text_parts.push(format!("Published update date: {}.", entry.iso_day));
        text_parts.push(format!(
            "Patients receiving {} for cancer care should discuss supply and treatment scheduling with their oncology team.",
            entry.drug_name
        ));

        items.push(FeedItem {
            title,
            url,
            text: text_parts.join(" "),
            published_at: (!entry.latest_date.is_empty()).then_some(entry.latest_date),
            external_id: Some(format!("shortage-{key}")),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(false),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            is_open_access: Some(false),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });
    }

    Ok(items)
}

/// Fetches `openFDA` Drug Shortages (`sort=update_date:desc&limit=100`).
pub async fn fetch_openfda_shortages(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let mut url = Url::parse(&source.feed_url)
        .map_err(|err| PipelineError::Config(format!("invalid openFDA shortages URL: {err}")))?;
    let existing: BTreeSet<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
    if !existing.contains("sort") {
        let sort_val = source.config_str("sort").unwrap_or("update_date:desc");
        url.query_pairs_mut().append_pair("sort", sort_val);
    }
    if !existing.contains("limit") {
        let limit_val = source
            .config_i64("limit")
            .filter(|n| *n > 0)
            .map_or_else(|| String::from("100"), |n| n.to_string());
        url.query_pairs_mut().append_pair("limit", &limit_val);
    }

    let raw = fetch_with_timeout(
        ctx,
        url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    parse_openfda_shortages_response(&raw, source)
}

fn extract_date_from_text(text: &str) -> Option<String> {
    let caps = re_captures_first(&INLINE_DATE_EXTRACT_RE, text)?;
    parse_date_to_iso(caps.get(1).map(|m| m.as_str()))
}

/// Parses the FDA Oncology / Hematologic Approval Notifications HTML listing using `scraper`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn parse_fda_approval_html(html: &str, base_url: &str, source: &SourceRecord) -> Vec<FeedItem> {
    let Ok(base_parsed) = Url::parse(base_url) else {
        return Vec::new();
    };
    let cleaned_html = {
        let s1 = re_replace_all(&SCRIPT_BLOCK_RE, html, " ");
        let s2 = re_replace_all(&STYLE_BLOCK_RE, &s1, " ");
        s2.into_owned()
    };
    let doc = Html::parse_document(&cleaned_html);

    let Ok(tr_sel) = Selector::parse("tr") else {
        return Vec::new();
    };
    let Ok(td_sel) = Selector::parse("td") else {
        return Vec::new();
    };
    let Ok(a_sel) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let Ok(li_sel) = Selector::parse("li") else {
        return Vec::new();
    };
    let Ok(time_sel) = Selector::parse("time") else {
        return Vec::new();
    };

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("US_FDA"));
    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();

    let mut try_push = |out_items: &mut Vec<FeedItem>,
                        raw_href: &str,
                        raw_title: &str,
                        row_context: &str,
                        raw_date_hint: &str| {
        let decoded_href = decode_html_entities(raw_href);
        let Ok(resolved) = base_parsed.join(decoded_href.trim()) else {
            return;
        };
        if resolved.scheme() != "https" {
            return;
        }
        let Some(host) = resolved.host_str().map(str::to_ascii_lowercase) else {
            return;
        };
        if host == "archive-it.org"
            || host.ends_with(".archive-it.org")
            || host == "web.archive.org"
            || host.ends_with(".web.archive.org")
        {
            return;
        }
        if !host.ends_with("fda.gov") || !resolved.path().contains("/drugs/") {
            return;
        }
        if resolved.path() == base_parsed.path()
            || re_is_match(&FDA_HUB_EXCLUDED_PATH_RE, resolved.path())
        {
            return;
        }

        let resolved_str = resolved.to_string();
        if seen_urls.contains(&resolved_str) {
            return;
        }
        let title = strip_html(raw_title);
        if title.len() < 8 {
            return;
        }
        let context_text = strip_html(row_context);
        let published_at = parse_date_to_iso(Some(raw_date_hint))
            .or_else(|| extract_date_from_text(&context_text));
        let Some(pub_iso) = published_at else {
            return;
        };

        seen_urls.insert(resolved_str.clone());
        out_items.push(FeedItem {
            title: title.clone(),
            url: resolved_str.clone(),
            text: if context_text.is_empty() {
                title
            } else {
                context_text
            },
            published_at: Some(pub_iso),
            external_id: Some(resolved_str),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(false),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });
    };

    for tr in doc.select(&tr_sel) {
        let cells: Vec<String> = tr
            .select(&td_sel)
            .map(|td| strip_html(&td.inner_html()))
            .filter(|c| !c.is_empty())
            .collect();
        if cells.is_empty() {
            continue;
        }
        let Some(anchor) = tr.select(&a_sel).next() else {
            continue;
        };
        let Some(href) = anchor.value().attr("href") else {
            continue;
        };
        let anchor_text = strip_html(&anchor.inner_html());
        let date_cell = cells
            .iter()
            .find(|c| extract_date_from_text(c).is_some())
            .cloned()
            .unwrap_or_default();
        let row_text = format!(
            "U.S. FDA oncology approval notification: {anchor_text}. {}",
            cells.join(" ")
        );
        try_push(&mut items, href, &anchor_text, &row_text, &date_cell);
    }

    if items.is_empty() {
        for li in doc.select(&li_sel) {
            if li
                .ancestors()
                .filter_map(scraper::ElementRef::wrap)
                .any(|anc| matches!(anc.value().name(), "header" | "footer" | "nav" | "aside"))
            {
                continue;
            }
            let Some(anchor) = li.select(&a_sel).find(|a| {
                a.value().attr("href").is_some_and(|h| {
                    h.contains("/drugs/cancer-approvals/")
                        || h.contains("/drugs/resources-information-approved-drugs/")
                })
            }) else {
                continue;
            };
            let Some(href) = anchor.value().attr("href") else {
                continue;
            };
            let anchor_text = strip_html(&anchor.inner_html());
            let time_text = li
                .select(&time_sel)
                .next()
                .map(|t| {
                    t.value()
                        .attr("datetime")
                        .map_or_else(|| strip_html(&t.inner_html()), str::to_owned)
                })
                .unwrap_or_default();
            try_push(&mut items, href, &anchor_text, &li.inner_html(), &time_text);
        }
    }

    items
}

fn extract_html_main_text(html: &str) -> String {
    let doc = Html::parse_document(html);
    if let Ok(sel) = Selector::parse("main")
        && let Some(main_el) = doc.select(&sel).next()
    {
        return truncate_section(&main_el.inner_html(), 6000);
    }
    if let Ok(sel) = Selector::parse("article")
        && let Some(art_el) = doc.select(&sel).next()
    {
        return truncate_section(&art_el.inner_html(), 6000);
    }
    truncate_section(html, 6000)
}

/// Fetches FDA Oncology / Hematologic Approval Notifications HTML with `0273c97` Akamai HTTP 401
/// retry + browser headers and `300 ms` spacing between up to 10 detail-page enrichments.
pub async fn fetch_fda_html_approvals(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let html = fetch_with_timeout(
        ctx,
        &source.feed_url,
        ExpectedContentKind::Html,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    let parsed = parse_fda_approval_html(&html, &source.feed_url, source);

    let mut enriched = Vec::with_capacity(parsed.len());
    let mut detail_fetches = 0usize;

    for mut item in parsed {
        if detail_fetches < 10 && item.text.split_whitespace().count() < 45 {
            detail_fetches += 1;
            if detail_fetches > 1 {
                ctx.sleeper.sleep_ms(FDA_DETAIL_FETCH_SPACING_MS).await;
            }
            match fetch_with_timeout(
                ctx,
                &item.url,
                ExpectedContentKind::Html,
                DEFAULT_REQUEST_TIMEOUT_MS,
            )
            .await
            {
                Ok(detail_html) => {
                    let detail_text = extract_html_main_text(&detail_html);
                    if detail_text.len() > item.text.len() {
                        item.text = format!("{} {detail_text}", item.text).trim().to_owned();
                    }
                }
                Err(err) => {
                    if err.is_unsafe_url() {
                        return Err(err);
                    }
                }
            }
        }
        enriched.push(item);
    }

    Ok(enriched)
}

/// Parses Health Canada Notice of Compliance (`NOC`) JSON responses.
pub fn parse_health_canada_noc_response(
    json_raw: &str,
    source: &SourceRecord,
) -> Result<Vec<FeedItem>, PipelineError> {
    let val: Value = serde_json::from_str(json_raw)?;
    let rows_slice = if let Some(arr) = val.as_array() {
        arr.as_slice()
    } else if let Some(arr) = val.get("results").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = val.get("data").and_then(Value::as_array) {
        arr.as_slice()
    } else {
        &[]
    };

    let mut rows: Vec<&Value> = rows_slice.iter().collect();
    rows.sort_by(|a, b| {
        let da = a.get("noc_date").and_then(Value::as_str).unwrap_or("");
        let db = b.get("noc_date").and_then(Value::as_str).unwrap_or("");
        db.cmp(da)
    });

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("HEALTH_CANADA"));
    let mut items = Vec::new();

    for row in rows {
        let vet_flag = row
            .get("noc_vet_flag")
            .and_then(Value::as_str)
            .unwrap_or("");
        let prod_type = row
            .get("noc_product_type")
            .and_then(Value::as_str)
            .unwrap_or("");
        if vet_flag.eq_ignore_ascii_case("Y")
            || prod_type.to_ascii_lowercase().contains("veterinary")
        {
            continue;
        }

        let noc_no = match row.get("noc_number") {
            Some(Value::String(s)) => s.trim().to_owned(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        if noc_no.is_empty() {
            continue;
        }

        let str_field = |keys: &[&str]| -> String {
            keys.iter()
                .find_map(|k| row.get(*k).and_then(Value::as_str))
                .map(strip_html)
                .unwrap_or_default()
        };

        let brand = str_field(&["noc_br_brandname", "brand_name"]);
        let ingredient = str_field(&[
            "noc_ingredient_name",
            "active_ingredient",
            "medicinal_ingredient",
        ]);
        let therapeutic_class = str_field(&["noc_therapeutic_class", "therapeutic_class"]);
        let reason = str_field(&["noc_reason_filing", "reason_for_filing"]);
        let sub_class = str_field(&["noc_sub_class", "submission_class"]);
        let sub_type = str_field(&["noc_on_submission_type", "submission_type"]);
        let manufacturer = str_field(&["noc_manufacturer_name", "manufacturer_name"]);
        let conditional = row.get("noc_status_with_conditions").is_some_and(|v| {
            v.as_bool() == Some(true)
                || v.as_str()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case("Y"))
        });

        let haystack = format!("{therapeutic_class} {reason} {brand} {ingredient} {sub_class}");
        let lower_haystack = haystack.to_ascii_lowercase();
        let is_oncology = ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&haystack))
            || ["antineoplastic", "immunomodulat", "oncology", "hematolog"]
                .iter()
                .any(|kw| lower_haystack.contains(kw));
        if !is_oncology {
            continue;
        }

        let display_drug = match (brand.is_empty(), ingredient.is_empty()) {
            (false, false) => format!("{brand} ({ingredient})"),
            (false, true) => brand,
            (true, false) => format!("({ingredient})"),
            (true, true) => format!("NOC {noc_no}"),
        };
        let approval_type = if conditional {
            "Health Canada Notice of Compliance with Conditions (NOC/c)"
        } else {
            "Health Canada Notice of Compliance (NOC)"
        };
        let url = format!(
            "https://health-products.canada.ca/noc-ac/nocInfo?no={}",
            encode_uri_component(&noc_no)
        );
        let noc_date_raw = row.get("noc_date").and_then(Value::as_str);
        let published_at = parse_date_to_iso(noc_date_raw);

        let mut parts = vec![format!(
            "{approval_type} {noc_no} issued for {display_drug}."
        )];
        if !therapeutic_class.is_empty() {
            parts.push(format!("Therapeutic class: {therapeutic_class}."));
        }
        if !reason.is_empty() {
            parts.push(format!("Reason for filing and indication: {reason}."));
        }
        if !sub_type.is_empty() {
            parts.push(format!("Submission type: {sub_type}."));
        }
        if !sub_class.is_empty() {
            parts.push(format!("Submission class: {sub_class}."));
        }
        if !manufacturer.is_empty() {
            parts.push(format!("Manufacturer: {manufacturer}."));
        }
        if let Some(d) = noc_date_raw.filter(|s| !s.trim().is_empty()) {
            parts.push(format!("Notice date: {d}."));
        }
        parts.push(String::from(
            "Health Canada regulatory authorization for human oncology or supportive care use.",
        ));

        items.push(FeedItem {
            title: format!("{approval_type} approves {display_drug}"),
            url,
            text: parts.join(" "),
            published_at,
            external_id: Some(format!("NOC-{noc_no}")),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(false),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });

        if items.len() >= 50 {
            break;
        }
    }

    Ok(items)
}

/// Fetches Health Canada NOC JSON API.
pub async fn fetch_health_canada_noc(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let raw = fetch_with_timeout(
        ctx,
        &source.feed_url,
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    parse_health_canada_noc_response(&raw, source)
}

/// Parses ClinicalTrials.gov v2 `/api/v2/studies` JSON search results into [`FeedItem`] entries.
#[allow(clippy::too_many_lines)]
pub fn parse_clinical_trials_response(
    json_raw: &str,
    source: &SourceRecord,
) -> Result<Vec<FeedItem>, PipelineError> {
    #[derive(Deserialize)]
    struct StudiesEnvelope {
        #[serde(default)]
        studies: Vec<crate::integrity::ClinicalTrialsStudyPayload>,
    }

    let parsed: StudiesEnvelope = serde_json::from_str(json_raw)?;
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));
    let mut items = Vec::new();

    for study in parsed.studies {
        let Some(ref proto) = study.protocol_section else {
            continue;
        };
        let nct_id = proto
            .identification_module
            .as_ref()
            .and_then(|id| id.nct_id.as_deref())
            .map_or("", str::trim)
            .to_ascii_uppercase();
        if nct_id.is_empty() {
            continue;
        }
        let overall_status = proto
            .status_module
            .as_ref()
            .and_then(|s| s.overall_status.as_deref())
            .unwrap_or("")
            .to_ascii_uppercase();
        if matches!(
            overall_status.as_str(),
            "TERMINATED" | "WITHDRAWN" | "SUSPENDED"
        ) {
            continue;
        }

        let title = proto
            .identification_module
            .as_ref()
            .and_then(|id| id.brief_title.as_deref().or(id.official_title.as_deref()))
            .map(strip_html)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let official_title = proto
            .identification_module
            .as_ref()
            .and_then(|id| id.official_title.as_deref())
            .map(strip_html)
            .unwrap_or_default();
        let enrollment = proto
            .design_module
            .as_ref()
            .and_then(|d| d.enrollment_info.as_ref())
            .and_then(|e| e.count);
        let conditions: Vec<String> = proto
            .conditions_module
            .as_ref()
            .map(|c| {
                c.conditions
                    .iter()
                    .map(|s| strip_html(s))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let interventions: Vec<String> = proto
            .arms_interventions_module
            .as_ref()
            .map(|a| {
                a.interventions
                    .iter()
                    .filter_map(|i| i.name.as_deref())
                    .map(strip_html)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let all_measures = study
            .results_section
            .as_ref()
            .and_then(|r| r.outcome_measures_module.as_ref())
            .map_or(&[][..], |m| m.outcome_measures.as_slice());
        let primary_measures: Vec<_> = all_measures
            .iter()
            .filter(|m| {
                m.measure_type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("PRIMARY"))
            })
            .collect();
        let measures_to_report: Vec<_> = if primary_measures.is_empty() {
            all_measures.iter().take(1).collect()
        } else {
            primary_measures.into_iter().take(3).collect()
        };

        let mut outcome_summaries = Vec::new();
        for measure in measures_to_report {
            let m_title = strip_html(measure.title.as_deref().unwrap_or(""));
            if m_title.is_empty() {
                continue;
            }
            let mut group_map = BTreeMap::new();
            for g in &measure.groups {
                if let (Some(id), Some(gt)) = (g.id.as_deref(), g.title.as_deref()) {
                    let clean_gt = strip_html(gt);
                    if !id.is_empty() && !clean_gt.is_empty() {
                        group_map.insert(id.to_owned(), clean_gt);
                    }
                }
            }
            let mut measurements = Vec::new();
            for cls in &measure.classes {
                for cat in &cls.categories {
                    for meas in &cat.measurements {
                        let Some(val) = meas.value.as_deref().filter(|v| !v.trim().is_empty())
                        else {
                            continue;
                        };
                        let g_name = meas
                            .group_id
                            .as_deref()
                            .and_then(|gid| group_map.get(gid).map(String::as_str).or(Some(gid)))
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Arm");
                        measurements.push(format!("{g_name}: {val}"));
                    }
                }
            }
            let mut stats = Vec::new();
            for analysis in &measure.analyses {
                let mut sp = Vec::new();
                if let (Some(pt), Some(pv)) = (
                    analysis.param_type.as_deref(),
                    analysis.param_value.as_deref(),
                ) {
                    sp.push(format!("{pt} {pv}"));
                }
                if let (Some(lo), Some(hi)) = (
                    analysis.ci_lower_limit.as_deref(),
                    analysis.ci_upper_limit.as_deref(),
                ) {
                    let pct = analysis.ci_pct_value.as_deref().unwrap_or("95");
                    sp.push(format!("{pct}% CI {lo} to {hi}"));
                }
                if let Some(pval) = analysis.p_value.as_deref() {
                    sp.push(format!("p = {pval}"));
                }
                if !sp.is_empty() {
                    stats.push(sp.join(", "));
                }
            }

            let tf_suffix = measure
                .time_frame
                .as_deref()
                .map(strip_html)
                .filter(|s| !s.is_empty())
                .map_or_else(String::new, |tf| format!(" ({tf})"));
            let mut segs = vec![format!("Primary outcome {m_title}{tf_suffix}")];
            if !measurements.is_empty() {
                segs.push(format!("Results: {}", measurements.join(" vs ")));
            }
            if !stats.is_empty() {
                segs.push(format!("Statistics: {}", stats.join("; ")));
            }
            outcome_summaries.push(segs.join(". "));
        }

        let published_at = parse_date_to_iso(
            proto
                .status_module
                .as_ref()
                .and_then(|s| s.results_first_post_date_struct.as_ref())
                .and_then(|d| d.date.as_deref()),
        );
        let url = format!("https://clinicaltrials.gov/study/{nct_id}");

        let official_suffix = if !official_title.is_empty() && official_title != title {
            format!(": {official_title}")
        } else {
            String::new()
        };
        let mut text_parts = vec![format!(
            "ClinicalTrials.gov Phase 3 study {nct_id}{official_suffix}."
        )];
        if let Some(count) = enrollment {
            text_parts.push(format!("Enrolled {count} patients."));
        }
        if !conditions.is_empty() {
            text_parts.push(format!("Conditions: {}.", conditions.join(", ")));
        }
        if !interventions.is_empty() {
            text_parts.push(format!("Interventions: {}.", interventions.join(", ")));
        }
        if !overall_status.is_empty() {
            text_parts.push(format!("Trial status: {overall_status}."));
        }
        text_parts.extend(outcome_summaries);

        items.push(FeedItem {
            title,
            url,
            text: text_parts.join(" "),
            published_at,
            external_id: Some(nct_id),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(false),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });
    }

    Ok(items)
}

/// Fetches ClinicalTrials.gov v2 completed Phase 3 cancer studies with posted results.
pub async fn fetch_clinical_trials_results(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let mut url = Url::parse(&source.feed_url).map_err(|err| {
        PipelineError::Config(format!("invalid ClinicalTrials.gov feed_url: {err}"))
    })?;
    let mut existing: BTreeSet<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();

    if let Some(qp_obj) = source
        .config
        .as_ref()
        .and_then(|c| c.get("query_params"))
        .and_then(Value::as_object)
    {
        for (k, v) in qp_obj {
            if !existing.contains(k) && !v.is_null() {
                let val_str = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                url.query_pairs_mut().append_pair(k, &val_str);
                existing.insert(k.clone());
            }
        }
    }

    let defaults = [
        ("query.cond", "cancer"),
        (
            "filter.advanced",
            "AREA[Phase]PHASE3 AND AREA[HasResults]true",
        ),
        ("sort", "ResultsFirstPostDate:desc"),
        ("pageSize", "25"),
        ("format", "json"),
    ];
    for (k, v) in defaults {
        if !existing.contains(k) {
            url.query_pairs_mut().append_pair(k, v);
        }
    }

    let raw = fetch_with_timeout(
        ctx,
        url.as_str(),
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    parse_clinical_trials_response(&raw, source)
}

/// Parses NICE Technology Appraisals HTML guidance listing using `scraper`.
#[must_use]
pub fn parse_nice_guidance_html(
    html: &str,
    base_url: &str,
    source: &SourceRecord,
) -> Vec<FeedItem> {
    let Ok(base_parsed) = Url::parse(base_url) else {
        return Vec::new();
    };
    let doc = Html::parse_document(html);
    let Ok(block_sel) = Selector::parse("tr, li") else {
        return Vec::new();
    };
    let Ok(a_sel) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let Ok(time_sel) = Selector::parse("time") else {
        return Vec::new();
    };

    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("UK_MHRA"));
    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();

    for block in doc.select(&block_sel) {
        let Some(anchor) = block.select(&a_sel).find(|a| {
            a.value()
                .attr("href")
                .is_some_and(|h| re_is_match(&NICE_TA_ID_RE, h))
        }) else {
            continue;
        };
        let Some(raw_href) = anchor.value().attr("href") else {
            continue;
        };
        let title = strip_html(&anchor.inner_html());
        if title.is_empty() {
            continue;
        }
        let Ok(resolved) = base_parsed.join(decode_html_entities(raw_href).trim()) else {
            continue;
        };
        if resolved.scheme() != "https"
            || !resolved
                .host_str()
                .is_some_and(|h| h.to_ascii_lowercase().ends_with("nice.org.uk"))
        {
            continue;
        }
        let resolved_str = resolved.to_string();
        if !seen_urls.insert(resolved_str.clone()) {
            continue;
        }

        let ta_id = re_captures_first(&NICE_TA_ID_RE, &resolved_str)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_ascii_uppercase());
        let context_text = strip_html(&block.inner_html());
        let time_text = block
            .select(&time_sel)
            .next()
            .map(|t| {
                t.value()
                    .attr("datetime")
                    .map_or_else(|| strip_html(&t.inner_html()), str::to_owned)
            })
            .unwrap_or_default();
        let published_at =
            parse_date_to_iso(Some(&time_text)).or_else(|| extract_date_from_text(&context_text));

        items.push(FeedItem {
            title,
            url: resolved_str.clone(),
            text: format!(
                "NICE Technology Appraisal guidance {}: {context_text}",
                ta_id.as_deref().unwrap_or("")
            )
            .trim()
            .to_owned(),
            published_at,
            external_id: Some(ta_id.unwrap_or(resolved_str)),
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(source.source_kind.clone()),
            is_general_feed: Some(true),
            is_guideline: Some(true),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });
    }

    items
}

/// Fetches NICE Technology Appraisals HTML guidance.
pub async fn fetch_nice_html_guidance(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let html = fetch_with_timeout(
        ctx,
        &source.feed_url,
        ExpectedContentKind::Html,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    Ok(parse_nice_guidance_html(&html, &source.feed_url, source))
}

/// Extracted metadata and bounded prose from a trusted detail page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedDetailPage {
    pub prose: String,
    pub ids: ExtractedStudyIds,
    pub page_title: Option<String>,
    pub published_at: Option<String>,
}

/// Extracts `<main>` / `<article>` prose, `citation_doi` / `citation_pmid` meta tags, primary
/// study IDs, `<h1>` / `<title>`, and publication timestamps from detail HTML using `scraper`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn extract_detail_page_content(html: &str, allow_prose_doi_pmid: bool) -> ExtractedDetailPage {
    let cleaned_full = {
        let s1 = re_replace_all(&SCRIPT_BLOCK_RE, html, " ");
        let s2 = re_replace_all(&STYLE_BLOCK_RE, &s1, " ");
        let s3 = re_replace_all(&NOSCRIPT_BLOCK_RE, &s2, " ");
        let s4 = re_replace_all(&SVG_BLOCK_RE, &s3, " ");
        re_replace_all(&HTML_COMMENT_RE, &s4, " ").into_owned()
    };

    let doc = Html::parse_document(&cleaned_full);

    let primary_region = Selector::parse("main article")
        .ok()
        .and_then(|s| doc.select(&s).next().map(|e| e.inner_html()))
        .or_else(|| {
            Selector::parse("article")
                .ok()
                .and_then(|s| doc.select(&s).next().map(|e| e.inner_html()))
        })
        .or_else(|| {
            Selector::parse("main")
                .ok()
                .and_then(|s| doc.select(&s).next().map(|e| e.inner_html()))
        })
        .or_else(|| {
            Selector::parse("body")
                .ok()
                .and_then(|s| doc.select(&s).next().map(|e| e.inner_html()))
        })
        .unwrap_or_else(|| cleaned_full.clone());

    let mut cleaned_region = primary_region;
    for container_tag in ["nav", "footer", "aside", "form"] {
        cleaned_region = strip_xml_sections_by_tag(&cleaned_region, container_tag);
    }

    let mut published_at = None;
    let date_meta_names = [
        "article:published_time",
        "og:published_time",
        "dc.date",
        "dc.date.issued",
        "dcterms.issued",
        "dcterms.created",
        "datepublished",
        "pubdate",
        "publish-date",
        "date",
        "citation_publication_date",
        "citation_online_date",
    ];
    let mut meta_id_values = Vec::new();
    if let Ok(meta_sel) = Selector::parse("meta") {
        for meta in doc.select(&meta_sel) {
            let key = meta
                .value()
                .attr("name")
                .or_else(|| meta.value().attr("property"))
                .or_else(|| meta.value().attr("itemprop"))
                .unwrap_or("")
                .to_ascii_lowercase();
            let content = meta.value().attr("content").unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            if published_at.is_none() && date_meta_names.contains(&key.as_str()) {
                published_at = parse_date_to_iso(Some(content));
            }
            if matches!(
                key.as_str(),
                "citation_doi" | "dc.identifier" | "prism.doi" | "citation_pmid"
            ) {
                meta_id_values.push(content.to_owned());
            }
        }
    }

    let region_doc = Html::parse_fragment(&cleaned_region);
    if published_at.is_none()
        && let Ok(time_sel) = Selector::parse("time")
        && let Some(time_el) = region_doc
            .select(&time_sel)
            .next()
            .or_else(|| doc.select(&time_sel).next())
    {
        let cand = time_el
            .value()
            .attr("datetime")
            .map_or_else(|| strip_html(&time_el.inner_html()), str::to_owned);
        published_at = parse_date_to_iso(Some(&cand));
    }

    if published_at.is_none() {
        let visible_text = strip_html(&cleaned_region);
        if let Some(caps) = re_captures_first(&DETAIL_VISIBLE_DATE_RE, &visible_text)
            && let Some(m) = caps.get(1)
        {
            published_at = parse_date_to_iso(Some(m.as_str()));
        }
    }

    let decoded_region_for_ids = strip_non_primary_sections(&decode_html_entities(&cleaned_region));
    let meta_ids = extract_primary_study_ids("", "", &meta_id_values.join(" "), None).extracted_ids;
    let prose_ids = extract_primary_study_ids("", "", &decoded_region_for_ids, None).extracted_ids;

    let mut nct_set = BTreeSet::new();
    for n in meta_ids.nct_ids.into_iter().chain(prose_ids.nct_ids) {
        nct_set.insert(n);
    }
    let ids = ExtractedStudyIds {
        doi: meta_ids
            .doi
            .or_else(|| allow_prose_doi_pmid.then_some(prose_ids.doi).flatten()),
        pmid: meta_ids
            .pmid
            .or_else(|| allow_prose_doi_pmid.then_some(prose_ids.pmid).flatten()),
        nct_ids: nct_set.into_iter().collect(),
    };

    let h1_title = Selector::parse("h1")
        .ok()
        .and_then(|s| {
            region_doc
                .select(&s)
                .next()
                .map(|e| strip_html(&e.inner_html()))
        })
        .filter(|s| !s.is_empty());
    let head_title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next().map(|e| strip_html(&e.inner_html())))
        .filter(|s| !s.is_empty());
    let page_title = h1_title.or(head_title);
    let prose = truncate_section(&cleaned_region, 3500);

    ExtractedDetailPage {
        prose,
        ids,
        page_title,
        published_at,
    }
}

async fn fetch_detail_html(
    ctx: &AdapterContext,
    url: &str,
    timeout_ms: u64,
) -> Result<Option<String>, PipelineError> {
    let accept_header = "text/html, application/xhtml+xml;q=0.9";
    let res = if is_www_fda_gov_url(url) {
        fetch_fda_with_akamai_retry(
            ctx.transport.as_ref(),
            ctx.sleeper.as_ref(),
            url,
            accept_header,
            timeout_ms,
            ctx.fda_akamai_retry_delay_ms,
        )
        .await?
    } else {
        let req = HttpRequest::get(url)
            .with_header("Accept", accept_header)
            .with_header("User-Agent", CHAIRSIDE_USER_AGENT);
        safe_fetch(
            ctx.transport.as_ref(),
            req,
            SafeFetchOptions {
                max_redirects: 3,
                timeout_ms,
            },
        )
        .await?
    };

    if !res.is_success() {
        return Ok(None);
    }
    let ct = res
        .header("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_html_bot_wall(&res.body, Some(&ct), ExpectedContentKind::Html) {
        return Ok(None);
    }

    let trimmed = res.body.trim();
    let lower_head: String = trimmed
        .chars()
        .take(500)
        .collect::<String>()
        .to_ascii_lowercase();
    if ct.contains("rss")
        || ct.contains("atom")
        || ct.contains("application/json")
        || re_is_match(&XML_FEED_ROOT_RE, trimmed)
        || (lower_head.starts_with("<?xml")
            && !lower_head.contains("<html")
            && !lower_head.contains("<!doctype html"))
    {
        return Ok(None);
    }

    Ok(Some(res.body))
}

/// Bounded (`max_fetches = 6`) detail-page HTML enrichment for short trusted regulatory/public-health
/// snippets and copyright-safe primary-DOI discovery on `ESMO`/`MASCC` society feeds.
#[allow(clippy::too_many_lines)]
pub async fn enrich_short_trusted_feed_items(
    items: Vec<FeedItem>,
    source: &SourceRecord,
    ctx: &AdapterContext,
    max_fetches: usize,
    timeout_ms: u64,
) -> Result<Vec<FeedItem>, PipelineError> {
    let is_society_source = source.effective_requires_primary_doi();
    let mut detail_fetches = 0usize;
    let mut fda_detail_fetches = 0usize;
    let mut enriched = Vec::with_capacity(items.len());

    for mut base_item in items {
        if is_society_source {
            base_item.is_public_domain = Some(false);
            base_item.is_open_access = Some(false);
            base_item.license_tier = Some(LicenseTier::Restricted);
        }

        let Some(hostname) = Url::parse(&base_item.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        else {
            enriched.push(base_item);
            continue;
        };

        if !DETAIL_ENRICHABLE_HOSTS.contains(&hostname.as_str()) {
            enriched.push(base_item);
            continue;
        }

        let general_feed = is_general_feed_item(&PrefilterInput {
            title: &base_item.title,
            url: &base_item.url,
            text: &base_item.text,
            source_name: base_item
                .source_name
                .as_deref()
                .or(Some(source.name.as_str())),
            feed_url: base_item
                .feed_url
                .as_deref()
                .or(Some(source.feed_url.as_str())),
            is_general_feed: base_item.is_general_feed.or(Some(source.is_general_feed)),
            ..PrefilterInput::default()
        });

        let haystack = format!("{} {}", base_item.title, base_item.text);
        let passes_relevance = !general_feed
            || is_society_source
            || ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE
                .as_ref()
                .is_some_and(|re| re.is_match(&haystack))
            || re_is_match(&ONCOLOGY_DRUG_OR_SHORTAGE_RE, &haystack);

        if !passes_relevance {
            enriched.push(base_item);
            continue;
        }

        let word_count = count_substantive_words(&base_item.text);
        let existing_ids = extract_study_ids(&strip_non_primary_sections(&haystack));
        let needs_word_enrichment = word_count < 65;
        let needs_primary_doi = is_society_source && existing_ids.doi.is_none();
        let needs_date_enrichment = base_item.published_at.is_none();

        if (!needs_word_enrichment && !needs_primary_doi && !needs_date_enrichment)
            || detail_fetches >= max_fetches
        {
            enriched.push(base_item);
            continue;
        }

        detail_fetches += 1;
        if is_www_fda_gov_url(&base_item.url) {
            fda_detail_fetches += 1;
            if fda_detail_fetches > 1 {
                ctx.sleeper.sleep_ms(FDA_DETAIL_FETCH_SPACING_MS).await;
            }
        }

        let html = match fetch_detail_html(ctx, &base_item.url, timeout_ms).await {
            Ok(Some(body)) => body,
            Ok(None) => {
                enriched.push(base_item);
                continue;
            }
            Err(err) => {
                if err.is_unsafe_url() {
                    return Err(err);
                }
                enriched.push(base_item);
                continue;
            }
        };

        let extracted = extract_detail_page_content(&html, is_society_source);
        if is_society_source {
            // Copyright guard: for society feeds (ESMO, MASCC), persist ONLY extracted
            // primary study DOI/PMID/NCT identifiers and trial title — never society article prose.
            let mut meta_bits = Vec::new();
            if let Some(ref pt) = extracted.page_title
                && !base_item
                    .title
                    .to_ascii_lowercase()
                    .contains(&pt.to_ascii_lowercase())
            {
                meta_bits.push(format!("Trial title: {pt}."));
            }
            if let Some(ref doi) = extracted.ids.doi
                && !base_item.text.to_ascii_lowercase().contains(doi)
            {
                meta_bits.push(format!("Primary DOI: {doi}."));
            }
            if let Some(ref pmid) = extracted.ids.pmid
                && !base_item.text.contains(pmid)
            {
                meta_bits.push(format!("PMID: {pmid}."));
            }
            if !extracted.ids.nct_ids.is_empty() {
                let upper_text = base_item.text.to_ascii_uppercase();
                let missing: Vec<&str> = extracted
                    .ids
                    .nct_ids
                    .iter()
                    .map(String::as_str)
                    .filter(|nct| !upper_text.contains(*nct))
                    .collect();
                if !missing.is_empty() {
                    meta_bits.push(format!("ClinicalTrials.gov: {}.", missing.join(", ")));
                }
            }

            let mut parts = Vec::new();
            if !base_item.text.is_empty() {
                parts.push(base_item.text);
            }
            parts.extend(meta_bits);
            base_item.text = parts.join(" ").trim().to_owned();
            base_item.published_at = base_item.published_at.or(extracted.published_at);
            base_item.is_public_domain = Some(false);
            base_item.is_open_access = Some(false);
            base_item.license_tier = Some(LicenseTier::Restricted);
            base_item.extracted_ids = Some(extracted.ids);
            enriched.push(base_item);
            continue;
        }

        let mut parts = vec![base_item.text.clone()];
        let prose_head: String = extracted.prose.chars().take(80).collect();
        if !extracted.prose.is_empty() && !base_item.text.contains(&prose_head) {
            parts.push(extracted.prose);
        }
        let combined_so_far = parts.join(" ");
        let combined_lower = combined_so_far.to_ascii_lowercase();
        let combined_upper = combined_so_far.to_ascii_uppercase();
        if let Some(ref doi) = extracted.ids.doi
            && !combined_lower.contains(doi)
        {
            parts.push(format!("DOI: {doi}."));
        }
        if let Some(ref pmid) = extracted.ids.pmid
            && !combined_so_far.contains(pmid)
        {
            parts.push(format!("PMID: {pmid}."));
        }
        if !extracted.ids.nct_ids.is_empty() {
            let missing: Vec<&str> = extracted
                .ids
                .nct_ids
                .iter()
                .map(String::as_str)
                .filter(|nct| !combined_upper.contains(*nct))
                .collect();
            if !missing.is_empty() {
                parts.push(format!("ClinicalTrials.gov: {}.", missing.join(", ")));
            }
        }

        let enriched_text = parts
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_owned();
        let resolved_published_at =
            resolve_ema_epar_authorization_date(&base_item.url, &base_item.title, &enriched_text)
                .or(base_item.published_at)
                .or(extracted.published_at);
        let pub_domain = base_item
            .is_public_domain
            .unwrap_or_else(|| is_public_domain_url(&base_item.url));

        let mut merged_ncts = BTreeSet::new();
        for n in existing_ids
            .nct_ids
            .into_iter()
            .chain(extracted.ids.nct_ids)
        {
            merged_ncts.insert(n);
        }

        base_item.text = enriched_text;
        base_item.published_at = resolved_published_at;
        base_item.is_public_domain = Some(pub_domain);
        base_item.license_tier = Some(base_item.license_tier.unwrap_or(if pub_domain {
            LicenseTier::PublicDomain
        } else {
            LicenseTier::Restricted
        }));
        base_item.extracted_ids = Some(ExtractedStudyIds {
            doi: existing_ids.doi.or(extracted.ids.doi),
            pmid: existing_ids.pmid.or(extracted.ids.pmid),
            nct_ids: merged_ncts.into_iter().collect(),
        });
        enriched.push(base_item);
    }

    Ok(enriched)
}

fn is_gov_uk_search_api_source(source: &SourceRecord) -> bool {
    if source.source_kind == "gov_uk_search_api"
        || source.config_str("adapter") == Some("gov_uk_search_api")
    {
        return true;
    }
    Url::parse(&source.feed_url).is_ok_and(|u| {
        u.host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("www.gov.uk"))
            && u.path() == "/api/search.json"
    })
}

/// Parses GOV.UK Search API JSON responses (`/api/search.json`) for UK MHRA safety & oncology notices.
pub fn parse_gov_uk_search_response(
    json_raw: &str,
    source: &SourceRecord,
) -> Result<Vec<FeedItem>, PipelineError> {
    #[derive(Deserialize)]
    struct GovUkEnvelope {
        #[serde(default)]
        results: Vec<GovUkRow>,
    }
    #[derive(Deserialize)]
    struct GovUkRow {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        link: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        public_timestamp: Option<String>,
        #[serde(default)]
        content_id: Option<String>,
        #[serde(rename = "_id", default)]
        id: Option<String>,
    }

    let parsed: GovUkEnvelope = serde_json::from_str(json_raw)?;
    let base =
        Url::parse("https://www.gov.uk").map_err(|err| PipelineError::Config(err.to_string()))?;
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("UK_MHRA"));
    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();

    for row in parsed.results {
        let title = strip_html(row.title.as_deref().unwrap_or(""));
        let raw_link = row.link.as_deref().map_or("", str::trim);
        if title.is_empty() || raw_link.is_empty() {
            continue;
        }
        let Ok(mut u) = base.join(raw_link) else {
            continue;
        };
        if u.scheme() == "http"
            && u.host_str().is_some_and(|h| {
                HTTPS_UPGRADEABLE_HOSTS
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(h))
            })
        {
            let _ = u.set_scheme("https");
        }
        if u.scheme() != "https" {
            continue;
        }
        let Some(host) = u.host_str().map(str::to_ascii_lowercase) else {
            continue;
        };
        if host != "www.gov.uk" && !host.ends_with(".gov.uk") {
            continue;
        }
        let resolved_url = u.to_string();
        if !seen_urls.insert(resolved_url.clone()) {
            continue;
        }

        let description = strip_html(row.description.as_deref().unwrap_or(""));
        let published_at = parse_date_to_iso(row.public_timestamp.as_deref());
        let external_id = row
            .content_id
            .or(row.id)
            .or_else(|| Some(resolved_url.clone()));

        items.push(FeedItem {
            title: title.clone(),
            url: resolved_url,
            text: if description.is_empty() {
                title
            } else {
                description
            },
            published_at,
            external_id,
            source_id: Some(source.id.clone()),
            source_name: Some(source.name.clone()),
            feed_url: Some(source.feed_url.clone()),
            source_kind: Some(String::from("gov_uk_search_api")),
            is_general_feed: Some(source.is_general_feed),
            jurisdiction: Some(jurisdiction.clone()),
            is_public_domain: Some(true),
            is_open_access: Some(false),
            license_tier: Some(LicenseTier::PublicDomain),
            ..FeedItem::default()
        });
    }

    Ok(items)
}

/// Fetches GOV.UK MHRA Search API JSON and enriches short items.
pub async fn fetch_gov_uk_search_api(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    let raw = fetch_with_timeout(
        ctx,
        &source.feed_url,
        ExpectedContentKind::Json,
        DEFAULT_REQUEST_TIMEOUT_MS,
    )
    .await?;
    let parsed = parse_gov_uk_search_response(&raw, source)?;
    enrich_short_trusted_feed_items(parsed, source, ctx, 6, 8_000).await
}

fn apply_society_primary_doi_policy(items: Vec<FeedItem>, source: &SourceRecord) -> Vec<FeedItem> {
    if !source.effective_requires_primary_doi() {
        return items;
    }

    let mut promoted = Vec::new();
    for mut item in items {
        let ids = extract_study_ids(&format!("{} {} {}", item.url, item.title, item.text));
        let promoted_url = if let Some(doi) = ids.doi {
            format!("https://doi.org/{doi}")
        } else if let Some(pmid) = ids.pmid {
            format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/")
        } else {
            continue;
        };

        if !item.text.contains(&item.url) {
            item.text = format!("{} Discovery link: {}.", item.text, item.url)
                .trim()
                .to_owned();
        }
        let pub_domain = is_public_domain_url(&promoted_url);
        item.url = promoted_url;
        item.is_public_domain = Some(pub_domain);
        item.is_open_access = Some(false);
        item.license_tier = Some(if pub_domain {
            LicenseTier::PublicDomain
        } else {
            LicenseTier::Restricted
        });
        promoted.push(item);
    }

    promoted
}

/// Dispatches `source` to its dedicated lane adapter (`PubMed`, `PMC OA`, `Europe PMC`, `Crossref`,
/// `openFDA`, `FDA HTML`, `Health Canada NOC`, `GOV.UK MHRA`, `NICE HTML`, `ClinicalTrials.gov v2`,
/// or `RSS`/`Atom`/`RDF` + bounded detail enrichment).
pub async fn fetch_feed_items(
    source: &SourceRecord,
    ctx: &AdapterContext,
) -> Result<Vec<FeedItem>, PipelineError> {
    if source.source_kind == "reference" {
        return Ok(Vec::new());
    }

    let lower_url = source.feed_url.to_ascii_lowercase();
    let jurisdiction = source
        .jurisdiction
        .clone()
        .unwrap_or_else(|| String::from("GLOBAL_TRIAL"));

    let items = if source.source_kind == "pmc_oa_query"
        || source.config_str("db") == Some("pmc")
        || source.config_str("adapter") == Some("pmc_oa_query")
    {
        fetch_pmc_oa_query(source, ctx).await?
    } else if source.source_kind == "pubmed_query"
        || (source.source_kind == "api" && lower_url.contains("eutils.ncbi.nlm.nih.gov"))
    {
        fetch_pubmed_query(source, ctx).await?
    } else if source.source_kind == "europe_pmc_query"
        || (source.source_kind == "api" && lower_url.contains("ebi.ac.uk/europepmc"))
    {
        fetch_europe_pmc_query(source, ctx).await?
    } else if source.config_str("adapter") == Some("crossref_query")
        || (source.source_kind == "api" && lower_url.contains("api.crossref.org/works"))
    {
        fetch_crossref_works(source, ctx).await?
    } else if source.source_kind == "gov_uk_search_api"
        || (source.source_kind == "api" && is_gov_uk_search_api_source(source))
    {
        fetch_gov_uk_search_api(source, ctx).await?
    } else if source.source_kind == "api" && lower_url.contains("api.fda.gov/drug/drugsfda.json") {
        fetch_openfda_approvals(source, ctx).await?
    } else if source.source_kind == "api" && lower_url.contains("api.fda.gov/drug/shortages.json") {
        fetch_openfda_shortages(source, ctx).await?
    } else if source.source_kind == "api"
        && lower_url.contains("health-products.canada.ca/api/notice-of-compliance")
    {
        fetch_health_canada_noc(source, ctx).await?
    } else if source.source_kind == "api" && lower_url.contains("clinicaltrials.gov/api/v2/studies")
    {
        fetch_clinical_trials_results(source, ctx).await?
    } else if source.source_kind == "html" && lower_url.contains("fda.gov") {
        fetch_fda_html_approvals(source, ctx).await?
    } else if source.source_kind == "html" && lower_url.contains("nice.org.uk") {
        fetch_nice_html_guidance(source, ctx).await?
    } else {
        let xml = fetch_with_timeout(
            ctx,
            &source.feed_url,
            ExpectedContentKind::Xml,
            DEFAULT_REQUEST_TIMEOUT_MS,
        )
        .await?;
        let parsed: Vec<FeedItem> = parse_feed_xml(&xml)
            .into_iter()
            .map(|mut item| {
                let pub_domain = is_public_domain_url(&item.url);
                item.source_id = Some(source.id.clone());
                item.source_name = Some(source.name.clone());
                item.feed_url = Some(source.feed_url.clone());
                item.source_kind = Some(source.source_kind.clone());
                item.is_general_feed = Some(source.is_general_feed);
                item.is_guideline = Some(item.is_guideline.unwrap_or(source.is_guideline));
                item.jurisdiction = Some(jurisdiction.clone());
                item.is_public_domain = Some(pub_domain);
                item.license_tier = Some(if pub_domain {
                    LicenseTier::PublicDomain
                } else {
                    LicenseTier::Restricted
                });
                item
            })
            .collect();
        enrich_short_trusted_feed_items(parsed, source, ctx, 6, 8_000).await?
    };

    let normalized: Vec<FeedItem> = items
        .into_iter()
        .map(|mut item| {
            let pub_domain = item
                .is_public_domain
                .unwrap_or_else(|| is_public_domain_url(&item.url));
            let tier = compute_license_tier(
                &item.url,
                item.license_tier,
                Some(pub_domain),
                item.is_open_access,
            );
            if item.jurisdiction.is_none() {
                item.jurisdiction = Some(jurisdiction.clone());
            }
            item.is_public_domain = Some(pub_domain);
            item.license_tier = Some(tier);
            item
        })
        .collect();

    Ok(apply_society_primary_doi_policy(normalized, source))
}

/// Runs deterministic prefiltering, canonical URL deduplication, multi-source clustering
/// (DOI / NCT / PMID + drug/trial title similarity), authority winner resolution, license-tier
/// classification, and topic/cancer-tag pre-classification across fetched [`FeedItem`]s.
#[must_use]
pub fn plan_ingestion(items: &[FeedItem], now: Option<DateTime<Utc>>) -> PlannedIngestion {
    let now_iso = now.map(format_utc_millis);
    let mut pre_kept: Vec<(FeedItem, DedupeResult, LicenseTier)> = Vec::new();
    let mut drop_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut dropped = 0usize;

    for item in items {
        let verdict = prefilter(&PrefilterInput {
            title: &item.title,
            url: &item.url,
            text: &item.text,
            source_name: item.source_name.as_deref(),
            feed_url: item.feed_url.as_deref(),
            is_general_feed: item.is_general_feed,
            published_at: item.published_at.as_deref(),
            require_published_at: Some(true),
            now: now_iso.as_deref(),
            is_guideline: item.is_guideline,
        });
        if !verdict.keep {
            dropped += 1;
            for reason in verdict.reasons {
                *drop_reasons.entry(reason).or_insert(0) += 1;
            }
            continue;
        }

        let dedupe = dedupe_for_candidate(
            &item.url,
            &item.title,
            &item.text,
            item.source_name.as_deref(),
            item.source_kind.as_deref(),
        );
        let tier = compute_license_tier(
            &dedupe.normalized_url,
            item.license_tier,
            item.is_public_domain,
            item.is_open_access,
        );
        pre_kept.push((item.clone(), dedupe, tier));
    }

    // Secondary multi-source clustering pass: merge cross-outlet coverage of the same drug/trial
    // when one or both items lack explicit study IDs (`cluster:url:*`) and share non-conflicting
    // drug/trial title fingerprints, preferring structured study-ID cluster keys when present.
    for i in 1..pre_kept.len() {
        for j in 0..i {
            if pre_kept[i].1.story_cluster_key == pre_kept[j].1.story_cluster_key {
                continue;
            }
            let i_is_url = pre_kept[i].1.story_cluster_key.starts_with("cluster:url:");
            let j_is_url = pre_kept[j].1.story_cluster_key.starts_with("cluster:url:");
            if !i_is_url && !j_is_url {
                continue;
            }
            if titles_represent_same_story(
                &pre_kept[j].0.title,
                &pre_kept[j].1.extracted_ids,
                &pre_kept[i].0.title,
                &pre_kept[i].1.extracted_ids,
            ) {
                let target_key = if !j_is_url {
                    pre_kept[j].1.story_cluster_key.clone()
                } else if !i_is_url {
                    pre_kept[i].1.story_cluster_key.clone()
                } else {
                    pre_kept[j].1.story_cluster_key.clone()
                };
                if i_is_url {
                    pre_kept[i].1.story_cluster_key = target_key;
                } else {
                    pre_kept[j].1.story_cluster_key = target_key;
                }
                break;
            }
        }
    }

    struct ClusterWinnerEntry {
        rank: u8,
        license_tier: LicenseTier,
        dedupe_key: String,
    }

    let mut best_winner_by_cluster: BTreeMap<String, ClusterWinnerEntry> = BTreeMap::new();
    for (_item, dedupe, license_tier) in &pre_kept {
        let promote = match best_winner_by_cluster.get(&dedupe.story_cluster_key) {
            None => true,
            Some(existing) => {
                resolve_cluster_winner(
                    existing.rank,
                    dedupe.authority_rank,
                    ResolveClusterWinnerOptions {
                        existing_ingest_status: None,
                        existing_license_tier: Some(existing.license_tier),
                        incoming_license_tier: Some(*license_tier),
                    },
                ) == ClusterWinnerDecision::PromoteIncoming
            }
        };
        if promote {
            best_winner_by_cluster.insert(
                dedupe.story_cluster_key.clone(),
                ClusterWinnerEntry {
                    rank: dedupe.authority_rank,
                    license_tier: *license_tier,
                    dedupe_key: dedupe.dedupe_key.clone(),
                },
            );
        }
    }

    let mut seen_dedupe_keys = BTreeSet::new();
    let mut kept = Vec::new();
    let mut suppressed_duplicates = 0usize;

    for (mut item, dedupe, license_tier) in pre_kept {
        if !seen_dedupe_keys.insert(dedupe.dedupe_key.clone()) {
            suppressed_duplicates += 1;
            continue;
        }

        let suppressed_by_cluster = best_winner_by_cluster
            .get(&dedupe.story_cluster_key)
            .is_some_and(|w| w.dedupe_key != dedupe.dedupe_key);
        if suppressed_by_cluster {
            suppressed_duplicates += 1;
        }

        let preclassified_cancer_tag = preclassify_cancer_tag(&item.title, &item.text);
        item.url = dedupe.normalized_url.clone();
        item.license_tier = Some(license_tier);

        kept.push(KeptCandidate {
            item,
            dedupe_key: dedupe.dedupe_key,
            story_cluster_key: dedupe.story_cluster_key,
            extracted_ids: dedupe.extracted_ids,
            authority_tier: dedupe.authority_tier,
            authority_rank: dedupe.authority_rank,
            suppressed_by_cluster,
            license_tier,
            preclassified_cancer_tag,
        });
    }

    kept.sort_by(|a, b| {
        a.suppressed_by_cluster
            .cmp(&b.suppressed_by_cluster)
            .then_with(|| b.authority_rank.cmp(&a.authority_rank))
    });

    let active_kept_count = kept.iter().filter(|k| !k.suppressed_by_cluster).count();
    PlannedIngestion {
        kept,
        summary: IngestSummary {
            fetched: items.len(),
            kept: active_kept_count,
            dropped,
            suppressed_duplicates,
            drop_reasons,
        },
    }
}

/// Structured per-source error entry reported in [`IngestRunReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFetchErrorEntry {
    pub source_id: String,
    pub source_name: String,
    pub error: String,
    pub consecutive_failures: i32,
}

/// Persistence progress counters matching `ingest-feeds/index.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistenceProgress {
    pub total_kept: usize,
    pub attempted: usize,
    pub persisted: usize,
    pub skipped_existing: usize,
    pub completed: bool,
    pub halted_by_wall_clock: bool,
}

/// Structured JSON report emitted by `chairside-pipeline ingest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestRunReport {
    pub status: String,
    pub dry_run: bool,
    pub sources_processed: usize,
    pub source_error_count: usize,
    pub max_consecutive_source_failures: i32,
    pub source_errors: Vec<SourceFetchErrorEntry>,
    pub persistence_progress: PersistenceProgress,
    pub persisted: usize,
    pub promoted_cluster_winners: usize,
    pub summary: IngestSummary,
}

impl IngestRunReport {
    /// Enforces `0273c97` warning-tolerance vs hard-failure exit semantics:
    /// - Tolerates `< 3` transient single-source fetch errors (`max_consecutive_source_failures < 3`)
    ///   with structured warnings.
    /// - Fails non-zero when `>= 3` sources fail in a single run, any source hits `>= 3`
    ///   consecutive failures, all sources fail, or persistence fails/truncates.
    #[must_use]
    pub fn should_fail_exit(&self) -> bool {
        !self.persistence_progress.completed
            || self.status == "all_sources_failed"
            || self.source_error_count >= 3
            || self.max_consecutive_source_failures >= 3
    }
}

/// Options controlling [`run_ingest`].
#[derive(Clone)]
pub struct IngestOptions {
    pub dry_run: bool,
    pub max_wall_clock_ms: u64,
    pub concurrency: usize,
    pub offline_default_sources_if_missing: bool,
}

impl Default for IngestOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            max_wall_clock_ms: MAX_INGEST_WALL_CLOCK_MS,
            concurrency: 4,
            offline_default_sources_if_missing: false,
        }
    }
}

#[derive(Debug, Deserialize)]
struct ExistingDedupeRow {
    #[serde(default)]
    dedupe_key: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ExistingClusterPeerRow {
    id: String,
    external_url: String,
    #[serde(default)]
    story_cluster_key: Option<String>,
    ingest_status: String,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    license_tier: Option<String>,
}

/// Executes the complete `chairside-pipeline ingest` subcommand against `store` (or offline
/// default sources when `store` is `None` in `--dry-run` mode).
#[allow(clippy::too_many_lines)]
pub async fn run_ingest(
    store: Option<&dyn SupabaseStore>,
    ctx: &AdapterContext,
    options: &IngestOptions,
) -> Result<IngestRunReport, PipelineError> {
    let started_at = Instant::now();
    let is_dry_run = options.dry_run || store.is_some_and(SupabaseStore::is_dry_run);

    let sources: Vec<SourceRecord> = match store {
        Some(db) => {
            supabase_select(db, "sources", "active=eq.true&source_kind=neq.reference").await?
        }
        None if is_dry_run && options.offline_default_sources_if_missing => {
            default_verified_source_registry()
        }
        None => {
            return Err(PipelineError::Config(String::from(
                "Supabase configuration missing for live ingestion.",
            )));
        }
    };

    let concurrency = options.concurrency.max(1);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut handles = Vec::with_capacity(sources.len());

    for source in &sources {
        let sem = Arc::clone(&semaphore);
        let src_clone = source.clone();
        let ctx_clone = ctx.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await;
            fetch_feed_items(&src_clone, &ctx_clone).await
        }));
    }

    let mut all_items: Vec<FeedItem> = Vec::new();
    let mut source_errors: Vec<SourceFetchErrorEntry> = Vec::new();
    let mut succeeded_sources: Vec<SourceRecord> = Vec::new();
    let mut failed_sources: Vec<(SourceRecord, String, i32)> = Vec::new();

    for (idx, handle) in handles.into_iter().enumerate() {
        let source = &sources[idx];
        match handle.await {
            Ok(Ok(items)) => {
                all_items.extend(items);
                succeeded_sources.push(source.clone());
            }
            Ok(Err(err)) => {
                let err_msg = err.to_string();
                let next_failures = source.consecutive_failures.unwrap_or(0).max(0) + 1;
                source_errors.push(SourceFetchErrorEntry {
                    source_id: source.id.clone(),
                    source_name: source.name.clone(),
                    error: err_msg.clone(),
                    consecutive_failures: next_failures,
                });
                failed_sources.push((source.clone(), err_msg, next_failures));
            }
            Err(join_err) => {
                let err_msg = format!("source task join error: {join_err}");
                let next_failures = source.consecutive_failures.unwrap_or(0).max(0) + 1;
                source_errors.push(SourceFetchErrorEntry {
                    source_id: source.id.clone(),
                    source_name: source.name.clone(),
                    error: err_msg.clone(),
                    consecutive_failures: next_failures,
                });
                failed_sources.push((source.clone(), err_msg, next_failures));
            }
        }
    }

    let planned = plan_ingestion(&all_items, Some(ctx.now));
    let now_iso = format_utc_millis(ctx.now);

    let mut persisted = 0usize;
    let mut attempted = 0usize;
    let mut skipped_existing = 0usize;
    let mut promoted_cluster_winners = 0usize;
    let mut halted_by_wall_clock = false;

    if let Some(db) = store
        && !planned.kept.is_empty()
    {
        // Even in --dry-run mode with a live Supabase connection, read-only dedupe & cluster
        // SELECTs are safe to run; all mutating UPDATE/INSERT calls are gated behind `!is_dry_run`
        // AND blocked by `SupabaseRestClient`'s client-level dry-run write barrier.
        let mut existing_dedupe_keys = BTreeSet::new();
        let unique_dedupe_keys: Vec<String> = planned
            .kept
            .iter()
            .map(|k| k.dedupe_key.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        for chunk in unique_dedupe_keys.chunks(INGEST_QUERY_CHUNK_SIZE) {
            let query = format!(
                "select=id,dedupe_key&dedupe_key={}",
                encode_uri_component(&build_postgrest_in_filter(chunk))
            );
            let rows: Vec<ExistingDedupeRow> =
                supabase_select(db, "raw_candidates", &query).await?;
            for row in rows {
                if let Some(dk) = row.dedupe_key
                    && !dk.is_empty()
                {
                    existing_dedupe_keys.insert(dk);
                }
            }
        }

        let new_candidates: Vec<&KeptCandidate> = planned
            .kept
            .iter()
            .filter(|c| !existing_dedupe_keys.contains(&c.dedupe_key))
            .collect();
        skipped_existing = planned.kept.len().saturating_sub(new_candidates.len());

        let cluster_keys_to_check: Vec<String> = new_candidates
            .iter()
            .filter(|c| {
                !c.suppressed_by_cluster
                    && !c.story_cluster_key.starts_with("cluster:url:")
                    && !c.story_cluster_key.starts_with("url:")
            })
            .map(|c| c.story_cluster_key.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        let mut peers_by_cluster: BTreeMap<String, Vec<ExistingClusterPeerRow>> = BTreeMap::new();
        for chunk in cluster_keys_to_check.chunks(INGEST_QUERY_CHUNK_SIZE) {
            let query = format!(
                "select=id,external_url,story_cluster_key,ingest_status,status,license_tier&story_cluster_key={}",
                encode_uri_component(&build_postgrest_in_filter(chunk))
            );
            let peer_rows: Vec<ExistingClusterPeerRow> =
                supabase_select(db, "raw_candidates", &query).await?;
            for peer in peer_rows {
                if let Some(ref ck) = peer.story_cluster_key
                    && !ck.is_empty()
                {
                    peers_by_cluster.entry(ck.clone()).or_default().push(peer);
                }
            }
        }

        if !is_dry_run {
            let mut peer_ids_to_demote = BTreeSet::new();
            let mut rows_to_insert = Vec::with_capacity(new_candidates.len());

            for candidate in new_candidates {
                let mut ingest_status = if candidate.suppressed_by_cluster {
                    "skipped_duplicate"
                } else {
                    "pending_vet"
                };

                if ingest_status == "pending_vet"
                    && let Some(peers) = peers_by_cluster.get(&candidate.story_cluster_key)
                {
                    for peer in peers {
                        let peer_rank =
                            classify_source_authority(&peer.external_url, None, None).rank();
                        let effective_status = if peer.status.as_deref() == Some("vet_failed") {
                            "vet_failed"
                        } else {
                            peer.ingest_status.as_str()
                        };
                        let peer_tier = peer
                            .license_tier
                            .as_deref()
                            .and_then(LicenseTier::from_wire);
                        let decision = resolve_cluster_winner(
                            peer_rank,
                            candidate.authority_rank,
                            ResolveClusterWinnerOptions {
                                existing_ingest_status: Some(effective_status),
                                existing_license_tier: peer_tier,
                                incoming_license_tier: Some(candidate.license_tier),
                            },
                        );
                        if decision == ClusterWinnerDecision::PromoteIncoming {
                            if peer.ingest_status == "pending_vet" && !peer.id.is_empty() {
                                peer_ids_to_demote.insert(peer.id.clone());
                            }
                        } else {
                            ingest_status = "skipped_duplicate";
                            break;
                        }
                    }
                }

                let purge_after = compute_raw_text_purge_after(candidate.license_tier, ctx.now);
                rows_to_insert.push(json!({
                    "source_id": candidate.item.source_id,
                    "external_url": candidate.item.url,
                    "external_id": candidate.item.external_id,
                    "title": candidate.item.title,
                    "raw_text": candidate.item.text,
                    "dedupe_key": candidate.dedupe_key,
                    "story_cluster_key": candidate.story_cluster_key,
                    "extracted_ids": candidate.extracted_ids,
                    "ingest_status": ingest_status,
                    "status": "quarantined_auto",
                    "fetched_at": now_iso,
                    "source_published_at": candidate.item.published_at,
                    "license_tier": candidate.license_tier.as_str(),
                    "raw_text_purge_after": purge_after,
                }));
            }

            let demote_vec: Vec<String> = peer_ids_to_demote.into_iter().collect();
            for id_chunk in demote_vec.chunks(INGEST_QUERY_CHUNK_SIZE) {
                let query = format!(
                    "id={}&ingest_status=eq.pending_vet",
                    encode_uri_component(&build_postgrest_in_filter(id_chunk))
                );
                db.update_raw(
                    "raw_candidates",
                    &query,
                    json!({ "ingest_status": "skipped_duplicate" }),
                )
                .await?;
                promoted_cluster_winners += id_chunk.len();
            }

            for batch_rows in rows_to_insert.chunks(INGEST_INSERT_BATCH_SIZE) {
                let elapsed_ms =
                    u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
                if elapsed_ms >= options.max_wall_clock_ms {
                    halted_by_wall_clock = true;
                    break;
                }
                attempted += batch_rows.len();
                db.insert_raw(
                    "raw_candidates",
                    Value::Array(batch_rows.to_vec()),
                    InsertOptions {
                        returning: false,
                        on_conflict: Some(String::from("dedupe_key")),
                        ignore_duplicates: true,
                    },
                )
                .await?;
                persisted += batch_rows.len();
            }
        }
    }

    // Update migration 0008 `public.sources` health telemetry AFTER persistence completes
    // so truncated or dry-run executions never advance `last_fetched_at`.
    if let Some(db) = store
        && !is_dry_run
    {
        if !halted_by_wall_clock {
            for source in &succeeded_sources {
                let query = format!("id=eq.{}", encode_uri_component(&source.id));
                let full_patch = json!({
                    "last_fetched_at": now_iso,
                    "last_attempted_at": now_iso,
                    "last_fetch_status": "ok",
                    "last_fetch_error": Value::Null,
                    "consecutive_failures": 0,
                });
                if db.update_raw("sources", &query, full_patch).await.is_err() {
                    let _ = db
                        .update_raw("sources", &query, json!({ "last_fetched_at": now_iso }))
                        .await;
                }
            }
        }

        for (failed_source, err_msg, next_failures) in &failed_sources {
            let query = format!("id=eq.{}", encode_uri_component(&failed_source.id));
            let truncated_err: String = err_msg.chars().take(1000).collect();
            let _ = db
                .update_raw(
                    "sources",
                    &query,
                    json!({
                        "last_attempted_at": now_iso,
                        "last_fetch_status": "error",
                        "last_fetch_error": truncated_err,
                        "consecutive_failures": next_failures,
                    }),
                )
                .await;
        }
    }

    let persistence_progress = PersistenceProgress {
        total_kept: planned.kept.len(),
        attempted: if is_dry_run { 0 } else { attempted },
        persisted,
        skipped_existing,
        completed: is_dry_run || !halted_by_wall_clock,
        halted_by_wall_clock,
    };

    let all_sources_failed = !sources.is_empty() && source_errors.len() == sources.len();
    let status = if all_sources_failed {
        "all_sources_failed"
    } else if !persistence_progress.completed {
        "incomplete_persistence"
    } else if !source_errors.is_empty() {
        "partial_source_errors"
    } else {
        "ok"
    };

    let max_consecutive_source_failures = source_errors
        .iter()
        .map(|e| e.consecutive_failures)
        .max()
        .unwrap_or(0);

    Ok(IngestRunReport {
        status: String::from(status),
        dry_run: is_dry_run,
        sources_processed: sources.len(),
        source_error_count: source_errors.len(),
        max_consecutive_source_failures,
        source_errors,
        persistence_progress,
        persisted,
        promoted_cluster_winners,
        summary: planned.summary,
    })
}
