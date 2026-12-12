//! Deterministic post-LLM and human-edit clinical draft validator (`_shared/post_validator.ts` port).
//!
//! Enforces style and punctuation hygiene (straight ASCII quotes, zero `!`, zero em/en dashes,
//! zero unreplaced manual-draft placeholders), all 12 banned hype/martial stem rules with
//! clinical exceptions, word/sentence ceilings, verbatim `https://` `primary_source_url`
//! locking, normalized numeric/phase/stage/HR-complement/unit/endpoint/comparator grounding
//! across combined grounding sources (`raw_source_text`, `ct_gov_grounding_text`,
//! `registered_primary_outcomes`, `editor_grounding_notes`), omnibus multi-therapy headline
//! rejection, and mandatory Layer 1 self-contained absolute efficacy metrics.

use std::collections::{BTreeMap, BTreeSet};

use chairside_types::{
    ApprovalPathway, CancerTag, DEFAULT_FIELD_LIMITS, EvidenceStage, FieldLimit, GroundingContext,
    Jurisdiction, MAX_CORRECTION_NOTE_WORDS, ScienceEditorOutput, StoryDraft, StoryDraftInput,
    ValidationResult,
};
use url::Url;

use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_all, re_captures_first, re_find_all, re_is_match,
    re_replace_all, re_replace_all_with,
};

/// Maximum `raw_text` character budget passed into the Science Editor prompt (`post_validator.ts`).
pub const MAX_PROMPT_RAW_TEXT_CHARS: usize = 16_000;

/// Truncation marker inserted in the middle of oversized candidate texts.
pub const PROMPT_TRUNCATION_MARKER: &str =
    "\n\n[... middle text truncated for token budget ...]\n\n";

/// Exact 12 banned stem rule labels in evaluation order (`BANNED_WORDS` in `post_validator.ts`).
pub const BANNED_STEM_LABELS: [&str; 12] = [
    "cure",
    "miracle",
    "breakthrough",
    "game_changer",
    "magic_bullet",
    "silver_bullet",
    "war_on_cancer",
    "fighting",
    "battling",
    "warrior",
    "lose_the_battle",
    "revolutionary",
];

// --- Banned stem & clinical carveout regexes ---
define_regex!(BANNED_CURE_RE, r"(?i)(?-u:\b)cur(?:e|ed|es|ing)(?-u:\b)");
define_regex!(
    BANNED_MIRACLE_RE,
    r"(?i)(?-u:\b)(?:miracles?|miraculous)(?-u:\b)"
);
define_regex!(
    BANNED_BREAKTHROUGH_TOKEN_RE,
    r"(?i)(?-u:\b)breakthroughs?(?-u:\b)"
);
define_regex!(
    BREAKTHROUGH_CLINICAL_AFTER_RE,
    r"(?i)^\s+(?:(?:cancer\s+)?pain|nausea|emesis|seizures?|bleeding|infections?|hemolysis)(?-u:\b)"
);
define_regex!(
    BREAKTHROUGH_DESIGNATION_AFTER_RE,
    r"(?i)^[\s-]+therapy[\s-]+designation(?-u:\b)"
);
define_regex!(BREAKTHROUGH_FDA_BEFORE_RE, r"(?i)(?-u:\b)fda(?:'s)?\s+$");
define_regex!(BREAKTHROUGH_THERAPY_AFTER_RE, r"(?i)^[\s-]+therapy(?-u:\b)");
define_regex!(
    BANNED_GAME_CHANGER_RE,
    r"(?i)(?-u:\b)game[\s-]+(?:changers?|changing)(?-u:\b)"
);
define_regex!(
    BANNED_MAGIC_BULLET_RE,
    r"(?i)(?-u:\b)magic[\s-]+bullets?(?-u:\b)"
);
define_regex!(
    BANNED_SILVER_BULLET_RE,
    r"(?i)(?-u:\b)silver[\s-]+bullets?(?-u:\b)"
);
define_regex!(
    BANNED_WAR_ON_CANCER_RE,
    r"(?i)(?-u:\b)war\s+on\s+cancer(?-u:\b)"
);
define_regex!(
    BANNED_FIGHTING_TOKEN_RE,
    r"(?i)(?-u:\b)fight(?:s|ing|er|ers)?(?-u:\b)"
);
define_regex!(
    FIGHTING_INFECTION_BEFORE_RE,
    r"(?i)(?-u:\b)infection[\s-]+$"
);
define_regex!(
    FIGHTING_WBC_AFTER_RE,
    r"(?i)^\s+(?:white\s+blood\s+cells?|neutrophils?)(?-u:\b)"
);
define_regex!(
    BANNED_BATTLING_RE,
    r"(?i)(?-u:\b)battl(?:e|es|ed|ing)(?-u:\b)"
);
define_regex!(BANNED_WARRIOR_RE, r"(?i)(?-u:\b)warriors?(?-u:\b)");
define_regex!(
    BANNED_LOSE_THE_BATTLE_RE,
    r"(?i)(?-u:\b)(?:lose|lost|losing)\s+(?:the|their|her|his)\s+battle(?-u:\b)"
);
define_regex!(
    BANNED_REVOLUTIONARY_RE,
    r"(?i)(?-u:\b)revolutionary(?-u:\b)"
);

// --- Placeholders & typography normalization ---
define_regex!(
    UNREPLACED_MANUAL_DRAFT_RE,
    r"(?i)(?-u:\b)manual\s+draft\s+required(?-u:\b)"
);
define_regex!(
    BRACKETED_PLACEHOLDER_RE,
    r"(?i)\[(?:manual\s+draft[^\]]*|tbd|todo|placeholder|insert\s+[^\]]*)\]"
);
define_regex!(PURGED_RAW_TEXT_RE, r"(?i)^\[purged(?-u:\b)");
define_regex!(EM_DASH_SPACED_RE, r"\s*\u{2014}\s*");
define_regex!(PUNCT_THEN_BANGS_RE, r"([.?])!+");
define_regex!(BANGS_THEN_PUNCT_RE, r"!+([.?])");
define_regex!(BANGS_RUN_RE, r"!+");
define_regex!(MULTI_SPACE_TAB_RE, r"[ \t]{2,}");

// --- Phases, stages, numbers, number-words ---
define_regex!(
    PHASE_PHRASE_RE,
    r"(?i)(?-u:\b)phases?\s+(iv|i{1,3}|[1-4])([a-c])?(?:\s*(?:/|-)\s*(iv|i{1,3}|[1-4])([a-c])?)?(?-u:\b)"
);
define_regex!(
    STAGE_PHRASE_RE,
    r"(?i)(?-u:\b)stages?\s+(iv|i{1,3}|[1-4])([a-c])?(?:\s*(?:/|-|\x{2013}|\x{2014}|(?-u:\b)to(?-u:\b)|(?-u:\b)and(?-u:\b))\s*(?:stage\s+)?(iv|i{1,3}|[1-4])([a-c])?)?(?-u:\b)"
);
// Source-side stage enumerations such as "Stage II, IIIA, and IIIB" or "stages I-II or IIIA":
// every listed numeral becomes a groundable `stage:` endpoint token (expand_sub_labels only).
define_regex!(
    STAGE_LIST_RE,
    r"(?i)(?-u:\b)stages?\s+((?:iv|i{1,3}|[1-4])[a-c]?(?:(?:\s*(?:,|/|-|\x{2013}|\x{2014}|;)\s*(?:(?:and|or)\s+)?|\s+(?:and|or|to)\s+)(?:stage\s+)?(?:iv|i{1,3}|[1-4])[a-c]?)+)(?-u:\b)"
);
define_regex!(
    STAGE_LIST_TOKEN_RE,
    r"(?i)(?-u:\b)(iv|i{1,3}|[1-4])([a-c])?(?-u:\b)"
);
define_regex!(RAW_NUMBER_TOKEN_RE, r"[0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?");
define_regex!(TRAILING_NONZERO_DEC_ZEROS_RE, r"(\.[0-9]*?[1-9])0+$");
define_regex!(TRAILING_ALL_DEC_ZEROS_RE, r"\.0+$");

define_regex!(
    NUMBER_WORD_RE,
    r"(?i)(?-u:\b)(twenty-eight|twenty-four|twenty-one|seventeen|quadruple|nineteen|fourteen|eighteen|thirteen|seventy|sixteen|fifteen|hundred|twenty|twelve|thirty|triple|thrice|single|ninety|eleven|eighty|three|sixty|seven|fifty|forty|eight|twice|once|nine|half|four|five|dual|double|two|ten|six|one)(?-u:\b)"
);
define_regex!(
    NON_QUANTITY_HALF_SUFFIX_RE,
    r"(?i)^-(?:life|lives|way|time|hearted|baked|measure)(?-u:\b)"
);
define_regex!(
    PATIENT_HALF_PHRASE_RE,
    r"(?i)(?-u:\b)half\s+(?:of\s+)?(?:the\s+)?(?:patients|participants|adults|people|responders|cohort|arm|group|men|women|children|subjects)(?-u:\b)"
);
define_regex!(YEAR_TOKEN_RE, r"(?-u:\b)((?:19|20)[0-9]{2})(?-u:\b)");
define_regex!(
    CONFIDENCE_INTERVAL_95_RE,
    r"(?i)(?-u:\b)95\s*%\s*(?:CI|confidence\s+interval)(?-u:\b)"
);

// --- Relative reduction & absolute efficacy metrics ---
define_regex!(
    RELATIVE_REDUCTION_RE,
    r"(?i)(?:(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:of\s+|=|:|\s|\()\s*0\.[0-9]+(?-u:\b)|(?-u:\b)[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))\s+(?:lower|less|reduced|reduction|decrease|decreased|fewer)\s+(?:in\s+(?:the\s+)?)?(?:relative\s+)?(?:risk|hazard|death|mortality|progression|recurrence|relapse)(?-u:\b)|(?-u:\b)(?:lowered|reduced|decreased|fell|dropped|cut|slashed)\s+(?:the\s+)?(?:relative\s+)?(?:risk|hazard|death|mortality|progression|recurrence|relapse)[^.]{0,90}?(?-u:\b)by\s+[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))|(?-u:\b)(?:relative\s+)?(?:risk|hazard|death|mortality|progression|recurrence|relapse)[^.]{0,60}?(?-u:\b)(?:fell|dropped|decreased|declined)\s+by\s+[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))|(?-u:\b)relative\s+risk\s+reduction[^.]{0,40}?[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b)))"
);
define_regex!(
    NON_EFFICACY_MEDIAN_CLAUSE_RE,
    r"(?i)(?-u:\b)median\s+(?:(?:duration\s+of\s+)?follow[\s-]?up|age|(?:number\s+of\s+)?cycles?|(?:duration\s+of\s+)?(?:treatment|therapy|exposure))(?-u:\b)(?:[^.,;]{0,40}?(?-u:\b)(?:months?|weeks?|years?|days?|cycles?)(?-u:\b)(?:\s*(?:vs\.?|versus|compared\s+(?:with|to))\s*[0-9]+(?:\.[0-9]+)?\s*(?:months?|weeks?|years?|days?|cycles?)(?-u:\b))?|[^.,;]{0,40})"
);
define_regex!(
    NON_EFFICACY_MEDIAN_CYCLES_RE,
    r"(?i)(?-u:\b)median\s+(?:of\s+)?[0-9]+(?:\.[0-9]+)?\s+cycles?(?-u:\b)"
);

