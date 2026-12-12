//! Clinical candidate vetting, `$0` free-tier closed-access copyright guard, DSMB-aware
//! ClinicalTrials.gov v2 verification, Gemini structured JSON client, and deterministic
//! `chairside-validator` rubric gating (`vet-candidates/index.ts` port + `0273c97` / migration `0008`).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use chairside_types::{
    ApprovalPathway, CancerTag, DeterministicEvaluationInput, EditorialStatus, EditorialSubscores,
    EvidenceStage, FREE_TIER_CT_GOV_GROUNDING_NOTE, FREE_TIER_MANUAL_DRAFT_REASON,
    GroundingContext, IngestStatus, LicenseTier, ScienceEditorOutput, StoryDraft, StoryDraftInput,
};
use chairside_validator::{
    MAX_PROMPT_RAW_TEXT_CHARS, clip_raw_text_for_prompt, evaluate_candidate_deterministically,
    is_valid_https_url, normalize_llm_draft_typography, strip_prompt_truncation_marker,
    validate_draft,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::dedupe::{
    extract_all_nct_ids, extract_doi, extract_pmid, infer_evidence_stage_heuristic,
    infer_jurisdiction_heuristic, preclassify_cancer_tag,
};
use crate::error::PipelineError;
use crate::http::{BoxFuture, HttpRequest, HttpTransport, SafeFetchOptions, Sleeper, safe_fetch};
use crate::integrity::{
    ClinicalTrialPublicSummary, check_clinical_trial_integrity, check_crossref_integrity,
    extract_primary_study_text_for_nct, fetch_clinical_trial_study_and_integrity,
    resolve_nct_ids_from_pmid, sanitize_ascii_prose, verify_europe_pmc_permissive_open_access,
};
use crate::prompt::{
    CandidatePromptInput, SCIENCE_EDITOR_SYSTEM_PROMPT, build_science_editor_user_prompt,
    parse_science_editor_output, science_editor_json_schema,
};
use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_first, re_is_match, re_replace_all,
};
use crate::supabase::{
    InsertOptions, SupabaseStore, encode_uri_component, supabase_select, supabase_upsert,
};

/// Default Gemini model for free-tier clinical drafting.
pub const DEFAULT_LLM_MODEL: &str = "gemini-3.5-flash-lite";
/// Default Google Generative Language v1beta base URL.
pub const DEFAULT_GEMINI_API_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
/// Default CLI `--batch-size` for `chairside-pipeline vet`.
pub const DEFAULT_VET_BATCH_SIZE: usize = 12;
/// Hard ceiling on LLM calls per `vet` invocation.
pub const MAX_CANDIDATES_PER_RUN: usize = 25;
/// Hard ceiling on total candidates (including `$0` deterministic holds) processed per run.
pub const MAX_DETERMINISTIC_PER_RUN: usize = 150;
/// Default inter-call Gemini pacing delay in live CLI runs (`4000 ms`, <= 15 RPM).
pub const DEFAULT_LLM_PACE_DELAY_MS: u64 = 4_000;
/// Maximum wall-clock budget (`120s`) per `vet` invocation.
pub const MAX_VET_WALL_CLOCK_MS: u64 = 120_000;
/// Poison-pill candidate block strike limit (`3`) before transitioning to `vet_failed`.
pub const MAX_VET_ATTEMPTS: i32 = 3;
/// Minimum substantive word count required for a public-domain ClinicalTrials.gov substitute summary.
pub const MIN_CT_GOV_PUBLIC_WORDS: usize = 40;

const PUBLIC_DOMAIN_VET_HOST_SUFFIXES: &[&str] = &[
    "fda.gov",
    "cancer.gov",
    "clinicaltrials.gov",
    "ema.europa.eu",
    "gov.uk",
    "nice.org.uk",
    "canada.ca",
    "cdc.gov",
    "who.int",
];

const HOSTNAME_SOURCE_LABELS: &[(&str, &str)] = &[
    ("fda.gov", "U.S. FDA"),
    ("pubmed.ncbi.nlm.nih.gov", "PubMed"),
    ("pmc.ncbi.nlm.nih.gov", "PubMed Central"),
    ("europepmc.org", "Europe PMC"),
    ("ebi.ac.uk", "Europe PMC"),
    ("clinicaltrials.gov", "ClinicalTrials.gov"),
    ("cancer.gov", "National Cancer Institute"),
    ("ema.europa.eu", "European Medicines Agency"),
    ("nice.org.uk", "NICE"),
    ("gov.uk", "UK MHRA"),
    ("canada.ca", "Health Canada"),
    ("ascopubs.org", "ASCO"),
    ("asco.org", "ASCO"),
    ("esmo.org", "ESMO"),
];

define_regex!(
    JOURNAL_IN_RAW_TEXT_RE,
    r"(?im)(?:^|\|\s*)Journal:\s*([^\r\n|;]{2,80})"
);
define_regex!(
    PUBMED_OR_EPMC_NAME_RE,
    r"(?i)(?-u:\b)(?:pubmed|europe\s*pmc)(?-u:\b)"
);
define_regex!(
    GEMINI_MODELS_GENERATE_PATH_RE,
    r"(?i)/models/[^/:]+:generateContent(?-u:\b)"
);
define_regex!(GEMINI_MODELS_TAIL_RE, r"(?i)/models/?$");
define_regex!(GEMINI_VERSION_TAIL_RE, r"(?i)/v1(?:beta|alpha)?/?$");
define_regex!(
    GUIDELINE_FRESHNESS_RE,
    r"(?i)(?-u:\b)(?:guideline|guidelines|practice\s+guideline|consensus\s+statement|cochrane\s+(?:review|database)|systematic\s+review)(?-u:\b)"
);
define_regex!(
    LLM_RATE_LIMIT_MSG_RE,
    r"(?i)(?-u:\b)(?:RESOURCE_EXHAUSTED|HTTP\s*429|status\s*(?:code\s*)?429|\(429\)|rate[-_\s]?limit(?:ed)?|too many requests)(?-u:\b)"
);
define_regex!(
    LLM_CONFIG_MSG_RE,
    r"(?i)(?-u:\b)(?:HTTP\s*(?:401|403|404)|status\s*(?:code\s*)?(?:401|403|404)|\((?:401|403|404)\)|API_KEY_INVALID|PERMISSION_DENIED|UNAUTHENTICATED|NOT_FOUND)(?-u:\b)|models/[^\s]+\s+is\s+not\s+found|model\s+not\s+found"
);
define_regex!(
    LLM_UPSTREAM_MSG_RE,
    r"(?i)(?-u:\b)(?:HTTP\s*50[0-9]|status\s*(?:code\s*)?50[0-9]|\(50[0-9]\)|UNAVAILABLE|DEADLINE_EXCEEDED|INTERNAL|ECONNRESET|ETIMEDOUT|EAI_AGAIN|ENOTFOUND|network\s+error|fetch\s+failed|timed\s*out|service\s+unavailable|bad\s+gateway)(?-u:\b)"
);
define_regex!(
    LLM_TRANSIENT_OUTPUT_MSG_RE,
    r"(?i)(?-u:\b)(?:finishReason=(?:MAX_TOKENS|LENGTH|OTHER|STOP_SEQUENCE|UNSPECIFIED)|finish_reason=(?:length|content_filter)|Unexpected\s+token|JSON|non-thought\s+JSON|no\s+message\s+content|Invalid\s+science\s+editor|Missing\s+or\s+invalid\s+string\s+field|Invalid\s+(?:cancer_tag|evidence_stage|jurisdiction|approval_pathway|score))(?-u:\b)"
);
define_regex!(
    LLM_CONTENT_BLOCK_MSG_RE,
    r"(?i)(?-u:\b)(?:blockReason=|finishReason=(?:SAFETY|RECITATION|PROHIBITED_CONTENT|BLOCKLIST|SPII|IMAGE_SAFETY))(?-u:\b)"
);
define_regex!(
    GEMINI_CONFIG_400_BODY_RE,
    r"(?i)(?-u:\b)(?:API_KEY_INVALID|NOT_FOUND|PERMISSION_DENIED|UNAUTHENTICATED)(?-u:\b)|model"
);
define_regex!(
    GEMINI_UPSTREAM_BODY_RE,
    r"(?i)(?-u:\b)(?:UNAVAILABLE|DEADLINE_EXCEEDED|INTERNAL)(?-u:\b)"
);

/// Returns all static regexes declared in `vet.rs` for compile-time unit test verification.
#[doc(hidden)]
#[must_use]
pub fn all_vet_regexes() -> Vec<&'static CompiledRegex> {
    vec![
        &JOURNAL_IN_RAW_TEXT_RE,
        &PUBMED_OR_EPMC_NAME_RE,
        &GEMINI_MODELS_GENERATE_PATH_RE,
        &GEMINI_MODELS_TAIL_RE,
        &GEMINI_VERSION_TAIL_RE,
        &GUIDELINE_FRESHNESS_RE,
        &LLM_RATE_LIMIT_MSG_RE,
        &LLM_CONFIG_MSG_RE,
        &LLM_UPSTREAM_MSG_RE,
        &LLM_TRANSIENT_OUTPUT_MSG_RE,
        &LLM_CONTENT_BLOCK_MSG_RE,
        &GEMINI_CONFIG_400_BODY_RE,
        &GEMINI_UPSTREAM_BODY_RE,
    ]
}

/// Joined `sources(name, config)` shape returned by PostgREST embedded resource select.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedSourceRecord {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub config: Option<Value>,
}

/// Flexible PostgREST relation representation (`object`, `[object]`, or `null`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JoinedSourcesField {
    Single(JoinedSourceRecord),
    Many(Vec<JoinedSourceRecord>),
}

/// Extended `raw_candidates.extracted_ids` JSON shape supporting optional `journal` and `is_open_access`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateExtractedIds {
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub pmid: Option<String>,
    #[serde(default)]
    pub nct_ids: Vec<String>,
    #[serde(default)]
    pub journal: Option<String>,
    #[serde(default)]
    pub is_open_access: Option<bool>,
}