define_regex!(
    ABS_METRIC_DURATION_VS_RE,
    r"(?i)(?-u:\b)[0-9]+(?:\.[0-9]+)?\s*(?:months?|weeks?|years?|days?)?\s+(?:vs\.?|versus|compared\s+(?:with|to))\s+[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)(?-u:\b)"
);
define_regex!(
    ABS_METRIC_NOT_REACHED_VS_RE,
    r"(?i)(?-u:\b)not\s+(?:yet\s+)?(?:been\s+)?reached(?-u:\b)[^.]{0,60}?(?-u:\b)(?:vs\.?|versus|compared\s+(?:with|to)|while)(?-u:\b)[^.]{0,50}?(?-u:\b)[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)(?-u:\b)"
);
define_regex!(
    ABS_METRIC_VS_MEDIAN_RE,
    r"(?i)(?-u:\b)(?:vs\.?|versus|compared\s+(?:with|to))\s+(?:a\s+)?median\s+(?:of\s+)?[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)(?-u:\b)"
);
define_regex!(
    ABS_METRIC_MEDIAN_ENDPOINT_RE,
    r"(?i)(?-u:\b)median\s+(?:overall\s+survival|OS|(?:radiographic\s+)?progression[\s-]+free\s+survival|r?PFS|event[\s-]+free\s+survival|EFS|disease[\s-]+free\s+survival|DFS|recurrence[\s-]+free\s+survival|RFS|duration\s+of\s+response|DoR|survival)(?-u:\b)[^.]{0,90}?(?:[0-9]+(?:\.[0-9]+)?\s*(?:months?|weeks?|years?|days?)|not\s+(?:yet\s+)?(?:been\s+)?reached)(?-u:\b)[^.]{0,80}?(?-u:\b)(?:vs\.?|versus|compared\s+(?:with|to)|and|while)(?-u:\b)[^.]{0,50}?(?-u:\b)[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)(?-u:\b)"
);
define_regex!(
    ABS_METRIC_EXTENDED_RE,
    r"(?i)(?-u:\b)(?:extended|prolonged|increased|lengthened|improved)(?-u:\b)[^.]{0,70}?(?-u:\b)(?:to\s+[0-9]+(?:\.[0-9]+)?\s*(?:months?|weeks?|years?|days?)\s+(?:from|vs\.?|versus|compared\s+(?:with|to))\s+[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)|from\s+[0-9]+(?:\.[0-9]+)?\s*(?:months?|weeks?|years?|days?)?\s+to\s+[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?)|by\s+[0-9]+(?:\.[0-9]+)?\s+(?:months?|weeks?|years?|days?))(?-u:\b)"
);
define_regex!(
    ABS_METRIC_PCT_VS_RE,
    r"(?i)(?-u:\b)[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))[^.]{0,60}?(?-u:\b)(?:vs\.?|versus|compared\s+(?:with|to))(?-u:\b)[^.]{0,40}?(?-u:\b)[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))"
);
define_regex!(
    ABS_METRIC_FROM_PCT_TO_PCT_RE,
    r"(?i)(?-u:\b)from\s+[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))\s+to\s+[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b))"
);
define_regex!(
    ABS_METRIC_FRACTION_PATIENTS_RE,
    r"(?i)(?-u:\b)[0-9]+(?:,[0-9]{3})*\s*(?:/|(?-u:\b)of(?-u:\b)|(?-u:\b)out\s+of(?-u:\b))\s*[0-9]+(?:,[0-9]{3})*\s*(?:patients?|participants?|people|responders?|[\[(]\s*[0-9]+(?:\.[0-9]+)?\s*(?:%|percent(?-u:\b)))"
);
define_regex!(
    ABS_METRIC_FRACTION_VS_RE,
    r"(?i)(?-u:\b)[0-9]+(?:,[0-9]{3})*\s*(?:/|(?-u:\b)of(?-u:\b)|(?-u:\b)out\s+of(?-u:\b))\s*[0-9]+(?:,[0-9]{3})*(?-u:\b)[^.]{0,30}?(?-u:\b)(?:vs\.?|versus|compared\s+(?:with|to))(?-u:\b)[^.]{0,30}?(?-u:\b)[0-9]+(?:,[0-9]{3})*\s*(?:/|(?-u:\b)of(?-u:\b)|(?-u:\b)out\s+of(?-u:\b))\s*[0-9]+(?:,[0-9]{3})*(?-u:\b)"
);
define_regex!(
    ABS_METRIC_EXPLICIT_TERM_RE,
    r"(?i)(?-u:\b)(?:absolute\s+(?:risk\s+)?(?:difference|reduction|benefit|gain)|percentage[\s-]+points?|number\s+needed\s+to\s+treat|NNT|ARR)(?-u:\b)"
);

// --- HR complement & unit mentions ---
define_regex!(
    HR_SUB_ONE_RE,
    r"(?i)(?:(?-u:\b)HR(?-u:\b)|(?-u:\b)hazard\s+ratio(?-u:\b))\s*(?:of\s+|=|:|\s|,|\()\s*(0\.[0-9]+)"
);
define_regex!(
    PCT_LOWER_RISK_RE,
    r"(?i)([0-9]{1,2}(?:\.[0-9]+)?)\s*(?:%|percent)\s+(?:lower\s+risk|risk\s+reduction|reduction\s+in\s+(?:the\s+)?risk)"
);
define_regex!(
    LOWERED_RISK_BY_PCT_RE,
    r"(?i)(?:lowered|reduced|cut|decreased)\s+(?:the\s+)?(?:relative\s+)?risk[^.]{0,60}?(?-u:\b)by\s+([0-9]{1,2}(?:\.[0-9]+)?)\s*(?:%|percent)"
);

define_regex!(
    UNIT_PCT_RE,
    r"(?i)([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(?:%|percent(?-u:\b))"
);
define_regex!(
    UNIT_PCT_PAIR_LEFT_RE,
    r"(?i)([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(?:%|percent(?-u:\b))?\s*(?:to|vs\.?|versus|compared\s+(?:with|to)|-|and|or)\s*([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(?:%|percent(?-u:\b))"
);
define_regex!(
    UNIT_HR_RE,
    r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:of\s+|was\s+|=|:|\s|,|\()\s*([0-9]+(?:\.[0-9]+)?)(?-u:\b)"
);
define_regex!(
    UNIT_DURATION_AFTER_RE,
    r"(?i)([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)(?:\s*(?:to|vs\.?|versus|compared\s+(?:with|to)|-|through|and|or)\s*([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?))?[\s-]+(months?|weeks?|years?|days?|hours?|minutes?|cycles?)(?-u:\b)"
);
define_regex!(
    UNIT_DURATION_BEFORE_RE,
    r"(?i)(?-u:\b)(days?|cycles?)[\s-]+([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)(?:\s*(?:to|through|-|and)\s*([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?))?(?-u:\b)"
);
define_regex!(
    UNIT_WORD_DURATION_RE,
    r"(?i)(?-u:\b)(twenty-eight|twenty-four|twenty-one|seventeen|quadruple|nineteen|fourteen|eighteen|thirteen|seventy|sixteen|fifteen|hundred|twenty|twelve|thirty|triple|thrice|single|ninety|eleven|eighty|three|sixty|seven|fifty|forty|eight|twice|once|nine|half|four|five|dual|double|two|ten|six|one)(?:\s+(?:to|or|and|-)\s+(twenty-eight|twenty-four|twenty-one|seventeen|quadruple|nineteen|fourteen|eighteen|thirteen|seventy|sixteen|fifteen|hundred|twenty|twelve|thirty|triple|thrice|single|ninety|eleven|eighty|three|sixty|seven|fifty|forty|eight|twice|once|nine|half|four|five|dual|double|two|ten|six|one))?[\s-]+(months?|weeks?|years?|days?|hours?|minutes?|cycles?)(?-u:\b)"
);

// --- Sentence splitting & endpoint attribution ---
define_regex!(SENTENCE_MASK_URL_RE, r"(?i)https?://\S+");
define_regex!(
    SENTENCE_MASK_ABBR_RE,
    r"(?i)(?-u:\b)(?:U\.S\.|U\.K\.|Dr\.|Mr\.|Ms\.|vs\.|e\.g\.|i\.e\.|et\s+al\.)"
);
define_regex!(SENTENCE_MASK_DECIMAL_RE, r"([0-9])\.([0-9])");
define_regex!(SENTENCE_COUNT_SPLIT_RE, r"[.!?]+(?:\s+|$)");
define_regex!(CLINICAL_SENTENCE_SPLIT_RE, r"(?:[.!?;]+(?:\s+|$)|\r?\n+)");

define_regex!(
    ENDPOINT_OS_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS|lived\s+longer)(?-u:\b)"
);
define_regex!(
    ENDPOINT_PFS_RE,
    r"(?i)(?-u:\b)(?:(?:radiographic\s+)?progression[-\s]free\s+survival|r?PFS|progression[-\s]free|time\s+without\s+(?:cancer\s+|tumor\s+|scan[-\s]detected\s+)?growth|slowed\s+(?:cancer\s+|tumor\s+)?growth|free\s+of\s+scan[-\s]confirmed\s+progression)(?-u:\b)"
);
define_regex!(
    ENDPOINT_EFS_RE,
    r"(?i)(?-u:\b)(?:(?:event|disease|recurrence|relapse)[-\s]free\s+survival|EFS|DFS|RFS)(?-u:\b)"
);
define_regex!(
    ENDPOINT_RESPONSE_RE,
    r"(?i)(?-u:\b)(?:(?:overall|objective|confirmed|complete|partial|delayed(?:[-\s]phase)?(?:\s+antiemetic)?|antiemetic|symptom)\s+(?:pathologic(?:al)?\s+)?(?:complete\s+)?response(?:\s+rate)?|complete\s+pathologic(?:al)?\s+response|pathologic(?:al)?\s+complete\s+response|response\s+rate|ORR|pCR|tumor\s+shrinkage)(?-u:\b)"
);
define_regex!(
    ENDPOINT_SAFETY_AE_RE,
    r"(?i)(?-u:\b)(?:adverse\s+(?:events?|reactions?)|side\s+effects?|treatment[-\s]emergent\s+adverse|grade\s+[1-5](?:\s*-\s*[1-5])?\s+[a-z]|dose\s+reductions?|discontinuations?\s+due\s+to)(?-u:\b)"
);

define_regex!(
    SENTENCE_HR_MENTION_RE,
    r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)(?-u:\b)"
);
define_regex!(
    SENTENCE_REL_FRAMING_RE,
    r"(?i)(?-u:\b)(?:lowered|reduced|decreased|fell|dropped|cut|slashed|lower|less|fewer)(?-u:\b)[^.]{0,70}(?-u:\b)(?:risk|hazard|death|mortality|progression|recurrence|relapse)(?-u:\b)"
);
define_regex!(
    YEAR_AS_UNIT_RE,
    r"(?i)(?:(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:of\s+|was\s+|=|:|\s|\()\s*((?:19|20)[0-9]{2})(?-u:\b)|(?-u:\b)((?:19|20)[0-9]{2})\s*(?:%|percent|patients?|participants?|months?|weeks?|years?|days?|hours?)(?-u:\b))"
);

define_regex!(
    COMPARATOR_PAIR_RE,
    r"(?i)(?-u:\b)([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(?:%|percent|months?|weeks?|years?)?\s+(?:vs\.?|versus|compared\s+(?:with|to))\s+([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(%|percent|months?|weeks?|years?)(?-u:\b)"
);
define_regex!(
    COMPARATOR_PAIR_LEFT_UNIT_RE,
    r"(?i)(?-u:\b)([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)\s*(%|percent|months?|weeks?|years?)\s+(?:vs\.?|versus|compared\s+(?:with|to))\s+([0-9]+(?:,[0-9]{3})*(?:\.[0-9]+)?)(?-u:\b)"
);
define_regex!(
    COMPARATOR_EXTENDED_TO_PREFIX_RE,
    r"(?i)(?-u:\b)(?:extended|prolonged|lengthened|increased|improved|raised)(?-u:\b)[^.,;]{0,80}?(?-u:\b)to\s*$"
);
define_regex!(
    OMNIBUS_MULTI_THERAPY_HEADLINE_RE,
    r"(?i)(?-u:\b)(?:multiple|several|various|numerous)\s+(?:cancer\s+|oncology\s+)?(?:therapies|treatments|drugs|medicines|agents|approvals)(?-u:\b)"
);
define_regex!(BARE_HALF_WORD_RE, r"(?i)(?-u:\b)half(?-u:\b)");

fn absolute_metric_patterns() -> [&'static CompiledRegex; 10] {
    [
        &ABS_METRIC_DURATION_VS_RE,
        &ABS_METRIC_NOT_REACHED_VS_RE,
        &ABS_METRIC_VS_MEDIAN_RE,
        &ABS_METRIC_MEDIAN_ENDPOINT_RE,
        &ABS_METRIC_EXTENDED_RE,
        &ABS_METRIC_PCT_VS_RE,
        &ABS_METRIC_FROM_PCT_TO_PCT_RE,
        &ABS_METRIC_FRACTION_PATIENTS_RE,
        &ABS_METRIC_FRACTION_VS_RE,
        &ABS_METRIC_EXPLICIT_TERM_RE,
    ]
}

#[cfg(test)]
pub(crate) fn all_post_validator_regexes() -> Vec<&'static CompiledRegex> {
    let mut all = vec![
        &BANNED_CURE_RE,
        &BANNED_MIRACLE_RE,
        &BANNED_BREAKTHROUGH_TOKEN_RE,
        &BREAKTHROUGH_CLINICAL_AFTER_RE,
        &BREAKTHROUGH_DESIGNATION_AFTER_RE,
        &BREAKTHROUGH_FDA_BEFORE_RE,
        &BREAKTHROUGH_THERAPY_AFTER_RE,
        &BANNED_GAME_CHANGER_RE,
        &BANNED_MAGIC_BULLET_RE,
        &BANNED_SILVER_BULLET_RE,
        &BANNED_WAR_ON_CANCER_RE,
        &BANNED_FIGHTING_TOKEN_RE,
        &FIGHTING_INFECTION_BEFORE_RE,
        &FIGHTING_WBC_AFTER_RE,
        &BANNED_BATTLING_RE,
        &BANNED_WARRIOR_RE,
        &BANNED_LOSE_THE_BATTLE_RE,
        &BANNED_REVOLUTIONARY_RE,
        &UNREPLACED_MANUAL_DRAFT_RE,
        &BRACKETED_PLACEHOLDER_RE,
        &PURGED_RAW_TEXT_RE,
        &EM_DASH_SPACED_RE,
        &PUNCT_THEN_BANGS_RE,
        &BANGS_THEN_PUNCT_RE,
        &BANGS_RUN_RE,
        &MULTI_SPACE_TAB_RE,
        &PHASE_PHRASE_RE,
        &STAGE_PHRASE_RE,
        &STAGE_LIST_RE,
        &STAGE_LIST_TOKEN_RE,
        &RAW_NUMBER_TOKEN_RE,
        &TRAILING_NONZERO_DEC_ZEROS_RE,
        &TRAILING_ALL_DEC_ZEROS_RE,
        &NUMBER_WORD_RE,
        &NON_QUANTITY_HALF_SUFFIX_RE,
        &PATIENT_HALF_PHRASE_RE,
        &YEAR_TOKEN_RE,
        &CONFIDENCE_INTERVAL_95_RE,
        &RELATIVE_REDUCTION_RE,
        &NON_EFFICACY_MEDIAN_CLAUSE_RE,
        &NON_EFFICACY_MEDIAN_CYCLES_RE,
        &HR_SUB_ONE_RE,
        &PCT_LOWER_RISK_RE,
        &LOWERED_RISK_BY_PCT_RE,
        &UNIT_PCT_RE,
        &UNIT_PCT_PAIR_LEFT_RE,
        &UNIT_HR_RE,
        &UNIT_DURATION_AFTER_RE,
        &UNIT_DURATION_BEFORE_RE,
        &UNIT_WORD_DURATION_RE,
        &SENTENCE_MASK_URL_RE,
        &SENTENCE_MASK_ABBR_RE,
        &SENTENCE_MASK_DECIMAL_RE,
        &SENTENCE_COUNT_SPLIT_RE,
        &CLINICAL_SENTENCE_SPLIT_RE,
        &ENDPOINT_OS_RE,
        &ENDPOINT_PFS_RE,
        &ENDPOINT_EFS_RE,
        &ENDPOINT_RESPONSE_RE,
        &ENDPOINT_SAFETY_AE_RE,
        &SENTENCE_HR_MENTION_RE,
        &SENTENCE_REL_FRAMING_RE,
        &YEAR_AS_UNIT_RE,
        &COMPARATOR_PAIR_RE,
        &COMPARATOR_PAIR_LEFT_UNIT_RE,
        &COMPARATOR_EXTENDED_TO_PREFIX_RE,
        &OMNIBUS_MULTI_THERAPY_HEADLINE_RE,
        &BARE_HALF_WORD_RE,
    ];
    all.extend(absolute_metric_patterns());
    all
}

/// Normalizes leading-dot decimals (`".71"` -> `"0.71"`, `"-.71"` -> `"-0.71"`) while preserving
/// DOIs, section identifiers (`2.1.4`), journal citations (`JCO.26.0001`), `Fig.3`, and `...3`.
///
/// Matches `text.replace(/(?<![A-Za-z0-9_./])\.(\d+)(?!\.\d)/g, "0.$1")` 1-to-1.
#[must_use]
pub fn normalize_leading_decimals(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 8);
    let mut last_copied = 0_usize;
    let mut i = 0_usize;

    while i < bytes.len() {
        if bytes[i] == b'.' {
            let prev_blocks = if i > 0 {
                let prev = bytes[i - 1];
                prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'.' || prev == b'/'
            } else {
                false
            };

            if !prev_blocks {
                let mut digit_end = i + 1;
                while digit_end < bytes.len() && bytes[digit_end].is_ascii_digit() {
                    digit_end += 1;
                }
                let digit_len = digit_end - (i + 1);
                if digit_len > 0 {
                    let followed_by_dot_digit = bytes.get(digit_end) == Some(&b'.')
                        && bytes.get(digit_end + 1).is_some_and(u8::is_ascii_digit);
                    // In JS `\.(\d+)(?!\.\d)`, `\d+` fails only when digit_len == 1 and followed by `.\d`;
                    // when digit_len >= 2, `\d+` backtracks by 1 digit and still inserts `0` before `.`.
                    if !(digit_len == 1 && followed_by_dot_digit) {
                        if let Some(prefix) = text.get(last_copied..i) {
                            out.push_str(prefix);
                        }
                        out.push('0');
                        last_copied = i;
                        i = digit_end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }

    if let Some(tail) = text.get(last_copied..) {
        out.push_str(tail);
    }
    out
}

/// Returns `true` when `text` contains at least one concrete absolute clinical efficacy metric
/// (excluding non-efficacy `median follow-up`, `median age`, or `median cycles`).
#[must_use]
pub fn has_absolute_metric(text: &str) -> bool {
    let norm = normalize_leading_decimals(text);
    let cleaned_1 = re_replace_all(&NON_EFFICACY_MEDIAN_CLAUSE_RE, &norm, " ");
    let cleaned_2 = re_replace_all(&NON_EFFICACY_MEDIAN_CYCLES_RE, &cleaned_1, " ");
    absolute_metric_patterns()
        .iter()
        .any(|re| re_is_match(re, &cleaned_2))
}

/// Strips thousands commas and trailing decimal zeroes (`"1,074"` -> `"1074"`, `"25.0"` -> `"25"`, `"0.70"` -> `"0.7"`).
#[must_use]
pub fn canonicalize_number_token(token: &str) -> String {
    let raw_no_commas = token.trim().replace(',', "");
    let no_commas = if raw_no_commas.starts_with('.')
        && raw_no_commas
            .get(1..)
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
    {
        format!("0{raw_no_commas}")
    } else {
        raw_no_commas
    };
    if !no_commas.contains('.') {
        return no_commas;
    }
    let step1 = re_replace_all(&TRAILING_NONZERO_DEC_ZEROS_RE, &no_commas, "$1");
    re_replace_all(&TRAILING_ALL_DEC_ZEROS_RE, &step1, "").into_owned()
}

fn roman_or_digit_to_arabic(part: &str) -> String {
    let lower = part.to_ascii_lowercase();
    match lower.as_str() {
        "i" | "1" => String::from("1"),
        "ii" | "2" => String::from("2"),
        "iii" | "3" => String::from("3"),
        "iv" | "4" => String::from("4"),
        _ => lower,
    }
}

fn normalize_clinical_numeral_token(part: &str, sub: Option<&str>) -> String {
    let base = roman_or_digit_to_arabic(part);
    match sub.filter(|s| !s.is_empty()) {
        Some(s) => format!("{base}{}", s.to_ascii_lowercase()),
        None => base,
    }
}

fn number_word_equivalents(word_lower: &str) -> &'static [&'static str] {
    match word_lower {
        "one" | "once" | "single" => &["1"],
        "two" | "twice" | "double" | "dual" => &["2"],
        "three" | "thrice" | "triple" => &["3"],
        "four" | "quadruple" => &["4"],
        "five" => &["5"],
        "six" => &["6"],
        "seven" => &["7"],
        "eight" => &["8"],
        "nine" => &["9"],
        "ten" => &["10"],
        "eleven" => &["11"],
        "twelve" => &["12"],
        "thirteen" => &["13"],
        "fourteen" => &["14"],
        "fifteen" => &["15"],
        "sixteen" => &["16"],
        "seventeen" => &["17"],
        "eighteen" => &["18"],
        "nineteen" => &["19"],
        "twenty" => &["20"],
        "twenty-one" => &["21"],
        "twenty-four" => &["24"],
        "twenty-eight" => &["28"],
        "thirty" => &["30"],
        "forty" => &["40"],
        "fifty" => &["50"],
        "sixty" => &["60"],
        "seventy" => &["70"],
        "eighty" => &["80"],
        "ninety" => &["90"],
        "hundred" => &["100"],
        "half" => &["0.5", "50"],
        _ => &[],
    }
}

/// JavaScript `Math.round(val)` semantics (rounds `.5` toward `+Infinity`).
fn js_math_round_i64(val: f64) -> i64 {
    (val + 0.5).floor() as i64
}

/// ECMAScript `Number.prototype.toFixed(decimals)` for `decimals` in `{1, 2}`.
fn js_to_fixed(val: f64, decimals: u8) -> String {
    if !val.is_finite() {
        return String::from("0");
    }
    let factor = match decimals {
        1 => 10.0,
        2 => 100.0,
        _ => 10_f64.powi(i32::from(decimals)),
    };
    let scaled = val * factor;
    if scaled.is_finite() && (0.0..1.0e13).contains(&val) && (scaled.fract() - 0.5).abs() == 0.0 {
        let int_scaled = (scaled + 0.5).floor() as u64;
        let divisor = match decimals {
            1 => 10_u64,
            2 => 100_u64,
            _ => 10_u64.pow(u32::from(decimals)),
        };
        let whole = int_scaled / divisor;
        let frac = int_scaled % divisor;
        let width = usize::from(decimals);
        return format!("{whole}.{frac:0width$}");
    }
    let width = usize::from(decimals);
    format!("{val:.width$}")
}

fn round_decimal_fixed(val: f64, decimals: u8) -> String {
    let shifted_str = format!("{val}e{decimals}");
    if let Ok(shifted) = shifted_str.parse::<f64>()
        && shifted.is_finite()
    {
        let rounded = (shifted + 0.5).floor();
        if let Ok(unshifted) = format!("{rounded}e-{decimals}").parse::<f64>()
            && unshifted.is_finite()
        {
            return js_to_fixed(unshifted, decimals);
        }
    }
    js_to_fixed(val, decimals)
}

/// Options controlling source number expansion in [`extract_phases_and_numbers`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtractNumbersOptions {
    pub expand_sub_labels: bool,
    pub expand_number_words: bool,
    pub expand_rounded_decimals: bool,
}

/// Canonicalized phase/stage tokens (`phase:3`, `stage:2-4a`, etc.) and numeric tokens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractedPhasesAndNumbers {
    pub phases: BTreeSet<String>,
    pub numbers: BTreeSet<String>,
}