/// Raw candidate row claimed from `public.raw_candidates` by `chairside-pipeline vet`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VetCandidateRow {
    pub id: String,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    pub external_url: String,
    #[serde(default)]
    pub raw_text: String,
    #[serde(default)]
    pub source_name: Option<String>,
    #[serde(default)]
    pub sources: Option<JoinedSourcesField>,
    #[serde(default)]
    pub fetched_at: Option<String>,
    #[serde(default)]
    pub source_published_at: Option<String>,
    #[serde(default)]
    pub license_tier: Option<String>,
    #[serde(default)]
    pub raw_text_purge_after: Option<String>,
    #[serde(default)]
    pub vet_attempts: Option<i32>,
    #[serde(default)]
    pub ingest_status: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub extracted_ids: Option<CandidateExtractedIds>,
}

impl VetCandidateRow {
    #[must_use]
    pub fn joined_source(&self) -> Option<&JoinedSourceRecord> {
        match self.sources.as_ref()? {
            JoinedSourcesField::Single(s) => Some(s),
            JoinedSourcesField::Many(v) => v.first(),
        }
    }
}

/// Environment-backed Gemini / OpenAI-compatible Science Editor LLM configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConfig {
    pub api_url: String,
    pub api_key: String,
    pub model: String,
}

impl LlmConfig {
    /// Reads `GEMINI_API_KEY` (fallback `LLM_API_KEY`), `GEMINI_MODEL` (fallback `LLM_MODEL`,
    /// default `"gemini-3.5-flash-lite"`), and `GEMINI_API_URL` (fallback `LLM_API_URL`,
    /// default `"https://generativelanguage.googleapis.com/v1beta"`).
    pub fn from_env() -> Result<Self, PipelineError> {
        let api_key = std::env::var("GEMINI_API_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("LLM_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .map(|s| s.trim().to_owned())
            .ok_or_else(|| {
                PipelineError::Config(String::from(
                    "GEMINI_API_KEY (or LLM_API_KEY) environment variable is missing",
                ))
            })?;

        let api_url = std::env::var("GEMINI_API_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("LLM_API_URL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .map_or_else(
                || String::from(DEFAULT_GEMINI_API_URL),
                |s| s.trim().to_owned(),
            );

        let model = std::env::var("GEMINI_MODEL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("LLM_MODEL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .map_or_else(|| String::from(DEFAULT_LLM_MODEL), |s| s.trim().to_owned());

        Ok(Self {
            api_url,
            api_key,
            model,
        })
    }
}

/// Returns `true` when `LLM_PAID_ZERO_RETENTION` is enabled (`true` / `1` / `yes`) or overridden.
#[must_use]
pub fn is_llm_paid_zero_retention_enabled(override_flag: Option<bool>) -> bool {
    if let Some(flag) = override_flag {
        return flag;
    }
    std::env::var("LLM_PAID_ZERO_RETENTION")
        .ok()
        .is_some_and(|raw| {
            matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes"
            )
        })
}

/// Resolves any Gemini base URL or `{model}` template into a `:generateContent` endpoint URL
/// honoring `model` (`vet-candidates/index.ts` `resolveGeminiEndpointUrl`).
#[must_use]
pub fn resolve_gemini_endpoint_url(api_url: &str, model: &str) -> String {
    let trimmed_model = model.trim();
    let stripped_model = trimmed_model
        .strip_prefix("models/")
        .or_else(|| trimmed_model.strip_prefix("MODELS/"))
        .unwrap_or(trimmed_model);
    let clean_model = if stripped_model.is_empty() {
        DEFAULT_LLM_MODEL
    } else {
        stripped_model
    };
    let encoded_model = encode_uri_component(clean_model);

    let resolved = api_url
        .replace("{model}", &encoded_model)
        .replace("{MODEL}", &encoded_model)
        .replace("%7Bmodel%7D", &encoded_model)
        .replace("%7bmodel%7d", &encoded_model);

    let replacement_segment = format!("/models/{encoded_model}:generateContent");
    let Ok(mut parsed) = Url::parse(&resolved) else {
        return re_replace_all(
            &GEMINI_MODELS_GENERATE_PATH_RE,
            &resolved,
            &replacement_segment,
        )
        .into_owned();
    };

    let path = parsed.path().to_owned();
    if re_is_match(&GEMINI_MODELS_GENERATE_PATH_RE, &path) {
        let updated = re_replace_all(&GEMINI_MODELS_GENERATE_PATH_RE, &path, &replacement_segment);
        parsed.set_path(&updated);
        return parsed.to_string();
    }
    if re_is_match(&GEMINI_MODELS_TAIL_RE, &path) {
        let base = path.trim_end_matches('/');
        parsed.set_path(&format!("{base}/{encoded_model}:generateContent"));
        return parsed.to_string();
    }
    if re_is_match(&GEMINI_VERSION_TAIL_RE, &path)
        || !path.to_ascii_lowercase().contains(":generatecontent")
    {
        let base = path.trim_end_matches('/');
        parsed.set_path(&format!("{base}/models/{encoded_model}:generateContent"));
        return parsed.to_string();
    }
    parsed.to_string()
}

/// Classified failure category for Science Editor LLM calls (`0273c97`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassifiedLlmErrorKind {
    RateLimit,
    ConfigError,
    UpstreamError,
    TransientOutput,
    CandidateBlock,
}

/// Structured error returned by [`ModelCaller`] and [`call_science_editor_llm`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    RateLimit {
        status: u16,
        retry_after_seconds: Option<u64>,
        message: String,
    },
    Config {
        status: u16,
        message: String,
    },
    Upstream {
        status: Option<u16>,
        message: String,
    },
    TransientOutput {
        message: String,
    },
    ContentBlock {
        block_reason: String,
        message: String,
    },
    BatchBudgetReached,
}

impl LlmError {
    #[must_use]
    pub fn classify(&self) -> ClassifiedLlmErrorKind {
        match self {
            Self::RateLimit { .. } => ClassifiedLlmErrorKind::RateLimit,
            Self::Config { .. } => ClassifiedLlmErrorKind::ConfigError,
            Self::Upstream { .. } => ClassifiedLlmErrorKind::UpstreamError,
            Self::TransientOutput { .. } => ClassifiedLlmErrorKind::TransientOutput,
            Self::ContentBlock { .. } => ClassifiedLlmErrorKind::CandidateBlock,
            Self::BatchBudgetReached => ClassifiedLlmErrorKind::RateLimit,
        }
    }
}

impl core::fmt::Display for LlmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::RateLimit { message, .. }
            | Self::Config { message, .. }
            | Self::Upstream { message, .. }
            | Self::TransientOutput { message }
            | Self::ContentBlock { message, .. } => f.write_str(message),
            Self::BatchBudgetReached => f.write_str("LLM batch budget reached"),
        }
    }
}

impl std::error::Error for LlmError {}

/// Classifies an arbitrary error message string into [`ClassifiedLlmErrorKind`], matching
/// `vet-candidates/index.ts` `classifyModelError` for custom/mock callers.
#[must_use]
pub fn classify_model_error_message(msg: &str) -> ClassifiedLlmErrorKind {
    if re_is_match(&LLM_RATE_LIMIT_MSG_RE, msg) {
        return ClassifiedLlmErrorKind::RateLimit;
    }
    if re_is_match(&LLM_CONFIG_MSG_RE, msg) {
        return ClassifiedLlmErrorKind::ConfigError;
    }
    if re_is_match(&LLM_CONTENT_BLOCK_MSG_RE, msg) {
        return ClassifiedLlmErrorKind::CandidateBlock;
    }
    if re_is_match(&LLM_UPSTREAM_MSG_RE, msg) {
        return ClassifiedLlmErrorKind::UpstreamError;
    }
    if re_is_match(&LLM_TRANSIENT_OUTPUT_MSG_RE, msg)
        || (msg.contains("returned no candidates (retryable)")
            && !msg.contains("returned no candidates (retryable): blockReason="))
    {
        return ClassifiedLlmErrorKind::TransientOutput;
    }
    ClassifiedLlmErrorKind::CandidateBlock
}

const PERMANENT_CONTENT_FINISH_REASONS: &[&str] = &[
    "SAFETY",
    "RECITATION",
    "PROHIBITED_CONTENT",
    "BLOCKLIST",
    "SPII",
    "IMAGE_SAFETY",
];

/// Injectable async Science Editor model caller trait.
pub trait ModelCaller: Send + Sync {
    fn call_model<'a>(
        &'a self,
        candidate: &'a VetCandidateRow,
        prompt_input: &'a CandidatePromptInput,
    ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>>;
}

/// Production Gemini / OpenAI-compatible [`ModelCaller`] backed by [`HttpTransport`].
pub struct HttpScienceEditorModelCaller {
    pub config: LlmConfig,
    pub transport: Arc<dyn HttpTransport>,
    pub sleeper: Arc<dyn Sleeper>,
    pub retry_delay_ms: u64,
}

impl ModelCaller for HttpScienceEditorModelCaller {
    fn call_model<'a>(
        &'a self,
        _candidate: &'a VetCandidateRow,
        prompt_input: &'a CandidatePromptInput,
    ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>> {
        Box::pin(async move {
            call_science_editor_llm(
                self.transport.as_ref(),
                self.sleeper.as_ref(),
                prompt_input,
                &self.config,
                self.retry_delay_ms,
            )
            .await
        })
    }
}