/// Returns `true` when `phase` is a draft stage range `stage:X-Y` whose two endpoints
/// (`stage:X` and `stage:Y`) both appear in the source-side `source_phases` set, e.g. a source
/// listing "Stage II, IIIA, and IIIB" grounds a draft "stages II to IIIB". Each endpoint is
/// still checked on its own by the caller, so a range never grounds an absent stage.
#[must_use]
pub fn is_stage_range_grounded_by_endpoints(phase: &str, source_phases: &BTreeSet<String>) -> bool {
    let Some(range) = phase.strip_prefix("stage:") else {
        return false;
    };
    let Some((start, end)) = range.split_once('-') else {
        return false;
    };
    if start.is_empty() || end.is_empty() || end.contains('-') {
        return false;
    }
    source_phases.contains(&format!("stage:{start}"))
        && source_phases.contains(&format!("stage:{end}"))
}

/// Extracts canonical clinical Phase/Stage tokens (preventing Roman/Arabic phase leakage into bare numbers)
/// and canonicalized numeric tokens.
#[must_use]
pub fn extract_phases_and_numbers(
    text: &str,
    options: ExtractNumbersOptions,
) -> ExtractedPhasesAndNumbers {
    let normalized_text = normalize_leading_decimals(text);
    let mut phases = BTreeSet::new();

    let phase_stripped = re_replace_all_with(&PHASE_PHRASE_RE, &normalized_text, |caps| {
        let first = caps.get(1).map_or("", |m| m.as_str());
        let first_sub = caps.get(2).map(|m| m.as_str());
        let second = caps.get(3).map(|m| m.as_str());
        let second_sub = caps.get(4).map(|m| m.as_str());

        let a = normalize_clinical_numeral_token(first, first_sub);
        let a_base = normalize_clinical_numeral_token(first, None);
        if let Some(sec) = second.filter(|s| !s.is_empty()) {
            let b = normalize_clinical_numeral_token(sec, second_sub);
            let b_base = normalize_clinical_numeral_token(sec, None);
            phases.insert(format!("phase:{a}/{b}"));
            if options.expand_sub_labels {
                phases.insert(format!("phase:{a}"));
                phases.insert(format!("phase:{b}"));
                phases.insert(format!("phase:{a_base}"));
                phases.insert(format!("phase:{b_base}"));
            }
        } else {
            phases.insert(format!("phase:{a}"));
            if options.expand_sub_labels && first_sub.is_some_and(|s| !s.is_empty()) {
                phases.insert(format!("phase:{a_base}"));
            }
        }
        String::from("Phase ")
    });

    if options.expand_sub_labels {
        for caps in re_captures_all(&STAGE_LIST_RE, &phase_stripped) {
            let Some(list) = caps.get(1) else {
                continue;
            };
            for tok in re_captures_all(&STAGE_LIST_TOKEN_RE, list.as_str()) {
                let numeral = tok.get(1).map_or("", |m| m.as_str());
                let sub = tok.get(2).map(|m| m.as_str());
                phases.insert(format!(
                    "stage:{}",
                    normalize_clinical_numeral_token(numeral, sub)
                ));
                phases.insert(format!(
                    "stage:{}",
                    normalize_clinical_numeral_token(numeral, None)
                ));
            }
        }
    }

    let stage_stripped = re_replace_all_with(&STAGE_PHRASE_RE, &phase_stripped, |caps| {
        let first = caps.get(1).map_or("", |m| m.as_str());
        let first_sub = caps.get(2).map(|m| m.as_str());
        let second = caps.get(3).map(|m| m.as_str());
        let second_sub = caps.get(4).map(|m| m.as_str());

        let a = normalize_clinical_numeral_token(first, first_sub);
        let a_base = normalize_clinical_numeral_token(first, None);
        phases.insert(format!("stage:{a}"));
        if options.expand_sub_labels && first_sub.is_some_and(|s| !s.is_empty()) {
            phases.insert(format!("stage:{a_base}"));
        }
        if let Some(sec) = second.filter(|s| !s.is_empty()) {
            let b = normalize_clinical_numeral_token(sec, second_sub);
            let b_base = normalize_clinical_numeral_token(sec, None);
            phases.insert(format!("stage:{b}"));
            phases.insert(format!("stage:{a}-{b}"));
            if options.expand_sub_labels && second_sub.is_some_and(|s| !s.is_empty()) {
                phases.insert(format!("stage:{b_base}"));
            }
        }
        String::from("Stage ")
    });

    let mut numbers = BTreeSet::new();
    for m in re_find_all(&RAW_NUMBER_TOKEN_RE, &stage_stripped) {
        let raw = m.as_str();
        numbers.insert(canonicalize_number_token(raw));
        if options.expand_rounded_decimals
            && raw.contains('.')
            && let Ok(val) = raw.replace(',', "").parse::<f64>()
            && val.is_finite()
        {
            if val > 0.0 {
                let fixed1 = canonicalize_number_token(&round_decimal_fixed(val, 1));
                let raw_fixed1 = canonicalize_number_token(&js_to_fixed(val, 1));
                if fixed1 != "0" {
                    numbers.insert(fixed1);
                }
                if raw_fixed1 != "0" {
                    numbers.insert(raw_fixed1);
                }

                let fixed2 = canonicalize_number_token(&round_decimal_fixed(val, 2));
                let raw_fixed2 = canonicalize_number_token(&js_to_fixed(val, 2));
                if fixed2 != "0" {
                    numbers.insert(fixed2);
                }
                if raw_fixed2 != "0" {
                    numbers.insert(raw_fixed2);
                }
            }
            if val >= 10.0 {
                numbers.insert(js_math_round_i64(val).to_string());
            }
        }
    }

    if options.expand_number_words {
        for m in re_find_all(&NUMBER_WORD_RE, &stage_stripped) {
            let word = m.as_str().to_ascii_lowercase();
            if word == "half" {
                let after = stage_stripped.get(m.end()..).unwrap_or("");
                if re_is_match(&NON_QUANTITY_HALF_SUFFIX_RE, after) {
                    continue;
                }
            }
            for &equiv in number_word_equivalents(&word) {
                numbers.insert(String::from(equiv));
            }
        }
    }

    ExtractedPhasesAndNumbers { phases, numbers }
}

fn add_hr_complement_numbers(source_text: &str, source_numbers: &mut BTreeSet<String>) {
    let normalized = normalize_leading_decimals(source_text);
    for caps in re_captures_all(&HR_SUB_ONE_RE, &normalized) {
        if let Some(hr_match) = caps.get(1)
            && let Ok(hr) = hr_match.as_str().parse::<f64>()
            && hr.is_finite()
            && hr > 0.0
            && hr < 1.0
        {
            let comp_exact = canonicalize_number_token(&js_to_fixed((1.0 - hr) * 100.0, 1));
            let comp_rounded = js_math_round_i64((1.0 - hr) * 100.0).to_string();
            source_numbers.insert(comp_exact);
            source_numbers.insert(comp_rounded);
        }
    }

    for re in [&PCT_LOWER_RISK_RE, &LOWERED_RISK_BY_PCT_RE] {
        for caps in re_captures_all(re, &normalized) {
            if let Some(pct_match) = caps.get(1)
                && let Ok(pct) = pct_match.as_str().parse::<f64>()
                && pct.is_finite()
                && pct > 0.0
                && pct < 100.0
            {
                let hr = (100.0 - pct) / 100.0;
                source_numbers.insert(canonicalize_number_token(&js_to_fixed(hr, 2)));
            }
        }
    }
}

/// Counts whitespace-delimited words matching `_shared/post_validator.ts`.
#[must_use]
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Counts clinical sentences after masking URLs, common abbreviations (`U.S.`, `Dr.`, `vs.`, `et al.`),
/// and decimal points (`_shared/post_validator.ts`).
#[must_use]
pub fn count_sentences(text: &str) -> usize {
    let norm = normalize_leading_decimals(text);
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let masked_1 = re_replace_all(&SENTENCE_MASK_URL_RE, trimmed, "URL");
    let masked_2 = re_replace_all(&SENTENCE_MASK_ABBR_RE, &masked_1, "ABBR");
    let masked_3 = re_replace_all(&SENTENCE_MASK_DECIMAL_RE, &masked_2, "${1}DECIMAL${2}");

    let mut non_empty_segments = 0_usize;
    let mut start = 0_usize;
    for m in re_find_all(&SENTENCE_COUNT_SPLIT_RE, &masked_3) {
        if let Some(seg) = masked_3.get(start..m.start())
            && !seg.trim().is_empty()
        {
            non_empty_segments += 1;
        }
        start = m.end();
    }
    if let Some(tail) = masked_3.get(start..)
        && !tail.trim().is_empty()
    {
        non_empty_segments += 1;
    }
    non_empty_segments.max(1)
}

/// Validates that `raw_url` is a well-formed `https://` URL with a non-empty hostname.
#[must_use]
pub fn is_valid_https_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    let has_https_prefix = trimmed
        .get(0..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"));
    if !has_https_prefix {
        return false;
    }
    Url::parse(trimmed).ok().is_some_and(|parsed| {
        parsed.scheme() == "https" && parsed.host_str().is_some_and(|h| !h.is_empty())
    })
}

/// Strict check that `draft_url` is a valid `https://` URL matching `canonical_url` byte-for-byte
/// (rejecting HTTP, URL mutation, query stripping/injection, fragment injection, or host swaps).
#[must_use]
pub fn is_verbatim_https_primary_source_url(draft_url: &str, canonical_url: &str) -> bool {
    let clean_draft = draft_url.trim();
    let clean_canonical = canonical_url.trim();
    !clean_canonical.is_empty()
        && clean_draft == clean_canonical
        && is_valid_https_url(clean_canonical)
}

fn has_non_exempt_breakthrough(value: &str) -> bool {
    for m in re_find_all(&BANNED_BREAKTHROUGH_TOKEN_RE, value) {
        let before = value.get(..m.start()).unwrap_or("");
        let after = value.get(m.end()..).unwrap_or("");

        let is_clinical_symptom = re_is_match(&BREAKTHROUGH_CLINICAL_AFTER_RE, after);
        let is_therapy_designation = re_is_match(&BREAKTHROUGH_DESIGNATION_AFTER_RE, after);
        let is_fda_breakthrough_therapy = m.as_str().eq_ignore_ascii_case("breakthrough")
            && re_is_match(&BREAKTHROUGH_FDA_BEFORE_RE, before)
            && re_is_match(&BREAKTHROUGH_THERAPY_AFTER_RE, after);

        if !(is_clinical_symptom || is_therapy_designation || is_fda_breakthrough_therapy) {
            return true;
        }
    }
    false
}

fn has_non_exempt_fighting(value: &str) -> bool {
    for m in re_find_all(&BANNED_FIGHTING_TOKEN_RE, value) {
        let before = value.get(..m.start()).unwrap_or("");
        let after = value.get(m.end()..).unwrap_or("");

        let is_infection_fighting_wbc = m.as_str().eq_ignore_ascii_case("fighting")
            && re_is_match(&FIGHTING_INFECTION_BEFORE_RE, before)
            && re_is_match(&FIGHTING_WBC_AFTER_RE, after);

        if !is_infection_fighting_wbc {
            return true;
        }
    }
    false
}

/// Checks all 12 banned hype and martial stem rules with exact clinical carveouts.
#[must_use]
pub fn check_banned_stems(field_name: &str, value: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let checks: [(&str, bool); 12] = [
        ("cure", re_is_match(&BANNED_CURE_RE, value)),
        ("miracle", re_is_match(&BANNED_MIRACLE_RE, value)),
        ("breakthrough", has_non_exempt_breakthrough(value)),
        ("game_changer", re_is_match(&BANNED_GAME_CHANGER_RE, value)),
        ("magic_bullet", re_is_match(&BANNED_MAGIC_BULLET_RE, value)),
        (
            "silver_bullet",
            re_is_match(&BANNED_SILVER_BULLET_RE, value),
        ),
        (
            "war_on_cancer",
            re_is_match(&BANNED_WAR_ON_CANCER_RE, value),
        ),
        ("fighting", has_non_exempt_fighting(value)),
        ("battling", re_is_match(&BANNED_BATTLING_RE, value)),
        ("warrior", re_is_match(&BANNED_WARRIOR_RE, value)),
        (
            "lose_the_battle",
            re_is_match(&BANNED_LOSE_THE_BATTLE_RE, value),
        ),
        (
            "revolutionary",
            re_is_match(&BANNED_REVOLUTIONARY_RE, value),
        ),
    ];

    for (label, matched) in checks {
        if matched {
            errors.push(format!("{field_name}:banned_word:{label}"));
        }
    }
    errors
}

/// Checks punctuation/typography hygiene (`!`, em/en dashes, curly quotes, manual-draft placeholders)
/// and all 12 banned stem rules on one prose field.
#[must_use]
pub fn check_style_and_banned_stems(field_name: &str, value: &str) -> Vec<String> {
    let mut errors = Vec::new();
    if value.contains('!') {
        errors.push(format!("{field_name}:exclamation_mark"));
    }
    if value.contains('\u{2014}') || value.contains('\u{2013}') {
        errors.push(format!("{field_name}:em_or_en_dash"));
    }
    if value
        .chars()
        .any(|c| matches!(c, '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}'))
    {
        errors.push(format!("{field_name}:curly_quotes"));
    }
    if re_is_match(&UNREPLACED_MANUAL_DRAFT_RE, value)
        || re_is_match(&BRACKETED_PLACEHOLDER_RE, value)
    {
        errors.push(format!("{field_name}:unreplaced_manual_draft_placeholder"));
    }
    errors.extend(check_banned_stems(field_name, value));
    errors
}

/// Normalizes raw LLM typography (NBSP, curly quotes/primes, em/en dashes, minus sign, `!`)
/// prior to deterministic scoring and validation (`vet-candidates/index.ts` `normalizeLlmProseField`).
#[must_use]
pub fn normalize_llm_prose_field(value: &str) -> String {
    let mut s = value
        .replace('\u{00A0}', " ")
        .replace(['\u{2018}', '\u{2019}', '\u{2032}'], "'")
        .replace(['\u{201C}', '\u{201D}', '\u{2033}'], "\"");
    s = re_replace_all(&EM_DASH_SPACED_RE, &s, " - ").into_owned();
    s = s.replace(['\u{2013}', '\u{2212}'], "-");
    s = re_replace_all(&PUNCT_THEN_BANGS_RE, &s, "$1").into_owned();
    s = re_replace_all(&BANGS_THEN_PUNCT_RE, &s, "$1").into_owned();
    s = re_replace_all(&BANGS_RUN_RE, &s, ".").into_owned();
    s = re_replace_all(&MULTI_SPACE_TAB_RE, &s, " ").into_owned();
    s.trim().to_owned()
}

/// Normalizes typography across all 5 prose fields of a [`ScienceEditorOutput`].
#[must_use]
pub fn normalize_llm_draft_typography(output: &ScienceEditorOutput) -> ScienceEditorOutput {
    ScienceEditorOutput {
        headline: normalize_llm_prose_field(&output.headline),
        badge: normalize_llm_prose_field(&output.badge),
        layer1: normalize_llm_prose_field(&output.layer1),
        layer2: normalize_llm_prose_field(&output.layer2),
        study_context: normalize_llm_prose_field(&output.study_context),
        ..output.clone()
    }
}

/// Validates an editorial `correction_note` (`<= 80` words, non-empty, style + banned-stem clean).
#[must_use]
pub fn validate_correction_note(note: &str) -> Vec<String> {
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return vec![String::from("correction_note:empty_required_field")];
    }
    let mut errors = check_style_and_banned_stems("correction_note", trimmed);
    if count_words(trimmed) > MAX_CORRECTION_NOTE_WORDS {
        errors.push(String::from("correction_note:word_limit_exceeded"));
    }
    errors
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EndpointFamily {
    Os,
    Pfs,
    Efs,
    Response,
    SafetyAe,
}