/// Invokes the Gemini (`:generateContent` with `responseJsonSchema`) or OpenAI-compatible
/// Science Editor endpoint with 16,000-char prompt clipping, 1 automatic retry on network/timeout/
/// `502`/`503`/`504`, `thought: true` part skipping, and strict `finishReason == "STOP"` enforcement.
#[allow(clippy::too_many_lines)]
pub async fn call_science_editor_llm(
    transport: &dyn HttpTransport,
    sleeper: &dyn Sleeper,
    prompt_input: &CandidatePromptInput,
    config: &LlmConfig,
    retry_delay_ms: u64,
) -> Result<ScienceEditorOutput, LlmError> {
    let mut clipped = prompt_input.clone();
    clipped.raw_text = clip_raw_text_for_prompt(&prompt_input.raw_text, MAX_PROMPT_RAW_TEXT_CHARS);
    let user_prompt = build_science_editor_user_prompt(&clipped);
    let schema = science_editor_json_schema();

    let is_gemini = config.api_url.contains("generativelanguage.googleapis.com")
        || config.api_url.contains(":generateContent");

    let (target_url, auth_header, body_json) = if is_gemini {
        let url = resolve_gemini_endpoint_url(&config.api_url, &config.model);
        let payload = json!({
            "systemInstruction": {
                "parts": [{ "text": SCIENCE_EDITOR_SYSTEM_PROMPT }]
            },
            "contents": [
                {
                    "role": "user",
                    "parts": [{ "text": user_prompt }]
                }
            ],
            "generationConfig": {
                "temperature": 0.1,
                "maxOutputTokens": 4096,
                "responseMimeType": "application/json",
                "responseJsonSchema": schema
            }
        });
        (
            url,
            (String::from("x-goog-api-key"), config.api_key.clone()),
            payload,
        )
    } else {
        let payload = json!({
            "model": config.model,
            "temperature": 0.1,
            "max_tokens": 4096,
            "messages": [
                { "role": "system", "content": SCIENCE_EDITOR_SYSTEM_PROMPT },
                { "role": "user", "content": user_prompt }
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": "chairside_science_editor_output",
                    "strict": true,
                    "schema": schema
                }
            }
        });
        (
            config.api_url.clone(),
            (
                String::from("Authorization"),
                format!("Bearer {}", config.api_key),
            ),
            payload,
        )
    };

    let serialized_body = serde_json::to_string(&body_json).map_err(|err| LlmError::Config {
        status: 400,
        message: format!("failed to serialize LLM request: {err}"),
    })?;

    let mut raw_response_body = String::new();
    for attempt in 0..2usize {
        let req = HttpRequest::post(target_url.clone(), Some(serialized_body.clone()))
            .with_header("Content-Type", "application/json")
            .with_header(auth_header.0.clone(), auth_header.1.clone())
            .with_timeout_ms(30_000);

        let res = match safe_fetch(
            transport,
            req,
            SafeFetchOptions {
                max_redirects: 0,
                timeout_ms: 30_000,
            },
        )
        .await
        {
            Ok(r) => r,
            Err(net_err) => {
                if net_err.is_unsafe_url() {
                    return Err(LlmError::Config {
                        status: 400,
                        message: net_err.to_string(),
                    });
                }
                if attempt == 0 {
                    if retry_delay_ms > 0 {
                        sleeper.sleep_ms(retry_delay_ms).await;
                    }
                    continue;
                }
                return Err(LlmError::Upstream {
                    status: None,
                    message: format!("LLM network/timeout error: {net_err}"),
                });
            }
        };

        if !res.is_success() && attempt == 0 && matches!(res.status, 502..=504) {
            if retry_delay_ms > 0 {
                sleeper.sleep_ms(retry_delay_ms).await;
            }
            continue;
        }

        raw_response_body = res.body.clone();
        if !res.is_success() {
            let snippet: String = raw_response_body.chars().take(300).collect();
            if res.status == 429
                || raw_response_body
                    .to_ascii_uppercase()
                    .contains("RESOURCE_EXHAUSTED")
            {
                let retry_after = res
                    .header("retry-after")
                    .and_then(|v| v.trim().parse::<u64>().ok());
                return Err(LlmError::RateLimit {
                    status: res.status,
                    retry_after_seconds: retry_after,
                    message: format!("LLM rate limited ({}): {snippet}", res.status),
                });
            }
            if matches!(res.status, 401 | 403 | 404)
                || (res.status == 400
                    && re_is_match(&GEMINI_CONFIG_400_BODY_RE, &raw_response_body))
            {
                return Err(LlmError::Config {
                    status: res.status,
                    message: format!("LLM config/model error ({}): {snippet}", res.status),
                });
            }
            if res.status >= 500 || re_is_match(&GEMINI_UPSTREAM_BODY_RE, &raw_response_body) {
                return Err(LlmError::Upstream {
                    status: Some(res.status),
                    message: format!("LLM upstream error ({}): {snippet}", res.status),
                });
            }
            return Err(LlmError::Config {
                status: res.status,
                message: format!("LLM request rejected ({}): {snippet}", res.status),
            });
        }
        break;
    }

    parse_llm_http_response_payload(&raw_response_body, is_gemini)
}

/// Parses an outer Gemini (`candidates[]`) or OpenAI (`choices[]`) HTTP response payload into
/// a validated [`ScienceEditorOutput`].
pub fn parse_llm_http_response_payload(
    raw_response_body: &str,
    is_gemini_endpoint: bool,
) -> Result<ScienceEditorOutput, LlmError> {
    let payload: Value =
        serde_json::from_str(raw_response_body).map_err(|err| LlmError::TransientOutput {
            message: format!("LLM outer JSON parse error: {err}"),
        })?;

    let json_content: Value = if is_gemini_endpoint || payload.get("candidates").is_some() {
        let candidate_opt = payload
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first());
        let Some(candidate) = candidate_opt else {
            if let Some(block_reason) = payload
                .get("promptFeedback")
                .and_then(|pf| pf.get("blockReason"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                return Err(LlmError::ContentBlock {
                    block_reason: block_reason.to_owned(),
                    message: format!("Gemini blocked candidate: blockReason={block_reason}"),
                });
            }
            return Err(LlmError::TransientOutput {
                message: String::from("Gemini returned no candidates (retryable)"),
            });
        };

        let finish_reason = candidate
            .get("finishReason")
            .and_then(Value::as_str)
            .unwrap_or("MISSING");
        if finish_reason != "STOP" {
            if PERMANENT_CONTENT_FINISH_REASONS.contains(&finish_reason) {
                return Err(LlmError::ContentBlock {
                    block_reason: finish_reason.to_owned(),
                    message: format!("Gemini candidate blocked: finishReason={finish_reason}"),
                });
            }
            return Err(LlmError::TransientOutput {
                message: format!(
                    "Gemini candidate did not finish cleanly (retryable): finishReason={finish_reason}"
                ),
            });
        }

        let parts = candidate
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);

        let text_str = parts
            .iter()
            .find(|p| {
                p.get("thought").and_then(Value::as_bool) != Some(true)
                    && p.get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|t| !t.trim().is_empty())
            })
            .or_else(|| {
                parts.iter().find(|p| {
                    p.get("thought").and_then(Value::as_bool) != Some(true)
                        && p.get("text").and_then(Value::as_str).is_some()
                })
            })
            .and_then(|p| p.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| LlmError::TransientOutput {
                message: String::from(
                    "Gemini candidate contained no non-thought JSON text part (retryable).",
                ),
            })?;

        serde_json::from_str(text_str).map_err(|err| LlmError::TransientOutput {
            message: format!("Gemini output JSON parse error: {err}"),
        })?
    } else if let Some(choices) = payload.get("choices").and_then(Value::as_array) {
        let choice = choices.first();
        if let Some(fr) = choice
            .and_then(|c| c.get("finish_reason"))
            .and_then(Value::as_str)
            && fr != "stop"
        {
            if fr == "content_filter" {
                return Err(LlmError::ContentBlock {
                    block_reason: fr.to_owned(),
                    message: format!("LLM choice blocked: finish_reason={fr}"),
                });
            }
            return Err(LlmError::TransientOutput {
                message: format!(
                    "LLM choice did not finish cleanly (retryable): finish_reason={fr}"
                ),
            });
        }
        let content = choice
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| LlmError::TransientOutput {
                message: String::from("LLM response contained no message content (retryable)."),
            })?;
        serde_json::from_str(content).map_err(|err| LlmError::TransientOutput {
            message: format!("LLM output JSON parse error: {err}"),
        })?
    } else {
        payload
    };

    parse_science_editor_output(&json_content)
        .map_err(|msg| LlmError::TransientOutput { message: msg })
}

fn host_matches_vet_suffix(hostname: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|s| {
        hostname == *s
            || (hostname.len() > s.len()
                && hostname.ends_with(s)
                && hostname.as_bytes()[hostname.len() - s.len() - 1] == b'.')
    })
}

fn is_public_domain_vet_hostname(hostname: &str) -> bool {
    let normalized = hostname.to_ascii_lowercase();
    let bare = normalized.strip_prefix("www.").unwrap_or(&normalized);
    if bare == "pubmed.ncbi.nlm.nih.gov" || bare == "pmc.ncbi.nlm.nih.gov" {
        return false;
    }
    host_matches_vet_suffix(bare, PUBLIC_DOMAIN_VET_HOST_SUFFIXES) || bare.ends_with(".gov")
}