impl EndpointFamily {
    const fn as_lower_str(self) -> &'static str {
        match self {
            Self::Os => "os",
            Self::Pfs => "pfs",
            Self::Efs => "efs",
            Self::Response => "response",
            Self::SafetyAe => "safety_ae",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EndpointTag {
    Specific(EndpointFamily),
    Neutral,
    Wildcard,
}

fn extract_published_year_token(published_at: Option<&str>) -> Option<String> {
    let raw = published_at?.trim();
    if raw.is_empty() {
        return None;
    }
    re_captures_first(&YEAR_TOKEN_RE, raw)
        .and_then(|caps| caps.get(1))
        .map(|m| String::from(m.as_str()))
}

fn add_expanded_unit_token(target: &mut BTreeSet<String>, raw_token: &str, allow_rounding: bool) {
    let canon = canonicalize_number_token(raw_token);
    target.insert(canon);
    if allow_rounding
        && raw_token.contains('.')
        && let Ok(val) = raw_token.replace(',', "").parse::<f64>()
        && val.is_finite()
    {
        if val > 0.0 {
            let fixed1 = canonicalize_number_token(&round_decimal_fixed(val, 1));
            let raw_fixed1 = canonicalize_number_token(&js_to_fixed(val, 1));
            if fixed1 != "0" {
                target.insert(fixed1);
            }
            if raw_fixed1 != "0" {
                target.insert(raw_fixed1);
            }

            let fixed2 = canonicalize_number_token(&round_decimal_fixed(val, 2));
            let raw_fixed2 = canonicalize_number_token(&js_to_fixed(val, 2));
            if fixed2 != "0" {
                target.insert(fixed2);
            }
            if raw_fixed2 != "0" {
                target.insert(raw_fixed2);
            }
        }
        if val >= 10.0 {
            target.insert(js_math_round_i64(val).to_string());
        }
    }
}

fn canonicalize_duration_unit(raw_unit: &str) -> String {
    let lower = raw_unit.to_ascii_lowercase();
    if lower.starts_with("month") {
        String::from("month")
    } else if lower.starts_with("week") {
        String::from("week")
    } else if lower.starts_with("year") {
        String::from("year")
    } else if lower.starts_with("day") {
        String::from("day")
    } else if lower.starts_with("hour") {
        String::from("hour")
    } else if lower.starts_with("minute") {
        String::from("minute")
    } else if lower.starts_with("cycle") {
        String::from("cycle")
    } else {
        lower
    }
}

#[derive(Debug, Clone)]
struct TokenMention {
    token: String,
    index: usize,
}

#[derive(Debug, Clone)]
struct DurationMention {
    token: String,
    unit: String,
    index: usize,
}

#[derive(Debug, Clone, Default)]
struct ExtractedUnitInfo {
    percentages: Vec<TokenMention>,
    hrs: Vec<TokenMention>,
    durations: Vec<DurationMention>,
    pct_set: BTreeSet<String>,
    hr_set: BTreeSet<String>,
    duration_sets: BTreeMap<String, BTreeSet<String>>,
}

fn mask_same_byte_len(text: &str, re: &CompiledRegex, fill: u8) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for m in re_find_all(re, text) {
        if let Some(slice) = bytes.get_mut(m.start()..m.end()) {
            slice.fill(fill);
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

fn extract_unit_mentions(
    text: &str,
    expand_rounded: bool,
    expand_words: bool,
) -> ExtractedUnitInfo {
    let norm = normalize_leading_decimals(text);
    let mut info = ExtractedUnitInfo::default();

    let mut add_dur = |raw_token: &str, unit: String, index: usize| {
        let canon = canonicalize_number_token(raw_token);
        info.durations.push(DurationMention {
            token: canon,
            unit: unit.clone(),
            index,
        });
        let set = info.duration_sets.entry(unit).or_default();
        add_expanded_unit_token(set, raw_token, expand_rounded);
    };

    // Mask "95% CI" / "95% confidence interval" with equal byte-length spaces before collecting
    // percentages so statistical CI levels never falsely ground clinical response/toxicity rates.
    let masked_for_pct = mask_same_byte_len(&norm, &CONFIDENCE_INTERVAL_95_RE, b' ');

    for caps in re_captures_all(&UNIT_PCT_RE, &masked_for_pct) {
        if let (Some(full), Some(num)) = (caps.get(0), caps.get(1)) {
            let idx = full.start();
            let raw_tok = num.as_str();
            let canon = canonicalize_number_token(raw_tok);
            info.percentages.push(TokenMention {
                token: canon,
                index: idx,
            });
            add_expanded_unit_token(&mut info.pct_set, raw_tok, expand_rounded);
        }
    }

    for caps in re_captures_all(&UNIT_PCT_PAIR_LEFT_RE, &masked_for_pct) {
        if let (Some(full), Some(left_num)) = (caps.get(0), caps.get(1)) {
            let idx = full.start();
            let raw_tok = left_num.as_str();
            let canon = canonicalize_number_token(raw_tok);
            if !info
                .percentages
                .iter()
                .any(|p| p.index == idx && p.token == canon)
            {
                info.percentages.push(TokenMention {
                    token: canon,
                    index: idx,
                });
            }
            add_expanded_unit_token(&mut info.pct_set, raw_tok, expand_rounded);
        }
    }

    if expand_words && re_is_match(&PATIENT_HALF_PHRASE_RE, &norm) {
        info.pct_set.insert(String::from("50"));
    }

    for caps in re_captures_all(&UNIT_HR_RE, &norm) {
        if let (Some(full), Some(num)) = (caps.get(0), caps.get(1)) {
            let idx = full.start();
            let raw_tok = num.as_str();
            let canon = canonicalize_number_token(raw_tok);
            info.hrs.push(TokenMention {
                token: canon,
                index: idx,
            });
            add_expanded_unit_token(&mut info.hr_set, raw_tok, expand_rounded);
        }
    }

    if expand_rounded {
        for re in [&PCT_LOWER_RISK_RE, &LOWERED_RISK_BY_PCT_RE] {
            for caps in re_captures_all(re, &norm) {
                if let Some(pct_m) = caps.get(1)
                    && let Ok(pct) = pct_m.as_str().parse::<f64>()
                    && pct.is_finite()
                    && pct > 0.0
                    && pct < 100.0
                {
                    let hr = canonicalize_number_token(&js_to_fixed((100.0 - pct) / 100.0, 2));
                    add_expanded_unit_token(&mut info.hr_set, &hr, true);
                }
            }
        }
    }

    for caps in re_captures_all(&UNIT_DURATION_AFTER_RE, &norm) {
        if let (Some(full), Some(first), Some(unit_m)) = (caps.get(0), caps.get(1), caps.get(3)) {
            let idx = full.start();
            let unit = canonicalize_duration_unit(unit_m.as_str());
            add_dur(first.as_str(), unit.clone(), idx);
            if let Some(second) = caps.get(2).filter(|m| !m.as_str().is_empty()) {
                add_dur(second.as_str(), unit, idx);
            }
        }
    }

    for caps in re_captures_all(&UNIT_DURATION_BEFORE_RE, &norm) {
        if let (Some(full), Some(unit_m), Some(first)) = (caps.get(0), caps.get(1), caps.get(2)) {
            let idx = full.start();
            let unit = canonicalize_duration_unit(unit_m.as_str());
            add_dur(first.as_str(), unit.clone(), idx);
            if let Some(second) = caps.get(3).filter(|m| !m.as_str().is_empty()) {
                add_dur(second.as_str(), unit, idx);
            }
        }
    }

    if expand_words {
        for caps in re_captures_all(&UNIT_WORD_DURATION_RE, &norm) {
            if let (Some(full), Some(unit_m)) = (caps.get(0), caps.get(3)) {
                let idx = full.start();
                let unit = canonicalize_duration_unit(unit_m.as_str());
                for group_idx in [1_usize, 2_usize] {
                    if let Some(word_m) = caps.get(group_idx) {
                        let lower = word_m.as_str().to_ascii_lowercase();
                        for &tok in number_word_equivalents(&lower) {
                            add_dur(tok, unit.clone(), idx);
                        }
                    }
                }
            }
        }
    }

    info
}

fn split_clinical_sentences(text: &str) -> Vec<String> {
    let norm_owned = normalize_leading_decimals(text);
    let norm = norm_owned.trim();
    if norm.is_empty() {
        return Vec::new();
    }

    // Preserve exact UTF-8 byte lengths across every mask pass so match byte offsets
    // in `masked` map 1-to-1 onto valid UTF-8 boundaries in `norm`.
    let masked_urls = mask_same_byte_len(norm, &SENTENCE_MASK_URL_RE, b'U');
    let masked_abbrs = mask_same_byte_len(&masked_urls, &SENTENCE_MASK_ABBR_RE, b'A');
    let mut masked_bytes = masked_abbrs.into_bytes();
    if let Ok(as_str) = core::str::from_utf8(&masked_bytes) {
        let decimal_dot_indices: Vec<usize> = re_captures_all(&SENTENCE_MASK_DECIMAL_RE, as_str)
            .into_iter()
            .filter_map(|c| c.get(0).map(|m| m.start() + 1))
            .collect();
        for dot_idx in decimal_dot_indices {
            if let Some(slot) = masked_bytes.get_mut(dot_idx) {
                *slot = b'D';
            }
        }
    }
    let masked = String::from_utf8(masked_bytes).unwrap_or_else(|_| norm.to_owned());

    let mut sentences = Vec::new();
    let mut start = 0_usize;
    for m in re_find_all(&CLINICAL_SENTENCE_SPLIT_RE, &masked) {
        let end = m.end();
        if let Some(slice) = norm.get(start..end) {
            let trimmed = slice.trim();
            if !trimmed.is_empty() {
                sentences.push(trimmed.to_owned());
            }
        }
        start = end;
    }
    if let Some(tail) = norm.get(start..) {
        let trimmed = tail.trim();
        if !trimmed.is_empty() {
            sentences.push(trimmed.to_owned());
        }
    }
    sentences
}

fn collect_endpoint_triggers_in_sentence(sentence: &str) -> Vec<(usize, EndpointFamily)> {
    let rules: [(&CompiledRegex, EndpointFamily); 5] = [
        (&ENDPOINT_OS_RE, EndpointFamily::Os),
        (&ENDPOINT_PFS_RE, EndpointFamily::Pfs),
        (&ENDPOINT_EFS_RE, EndpointFamily::Efs),
        (&ENDPOINT_RESPONSE_RE, EndpointFamily::Response),
        (&ENDPOINT_SAFETY_AE_RE, EndpointFamily::SafetyAe),
    ];
    let mut triggers = Vec::new();
    for (re, family) in rules {
        for m in re_find_all(re, sentence) {
            triggers.push((m.start(), family));
        }
    }
    triggers.sort_by_key(|(idx, _)| *idx);
    triggers
}

fn resolve_endpoint_at_offset(
    triggers: &[(usize, EndpointFamily)],
    offset: usize,
) -> Option<EndpointFamily> {
    if triggers.is_empty() {
        return None;
    }
    let mut preceding: Option<EndpointFamily> = None;
    for &(idx, family) in triggers {
        if idx <= offset {
            preceding = Some(family);
        } else {
            break;
        }
    }
    if preceding.is_some() {
        return preceding;
    }
    if triggers.len() == 1 {
        return Some(triggers[0].1);
    }
    None
}

#[derive(Debug, Default)]
struct SourceEndpointIndex {
    token_endpoints: BTreeMap<String, BTreeSet<EndpointTag>>,
    sentence_token_sets: Vec<BTreeSet<String>>,
    editor_tokens: BTreeSet<String>,
}

fn build_source_endpoint_index(source_segments: &[(&str, bool)]) -> SourceEndpointIndex {
    let mut index = SourceEndpointIndex::default();

    let mut register_endpoint = |token: String, ep: EndpointTag| {
        index.token_endpoints.entry(token).or_default().insert(ep);
    };

    for &(segment_text, is_editor_note) in source_segments {
        for sentence in split_clinical_sentences(segment_text) {
            let mut extracted = extract_phases_and_numbers(
                &sentence,
                ExtractNumbersOptions {
                    expand_sub_labels: false,
                    expand_number_words: true,
                    expand_rounded_decimals: true,
                },
            );
            add_hr_complement_numbers(&sentence, &mut extracted.numbers);
            if is_editor_note {
                for tok in &extracted.numbers {
                    index.editor_tokens.insert(tok.clone());
                }
            }
            index.sentence_token_sets.push(extracted.numbers);

            let triggers = collect_endpoint_triggers_in_sentence(&sentence);
            let unit_info = extract_unit_mentions(&sentence, true, true);

            let resolve_source_tag = |offset: usize| -> EndpointTag {
                if is_editor_note && triggers.is_empty() {
                    EndpointTag::Wildcard
                } else {
                    match resolve_endpoint_at_offset(&triggers, offset) {
                        Some(fam) => EndpointTag::Specific(fam),
                        None => EndpointTag::Neutral,
                    }
                }
            };

            for p in &unit_info.percentages {
                let ep = resolve_source_tag(p.index);
                let mut tmp = BTreeSet::new();
                add_expanded_unit_token(&mut tmp, &p.token, true);
                for t in tmp {
                    register_endpoint(t, ep);
                }
            }

            for h in &unit_info.hrs {
                let ep = resolve_source_tag(h.index);
                let mut tmp = BTreeSet::new();
                add_expanded_unit_token(&mut tmp, &h.token, true);
                for t in tmp {
                    register_endpoint(t, ep);
                }

                if let Ok(hr_val) = h.token.parse::<f64>()
                    && hr_val.is_finite()
                    && hr_val > 0.0
                    && hr_val < 1.0
                {
                    let comp_exact =
                        canonicalize_number_token(&js_to_fixed((1.0 - hr_val) * 100.0, 1));
                    let comp_rounded = js_math_round_i64((1.0 - hr_val) * 100.0).to_string();
                    register_endpoint(comp_exact, ep);
                    register_endpoint(comp_rounded, ep);
                }
            }

            for d in &unit_info.durations {
                if d.unit == "month" || d.unit == "week" || d.unit == "year" {
                    let ep = resolve_source_tag(d.index);
                    let mut tmp = BTreeSet::new();
                    add_expanded_unit_token(&mut tmp, &d.token, true);
                    for t in tmp {
                        register_endpoint(t, ep);
                    }
                }
            }
        }
    }

    index
}

fn check_sentence_has_relative_risk_framing(sentence: &str) -> bool {
    let norm = normalize_leading_decimals(sentence);
    re_is_match(&RELATIVE_REDUCTION_RE, &norm)
        || re_is_match(&SENTENCE_HR_MENTION_RE, &norm)
        || re_is_match(&SENTENCE_REL_FRAMING_RE, &norm)
}

fn sentence_uses_year_as_quantity(norm_sentence: &str, year_token: &str) -> bool {
    for caps in re_captures_all(&YEAR_AS_UNIT_RE, norm_sentence) {
        if caps.get(1).is_some_and(|m| m.as_str() == year_token)
            || caps.get(2).is_some_and(|m| m.as_str() == year_token)
        {
            return true;
        }
    }
    false
}

/// Validates a story draft against all style, banned-stem, limit, URL-locking, numeric/unit/endpoint/comparator
/// grounding, single-event headline, and paired absolute-metric invariants (`_shared/post_validator.ts`).
#[must_use]
pub fn validate_draft(
    draft_input: &StoryDraftInput,
    grounding: &GroundingContext,
) -> ValidationResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let canonical_url = if !grounding.external_url.trim().is_empty() {
        grounding.external_url.trim().to_owned()
    } else {
        draft_input
            .primary_source_url
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_owned()
    };

    let published_year = extract_published_year_token(grounding.published_at.as_deref());

    let mut primary_source_segments: Vec<String> = Vec::new();
    let mut editor_note_segments: Vec<String> = Vec::new();

    let raw_trimmed = grounding.raw_source_text.as_deref().unwrap_or("").trim();
    let is_purged_raw = raw_trimmed.is_empty() || re_is_match(&PURGED_RAW_TEXT_RE, raw_trimmed);

    let clean_ct_gov = grounding
        .ct_gov_grounding_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let effective_raw_body: String = if let Some(ct_text) = clean_ct_gov {
        ct_text.to_owned()
    } else if is_purged_raw {
        grounding
            .persisted_story_baseline
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_owned()
    } else {
        strip_prompt_truncation_marker(&clip_raw_text_for_prompt(
            raw_trimmed,
            MAX_PROMPT_RAW_TEXT_CHARS,
        ))
    };

    let title_trimmed = grounding.title.as_deref().map(str::trim).unwrap_or("");
    let base_source_text = match (title_trimmed.is_empty(), effective_raw_body.is_empty()) {
        (true, true) => String::new(),
        (false, true) => title_trimmed.to_owned(),
        (true, false) => effective_raw_body,
        (false, false) => format!("{title_trimmed} {effective_raw_body}"),
    };
    if !base_source_text.is_empty() {
        primary_source_segments.push(base_source_text);
    }

    for outcome in &grounding.registered_primary_outcomes {
        let trimmed = outcome.trim();
        if !trimmed.is_empty() {
            primary_source_segments.push(trimmed.to_owned());
        }
    }

    if let Some(notes) = grounding
        .editor_grounding_notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        editor_note_segments.push(notes.to_owned());
    }

    let combined_source_text = primary_source_segments
        .iter()
        .chain(editor_note_segments.iter())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");

    let resolved_layer1 = draft_input
        .layer1
        .as_deref()
        .or(draft_input.why_it_matters.as_deref())
        .unwrap_or("")
        .trim()
        .to_owned();
    let resolved_layer2 = draft_input
        .layer2
        .as_deref()
        .or(draft_input.layer_two_body.as_deref())
        .unwrap_or("")
        .trim()
        .to_owned();

    let locked = StoryDraft {
        badge: draft_input.badge.as_deref().unwrap_or("").trim().to_owned(),
        headline: draft_input
            .headline
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_owned(),
        layer1: resolved_layer1,
        layer2: resolved_layer2,
        study_context: draft_input
            .study_context
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_owned(),
        primary_source_url: canonical_url.clone(),
        cancer_tag: draft_input
            .cancer_tag
            .as_deref()
            .map(|s| s.trim().to_owned()),
        evidence_stage: draft_input
            .evidence_stage
            .as_deref()
            .map(|s| s.trim().to_owned()),
        jurisdiction: draft_input
            .jurisdiction
            .as_deref()
            .map(|s| s.trim().to_owned()),
        approval_pathway: draft_input
            .approval_pathway
            .as_deref()
            .map(|s| s.trim().to_owned()),
        is_supportive_care: draft_input.is_supportive_care,
    };

    if let Some(input_url) = draft_input.primary_source_url.as_deref()
        && input_url.trim() != canonical_url
    {
        warnings.push(String::from("primary_source_url_relocked_to_raw_candidate"));
    }

    if locked.primary_source_url.is_empty() {
        errors.push(String::from("primary_source_url:empty_required_field"));
    } else if !is_valid_https_url(&locked.primary_source_url) {
        errors.push(String::from("primary_source_url:must_be_https"));
    }

    if let Some(tag) = locked.cancer_tag.as_deref()
        && CancerTag::from_wire(tag).is_none()
    {
        errors.push(format!("cancer_tag:invalid_enum:{tag}"));
    }
    if let Some(stage) = locked.evidence_stage.as_deref()
        && EvidenceStage::from_wire(stage).is_none()
    {
        errors.push(format!("evidence_stage:invalid_enum:{stage}"));
    }
    if let Some(jur) = locked.jurisdiction.as_deref()
        && Jurisdiction::from_wire(jur).is_none()
    {
        errors.push(format!("jurisdiction:invalid_enum:{jur}"));
    }
    if let Some(pathway) = locked.approval_pathway.as_deref()
        && ApprovalPathway::from_wire(pathway).is_none()
    {
        errors.push(format!("approval_pathway:invalid_enum:{pathway}"));
    }

    let source_expanded = extract_phases_and_numbers(
        &combined_source_text,
        ExtractNumbersOptions {
            expand_sub_labels: true,
            expand_number_words: true,
            expand_rounded_decimals: true,
        },
    );
    let mut base_source_numbers = source_expanded.numbers.clone();

    // Admit "50" / "0.5" from "half" ONLY when "half" describes a patient/cohort proportion
    // (never "half-life" or unrelated prose).
    if re_is_match(&BARE_HALF_WORD_RE, &combined_source_text)
        && !re_is_match(&PATIENT_HALF_PHRASE_RE, &combined_source_text)
    {
        let source_no_words = extract_phases_and_numbers(
            &combined_source_text,
            ExtractNumbersOptions {
                expand_sub_labels: true,
                expand_number_words: false,
                expand_rounded_decimals: true,
            },
        );
        if !source_no_words.numbers.contains("50") {
            base_source_numbers.remove("50");
        }
        if !source_no_words.numbers.contains("0.5") {
            base_source_numbers.remove("0.5");
        }
    }

    let mut all_source_numbers = base_source_numbers.clone();
    add_hr_complement_numbers(&combined_source_text, &mut all_source_numbers);
    let hr_complement_only_numbers: BTreeSet<String> = all_source_numbers
        .difference(&base_source_numbers)
        .cloned()
        .collect();

    let source_unit_info = extract_unit_mentions(&combined_source_text, true, true);
    let indexed_segments: Vec<(&str, bool)> = primary_source_segments
        .iter()
        .map(|s| (s.as_str(), false))
        .chain(editor_note_segments.iter().map(|s| (s.as_str(), true)))
        .collect();
    let source_endpoint_index = build_source_endpoint_index(&indexed_segments);

    let fields: [(&str, &str, FieldLimit); 5] = [
        ("badge", &locked.badge, DEFAULT_FIELD_LIMITS.badge),
        ("headline", &locked.headline, DEFAULT_FIELD_LIMITS.headline),
        ("layer1", &locked.layer1, DEFAULT_FIELD_LIMITS.layer1),
        ("layer2", &locked.layer2, DEFAULT_FIELD_LIMITS.layer2),
        (
            "study_context",
            &locked.study_context,
            DEFAULT_FIELD_LIMITS.study_context,
        ),
    ];

    for (name, value, limit) in fields {
        if value.is_empty() {
            errors.push(format!("{name}:empty_required_field"));
            continue;
        }

        errors.extend(check_style_and_banned_stems(name, value));

        let words = count_words(value);
        if words > limit.max_words {
            errors.push(format!(
                "{name}:word_limit_exceeded:{words}_gt_{}",
                limit.max_words
            ));
        }
        if let Some(max_sentences) = limit.max_sentences {
            let sentences = count_sentences(value);
            if sentences > max_sentences {
                errors.push(format!(
                    "{name}:sentence_limit_exceeded:{sentences}_gt_{max_sentences}"
                ));
            }
        }

        if !grounding.skip_number_grounding {
            let draft_extracted =
                extract_phases_and_numbers(value, ExtractNumbersOptions::default());
            for phase in &draft_extracted.phases {
                if !source_expanded.phases.contains(phase)
                    && !is_stage_range_grounded_by_endpoints(phase, &source_expanded.phases)
                {
                    errors.push(format!("{name}:ungrounded_number:{phase}"));
                }
            }

            let published_year_only_token = published_year
                .as_deref()
                .filter(|yr| !all_source_numbers.contains(*yr));

            for token in &draft_extracted.numbers {
                if published_year_only_token == Some(token.as_str()) {
                    continue;
                }
                if !all_source_numbers.contains(token) {
                    errors.push(format!("{name}:ungrounded_number:{token}"));
                }
            }

            for sentence in split_clinical_sentences(value) {
                let norm_sentence = normalize_leading_decimals(&sentence);
                let sentence_has_relative =
                    check_sentence_has_relative_risk_framing(&norm_sentence);

                if let Some(yr_tok) = published_year_only_token
                    && sentence_uses_year_as_quantity(&norm_sentence, yr_tok)
                {
                    errors.push(format!("{name}:ungrounded_number:{yr_tok}"));
                }

                let sent_extracted =
                    extract_phases_and_numbers(&norm_sentence, ExtractNumbersOptions::default());
                for tok in &sent_extracted.numbers {
                    if hr_complement_only_numbers.contains(tok) && !sentence_has_relative {
                        errors.push(format!("{name}:ungrounded_number:{tok}"));
                    }
                }

                let draft_units = extract_unit_mentions(&norm_sentence, false, false);
                let triggers = collect_endpoint_triggers_in_sentence(&norm_sentence);

                let check_endpoint_mismatch = |token: &str, offset: usize| -> Option<String> {
                    let draft_ep = resolve_endpoint_at_offset(&triggers, offset)?;
                    let allowed_eps = source_endpoint_index.token_endpoints.get(token)?;
                    if !allowed_eps.is_empty()
                        && !allowed_eps.contains(&EndpointTag::Specific(draft_ep))
                        && !allowed_eps.contains(&EndpointTag::Neutral)
                        && !allowed_eps.contains(&EndpointTag::Wildcard)
                    {
                        Some(format!(
                            "{name}:endpoint_number_mismatch:{}:{token}",
                            draft_ep.as_lower_str()
                        ))
                    } else {
                        None
                    }
                };

                for pct in &draft_units.percentages {
                    let is_valid_pct = source_unit_info.pct_set.contains(&pct.token)
                        || (hr_complement_only_numbers.contains(&pct.token)
                            && sentence_has_relative);
                    if !is_valid_pct {
                        errors.push(format!("{name}:ungrounded_percentage:{}", pct.token));
                        continue;
                    }
                    if let Some(err) = check_endpoint_mismatch(&pct.token, pct.index) {
                        errors.push(err);
                    }
                }

                for hr in &draft_units.hrs {
                    if !source_unit_info.hr_set.contains(&hr.token) {
                        errors.push(format!("{name}:ungrounded_hazard_ratio:{}", hr.token));
                        continue;
                    }
                    if let Some(err) = check_endpoint_mismatch(&hr.token, hr.index) {
                        errors.push(err);
                    }
                }

                for dur in &draft_units.durations {
                    let is_grounded_dur = source_unit_info
                        .duration_sets
                        .get(&dur.unit)
                        .is_some_and(|allowed| allowed.contains(&dur.token));
                    if !is_grounded_dur {
                        errors.push(format!(
                            "{name}:ungrounded_duration:{}_{}",
                            dur.token, dur.unit
                        ));
                        continue;
                    }
                    if (dur.unit == "month" || dur.unit == "week" || dur.unit == "year")
                        && let Some(err) = check_endpoint_mismatch(&dur.token, dur.index)
                    {
                        errors.push(err);
                    }
                }

                // Comparator pair co-occurrence & superiority direction check
                let mut seen_pairs = BTreeSet::new();
                let mut comparator_matches: Vec<(String, String, usize)> = Vec::new();
                for caps in re_captures_all(&COMPARATOR_PAIR_RE, &norm_sentence) {
                    if let (Some(full), Some(mx), Some(my)) =
                        (caps.get(0), caps.get(1), caps.get(2))
                    {
                        comparator_matches.push((
                            mx.as_str().to_owned(),
                            my.as_str().to_owned(),
                            full.start(),
                        ));
                    }
                }
                for caps in re_captures_all(&COMPARATOR_PAIR_LEFT_UNIT_RE, &norm_sentence) {
                    if let (Some(full), Some(mx), Some(my)) =
                        (caps.get(0), caps.get(1), caps.get(3))
                    {
                        comparator_matches.push((
                            mx.as_str().to_owned(),
                            my.as_str().to_owned(),
                            full.start(),
                        ));
                    }
                }

                for (raw_x, raw_y, match_idx) in comparator_matches {
                    let x = canonicalize_number_token(&raw_x);
                    let y = canonicalize_number_token(&raw_y);
                    let pair_key = format!("{x}_vs_{y}");
                    if !seen_pairs.insert(pair_key.clone()) {
                        continue;
                    }

                    let in_editor_notes = source_endpoint_index.editor_tokens.contains(&x)
                        || source_endpoint_index.editor_tokens.contains(&y);
                    if !in_editor_notes && !source_endpoint_index.sentence_token_sets.is_empty() {
                        let mut co_occurs = false;
                        for (idx, cur) in
                            source_endpoint_index.sentence_token_sets.iter().enumerate()
                        {
                            if cur.contains(&x) && cur.contains(&y) {
                                co_occurs = true;
                                break;
                            }
                            if let Some(next) =
                                source_endpoint_index.sentence_token_sets.get(idx + 1)
                                && ((cur.contains(&x) && next.contains(&y))
                                    || (cur.contains(&y) && next.contains(&x)))
                            {
                                co_occurs = true;
                                break;
                            }
                        }
                        if !co_occurs {
                            errors.push(format!("{name}:unpaired_comparator_numbers:{pair_key}"));
                        }
                    }

                    let prefix = norm_sentence.get(..match_idx).unwrap_or("");
                    if re_is_match(&COMPARATOR_EXTENDED_TO_PREFIX_RE, prefix)
                        && let (Ok(x_val), Ok(y_val)) = (x.parse::<f64>(), y.parse::<f64>())
                        && x_val.is_finite()
                        && y_val.is_finite()
                        && x_val < y_val
                    {
                        errors.push(format!("{name}:inverted_comparator_direction:{x}_lt_{y}"));
                    }
                }
            }
        }
    }

    let norm_headline = normalize_leading_decimals(&locked.headline);
    let norm_layer1 = normalize_leading_decimals(&locked.layer1);
    let norm_layer2 = normalize_leading_decimals(&locked.layer2);
    let norm_study_context = normalize_leading_decimals(&locked.study_context);
    let combined_draft_prose =
        format!("{norm_headline} {norm_layer1} {norm_layer2} {norm_study_context}");

    if re_is_match(&OMNIBUS_MULTI_THERAPY_HEADLINE_RE, &locked.headline) {
        errors.push(String::from("omnibus_multi_therapy_headline"));
    }

    if re_is_match(&RELATIVE_REDUCTION_RE, &combined_draft_prose)
        && !has_absolute_metric(&combined_draft_prose)
    {
        errors.push(String::from(
            "missing_absolute_metric_for_relative_reduction",
        ));
    }

    if (re_is_match(&RELATIVE_REDUCTION_RE, &norm_headline)
        || re_is_match(&RELATIVE_REDUCTION_RE, &norm_layer1))
        && !has_absolute_metric(&norm_layer1)
    {
        errors.push(String::from(
            "missing_absolute_metric_in_layer1_for_relative_reduction",
        ));
    }

    ValidationResult {
        valid: errors.is_empty(),
        errors,
        warnings,
        draft: locked,
    }
}

/// Strips [`PROMPT_TRUNCATION_MARKER`] from prompt-clipped candidate text so grounding
/// evaluates strictly against the prompt-visible head and tail segments.
#[must_use]
pub fn strip_prompt_truncation_marker(clipped: &str) -> String {
    if clipped.contains(PROMPT_TRUNCATION_MARKER) {
        clipped.replacen(PROMPT_TRUNCATION_MARKER, "\n\n", 1)
    } else {
        clipped.to_owned()
    }
}

/// Clips oversized candidate `raw_text` to `max_chars` (preserving ~65% head and ~35% outcome tail)
/// without splitting multi-byte UTF-8 codepoints (`_shared/post_validator.ts`).
#[must_use]
pub fn clip_raw_text_for_prompt(raw_text: &str, max_chars: usize) -> String {
    let char_offsets: Vec<usize> = raw_text.char_indices().map(|(idx, _)| idx).collect();
    let total_chars = char_offsets.len();
    if total_chars <= max_chars {
        return raw_text.to_owned();
    }

    let sep_chars = PROMPT_TRUNCATION_MARKER.chars().count();
    if max_chars <= sep_chars + 200 {
        let end_byte = char_offsets
            .get(max_chars)
            .copied()
            .unwrap_or(raw_text.len());
        return raw_text.get(..end_byte).unwrap_or(raw_text).to_owned();
    }

    let budget = max_chars - sep_chars;
    let mut head_chars = ((budget as f64) * 0.65).floor() as usize;
    let tail_chars = budget - head_chars;

    let head_byte_limit = char_offsets
        .get(head_chars)
        .copied()
        .unwrap_or(raw_text.len());
    if let Some(prefix) = raw_text.get(..head_byte_limit)
        && let Some(space_byte) = prefix.rfind(' ')
    {
        let snapped_chars = prefix.get(..space_byte).map_or(0, |s| s.chars().count());
        if snapped_chars + 60 > head_chars && snapped_chars > 0 {
            head_chars = snapped_chars;
        }
    }

    let tail_start_candidate_chars = total_chars.saturating_sub(tail_chars);
    let mut tail_start_chars = tail_start_candidate_chars;
    let tail_candidate_byte = char_offsets
        .get(tail_start_candidate_chars)
        .copied()
        .unwrap_or(raw_text.len());
    if let Some(suffix) = raw_text.get(tail_candidate_byte..)
        && let Some(rel_space_byte) = suffix.find(' ')
    {
        let delta_chars = suffix
            .get(..rel_space_byte)
            .map_or(0, |s| s.chars().count());
        if delta_chars < 60 {
            tail_start_chars = (tail_start_candidate_chars + delta_chars + 1).min(total_chars);
        }
    }

    let final_head_byte = char_offsets
        .get(head_chars)
        .copied()
        .unwrap_or(raw_text.len());
    let final_tail_byte = char_offsets
        .get(tail_start_chars)
        .copied()
        .unwrap_or(raw_text.len());

    let head_part = raw_text.get(..final_head_byte).unwrap_or("").trim_end();
    let tail_part = raw_text.get(final_tail_byte..).unwrap_or("").trim_start();
    let clipped = format!("{head_part}{PROMPT_TRUNCATION_MARKER}{tail_part}");

    if clipped.chars().count() <= max_chars {
        clipped
    } else {
        clipped.chars().take(max_chars).collect()
    }
}