/// Resolves a human-readable source attribution label (`U.S. FDA`, journal name, `National Cancer Institute`, etc.).
#[must_use]
pub fn resolve_source_name(candidate: &VetCandidateRow) -> String {
    let joined = candidate.joined_source();
    let joined_name = joined.and_then(|j| j.name.as_deref()).map_or("", str::trim);
    let direct_name = candidate.source_name.as_deref().map_or("", str::trim);
    let base_name = if !joined_name.is_empty() {
        joined_name
    } else {
        direct_name
    };

    let config_journal = joined
        .and_then(|j| j.config.as_ref())
        .and_then(|c| c.get("journal_name"))
        .and_then(Value::as_str)
        .map_or("", str::trim);
    let extracted_journal = candidate
        .extracted_ids
        .as_ref()
        .and_then(|e| e.journal.as_deref())
        .map_or("", str::trim);
    let raw_journal = re_captures_first(&JOURNAL_IN_RAW_TEXT_RE, &candidate.raw_text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_owned())
        .unwrap_or_default();

    let journal_name = if !extracted_journal.is_empty() {
        extracted_journal
    } else if !config_journal.is_empty() {
        config_journal
    } else {
        raw_journal.as_str()
    };

    if !base_name.is_empty()
        && re_is_match(&PUBMED_OR_EPMC_NAME_RE, base_name)
        && !journal_name.is_empty()
        && !journal_name.eq_ignore_ascii_case("primary source")
    {
        return journal_name.to_owned();
    }
    if !base_name.is_empty() && !base_name.eq_ignore_ascii_case("primary source") {
        return base_name.to_owned();
    }
    if !journal_name.is_empty() && !journal_name.eq_ignore_ascii_case("primary source") {
        return journal_name.to_owned();
    }

    if let Ok(parsed) = Url::parse(&candidate.external_url)
        && let Some(host) = parsed.host_str()
    {
        let lower = host.to_ascii_lowercase();
        for (suffix, label) in HOSTNAME_SOURCE_LABELS {
            if lower == *suffix || lower.ends_with(&format!(".{suffix}")) {
                return (*label).to_owned();
            }
        }
        let stripped = lower.strip_prefix("www.").unwrap_or(&lower);
        if !stripped.is_empty() {
            return stripped.to_owned();
        }
    }
    String::from("Clinical Registry")
}

/// Resolves a candidate's effective [`LicenseTier`] (`PublicDomain`, `OpenAccess`, or `Restricted`).
#[must_use]
pub fn resolve_candidate_license_tier(candidate: &VetCandidateRow) -> LicenseTier {
    if let Some(raw) = candidate.license_tier.as_deref()
        && let Some(tier) = LicenseTier::from_wire(&raw.trim().to_ascii_lowercase())
    {
        return tier;
    }

    let has_purge_after = candidate
        .raw_text_purge_after
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    if let Ok(parsed) = Url::parse(&candidate.external_url)
        && let Some(host) = parsed.host_str()
    {
        let lower = host.to_ascii_lowercase();
        if is_public_domain_vet_hostname(&lower) {
            return LicenseTier::PublicDomain;
        }
        if lower == "pmc.ncbi.nlm.nih.gov" {
            if has_purge_after
                || candidate
                    .extracted_ids
                    .as_ref()
                    .and_then(|e| e.is_open_access)
                    == Some(false)
            {
                return LicenseTier::Restricted;
            }
            return LicenseTier::OpenAccess;
        }
    }

    if has_purge_after
        || candidate
            .extracted_ids
            .as_ref()
            .and_then(|e| e.is_open_access)
            == Some(false)
    {
        return LicenseTier::Restricted;
    }

    let open_access_source = candidate
        .joined_source()
        .and_then(|j| j.config.as_ref())
        .and_then(|c| c.get("open_access_only"))
        .and_then(Value::as_bool)
        == Some(true);

    if open_access_source
        || candidate
            .extracted_ids
            .as_ref()
            .and_then(|e| e.is_open_access)
            == Some(true)
    {
        return LicenseTier::OpenAccess;
    }

    LicenseTier::Restricted
}

/// Default retention window ingest schedules for every `Restricted` row
/// (`raw_text_purge_after = fetched_at + 14 days`).
const INGEST_DEFAULT_PURGE_DAYS: i64 = 14;

/// Returns `true` when `raw_text_purge_after` is an explicit override rather than the automatic
/// ingest schedule. Ingest stamps every `Restricted` row with `fetched_at + 14 days`, so only a
/// timestamp that differs from that default (by more than one second), or one that cannot be
/// compared against `fetched_at`, counts as an override.
#[must_use]
pub fn has_explicit_raw_text_purge_override(candidate: &VetCandidateRow) -> bool {
    let Some(purge_raw) = candidate
        .raw_text_purge_after
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    let parse = |raw: &str| DateTime::parse_from_rfc3339(raw.trim()).ok();
    let (Some(purge_at), Some(fetched_at)) = (
        parse(purge_raw),
        candidate.fetched_at.as_deref().and_then(parse),
    ) else {
        return true;
    };
    let drift = (purge_at - fetched_at) - ChronoDuration::days(INGEST_DEFAULT_PURGE_DAYS);
    drift.num_milliseconds().abs() > 1_000
}

/// Returns `true` when a `Restricted` PubMed (`pubmed.ncbi.nlm.nih.gov`) candidate may be
/// re-checked against Europe PMC for a permissive CC BY / CC0 open-access license before the
/// free-tier copyright guard holds it: no explicit `raw_text_purge_after` override (see
/// [`has_explicit_raw_text_purge_override`]) and not marked `is_open_access = false`.
#[must_use]
pub fn is_europe_pmc_open_access_rescue_eligible(candidate: &VetCandidateRow) -> bool {
    if resolve_candidate_license_tier(candidate) != LicenseTier::Restricted {
        return false;
    }
    let is_pubmed = Url::parse(&candidate.external_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "pubmed.ncbi.nlm.nih.gov" || h == "www.ncbi.nlm.nih.gov");
    if !is_pubmed {
        return false;
    }
    let marked_closed = candidate
        .extracted_ids
        .as_ref()
        .and_then(|e| e.is_open_access)
        == Some(false);
    !marked_closed && !has_explicit_raw_text_purge_override(candidate)
}

/// Stable-sorts claimed candidates by [`LicenseTier::vet_queue_priority`]
/// (`PublicDomain` -> `OpenAccess` -> `Restricted`).
#[must_use]
pub fn prioritize_candidates_by_license_tier(
    candidates: Vec<VetCandidateRow>,
) -> Vec<VetCandidateRow> {
    let mut indexed: Vec<(usize, u8, VetCandidateRow)> = candidates
        .into_iter()
        .enumerate()
        .map(|(idx, cand)| {
            let prio = resolve_candidate_license_tier(&cand).vet_queue_priority();
            (idx, prio, cand)
        })
        .collect();
    indexed.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    indexed.into_iter().map(|(_, _, cand)| cand).collect()
}

/// Computes `raw_text_purge_after` (`Some(Some(iso))` for newly scheduled 14-day closed-access purge,
/// `Some(None)` for public-domain/open-access, or `None` when already scheduled).
#[must_use]
pub fn compute_closed_access_purge_after(
    candidate: &VetCandidateRow,
    now: DateTime<Utc>,
) -> Option<Option<String>> {
    if candidate
        .raw_text_purge_after
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return None;
    }

    let tier = resolve_candidate_license_tier(candidate);
    if matches!(tier, LicenseTier::PublicDomain | LicenseTier::OpenAccess) {
        return Some(None);
    }

    let purge_at = now + ChronoDuration::days(14);
    Some(Some(
        purge_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    ))
}

/// Checks whether a `pending_vet` candidate is still within editorial freshness windows
/// (`30d` standard, `90d` guidelines / Cochrane / systematic reviews).
#[must_use]
pub fn check_candidate_freshness_for_vet(
    candidate: &VetCandidateRow,
    now: DateTime<Utc>,
) -> (bool, Option<&'static str>) {
    let raw_date = candidate
        .source_published_at
        .as_deref()
        .or(candidate.fetched_at.as_deref())
        .filter(|s| !s.trim().is_empty());
    let Some(date_str) = raw_date else {
        return (true, None);
    };

    let parsed_opt = DateTime::parse_from_rfc3339(date_str)
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| {
            crate::ingest::parse_date_to_iso(Some(date_str))
                .and_then(|iso| DateTime::parse_from_rfc3339(&iso).ok())
                .map(|d| d.with_timezone(&Utc))
        });

    let Some(pub_dt) = parsed_opt else {
        return (false, Some("missing_or_invalid_published_date"));
    };

    #[allow(clippy::cast_precision_loss)]
    let age_days = ((now.timestamp_millis() - pub_dt.timestamp_millis()) as f64) / 86_400_000.0;
    if age_days < -60.0 {
        return (false, Some("invalid_future_published_date"));
    }

    let combined = format!(
        "{} {}",
        candidate.title.as_deref().unwrap_or(""),
        candidate.raw_text
    );
    let is_guideline = re_is_match(&GUIDELINE_FRESHNESS_RE, &combined);
    let max_days = if is_guideline { 90.0 } else { 30.0 };
    if age_days > max_days {
        return (
            false,
            Some(if is_guideline {
                "stale_guideline_over_90d"
            } else {
                "stale_item_over_30d"
            }),
        );
    }

    (true, None)
}

fn build_deterministic_headline(raw_title: &str) -> String {
    let cleaned = sanitize_ascii_prose(raw_title);
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() {
        return String::from("Closed-access oncology study held for manual review");
    }
    let clipped = if words.len() <= 22 {
        cleaned
    } else {
        words[..22].join(" ")
    };
    clipped.trim_end_matches(['.', ':', ';', ',']).to_owned()
}

/// Complete vetting outcome for a single [`VetCandidateRow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VetOutcome {
    pub candidate_id: String,
    pub status: EditorialStatus,
    pub ingest_status: IngestStatus,
    pub gate_passed: bool,
    pub hard_fail_reasons: Vec<String>,
    pub validator_errors: Vec<String>,
    pub validator_warnings: Vec<String>,
    pub output: Option<ScienceEditorOutput>,
    pub draft: Option<StoryDraft>,
    pub editor_grounding_notes: Option<String>,
    pub license_tier: LicenseTier,
    pub used_clinical_trials_only_prompt: bool,
    pub public_grounding_corpus: Option<String>,
    pub registered_primary_outcomes: Vec<String>,
    pub code_scores: Option<EditorialSubscores>,
    pub model_self_scores: Option<EditorialSubscores>,
}

fn build_manual_draft_quarantine_outcome(
    candidate: &VetCandidateRow,
    resolved_source_name: &str,
    doi: Option<&str>,
    pmid: Option<&str>,
    nct_ids: &[String],
    pre_warnings: Vec<String>,
) -> VetOutcome {
    let is_supportive_source = candidate
        .joined_source()
        .and_then(|j| j.config.as_ref())
        .and_then(|c| c.get("is_supportive_care"))
        .and_then(Value::as_bool)
        == Some(true);

    let title_str = candidate.title.as_deref().unwrap_or("");
    let mut cancer_tag = preclassify_cancer_tag(title_str, resolved_source_name);
    if is_supportive_source && cancer_tag == CancerTag::OtherAndMultiCancer {
        cancer_tag = CancerTag::SupportiveCare;
    }
    let is_supportive_care = is_supportive_source || cancer_tag == CancerTag::SupportiveCare;
    let evidence_stage =
        if is_supportive_care && title_str.to_ascii_lowercase().contains("guideline") {
            EvidenceStage::SupportiveCareGuideline
        } else {
            infer_evidence_stage_heuristic(title_str, "", &candidate.external_url)
        };
    let jurisdiction = infer_jurisdiction_heuristic(&candidate.external_url, None);

    let primary_url = if is_valid_https_url(&candidate.external_url) {
        candidate.external_url.clone()
    } else if let Some(p) = pmid {
        format!(
            "https://pubmed.ncbi.nlm.nih.gov/{}/",
            encode_uri_component(p)
        )
    } else if let Some(d) = doi {
        format!(
            "https://doi.org/{}",
            encode_uri_component(d).replace("%2F", "/")
        )
    } else {
        candidate.external_url.clone()
    };

    let mut id_tokens = Vec::new();
    if let Some(p) = pmid {
        id_tokens.push(format!("PMID {p}"));
    }
    if let Some(d) = doi {
        id_tokens.push(format!("DOI {d}"));
    }
    if !nct_ids.is_empty() {
        id_tokens.push(format!("NCT {}", nct_ids.join(", ")));
    }

    let headline = build_deterministic_headline(title_str);
    let badge = format!("Manual Draft Required \u{00B7} {}", cancer_tag.as_str());
    let layer1 = String::from(
        "[Manual draft required] Closed-access citation held by the free-tier license guard. Review the linked primary publication and draft a plain-English summary with absolute efficacy metrics before rescuing to Pending Review.",
    );
    let layer2 = String::from(
        "[Manual draft required] Summarize treatment delivery, plain-English mechanism, and common or serious side effects directly from the primary publication.",
    );
    let id_sentence = if id_tokens.is_empty() {
        String::new()
    } else {
        format!(" Identifiers: {}.", id_tokens.join(" | "))
    };
    let study_context = format!(
        "Study context and limits: [Manual draft required] Source: {resolved_source_name}.{id_sentence} Verify study design, enrollment, primary endpoint, and limits directly from the linked publication."
    );
    let id_paren = if id_tokens.is_empty() {
        String::new()
    } else {
        format!(" ({})", id_tokens.join(", "))
    };
    let grounding_note = format!(
        "Closed-access source held by free-tier license guard (zero LLM cost). Review linked primary publication{id_paren} and replace placeholder copy before rescuing to review."
    );

    let output = ScienceEditorOutput {
        headline: headline.clone(),
        badge: badge.clone(),
        layer1: layer1.clone(),
        layer2: layer2.clone(),
        study_context: study_context.clone(),
        primary_source_url: primary_url.clone(),
        cancer_tag,
        evidence_stage,
        jurisdiction,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care,
        evidence_stage_score: 0,
        human_relevance_score: 0,
        readability_score: 0,
        constructive_hope_score: 0,
        hard_fail_triggered: true,
        hard_fail_reasons: vec![String::from(FREE_TIER_MANUAL_DRAFT_REASON)],
        reasoning: String::from(
            "Held deterministically at $0 LLM cost by free-tier zero-copyright-leakage guard (license_tier=restricted, LLM_PAID_ZERO_RETENTION=false, no public-domain ClinicalTrials.gov posted outcomes record >= 40 words). Draft manually in /admin from the linked primary publication.",
        ),
    };

    let draft = StoryDraft {
        badge,
        headline,
        layer1,
        layer2,
        study_context,
        primary_source_url: primary_url,
        cancer_tag: Some(String::from(cancer_tag.as_str())),
        evidence_stage: Some(String::from(evidence_stage.as_str())),
        jurisdiction: Some(String::from(jurisdiction.as_str())),
        approval_pathway: Some(String::from(ApprovalPathway::NotApplicable.as_str())),
        is_supportive_care: Some(is_supportive_care),
    };

    VetOutcome {
        candidate_id: candidate.id.clone(),
        status: EditorialStatus::QuarantinedAuto,
        ingest_status: IngestStatus::VettedFail,
        gate_passed: false,
        hard_fail_reasons: vec![String::from(FREE_TIER_MANUAL_DRAFT_REASON)],
        validator_errors: Vec::new(),
        validator_warnings: pre_warnings,
        output: Some(output),
        draft: Some(draft),
        editor_grounding_notes: Some(grounding_note),
        license_tier: LicenseTier::Restricted,
        used_clinical_trials_only_prompt: false,
        public_grounding_corpus: None,
        registered_primary_outcomes: Vec::new(),
        code_scores: None,
        model_self_scores: None,
    }
}

/// Dependencies for [`vet_candidate`].
pub struct VetCandidateDeps<'a> {
    pub model_caller: &'a dyn ModelCaller,
    pub transport: &'a dyn HttpTransport,
    pub skip_external_integrity_checks: bool,
    pub llm_paid_zero_retention: bool,
}

/// Evaluates a single [`VetCandidateRow`]:
/// 1. Pre-LLM Crossref retraction check, Europe PMC primary-section PMID-to-NCT lookup, and
///    ClinicalTrials.gov v2 DSMB-aware status + `registered_primary_outcomes` + `resultsSection`.
/// 2. `$0` Free-Tier Copyright Guard (`LicenseTier::Restricted` never sent to free-tier Gemini).
/// 3. Science Editor LLM call + `normalize_llm_draft_typography`.
/// 4. Deterministic scoring (`evaluate_candidate_deterministically`) & post-validation
///    (`validate_draft` with `raw_source_text`, `ct_gov_grounding_text`, `registered_primary_outcomes`).
#[allow(clippy::too_many_lines)]
pub async fn vet_candidate(
    candidate: &VetCandidateRow,
    deps: &VetCandidateDeps<'_>,
) -> Result<VetOutcome, LlmError> {
    let title_str = candidate.title.as_deref().unwrap_or("");
    let primary_study_text =
        extract_primary_study_text_for_nct(title_str, &candidate.raw_text, &candidate.external_url);

    let doi = candidate
        .extracted_ids
        .as_ref()
        .and_then(|e| e.doi.clone())
        .or_else(|| extract_doi(&primary_study_text));
    let pmid = candidate
        .extracted_ids
        .as_ref()
        .and_then(|e| e.pmid.clone())
        .or_else(|| extract_pmid(&primary_study_text));

    let mut pre_warnings: Vec<String> = Vec::new();

    // Free-tier Europe PMC open-access rescue: a Restricted PubMed record whose Europe PMC
    // metadata confirms `isOpenAccess = Y` under a permissive CC BY / CC0 license (the ingest OA
    // rule) is treated as OpenAccess, so genuinely open papers are not held as
    // `free_tier_closed_access_manual_draft`. Any lookup failure keeps it Restricted.
    let mut license_tier = resolve_candidate_license_tier(candidate);
    if !deps.llm_paid_zero_retention
        && !deps.skip_external_integrity_checks
        && is_europe_pmc_open_access_rescue_eligible(candidate)
        && let Some(ref pmid_val) = pmid
        && let Some(license) =
            verify_europe_pmc_permissive_open_access(deps.transport, pmid_val).await
    {
        license_tier = LicenseTier::OpenAccess;
        let label = license
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>();
        pre_warnings.push(format!("license_rescue:europe_pmc_open_access:{label}"));
    }
    let is_restricted_free_tier =
        !deps.llm_paid_zero_retention && license_tier == LicenseTier::Restricted;

    let mut nct_set: BTreeSet<String> = candidate
        .extracted_ids
        .as_ref()
        .map_or_else(BTreeSet::new, |e| {
            e.nct_ids.iter().map(|n| n.to_ascii_uppercase()).collect()
        });
    for nct in extract_all_nct_ids(&primary_study_text) {
        nct_set.insert(nct);
    }

    let mut pre_hard_fail_reasons: Vec<String> = Vec::new();
    let mut registered_outcomes: Vec<String> = Vec::new();
    let mut ct_public_summaries: Vec<ClinicalTrialPublicSummary> = Vec::new();
    let mut trial_status: Option<String> = None;

    if !deps.skip_external_integrity_checks {
        if let Some(ref doi_val) = doi {
            let crossref = check_crossref_integrity(deps.transport, doi_val).await;
            pre_warnings.extend(crossref.warnings);
            if crossref.compromised {
                pre_hard_fail_reasons.extend(crossref.reasons);
            }
        }

        if pre_hard_fail_reasons.is_empty()
            && nct_set.is_empty()
            && let Some(ref pmid_val) = pmid
        {
            for resolved_nct in resolve_nct_ids_from_pmid(deps.transport, pmid_val).await {
                nct_set.insert(resolved_nct);
            }
        }

        if pre_hard_fail_reasons.is_empty() {
            for nct_id in &nct_set {
                let trial = if is_restricted_free_tier {
                    fetch_clinical_trial_study_and_integrity(deps.transport, nct_id).await
                } else {
                    check_clinical_trial_integrity(deps.transport, nct_id).await
                };
                pre_warnings.extend(trial.warnings);
                if trial_status.is_none() && trial.overall_status.is_some() {
                    trial_status.clone_from(&trial.overall_status);
                }
                registered_outcomes.extend(trial.primary_outcomes);
                if trial.compromised {
                    pre_hard_fail_reasons.extend(trial.reasons);
                } else if is_restricted_free_tier
                    && let Some(summary) = trial.public_summary
                    && summary.has_posted_outcomes
                    && summary.substantive_word_count >= MIN_CT_GOV_PUBLIC_WORDS
                {
                    ct_public_summaries.push(summary);
                }
            }
        }
    }

    if !pre_hard_fail_reasons.is_empty() {
        return Ok(VetOutcome {
            candidate_id: candidate.id.clone(),
            status: EditorialStatus::QuarantinedAuto,
            ingest_status: IngestStatus::VettedFail,
            gate_passed: false,
            hard_fail_reasons: pre_hard_fail_reasons,
            validator_errors: Vec::new(),
            validator_warnings: pre_warnings,
            output: None,
            draft: None,
            editor_grounding_notes: None,
            license_tier,
            used_clinical_trials_only_prompt: false,
            public_grounding_corpus: None,
            registered_primary_outcomes: registered_outcomes,
            code_scores: None,
            model_self_scores: None,
        });
    }

    let resolved_source_name = resolve_source_name(candidate);
    let resolved_published_at = candidate
        .source_published_at
        .clone()
        .or_else(|| candidate.fetched_at.clone());

    let nct_list: Vec<String> = nct_set.into_iter().collect();
    let mut prompt_raw_text =
        clip_raw_text_for_prompt(&candidate.raw_text, MAX_PROMPT_RAW_TEXT_CHARS);
    let mut grounding_raw_text = strip_prompt_truncation_marker(&prompt_raw_text);
    let mut editor_grounding_notes: Option<String> = None;
    let mut used_clinical_trials_only_prompt = false;

    if is_restricted_free_tier {
        if ct_public_summaries.is_empty() {
            return Ok(build_manual_draft_quarantine_outcome(
                candidate,
                &resolved_source_name,
                doi.as_deref(),
                pmid.as_deref(),
                &nct_list,
                pre_warnings,
            ));
        }

        let mut id_parts = Vec::new();
        if let Some(ref p) = pmid {
            id_parts.push(format!("PMID: {p}"));
        }
        if let Some(ref d) = doi {
            id_parts.push(format!("DOI: {d}"));
        }
        if !nct_list.is_empty() {
            id_parts.push(format!("NCT: {}", nct_list.join(", ")));
        }

        let mut ct_lines = vec![
            String::from(
                "Bibliographic metadata (publisher abstract withheld by free-tier license guard):",
            ),
            format!("Title: {}", sanitize_ascii_prose(title_str)),
            format!("Journal / Source: {resolved_source_name}"),
            format!(
                "Published: {}",
                resolved_published_at.as_deref().unwrap_or("unknown")
            ),
        ];
        if !id_parts.is_empty() {
            ct_lines.push(format!("Identifiers: {}", id_parts.join(" | ")));
        }
        ct_lines.push(String::new());
        ct_lines.push(String::from(
            "Public-domain ClinicalTrials.gov v2 trial record and posted outcomes:",
        ));
        for summary in &ct_public_summaries {
            ct_lines.push(summary.text.clone());
        }

        let ct_only_body = ct_lines.join("\n");
        prompt_raw_text = clip_raw_text_for_prompt(&ct_only_body, MAX_PROMPT_RAW_TEXT_CHARS);
        grounding_raw_text = strip_prompt_truncation_marker(&prompt_raw_text);
        editor_grounding_notes = Some(String::from(FREE_TIER_CT_GOV_GROUNDING_NOTE));
        used_clinical_trials_only_prompt = true;
    }

    let prompt_input = CandidatePromptInput {
        title: title_str.to_owned(),
        source_name: resolved_source_name,
        source_url: candidate.external_url.clone(),
        published_at: resolved_published_at.clone(),
        raw_text: prompt_raw_text,
        registered_primary_outcomes: registered_outcomes.clone(),
        trial_status,
    };

    let raw_output = deps
        .model_caller
        .call_model(candidate, &prompt_input)
        .await?;
    let output = normalize_llm_draft_typography(&raw_output);

    let evidence_stage_hint = candidate
        .joined_source()
        .and_then(|j| j.config.as_ref())
        .and_then(|c| c.get("evidence_stage_hint"))
        .and_then(Value::as_str)
        .and_then(EvidenceStage::from_wire);

    let det_scores = evaluate_candidate_deterministically(&DeterministicEvaluationInput {
        title: title_str.to_owned(),
        raw_text: grounding_raw_text.clone(),
        external_url: candidate.external_url.clone(),
        model_output: output.clone(),
        evidence_stage_hint,
        registered_primary_outcomes: registered_outcomes.clone(),
    });

    let gate_passed = det_scores.passes_editorial_gate;

    // Build GroundingContext passing raw_source_text (for public/OA or paid tier) OR
    // ct_gov_grounding_text (for free-tier CT.gov substitution, ensuring zero restricted abstract
    // usage during numeric grounding), plus registered_primary_outcomes.
    let pre_validation_output = det_scores.apply_to_output(&output, &[]);
    let draft_input = StoryDraftInput::from(&pre_validation_output);
    let grounding_ctx = GroundingContext {
        title: candidate.title.clone(),
        raw_source_text: (!used_clinical_trials_only_prompt).then(|| grounding_raw_text.clone()),
        external_url: candidate.external_url.clone(),
        published_at: resolved_published_at,
        editor_grounding_notes: None,
        ct_gov_grounding_text: used_clinical_trials_only_prompt.then(|| grounding_raw_text.clone()),
        registered_primary_outcomes: registered_outcomes.clone(),
        persisted_story_baseline: None,
        skip_number_grounding: false,
    };

    let validation = validate_draft(&draft_input, &grounding_ctx);
    let final_output = det_scores.apply_to_output(&output, &validation.errors);

    let mut combined_warnings = pre_warnings;
    combined_warnings.extend(det_scores.warnings.clone());
    combined_warnings.extend(validation.warnings);

    let passed = gate_passed && validation.valid;

    Ok(VetOutcome {
        candidate_id: candidate.id.clone(),
        status: if passed {
            EditorialStatus::InReview
        } else {
            EditorialStatus::QuarantinedAuto
        },
        ingest_status: if passed {
            IngestStatus::VettedPass
        } else {
            IngestStatus::VettedFail
        },
        gate_passed,
        hard_fail_reasons: final_output.hard_fail_reasons.clone(),
        validator_errors: validation.errors,
        validator_warnings: combined_warnings,
        output: Some(final_output),
        draft: passed.then_some(validation.draft),
        editor_grounding_notes,
        license_tier,
        used_clinical_trials_only_prompt,
        public_grounding_corpus: used_clinical_trials_only_prompt.then_some(grounding_raw_text),
        registered_primary_outcomes: registered_outcomes,
        code_scores: Some(det_scores.code_scores),
        model_self_scores: Some(det_scores.model_self_scores),
    })
}

/// Per-candidate summary entry in [`VetRunReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VetCandidateResultEntry {
    pub candidate_id: String,
    pub status: String,
    pub ingest_status: String,
    pub errors: Vec<String>,
    /// Non-blocking validator / integrity warnings (for example the
    /// `license_rescue:europe_pmc_open_access:*` marker). Never contains candidate prose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Structured JSON report emitted by `chairside-pipeline vet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VetRunReport {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub dry_run: bool,
    pub processed: usize,
    pub in_review: usize,
    pub quarantined: usize,
    pub expired_stale: usize,
    pub vet_failed: usize,
    pub requeued_vet_failed: usize,
    pub rate_limited_deferred: usize,
    pub upstream_deferred: usize,
    pub transient_output_deferred: usize,
    pub wall_clock_reached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferred_remaining: Option<usize>,
    pub purged_expired_texts: bool,
    pub results: Vec<VetCandidateResultEntry>,
}

impl VetRunReport {
    /// Returns `true` when `status == "llm_config_error"` (HTTP 401/403/404 systemic LLM failure).
    #[must_use]
    pub fn should_fail_exit(&self) -> bool {
        self.status == "llm_config_error"
    }
}

/// Options controlling [`run_vet`].
#[derive(Debug, Clone)]
pub struct VetOptions {
    pub batch_size: usize,
    pub dry_run: bool,
    pub requeue_vet_failed: bool,
    pub requeue_max_age_days: u32,
    pub skip_external_integrity_checks: bool,
    pub llm_paid_zero_retention: Option<bool>,
    pub pace_delay_ms: u64,
    pub max_wall_clock_ms: u64,
    pub now: DateTime<Utc>,
}

impl Default for VetOptions {
    fn default() -> Self {
        let env_pace = std::env::var("LLM_PACE_DELAY_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_LLM_PACE_DELAY_MS);
        Self {
            batch_size: DEFAULT_VET_BATCH_SIZE,
            dry_run: false,
            requeue_vet_failed: false,
            requeue_max_age_days: 30,
            skip_external_integrity_checks: false,
            llm_paid_zero_retention: None,
            pace_delay_ms: env_pace,
            max_wall_clock_ms: MAX_VET_WALL_CLOCK_MS,
            now: Utc::now(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct IdOnlyRow {
    id: String,
}

async fn invoke_optional_int_rpc(
    store: &dyn SupabaseStore,
    fn_name: &str,
    args: Value,
) -> (bool, usize) {
    match store.rpc_raw(fn_name, args).await {
        Ok(val) => {
            let count = val
                .as_i64()
                .and_then(|n| usize::try_from(n.max(0)).ok())
                .unwrap_or(0);
            (true, count)
        }
        Err(_) => (false, 0),
    }
}

/// Executes the complete `chairside-pipeline vet` subcommand:
/// - Invokes migration `0008` `expire_stale_pending_candidates` RPC (and optional
///   `requeue_vet_failed_candidates` RPC) before claiming candidates.
/// - Claims newest `pending_vet` candidates (`vet_attempts < 3`), prioritizes by `LicenseTier`
///   (`PublicDomain` -> `OpenAccess` -> `Restricted`), and paces LLM calls sequentially.
/// - Persists `stories`, `curation_audit_logs` (`model_self_scores`, `code_scores`,
///   `ct_gov_grounding_text`, `registered_primary_outcomes`), and `raw_candidates` transitions.
/// - Invokes `purge_expired_raw_candidate_texts()` (14-day raw text wipe) after live runs.
#[allow(clippy::too_many_lines)]
pub async fn run_vet(
    store: &dyn SupabaseStore,
    transport: &dyn HttpTransport,
    sleeper: &dyn Sleeper,
    model_caller: &dyn ModelCaller,
    options: &VetOptions,
) -> Result<VetRunReport, PipelineError> {
    let started_at = Instant::now();
    let is_dry_run = options.dry_run || store.is_dry_run();
    let batch_size = options.batch_size.clamp(1, MAX_CANDIDATES_PER_RUN);
    let paid_zero_retention = is_llm_paid_zero_retention_enabled(options.llm_paid_zero_retention);
    let now_iso = options
        .now
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let mut requeued_vet_failed = 0usize;
    if options.requeue_vet_failed && !is_dry_run {
        let max_age_days = options.requeue_max_age_days.clamp(1, 90);
        let (invoked, count) = invoke_optional_int_rpc(
            store,
            "requeue_vet_failed_candidates",
            json!({ "p_max_age_days": max_age_days }),
        )
        .await;
        if invoked {
            requeued_vet_failed = count;
        } else {
            let cutoff = options.now - ChronoDuration::days(i64::from(max_age_days));
            let cutoff_iso = cutoff.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let encoded_cutoff = encode_uri_component(&cutoff_iso);
            let query = format!(
                "and=(or(status.eq.vet_failed,ingest_status.eq.vet_failed,and(ingest_status.eq.vetted_fail,vet_attempts.gte.{MAX_VET_ATTEMPTS})),or(source_published_at.gte.{encoded_cutoff},and(source_published_at.is.null,fetched_at.gte.{encoded_cutoff})))"
            );
            if let Ok(Value::Array(arr)) = store
                .update_raw(
                    "raw_candidates",
                    &query,
                    json!({
                        "ingest_status": "pending_vet",
                        "status": "quarantined_auto",
                        "vet_attempts": 0,
                        "last_vet_error": Value::Null,
                    }),
                )
                .await
            {
                requeued_vet_failed = arr.len();
            }
        }
    }

    let mut bulk_expired_stale = 0usize;
    if !is_dry_run {
        let (invoked, count) = invoke_optional_int_rpc(
            store,
            "expire_stale_pending_candidates",
            json!({ "p_now": now_iso }),
        )
        .await;
        if invoked {
            bulk_expired_stale = count;
        }
    }

    let fetch_window = (batch_size * 15).clamp(150, 250);
    let select_query = format!(
        "select=id,source_id,title,external_url,raw_text,fetched_at,source_published_at,extracted_ids,license_tier,raw_text_purge_after,vet_attempts,ingest_status,status,sources(name,config)&ingest_status=eq.pending_vet&vet_attempts=lt.{MAX_VET_ATTEMPTS}&order=source_published_at.desc.nullslast,fetched_at.desc&limit={fetch_window}"
    );
    let raw_candidates: Vec<VetCandidateRow> =
        supabase_select(store, "raw_candidates", &select_query).await?;
    let candidates = prioritize_candidates_by_license_tier(raw_candidates);
    let max_total_processed = (batch_size * 6).clamp(60, MAX_DETERMINISTIC_PER_RUN);

    let llm_calls_attempted = std::sync::atomic::AtomicUsize::new(0);

    struct BudgetedPacedCaller<'a> {
        inner: &'a dyn ModelCaller,
        sleeper: &'a dyn Sleeper,
        budget: usize,
        pace_delay_ms: u64,
        counter: &'a std::sync::atomic::AtomicUsize,
    }

    impl ModelCaller for BudgetedPacedCaller<'_> {
        fn call_model<'a>(
            &'a self,
            candidate: &'a VetCandidateRow,
            prompt_input: &'a CandidatePromptInput,
        ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>> {
            Box::pin(async move {
                let prev = self.counter.load(std::sync::atomic::Ordering::SeqCst);
                if prev >= self.budget {
                    return Err(LlmError::BatchBudgetReached);
                }
                if prev > 0 && self.pace_delay_ms > 0 {
                    self.sleeper.sleep_ms(self.pace_delay_ms).await;
                }
                self.counter
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.inner.call_model(candidate, prompt_input).await
            })
        }
    }

    let paced_caller = BudgetedPacedCaller {
        inner: model_caller,
        sleeper,
        budget: batch_size,
        pace_delay_ms: options.pace_delay_ms,
        counter: &llm_calls_attempted,
    };

    let mut results: Vec<VetCandidateResultEntry> = Vec::new();
    let mut total_processed = 0usize;
    let mut rate_limited = false;
    let mut config_error: Option<String> = None;
    let mut wall_clock_reached = false;
    let mut consecutive_upstream_errors = 0usize;

    for candidate in &candidates {
        if total_processed >= max_total_processed {
            break;
        }
        let elapsed_ms = u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
        if elapsed_ms >= options.max_wall_clock_ms {
            wall_clock_reached = true;
            break;
        }

        let (is_fresh, stale_reason) = check_candidate_freshness_for_vet(candidate, options.now);
        if !is_fresh && let Some(reason) = stale_reason {
            if !is_dry_run {
                let query = format!("id=eq.{}", encode_uri_component(&candidate.id));
                let _ = store
                    .update_raw(
                        "raw_candidates",
                        &query,
                        json!({
                            "ingest_status": "rejected_prefilter",
                            "status": "quarantined_auto",
                            "last_vet_error": format!("expired_before_vet:{reason}"),
                        }),
                    )
                    .await;
            }
            results.push(VetCandidateResultEntry {
                candidate_id: candidate.id.clone(),
                status: String::from("expired_stale"),
                ingest_status: String::from("rejected_prefilter"),
                errors: vec![String::from(reason)],
                warnings: Vec::new(),
            });
            total_processed += 1;
            continue;
        }

        let candidate_tier = resolve_candidate_license_tier(candidate);
        if llm_calls_attempted.load(std::sync::atomic::Ordering::SeqCst) >= batch_size {
            if paid_zero_retention {
                break;
            }
            // Past the LLM budget only no-LLM Restricted holds proceed; a Restricted PubMed row
            // that may be rescued as open access (and would then call the LLM) is deferred.
            if candidate_tier != LicenseTier::Restricted
                || (!options.skip_external_integrity_checks
                    && is_europe_pmc_open_access_rescue_eligible(candidate))
            {
                continue;
            }
        }

        let vet_deps = VetCandidateDeps {
            model_caller: &paced_caller,
            transport,
            skip_external_integrity_checks: options.skip_external_integrity_checks,
            llm_paid_zero_retention: paid_zero_retention,
        };

        match vet_candidate(candidate, &vet_deps).await {
            Ok(outcome) => {
                consecutive_upstream_errors = 0;
                let resolved_source_name = resolve_source_name(candidate);
                let resolved_published_at = candidate
                    .source_published_at
                    .clone()
                    .or_else(|| candidate.fetched_at.clone());

                if !is_dry_run {
                    let mut story_id: Option<String> = None;
                    let story_primary_url = outcome
                        .draft
                        .as_ref()
                        .map(|d| d.primary_source_url.as_str())
                        .or_else(|| {
                            outcome
                                .output
                                .as_ref()
                                .map(|o| o.primary_source_url.as_str())
                        })
                        .unwrap_or(&candidate.external_url);

                    let should_upsert_story = outcome.output.is_some()
                        && is_valid_https_url(story_primary_url)
                        && (outcome.status == EditorialStatus::InReview
                            || (outcome.gate_passed
                                && !outcome
                                    .hard_fail_reasons
                                    .iter()
                                    .any(|r| r == FREE_TIER_MANUAL_DRAFT_REASON)));

                    if should_upsert_story && let Some(ref out) = outcome.output {
                        let mut story_payload = json!({
                            "raw_candidate_id": candidate.id,
                            "badge": outcome.draft.as_ref().map_or(out.badge.as_str(), |d| d.badge.as_str()),
                            "cancer_tag": out.cancer_tag.as_str(),
                            "headline": outcome.draft.as_ref().map_or(out.headline.as_str(), |d| d.headline.as_str()),
                            "why_it_matters": outcome.draft.as_ref().map_or(out.layer1.as_str(), |d| d.layer1.as_str()),
                            "layer_two_body": outcome.draft.as_ref().map_or(out.layer2.as_str(), |d| d.layer2.as_str()),
                            "study_context": outcome.draft.as_ref().map_or(out.study_context.as_str(), |d| d.study_context.as_str()),
                            "primary_source_url": story_primary_url,
                            "evidence_stage": out.evidence_stage.as_str(),
                            "status": outcome.status.as_str(),
                            "source_name": resolved_source_name,
                            "source_published_at": resolved_published_at,
                            "jurisdiction": out.jurisdiction.as_str(),
                            "approval_pathway": out.approval_pathway.as_str(),
                            "is_supportive_care": out.is_supportive_care,
                            "retraction_status": "clear",
                        });
                        if let (Some(notes), Some(obj)) = (
                            outcome.editor_grounding_notes.as_deref(),
                            story_payload.as_object_mut(),
                        ) {
                            obj.insert(
                                String::from("editor_grounding_notes"),
                                Value::String(notes.to_owned()),
                            );
                        }

                        let upserted: Vec<IdOnlyRow> =
                            supabase_upsert(store, "stories", &story_payload, "raw_candidate_id")
                                .await?;
                        story_id = upserted.into_iter().next().map(|r| r.id);
                    }

                    let raw_llm_json = if let Some(ref out) = outcome.output {
                        let mut base = serde_json::to_value(out)?;
                        if let Some(obj) = base.as_object_mut() {
                            if let Some(ms) = outcome.model_self_scores {
                                obj.insert(
                                    String::from("model_self_scores"),
                                    serde_json::to_value(ms)?,
                                );
                            }
                            if let Some(cs) = outcome.code_scores {
                                obj.insert(String::from("code_scores"), serde_json::to_value(cs)?);
                            }
                            if outcome.used_clinical_trials_only_prompt
                                && let Some(ref corpus) = outcome.public_grounding_corpus
                            {
                                obj.insert(
                                    String::from("ct_gov_grounding_text"),
                                    Value::String(corpus.clone()),
                                );
                            }
                            if !outcome.registered_primary_outcomes.is_empty() {
                                obj.insert(
                                    String::from("registered_primary_outcomes"),
                                    serde_json::to_value(&outcome.registered_primary_outcomes)?,
                                );
                            }
                        }
                        base
                    } else {
                        json!({ "auto_quarantine_reasons": outcome.hard_fail_reasons })
                    };

                    let mut all_fail_reasons = outcome.hard_fail_reasons.clone();
                    all_fail_reasons.extend(outcome.validator_errors.clone());

                    let audit_row = json!({
                        "raw_candidate_id": candidate.id,
                        "story_id": story_id,
                        "evidence_stage_score": outcome.output.as_ref().map_or(0, |o| o.evidence_stage_score),
                        "human_relevance_score": outcome.output.as_ref().map_or(0, |o| o.human_relevance_score),
                        "readability_score": outcome.output.as_ref().map_or(0, |o| o.readability_score),
                        "constructive_hope_score": outcome.output.as_ref().map_or(0, |o| o.constructive_hope_score),
                        "hard_fail_triggered": !outcome.gate_passed
                            || !outcome.hard_fail_reasons.is_empty()
                            || !outcome.validator_errors.is_empty(),
                        "hard_fail_reasons": all_fail_reasons,
                        "validator_warnings": outcome.validator_warnings,
                        "raw_llm_json": raw_llm_json,
                    });
                    store
                        .insert_raw(
                            "curation_audit_logs",
                            audit_row,
                            InsertOptions {
                                returning: false,
                                on_conflict: None,
                                ignore_duplicates: false,
                            },
                        )
                        .await?;

                    let mut cand_patch = json!({
                        "ingest_status": outcome.ingest_status.as_str(),
                        "status": outcome.status.as_str(),
                        "last_vet_error": Value::Null,
                    });
                    if let (Some(Some(purge_iso)), Some(obj)) = (
                        compute_closed_access_purge_after(candidate, options.now),
                        cand_patch.as_object_mut(),
                    ) {
                        obj.insert(
                            String::from("raw_text_purge_after"),
                            Value::String(purge_iso),
                        );
                    }
                    let cand_query = format!("id=eq.{}", encode_uri_component(&candidate.id));
                    store
                        .update_raw("raw_candidates", &cand_query, cand_patch)
                        .await?;
                }

                let outcome_warnings = outcome.validator_warnings;
                let mut combined_errors = outcome.hard_fail_reasons;
                combined_errors.extend(outcome.validator_errors);
                results.push(VetCandidateResultEntry {
                    candidate_id: candidate.id.clone(),
                    status: String::from(outcome.status.as_str()),
                    ingest_status: String::from(outcome.ingest_status.as_str()),
                    errors: combined_errors,
                    warnings: outcome_warnings,
                });
                total_processed += 1;
            }
            Err(LlmError::BatchBudgetReached) => {}
            Err(err) => {
                let error_message = err.to_string();
                let kind = match err {
                    LlmError::RateLimit { .. }
                    | LlmError::Config { .. }
                    | LlmError::Upstream { .. }
                    | LlmError::ContentBlock { .. } => err.classify(),
                    LlmError::TransientOutput { ref message } => {
                        let by_msg = classify_model_error_message(message);
                        if by_msg == ClassifiedLlmErrorKind::CandidateBlock {
                            ClassifiedLlmErrorKind::TransientOutput
                        } else {
                            by_msg
                        }
                    }
                    LlmError::BatchBudgetReached => ClassifiedLlmErrorKind::RateLimit,
                };

                match kind {
                    ClassifiedLlmErrorKind::RateLimit => {
                        rate_limited = true;
                        results.push(VetCandidateResultEntry {
                            candidate_id: candidate.id.clone(),
                            status: String::from("rate_limited_429_deferred"),
                            ingest_status: String::from("pending_vet"),
                            errors: vec![error_message],
                            warnings: Vec::new(),
                        });
                        break;
                    }
                    ClassifiedLlmErrorKind::ConfigError => {
                        config_error = Some(error_message.clone());
                        results.push(VetCandidateResultEntry {
                            candidate_id: candidate.id.clone(),
                            status: String::from("llm_config_error"),
                            ingest_status: String::from("pending_vet"),
                            errors: vec![error_message],
                            warnings: Vec::new(),
                        });
                        break;
                    }
                    ClassifiedLlmErrorKind::UpstreamError => {
                        consecutive_upstream_errors += 1;
                        if !is_dry_run {
                            let cand_query =
                                format!("id=eq.{}", encode_uri_component(&candidate.id));
                            let clipped_err: String = error_message.chars().take(950).collect();
                            let _ = store
                                .update_raw(
                                    "raw_candidates",
                                    &cand_query,
                                    json!({
                                        "last_vet_error": format!("deferred_upstream:{clipped_err}"),
                                    }),
                                )
                                .await;
                        }
                        results.push(VetCandidateResultEntry {
                            candidate_id: candidate.id.clone(),
                            status: String::from("upstream_error_deferred"),
                            ingest_status: String::from("pending_vet"),
                            errors: vec![error_message],
                            warnings: Vec::new(),
                        });
                        if consecutive_upstream_errors >= 2 {
                            break;
                        }
                    }
                    ClassifiedLlmErrorKind::TransientOutput => {
                        consecutive_upstream_errors = 0;
                        if !is_dry_run {
                            let cand_query =
                                format!("id=eq.{}", encode_uri_component(&candidate.id));
                            let clipped_err: String = error_message.chars().take(950).collect();
                            let _ = store
                                .update_raw(
                                    "raw_candidates",
                                    &cand_query,
                                    json!({
                                        "last_vet_error": format!("deferred_output:{clipped_err}"),
                                    }),
                                )
                                .await;
                        }
                        results.push(VetCandidateResultEntry {
                            candidate_id: candidate.id.clone(),
                            status: String::from("transient_output_deferred"),
                            ingest_status: String::from("pending_vet"),
                            errors: vec![error_message],
                            warnings: Vec::new(),
                        });
                        total_processed += 1;
                    }
                    ClassifiedLlmErrorKind::CandidateBlock => {
                        consecutive_upstream_errors = 0;
                        let next_attempts = candidate.vet_attempts.unwrap_or(0).max(0) + 1;
                        let is_poison_pill = next_attempts >= MAX_VET_ATTEMPTS;

                        if !is_dry_run {
                            let cand_query =
                                format!("id=eq.{}", encode_uri_component(&candidate.id));
                            let clipped_err: String = error_message.chars().take(1000).collect();
                            let patch = if is_poison_pill {
                                json!({
                                    "vet_attempts": next_attempts,
                                    "last_vet_error": clipped_err,
                                    "status": EditorialStatus::VetFailed.as_str(),
                                    "ingest_status": IngestStatus::VettedFail.as_str(),
                                })
                            } else {
                                json!({
                                    "vet_attempts": next_attempts,
                                    "last_vet_error": clipped_err,
                                })
                            };
                            let _ = store.update_raw("raw_candidates", &cand_query, patch).await;
                        }

                        results.push(VetCandidateResultEntry {
                            candidate_id: candidate.id.clone(),
                            status: String::from(if is_poison_pill {
                                EditorialStatus::VetFailed.as_str()
                            } else {
                                "error"
                            }),
                            ingest_status: String::from(if is_poison_pill {
                                IngestStatus::VettedFail.as_str()
                            } else {
                                IngestStatus::PendingVet.as_str()
                            }),
                            errors: vec![error_message],
                            warnings: Vec::new(),
                        });
                        total_processed += 1;
                    }
                }
            }
        }
    }

    let mut purged_expired_texts = false;
    if !is_dry_run {
        purged_expired_texts = store
            .rpc_raw("purge_expired_raw_candidate_texts", json!({}))
            .await
            .is_ok();
    }

    let rate_limited_deferred = results
        .iter()
        .filter(|r| r.status == "rate_limited_429_deferred")
        .count();
    let upstream_deferred = results
        .iter()
        .filter(|r| r.status == "upstream_error_deferred")
        .count();
    let transient_output_deferred = results
        .iter()
        .filter(|r| r.status == "transient_output_deferred")
        .count();
    let expired_stale = results
        .iter()
        .filter(|r| r.status == "expired_stale")
        .count();
    let in_review = results.iter().filter(|r| r.status == "in_review").count();
    let quarantined = results
        .iter()
        .filter(|r| r.status == "quarantined_auto")
        .count();
    let vet_failed = results.iter().filter(|r| r.status == "vet_failed").count();
    let processed = results
        .iter()
        .filter(|r| {
            !matches!(
                r.status.as_str(),
                "rate_limited_429_deferred"
                    | "llm_config_error"
                    | "upstream_error_deferred"
                    | "transient_output_deferred"
            )
        })
        .count();

    let response_status = if config_error.is_some() {
        "llm_config_error"
    } else if rate_limited {
        "rate_limited_429_deferred"
    } else if upstream_deferred > 0 {
        "upstream_error_deferred"
    } else if wall_clock_reached {
        "wall_clock_partial"
    } else {
        "ok"
    };

    let deferred_remaining = (rate_limited || config_error.is_some() || upstream_deferred > 0)
        .then(|| candidates.len().saturating_sub(results.len()));

    Ok(VetRunReport {
        status: String::from(response_status),
        error: config_error,
        dry_run: is_dry_run,
        processed,
        in_review,
        quarantined,
        expired_stale: expired_stale + bulk_expired_stale,
        vet_failed,
        requeued_vet_failed,
        rate_limited_deferred,
        upstream_deferred,
        transient_output_deferred,
        wall_clock_reached,
        deferred_remaining,
        purged_expired_texts,
        results,
    })
}
