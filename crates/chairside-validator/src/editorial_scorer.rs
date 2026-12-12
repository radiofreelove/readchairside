//! Deterministic clinical evidence stage verifier, survival benefit parser, rubric ceiling
//! evaluator, and `[Deterministic audit: ...]` rationale formatter (`_shared/editorial_scorer.ts`
//! and `vet-candidates/index.ts` `formatDeterministicAuditNote` port at `0273c97+`).

use std::collections::BTreeSet;

use chairside_types::{
    CancerTag, DeterministicEvaluationInput, EditorialScores, EditorialSubscores, EvidenceStage,
    ScienceEditorOutput,
};

use crate::passes_editorial_gate;
use crate::post_validator::count_words;
use crate::prefilter::{PrefilterInput, prefilter};
use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_all, re_captures_first, re_find_all, re_is_match,
    re_replace_all,
};

const PREFILTER_HARD_FAIL_REASONS: [&str; 11] = [
    "preclinical_title",
    "preclinical_no_human_markers",
    "blocked_protocol",
    "blocked_erratum",
    "blocked_commentary",
    "blocked_recall",
    "press_wire",
    "blocked_index_or_roundup",
    "epidemiology_scare_headline",
    "hospital_promotional_marketing",
    "paywalled_stat_plus",
];

const WELL_KNOWN_ACRONYMS: [&str; 18] = [
    "FDA", "EMA", "NICE", "MHRA", "NHS", "NCI", "ASCO", "ESMO", "NCCN", "DNA", "RNA", "CAR", "MRI",
    "PET", "PSA", "USA", "UK", "NCT",
];

define_regex!(
    EXPLICIT_PAYWALL_PHRASE_RE,
    r"(?i)(?-u:\b)(?:purchase\s+access|subscribe\s+to\s+read\s+full|subscribe\s+to\s+continue\s+reading|buy\s+this\s+article|institutional\s+access\s+required)(?-u:\b)"
);

// --- Negated, immature, non-significant, or secondary-only survival patterns ---
define_regex!(
    NEG_SURVIVAL_1_RE,
    r"(?i)(?-u:\b)(?:(?:overall\s+|median\s+)?survival|OS(?-u:\b))\s+(?:data\s+|results\s+|analysis\s+|outcomes?\s+)?(?:did\s+not|was\s+not|were\s+not|failed\s+to)\s+(?:statistically\s+)?(?:significantly\s+)?(?:improve|differ|prolong(?:ed)?|extend(?:ed)?|reach(?:ed)?)"
);
define_regex!(
    NEG_SURVIVAL_2_RE,
    r"(?i)(?-u:\b)(?:did\s+not|failed\s+to)\s+(?:statistically\s+)?(?:significantly\s+)?(?:improve|prolong|extend|meet\s+(?:the\s+|its\s+)?(?:primary\s+|coprimary\s+|secondary\s+)?(?:end\s*point|outcome)\s+of)\s+(?:overall\s+|median\s+)?(?:survival|OS(?-u:\b))"
);
define_regex!(
    NEG_SURVIVAL_3_RE,
    r"(?i)(?-u:\b)no\s+(?:statistically\s+)?significant\s+(?:difference|improvement|benefit|advantage|gain)\s+in\s+(?:overall\s+|median\s+)?(?:survival|OS(?-u:\b))"
);
define_regex!(
    NEG_SURVIVAL_4_RE,
    r"(?i)(?-u:\b)(?:(?:overall|median)\s+survival|OS(?-u:\b))\s*(?:data|results|analysis|outcomes?)?\s*(?:were|was|are|is|remained|remains)\s*(?:similar|comparable|not\s+reached|not\s+yet\s+reached|not\s+(?:statistically\s+)?significant(?:ly)?(?:\s+(?:different|improved|prolonged|extended))?|immature|not\s+mature|not\s+yet\s+mature|ongoing|pending|underpowered|at\s+[0-9]+(?:\.[0-9]+)?\s*%\s*maturity)"
);
define_regex!(
    NEG_SURVIVAL_5_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS(?-u:\b))[^;\n]{0,45}(?-u:\b)(?:[0-9]+(?:\.[0-9]+)?\s*%\s*maturity|immature|not\s+yet\s+mature)(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_6_RE,
    r"(?i)(?-u:\b)follow[-\s]?up\s+for\s+(?:overall\s+survival|OS(?-u:\b))\s+(?:is|was|remains)\s+ongoing(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_7_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS(?-u:\b))\s+follow[-\s]?up\s+(?:is|was|remains)\s+ongoing(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_8_RE,
    r"(?i)(?-u:\b)(?:primary|secondary|exploratory|key\s+secondary)\s+(?:end\s*points?|outcomes?|objectives?)\s+(?:included|were|was|are|is)\s+[^.;\n]{0,100}(?-u:\b)(?:overall\s+survival|OS)(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_9_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS(?-u:\b))\s+(?:was|is)\s+a\s+(?:secondary|exploratory|key\s+secondary)\s+(?:end\s*point|outcome)(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_10_HR_GTE_095_RE,
    r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:of\s+|was\s+|=|:|\s|\()\s*(?:[1-9][0-9]*(?:\.[0-9]+)?|0\.9[5-9][0-9]*)(?-u:\b)"
);
define_regex!(
    NEG_SURVIVAL_11_P_GTE_005_RE,
    r"(?i)(?-u:\b)p\s*(?:=|>|>=)\s*(?:0\.(?:0[5-9]|[1-9][0-9]*)|[1-9][0-9]*(?:\.[0-9]+)?)(?-u:\b)"
);

// Helpers for NEG_SURVIVAL_12 (HR ... CI ... [to|-] >=1 not followed by duration unit):
define_regex!(HR_WORD_RE, r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)(?-u:\b)");
define_regex!(CI_WORD_RE, r"(?i)(?-u:\b)CI(?-u:\b)");
define_regex!(TO_OR_HYPHEN_RE, r"(?i)(?:(?-u:\b)to(?-u:\b)|-)");
define_regex!(
    UPPER_BOUND_GE_ONE_PREFIX_RE,
    r"^\s*(?-u:\b)([1-9][0-9]*)(?:\.([0-9]+))?(?-u:\b)"
);
define_regex!(
    DURATION_UNIT_AFTER_RE,
    r"(?i)^\s*(?:months?|weeks?|years?|days?)"
);

// --- Unit splitting and per-os / lowercase-os normalization ---
define_regex!(
    REGISTERED_PRIMARY_OUTCOMES_LINE_RE,
    r"(?i)^\s*Registered\s+primary\s+outcomes\s*:"
);
define_regex!(CT_GOV_OUTCOME_LINE_RE, r"^\s*(?:[A-Z_]+\s+)?Outcome:\s*");
define_regex!(PER_OS_RE, r"(?i)(?-u:\b)per\s+os(?-u:\b)");
define_regex!(NON_UPPER_OS_RE, r"(?-u:\b)(?:os|Os|oS)(?-u:\b)");

// --- Positive OS survival benefit patterns ---
define_regex!(
    SURVIVAL_TOPIC_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|median\s+survival|OS|death|mortality)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_VERB_BEFORE_RE,
    r"(?i)(?-u:\b)(?:improved|improves|prolonged|prolongs|extended|extends|increased|increases|lengthened|lengthens|longer|superior)\s+(?:median\s+)?(?:overall\s+survival|OS)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_VERB_AFTER_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS(?-u:\b))\s+(?:was\s+|were\s+)?(?:statistically\s+)?(?:significantly\s+)?(?:longer|improved|prolonged|extended|higher|increased|favored|superior)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_MEDIAN_VS_RE,
    r"(?i)(?-u:\b)median\s+(?:overall\s+survival|OS)(?-u:\b)[^;\n]{0,90}?(?-u:\b)([0-9]+(?:\.[0-9]+)?)\s*(?:months?|years?)?\s*(?:vs\.?|versus|compared\s+(?:with|to))\s*([0-9]+(?:\.[0-9]+)?)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_MEDIAN_FROM_TO_RE,
    r"(?i)(?-u:\b)median\s+(?:overall\s+survival|OS)(?-u:\b)[^;\n]{0,60}?(?-u:\b)from\s+([0-9]+(?:\.[0-9]+)?)\s*(?:months?|years?)?\s+to\s+([0-9]+(?:\.[0-9]+)?)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_HR_AFTER_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS(?-u:\b)|risk\s+of\s+death|mortality)(?-u:\b)[^;\n]{0,160}?(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:for\s+death\s*)?(?:of\s+|was\s+|=|:|\s|\()\s*(0\.[0-9]+)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_HR_BEFORE_RE,
    r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)\s+(?:for\s+)?(?:death|overall\s+survival|OS(?-u:\b)|mortality)(?-u:\b)[^;\n]{0,40}?(?-u:\b)(0\.[0-9]+)(?-u:\b)"
);
define_regex!(
    POS_SURVIVAL_CT_OUTCOME_RE,
    r"(?i)(?-u:\b)Outcome:\s*[^\n]*?(?-u:\b)(?:overall\s+survival|OS)(?-u:\b)[^\n]*?(?-u:\b)Results:\s*[^:\n]+:\s*([0-9]+(?:\.[0-9]+)?)\s*(?:months?|years?)\s+vs\s+[^:\n]+:\s*([0-9]+(?:\.[0-9]+)?)\s*(?:months?|years?)"
);
define_regex!(
    POS_SURVIVAL_PCT_RATE_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|OS)(?-u:\b)[^;\n]{0,60}?(?-u:\b)([0-9]+(?:\.[0-9]+)?)\s*%\s*(?:vs\.?|versus|compared\s+(?:with|to))\s*([0-9]+(?:\.[0-9]+)?)\s*%"
);

// --- Evidence stage & clinical magnitude regexes ---
define_regex!(
    REGULATORY_APPROVAL_RE,
    r"(?i)(?-u:\b)(?:(?:FDA|U\.S\.\s+FDA|MHRA|EMA|European\s+Commission|CHMP|Health\s+Canada|NICE)(?-u:\b)[^.]{0,90}(?-u:\b)(?:approv(?:es|ed|al)|grant(?:s|ed)\s+(?:accelerated|traditional|regular)\s+approval|authori[sz](?:es|ed|ation)|recommend(?:s|ed)\s+(?:for\s+use|routine\s+commissioning|marketing))|(?:accelerated|traditional|regular)\s+approval(?-u:\b)|marketing\s+authori[sz]ation(?-u:\b))"
);
define_regex!(
    SHORTAGE_OR_SAFETY_RE,
    r"(?i)(?-u:\b)(?:drug\s+shortage|shortage\s+(?:alert|update|notice)|discontinuation\s+of\s+supply|safety\s+(?:communication|alert|update|notice|announcement)|boxed\s+warning|black\s+box\s+warning)(?-u:\b)"
);
define_regex!(
    GUIDELINE_SOURCE_RE,
    r"(?i)(?-u:\b)(?:clinical\s+practice\s+(?:guideline|statements?)|(?:ASCO|ESMO|NCCN|NICE|ASTRO|SGO|ASH|MASCC(?:\s*/\s*ISOO)?|ONS|SIO|Multinational\s+Association\s+of\s+Supportive\s+Care\s+in\s+Cancer)\s+(?:clinical\s+)?(?:practice\s+)?(?:guideline|recommendation|consensus\s+statements?|statements?)|consensus\s+(?:guideline|recommendation|statements?)|technology\s+appraisal\s+guidance|systematic\s+review\s+and\s+meta-analysis)(?-u:\b)"
);
define_regex!(
    PHASE_3_RE,
    r"(?i)(?-u:\b)(?:phase\s*(?:III|3)(?-u:\b)|PHASE3(?-u:\b)|phase\s*(?:II/III|2/3)(?-u:\b))"
);
define_regex!(
    PHASE_2_RE,
    r"(?i)(?-u:\b)(?:phase\s*(?:II|2|I/II|1/2|Ib/II|1b/2)(?-u:\b)|PHASE2(?-u:\b))"
);
define_regex!(
    PHASE_1_RE,
    r"(?i)(?-u:\b)(?:phase\s*(?:I|1|Ia|1a|Ib|1b)(?-u:\b)|PHASE1(?-u:\b)|first-in-human|dose[-\s]escalation|dose[-\s]finding|maximum\s+tolerated\s+dose)(?-u:\b)"
);
define_regex!(
    OBSERVATIONAL_STUDY_RE,
    r"(?i)(?-u:\b)(?:retrospective\s+(?:study|cohort|analysis|review)|observational\s+(?:study|cohort)|case[-\s]control\s+study|real[-\s]world\s+(?:cohort|study|analysis|database)|SEER\s+(?:database|analysis)|NCDB|claims\s+database)(?-u:\b)"
);
define_regex!(
    SUPPORTIVE_CARE_RE,
    r"(?i)(?-u:\b)(?:supportive\s+care|palliative\s+care|quality\s+of\s+life|symptom\s+burden|antiemetic|chemotherapy[-\s]induced\s+(?:nausea|vomiting|peripheral\s+neuropathy)|peripheral\s+neuropathy|febrile\s+neutropenia|mucositis|lymphedema|cancer[-\s]related\s+fatigue|cardiotoxicity|pain\s+management|fertility\s+preservation|psychological\s+distress)(?-u:\b)"
);
define_regex!(
    RANDOMIZED_RE,
    r"(?i)(?-u:\b)(?:randomi[sz]ed|double[-\s]blind|placebo[-\s]controlled|versus\s+(?:standard|chemotherapy|placebo|control|observation)|compared\s+with\s+(?:standard|chemotherapy|placebo|control))(?-u:\b)"
);
define_regex!(
    CLINICAL_EFFICACY_ENDPOINT_RE,
    r"(?i)(?-u:\b)(?:overall\s+survival|progression[-\s]free\s+survival|disease[-\s]free\s+survival|event[-\s]free\s+survival|recurrence[-\s]free\s+survival|relapse[-\s]free\s+survival|objective\s+response\s+rate|overall\s+response\s+rate|complete\s+response|pathologic(?:al)?\s+complete\s+response|quality\s+of\s+life|antiemetic\s+response|symptom\s+(?:score|relief|control))(?-u:\b)"
);
define_regex!(
    SURROGATE_ONLY_RE,
    r"(?i)(?-u:\b)(?:progression[-\s]free\s+survival|r?PFS|objective\s+response\s+rate|overall\s+response\s+rate|ORR|pathologic\s+complete\s+response|pCR|disease\s+control\s+rate)(?-u:\b)"
);
define_regex!(
    NEGATIVE_PRIMARY_ENDPOINT_RE,
    r"(?i)(?-u:\b)(?:did\s+not\s+meet\s+(?:the\s+|its\s+)?primary\s+(?:end\s*point|outcome)|failed\s+to\s+meet\s+(?:the\s+|its\s+)?primary\s+(?:end\s*point|outcome)|no\s+statistically\s+significant\s+(?:improvement|difference|benefit)\s+in\s+(?:overall\s+survival|progression[-\s]free\s+survival|disease[-\s]free\s+survival|event[-\s]free\s+survival)|did\s+not\s+significantly\s+(?:improve|prolong|extend)\s+(?:overall\s+survival|progression[-\s]free\s+survival)|negative\s+phase\s*(?:III|3|II|2)\s+(?:trial|study))(?-u:\b)"
);
define_regex!(
    NON_INFERIORITY_CONFIRMED_RE,
    r"(?i)(?-u:\b)(?:non[-\s]?inferior(?:ity)?\s+(?:was\s+)?(?:demonstrated|confirmed|established|met|achieved)|met\s+(?:its\s+|the\s+)?non[-\s]?inferiority\s+(?:primary\s+)?(?:end\s*point|margin))(?-u:\b)"
);
define_regex!(
    POSITIVE_COPRIMARY_OR_APPROVAL_RE,
    r"(?i)(?-u:\b)(?:coprimary\s+(?:end\s*point|outcome)[^.]{0,60}(?-u:\b)met(?-u:\b)|met\s+(?:its\s+)?other\s+primary\s+end\s*point|FDA\s+approv(?:es|ed)|traditional\s+approval)(?-u:\b)"
);
define_regex!(
    MULTI_DRUG_ROUNDUP_TITLE_RE,
    r"(?i)(?-u:\b)(?:multiple\s+(?:cancer\s+)?(?:therapies|drugs|agents|approvals)|approval\s+notifications|roundup|summary\s+of\s+(?:oncology|FDA|EMA|CHMP)\s+approvals)(?-u:\b)"
);
define_regex!(
    PATIENT_PRESENCE_RE,
    r"(?i)(?-u:\b)(?:[0-9][0-9,]*\s+)?(?:patients|participants|adults|people|women|men|children|survivors|caregivers)(?-u:\b)"
);
define_regex!(
    DISEASE_SPECIFIER_RE,
    r"(?i)(?-u:\b)(?:stage\s+(?:I|II|III|IV|1|2|3|4)|metastatic|advanced|unresectable|resected|early[-\s]stage|locally\s+advanced|relapsed|refractory|adjuvant|neoadjuvant|first[-\s]line|second[-\s]line)(?-u:\b)"
);
define_regex!(
    SAFETY_OR_DOSING_RE,
    r"(?i)(?-u:\b)(?:adverse\s+(?:events?|reactions?)|side\s+effects?|grade\s+[34]|dose\s+(?:reduction|modification|daily)|toxicity|toxicities|tolerability|tablet|oral(?:ly)?|infusion|intravenous|subcutaneous)(?-u:\b)"
);
define_regex!(
    PK_OR_BIOMARKER_ONLY_RE,
    r"(?i)(?-u:\b)(?:pharmacokinetic|pharmacodynamics?|dose[-\s]limiting\s+toxicit|biomarker[-\s]only|ctDNA\s+kinetics|maximum\s+tolerated\s+dose)(?-u:\b)"
);
define_regex!(
    SYSTEMATIC_OR_META_RE,
    r"(?i)(?-u:\b)meta-analysis(?-u:\b)|(?-u:\b)systematic\s+review(?-u:\b)"
);

// --- Numeric extractors for deterministic magnitude ---
define_regex!(
    COHORT_SIZE_RE,
    r"(?i)(?-u:\b)Enrollment:\s*([0-9]{1,6})\s+participants(?-u:\b)|(?-u:\b)([0-9]{1,6})\s+(?:adult\s+|pediatric\s+)?(?:patients|participants|adults|subjects|women|men)(?-u:\b)|(?-u:\b)[nN]\s*=\s*([0-9]{1,6})(?-u:\b)"
);
define_regex!(
    MEDIAN_GAP_DIRECT_RE,
    r"(?i)([0-9]+(?:\.[0-9]+)?)\s*(?:months?)?\s*(?:vs\.?|versus|compared\s+with)\s*([0-9]+(?:\.[0-9]+)?)\s*months?(?-u:\b)"
);
define_regex!(
    MEDIAN_GAP_COLON_RE,
    r"(?i):\s*([0-9]+(?:\.[0-9]+)?)\s+months?\s+vs\s+[^:\n]{1,60}:\s*([0-9]+(?:\.[0-9]+)?)\s+months?(?-u:\b)"
);
define_regex!(PCT_VALUE_RE, r"([0-9]{1,3}(?:\.[0-9]+)?)\s*%");
define_regex!(
    PCT_PAIR_RE,
    r"(?i)([0-9]{1,3}(?:\.[0-9]+)?)\s*%?\s*(?:vs\.?|versus|compared\s+with)\s*([0-9]{1,3}(?:\.[0-9]+)?)\s*%"
);
define_regex!(
    BEST_HR_RE,
    r"(?i)(?-u:\b)(?:HR|hazard\s+ratio)\s*(?:of\s+|was\s+|=|:|\s|\()\s*([0-9](?:\.[0-9]+)?)(?-u:\b)"
);

// --- Readability helpers ---
define_regex!(READABILITY_SENTENCE_SPLIT_RE, r"[.!?]+(?:\s+|$)");
define_regex!(
    ACRONYM_CANDIDATE_RE,
    r"(?-u:\b)([A-Z][A-Z0-9-]{2,6})(?-u:\b)"
);
define_regex!(NCT_ACRONYM_RE, r"(?i)^NCT[0-9]+$");
define_regex!(ROMAN_ONLY_RE, r"^[IVX]+$");
define_regex!(HR_EXPLAINED_RE, r"(?i)hazard\s+ratio|risk");
define_regex!(
    UNTRANSLATED_JARGON_RE,
    r"(?i)(?-u:\b)(?:pharmacokinetic|myelosuppression|pancytopenia|thrombocytopenia|paresthesia|hyperbilirubinemia|statistically\s+significant\s+hazard\s+ratio)(?-u:\b)"
);

#[cfg(test)]
pub(crate) fn all_editorial_scorer_regexes() -> [&'static CompiledRegex; 48] {
    [
        &EXPLICIT_PAYWALL_PHRASE_RE,
        &NEG_SURVIVAL_1_RE,
        &NEG_SURVIVAL_2_RE,
        &NEG_SURVIVAL_3_RE,
        &NEG_SURVIVAL_4_RE,
        &NEG_SURVIVAL_5_RE,
        &NEG_SURVIVAL_6_RE,
        &NEG_SURVIVAL_7_RE,
        &NEG_SURVIVAL_8_RE,
        &NEG_SURVIVAL_9_RE,
        &NEG_SURVIVAL_10_HR_GTE_095_RE,
        &NEG_SURVIVAL_11_P_GTE_005_RE,
        &HR_WORD_RE,
        &CI_WORD_RE,
        &TO_OR_HYPHEN_RE,
        &UPPER_BOUND_GE_ONE_PREFIX_RE,
        &DURATION_UNIT_AFTER_RE,
        &REGISTERED_PRIMARY_OUTCOMES_LINE_RE,
        &CT_GOV_OUTCOME_LINE_RE,
        &PER_OS_RE,
        &NON_UPPER_OS_RE,
        &SURVIVAL_TOPIC_RE,
        &POS_SURVIVAL_VERB_BEFORE_RE,
        &POS_SURVIVAL_VERB_AFTER_RE,
        &POS_SURVIVAL_MEDIAN_VS_RE,
        &POS_SURVIVAL_MEDIAN_FROM_TO_RE,
        &POS_SURVIVAL_HR_AFTER_RE,
        &POS_SURVIVAL_HR_BEFORE_RE,
        &POS_SURVIVAL_CT_OUTCOME_RE,
        &POS_SURVIVAL_PCT_RATE_RE,
        &REGULATORY_APPROVAL_RE,
        &SHORTAGE_OR_SAFETY_RE,
        &GUIDELINE_SOURCE_RE,
        &PHASE_3_RE,
        &PHASE_2_RE,
        &PHASE_1_RE,
        &OBSERVATIONAL_STUDY_RE,
        &SUPPORTIVE_CARE_RE,
        &RANDOMIZED_RE,
        &CLINICAL_EFFICACY_ENDPOINT_RE,
        &SURROGATE_ONLY_RE,
        &NEGATIVE_PRIMARY_ENDPOINT_RE,
        &NON_INFERIORITY_CONFIRMED_RE,
        &POSITIVE_COPRIMARY_OR_APPROVAL_RE,
        &MULTI_DRUG_ROUNDUP_TITLE_RE,
        &PATIENT_PRESENCE_RE,
        &DISEASE_SPECIFIER_RE,
        &SAFETY_OR_DOSING_RE,
    ]
}

#[cfg(test)]
pub(crate) fn all_editorial_scorer_extra_regexes() -> [&'static CompiledRegex; 15] {
    [
        &PK_OR_BIOMARKER_ONLY_RE,
        &SYSTEMATIC_OR_META_RE,
        &COHORT_SIZE_RE,
        &MEDIAN_GAP_DIRECT_RE,
        &MEDIAN_GAP_COLON_RE,
        &PCT_VALUE_RE,
        &PCT_PAIR_RE,
        &BEST_HR_RE,
        &READABILITY_SENTENCE_SPLIT_RE,
        &ACRONYM_CANDIDATE_RE,
        &NCT_ACRONYM_RE,
        &ROMAN_ONLY_RE,
        &HR_EXPLAINED_RE,
        &UNTRANSLATED_JARGON_RE,
        &EXPLICIT_PAYWALL_PHRASE_RE,
    ]
}

#[inline]
const fn is_js_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn clamp_score(value: i32) -> u8 {
    if value <= 0 {
        0
    } else if value >= 25 {
        25
    } else {
        value as u8
    }
}

/// Computes the sum of the 4 dimension subscores (`0..=100`), matching `computeCompositeScore`.
#[must_use]
pub const fn compute_composite_score(
    evidence_stage_score: u8,
    human_relevance_score: u8,
    readability_score: u8,
    constructive_hope_score: u8,
) -> u8 {
    evidence_stage_score
        .saturating_add(human_relevance_score)
        .saturating_add(readability_score)
        .saturating_add(constructive_hope_score)
}

/// Splits clinical source text into sentence/clause survival evaluation units, matching
/// `splitClinicalSurvivalUnits` (`_shared/editorial_scorer.ts` lines 103-122):
/// - Skips `Registered primary outcomes:` metadata headers so registered endpoints are never
///   mistaken for reported positive survival benefits.
/// - Preserves structured ClinicalTrials.gov `Outcome: ... Results: ...` lines intact.
/// - Splits prose lines on `.` (not preceded by `\d` or `\bvs`, followed by whitespace or EOL)
///   and on `;` not inside parentheses `(...)`.
#[must_use]
pub fn split_clinical_survival_units(text: &str) -> Vec<String> {
    let mut units = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if re_is_match(&REGISTERED_PRIMARY_OUTCOMES_LINE_RE, line) {
            continue;
        }
        if re_is_match(&CT_GOV_OUTCOME_LINE_RE, line) {
            units.push(line.to_owned());
            continue;
        }

        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut seg_start = 0_usize;
        let mut idx = 0_usize;

        while idx < len {
            let b = bytes[idx];
            let mut should_split = false;

            if b == b'.' {
                let preceded_by_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
                let preceded_by_vs = idx >= 2
                    && bytes.get(idx - 2..idx) == Some(b"vs")
                    && (idx == 2 || !is_js_word_byte(bytes[idx - 3]));
                let followed_by_ws_or_end = if idx + 1 >= len {
                    true
                } else {
                    line.get(idx + 1..)
                        .and_then(|rest| rest.chars().next())
                        .is_some_and(char::is_whitespace)
                };

                if !preceded_by_digit && !preceded_by_vs && followed_by_ws_or_end {
                    should_split = true;
                }
            } else if b == b';' {
                // Equivalent to `;(?![^()]*\))`: split unless the first '(' or ')' after `;` is ')'.
                let mut first_paren: Option<u8> = None;
                for &after_b in bytes.get(idx + 1..).unwrap_or(&[]) {
                    if after_b == b'(' || after_b == b')' {
                        first_paren = Some(after_b);
                        break;
                    }
                }
                if first_paren != Some(b')') {
                    should_split = true;
                }
            }

            if should_split {
                if let Some(part) = line.get(seg_start..idx) {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        units.push(trimmed.to_owned());
                    }
                }
                seg_start = idx + 1;
            }

            idx += 1;
        }

        if let Some(tail) = line.get(seg_start..) {
            let trimmed = tail.trim();
            if !trimmed.is_empty() {
                units.push(trimmed.to_owned());
            }
        }
    }
    units
}

fn normalize_survival_unit(raw_unit: &str) -> String {
    let without_per_os = re_replace_all(&PER_OS_RE, raw_unit, "by mouth");
    re_replace_all(&NON_UPPER_OS_RE, &without_per_os, "").into_owned()
}

/// Exact translation of line 73 in `editorial_scorer.ts`:
/// `/\b(?:HR|hazard\s+ratio)\b[^.;\n]{0,40}?\bCI\b[^);\n]{0,30}?(?:\bto\b|-)\s*\b[1-9]\d*(?:\.\d+)?\b(?!(?:\s*(?:months?|weeks?|years?|days?)))/i`
fn has_hr_ci_upper_bound_crossing_one(unit: &str) -> bool {
    for hr_m in re_find_all(&HR_WORD_RE, unit) {
        let after_hr = unit.get(hr_m.end()..).unwrap_or("");
        let hr_stop = after_hr.find(['.', ';', '\n']).unwrap_or(after_hr.len());
        let hr_window = after_hr.get(..hr_stop).unwrap_or("");

        for ci_m in re_find_all(&CI_WORD_RE, hr_window) {
            let chars_before_ci = hr_window
                .get(..ci_m.start())
                .map_or(0, |s| s.chars().count());
            if chars_before_ci > 40 {
                break;
            }

            let ci_abs_end = hr_m.end() + ci_m.end();
            let after_ci = unit.get(ci_abs_end..).unwrap_or("");
            let ci_stop = after_ci.find([')', ';', '\n']).unwrap_or(after_ci.len());
            let ci_window = after_ci.get(..ci_stop).unwrap_or("");

            for sep_m in re_find_all(&TO_OR_HYPHEN_RE, ci_window) {
                let chars_before_sep = ci_window
                    .get(..sep_m.start())
                    .map_or(0, |s| s.chars().count());
                if chars_before_sep > 30 {
                    break;
                }

                let sep_abs_end = ci_abs_end + sep_m.end();
                let after_sep = unit.get(sep_abs_end..).unwrap_or("");
                if let Some(num_caps) = re_captures_first(&UPPER_BOUND_GE_ONE_PREFIX_RE, after_sep)
                    && let Some(full_num) = num_caps.get(0)
                {
                    // If a fractional part `.digits` is present, JS `\b[1-9]\d*(?:\.\d+)?\b` either
                    // matches the full decimal (when not followed by duration unit) or backtracks
                    // to the integer before `.` (whose suffix starts with `.`, never matching duration).
                    if num_caps.get(2).is_some() {
                        return true;
                    }
                    let suffix = after_sep.get(full_num.end()..).unwrap_or("");
                    if !re_is_match(&DURATION_UNIT_AFTER_RE, suffix) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn is_negated_or_immature_survival_unit(unit: &str) -> bool {
    let basic_patterns: [&CompiledRegex; 11] = [
        &NEG_SURVIVAL_1_RE,
        &NEG_SURVIVAL_2_RE,
        &NEG_SURVIVAL_3_RE,
        &NEG_SURVIVAL_4_RE,
        &NEG_SURVIVAL_5_RE,
        &NEG_SURVIVAL_6_RE,
        &NEG_SURVIVAL_7_RE,
        &NEG_SURVIVAL_8_RE,
        &NEG_SURVIVAL_9_RE,
        &NEG_SURVIVAL_10_HR_GTE_095_RE,
        &NEG_SURVIVAL_11_P_GTE_005_RE,
    ];
    basic_patterns.iter().any(|re| re_is_match(re, unit))
        || has_hr_ci_upper_bound_crossing_one(unit)
}

/// Evaluates whether `primary_clinical_text` documents a positive, statistically mature overall
/// survival (`OS`) benefit in the same clinical sentence/unit (`0273c97+` Pass 6 tightening).
///
/// Rejects Latin `"per os"` (oral dosing), lowercase `"os"`, `"Registered primary outcomes:"`
/// headers, secondary-endpoint listings, immature/not-reached/ongoing OS follow-up, `HR >= 0.95`,
/// `p >= 0.05`, and negated OS sentences so marginal surrogate-only trials cannot bypass the
/// ESMO-MCBS `constructive_hope_score <= 14` ceiling.
#[must_use]
pub fn has_verified_survival_benefit(primary_clinical_text: &str) -> bool {
    for raw_unit in split_clinical_survival_units(primary_clinical_text) {
        let unit = normalize_survival_unit(&raw_unit);
        if !re_is_match(&SURVIVAL_TOPIC_RE, &unit) {
            continue;
        }
        if is_negated_or_immature_survival_unit(&unit) {
            continue;
        }

        if re_is_match(&POS_SURVIVAL_VERB_BEFORE_RE, &unit)
            || re_is_match(&POS_SURVIVAL_VERB_AFTER_RE, &unit)
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_MEDIAN_VS_RE, &unit)
            && let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
            && let (Ok(first), Ok(second)) =
                (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
            && first.is_finite()
            && second.is_finite()
            && first > second
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_MEDIAN_FROM_TO_RE, &unit)
            && let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
            && let (Ok(from_val), Ok(to_val)) =
                (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
            && from_val.is_finite()
            && to_val.is_finite()
            && to_val > from_val
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_HR_AFTER_RE, &unit)
            && let Some(m1) = caps.get(1)
            && let Ok(hr) = m1.as_str().parse::<f64>()
            && hr.is_finite()
            && hr > 0.0
            && hr < 0.95
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_HR_BEFORE_RE, &unit)
            && let Some(m1) = caps.get(1)
            && let Ok(hr) = m1.as_str().parse::<f64>()
            && hr.is_finite()
            && hr > 0.0
            && hr < 0.95
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_CT_OUTCOME_RE, &unit)
            && let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
            && let (Ok(first), Ok(second)) =
                (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
            && first.is_finite()
            && second.is_finite()
            && first > second
        {
            return true;
        }

        if let Some(caps) = re_captures_first(&POS_SURVIVAL_PCT_RATE_RE, &unit)
            && let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
            && let (Ok(first), Ok(second)) =
                (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
            && first.is_finite()
            && second.is_finite()
            && first > second
        {
            return true;
        }
    }

    false
}

fn extract_largest_cohort_size(text: &str) -> u32 {
    let mut max_n = 0_u32;
    for caps in re_captures_all(&COHORT_SIZE_RE, text) {
        let raw = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map_or("", |m| m.as_str());
        let cleaned = raw.replace(',', "");
        if let Ok(parsed) = cleaned.parse::<u32>()
            && parsed > max_n
            && parsed < 500_000
        {
            max_n = parsed;
        }
    }
    max_n
}

fn extract_max_median_duration_gap_months(text: &str) -> (bool, f64) {
    let mut has_pair = false;
    let mut max_gap = 0.0_f64;

    for re in [&MEDIAN_GAP_DIRECT_RE, &MEDIAN_GAP_COLON_RE] {
        for caps in re_captures_all(re, text) {
            if let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
                && let (Ok(a), Ok(b)) = (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
                && a.is_finite()
                && b.is_finite()
                && a < 200.0
                && b < 200.0
            {
                has_pair = true;
                let gap = (a - b).abs();
                if gap > max_gap {
                    max_gap = gap;
                }
            }
        }
    }

    (has_pair, max_gap)
}

fn extract_max_percentage_or_gain(text: &str) -> (f64, f64) {
    let mut max_pct = 0.0_f64;
    let mut max_gain_pts = 0.0_f64;

    for caps in re_captures_all(&PCT_VALUE_RE, text) {
        if let Some(m1) = caps.get(1)
            && let Ok(v) = m1.as_str().parse::<f64>()
            && v.is_finite()
            && (v - 95.0).abs() > f64::EPSILON
            && v <= 100.0
            && v > max_pct
        {
            max_pct = v;
        }
    }

    for caps in re_captures_all(&PCT_PAIR_RE, text) {
        if let (Some(m1), Some(m2)) = (caps.get(1), caps.get(2))
            && let (Ok(a), Ok(b)) = (m1.as_str().parse::<f64>(), m2.as_str().parse::<f64>())
            && a.is_finite()
            && b.is_finite()
            && a <= 100.0
            && b <= 100.0
        {
            let gain = (a - b).abs();
            if gain > max_gain_pts {
                max_gain_pts = gain;
            }
        }
    }

    (max_pct, max_gain_pts)
}

fn extract_best_hazard_ratio(text: &str) -> Option<f64> {
    let mut best: Option<f64> = None;
    for caps in re_captures_all(&BEST_HR_RE, text) {
        if let Some(m1) = caps.get(1)
            && let Ok(v) = m1.as_str().parse::<f64>()
            && v.is_finite()
            && v > 0.05
            && v < 3.0
        {
            match best {
                None => best = Some(v),
                Some(cur) if v < cur => best = Some(v),
                Some(_) => {}
            }
        }
    }
    best
}

#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_excessive_bools)]
struct StageFlags {
    is_regulatory_approval: bool,
    is_shortage_or_safety: bool,
    is_guideline: bool,
    is_phase3: bool,
    is_phase2: bool,
    is_supportive: bool,
    is_randomized: bool,
}

fn resolve_verified_evidence_stage(
    source_text: &str,
    external_url: &str,
    model_output: &ScienceEditorOutput,
    hint: Option<EvidenceStage>,
) -> (EvidenceStage, StageFlags) {
    let lower_url = external_url.to_ascii_lowercase();
    let is_regulatory_url = lower_url
        .contains("fda.gov/drugs/resources-information-approved-drugs")
        || lower_url.contains("fda.gov/drugs/news-events-human-drugs/fda-approves")
        || lower_url.contains("gov.uk/government/news")
        || lower_url.contains("ema.europa.eu/en/medicines/human/epar");
    let is_shortage_url = lower_url.contains("accessdata.fda.gov/scripts/drugshortages");

    let is_shortage_or_safety = is_shortage_url || re_is_match(&SHORTAGE_OR_SAFETY_RE, source_text);
    let is_regulatory_approval = !is_shortage_or_safety
        && (is_regulatory_url || re_is_match(&REGULATORY_APPROVAL_RE, source_text));
    let is_guideline = re_is_match(&GUIDELINE_SOURCE_RE, source_text);
    let is_phase3 = re_is_match(&PHASE_3_RE, source_text);
    let is_phase2 = re_is_match(&PHASE_2_RE, source_text);
    let is_phase1 = re_is_match(&PHASE_1_RE, source_text) && !is_phase2 && !is_phase3;
    let is_observational = !is_regulatory_approval
        && !is_phase3
        && !is_phase2
        && re_is_match(&OBSERVATIONAL_STUDY_RE, source_text);
    let is_supportive =
        model_output.is_supportive_care || re_is_match(&SUPPORTIVE_CARE_RE, source_text);
    let is_randomized = re_is_match(&RANDOMIZED_RE, source_text);

    let mut stage = model_output.evidence_stage;

    if stage == EvidenceStage::FdaApproval && !is_regulatory_approval && !is_shortage_or_safety {
        if is_guideline || is_supportive {
            stage = EvidenceStage::SupportiveCareGuideline;
        } else if is_phase3 {
            stage = EvidenceStage::Phase3Trial;
        } else if is_phase2 {
            stage = EvidenceStage::Phase2Trial;
        } else if is_phase1 {
            stage = EvidenceStage::Phase1Trial;
        } else {
            stage = EvidenceStage::RealWorldOutcomes;
        }
    } else if stage == EvidenceStage::Phase3Trial && !is_phase3 && !is_regulatory_approval {
        if is_phase2 {
            stage = EvidenceStage::Phase2Trial;
        } else if is_guideline {
            stage = EvidenceStage::SupportiveCareGuideline;
        } else if is_phase1 {
            stage = EvidenceStage::Phase1Trial;
        } else if is_supportive && is_randomized {
            // Unphased randomized supportive-care / survivorship trials (behavioral, eHealth,
            // exercise, nutrition) are routinely published without a Phase label. Route them to
            // the supportive-care tier, whose scorer already rewards `flags.is_randomized`,
            // instead of mislabelling them as observational real-world outcomes.
            stage = EvidenceStage::SupportiveCareGuideline;
        } else {
            stage = EvidenceStage::RealWorldOutcomes;
        }
    } else if stage == EvidenceStage::Phase2Trial
        && !is_phase2
        && !is_phase3
        && !is_regulatory_approval
    {
        if is_phase1 {
            stage = EvidenceStage::Phase1Trial;
        } else if is_supportive && is_randomized {
            stage = EvidenceStage::SupportiveCareGuideline;
        } else if is_observational {
            stage = EvidenceStage::RealWorldOutcomes;
        }
    } else if stage == EvidenceStage::SupportiveCareGuideline
        && is_phase1
        && !is_phase2
        && !is_phase3
        && !is_randomized
        && !is_guideline
        && !is_shortage_or_safety
    {
        stage = EvidenceStage::Phase1Trial;
    }

    if let Some(hint_stage) = hint
        && hint_stage != stage
    {
        if hint_stage == EvidenceStage::FdaApproval
            && (is_regulatory_approval || is_shortage_or_safety)
        {
            stage = EvidenceStage::FdaApproval;
        } else if hint_stage == EvidenceStage::SupportiveCareGuideline
            && (is_guideline || is_supportive || is_shortage_or_safety)
        {
            stage = EvidenceStage::SupportiveCareGuideline;
        }
    }

    (
        stage,
        StageFlags {
            is_regulatory_approval,
            is_shortage_or_safety,
            is_guideline,
            is_phase3,
            is_phase2,
            is_supportive,
            is_randomized,
        },
    )
}

fn is_acronym_explained_in_text(tok: &str, combined: &str, lower_combined: &str) -> bool {
    let lower_tok = tok.to_ascii_lowercase();
    let parenthesized = format!("({lower_tok})");
    if lower_combined.contains(&parenthesized) {
        return true;
    }

    // Equivalent to `new RegExp(escaped + "\\s*\\(", "i").test(combined)`:
    // `to_ascii_lowercase` preserves exact UTF-8 byte offsets in `combined`.
    let mut search_from = 0_usize;
    while let Some(rel_pos) = lower_combined
        .get(search_from..)
        .and_then(|s| s.find(&lower_tok))
    {
        let abs_end = search_from + rel_pos + lower_tok.len();
        if combined
            .get(abs_end..)
            .is_some_and(|rest| rest.trim_start().starts_with('('))
        {
            return true;
        }
        search_from = abs_end;
    }
    false
}

fn count_unexplained_draft_acronyms(draft_text: &str, headline_text: &str) -> usize {
    let mut count = 0_usize;
    let mut seen = BTreeSet::new();
    let combined = format!("{headline_text} {draft_text}");
    let lower_combined = combined.to_ascii_lowercase();
    let hr_explained_by_context = re_is_match(&HR_EXPLAINED_RE, &combined);

    for caps in re_captures_all(&ACRONYM_CANDIDATE_RE, &combined) {
        let Some(m1) = caps.get(1) else {
            continue;
        };
        let tok = m1.as_str();
        if WELL_KNOWN_ACRONYMS.contains(&tok)
            || re_is_match(&NCT_ACRONYM_RE, tok)
            || re_is_match(&ROMAN_ONLY_RE, tok)
        {
            continue;
        }
        if tok == "HR" && hr_explained_by_context {
            continue;
        }

        if !seen.contains(tok) && !is_acronym_explained_in_text(tok, &combined, &lower_combined) {
            seen.insert(tok.to_owned());
            count += 1;
        }
    }

    count
}

fn count_readability_sentences(patient_body: &str) -> usize {
    let mut count = 0_usize;
    let mut start = 0_usize;
    for m in re_find_all(&READABILITY_SENTENCE_SPLIT_RE, patient_body) {
        if let Some(seg) = patient_body.get(start..m.start())
            && !seg.trim().is_empty()
        {
            count += 1;
        }
        start = m.end();
    }
    if let Some(tail) = patient_body.get(start..)
        && !tail.trim().is_empty()
    {
        count += 1;
    }
    count
}

/// Formats the `[Deterministic audit: ...]` rationale suffix when deterministic verification
/// downgraded `evidence_stage`, clamped `model_self_scores`, or added `deterministic:*` hard-fails
/// (`vet-candidates/index.ts` `formatDeterministicAuditNote`, lines 1623-1676).
#[must_use]
pub fn format_deterministic_audit_note(
    model_output: &ScienceEditorOutput,
    verified_stage: EvidenceStage,
    final_scores: EditorialSubscores,
    model_self_scores: EditorialSubscores,
    warnings: &[String],
    hard_fail_reasons: &[String],
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();

    if verified_stage != model_output.evidence_stage {
        parts.push(format!(
            "stage {} -> {}",
            model_output.evidence_stage.as_str(),
            verified_stage.as_str()
        ));
    }

    if final_scores.composite_score < model_self_scores.composite_score {
        let mut sub_clamps: Vec<String> = Vec::new();
        if final_scores.evidence_stage_score < model_self_scores.evidence_stage_score {
            sub_clamps.push(format!(
                "evidence {} -> {}",
                model_self_scores.evidence_stage_score, final_scores.evidence_stage_score
            ));
        }
        if final_scores.human_relevance_score < model_self_scores.human_relevance_score {
            sub_clamps.push(format!(
                "relevance {} -> {}",
                model_self_scores.human_relevance_score, final_scores.human_relevance_score
            ));
        }
        if final_scores.readability_score < model_self_scores.readability_score {
            sub_clamps.push(format!(
                "readability {} -> {}",
                model_self_scores.readability_score, final_scores.readability_score
            ));
        }
        if final_scores.constructive_hope_score < model_self_scores.constructive_hope_score {
            let hope_cap_reason = warnings.iter().find(|w| {
                w.as_str() == "marginal_surrogate_magnitude_cap"
                    || w.as_str() == "early_small_cohort_hope_cap"
            });
            let suffix = match hope_cap_reason {
                Some(reason) => format!(": {reason}"),
                None => String::new(),
            };
            sub_clamps.push(format!(
                "hope {} -> {}{suffix}",
                model_self_scores.constructive_hope_score, final_scores.constructive_hope_score
            ));
        }

        if sub_clamps.is_empty() {
            parts.push(format!(
                "scores clamped {} -> {}",
                model_self_scores.composite_score, final_scores.composite_score
            ));
        } else {
            parts.push(format!(
                "scores clamped {} -> {} ({})",
                model_self_scores.composite_score,
                final_scores.composite_score,
                sub_clamps.join(", ")
            ));
        }
    }

    let det_hard_fails: Vec<&str> = hard_fail_reasons
        .iter()
        .map(String::as_str)
        .filter(|r| r.starts_with("deterministic:"))
        .collect();
    if !det_hard_fails.is_empty() {
        parts.push(format!("hard-fail {}", det_hard_fails.join(", ")));
    }

    if parts.is_empty() {
        None
    } else {
        Some(format!("[Deterministic audit: {}]", parts.join("; ")))
    }
}

/// Computes source-grounded editorial subscores (`code_scores`), clamps model self-reported
/// subscores via `min(code_score, model_score)`, verifies `evidence_stage`, enforces
/// deterministic hard-fails and the ESMO-MCBS marginal-surrogate ceiling, evaluates
/// `passes_editorial_gate`, and formats the `[Deterministic audit: ...]` rationale suffix
/// (`_shared/editorial_scorer.ts` at `0273c97+`).
#[must_use]
pub fn evaluate_candidate_deterministically(
    input: &DeterministicEvaluationInput,
) -> EditorialScores {
    let registered_text = input.registered_primary_outcomes.join(" ");
    let raw_source_joined = format!("{}\n{}\n{}", input.title, input.raw_text, registered_text);
    let source_text = raw_source_joined.trim();

    let mut warnings: Vec<String> = Vec::new();
    let mut det_hard_fail_reasons: Vec<String> = Vec::new();

    let pf = prefilter(&PrefilterInput {
        title: &input.title,
        url: &input.external_url,
        text: &input.raw_text,
        require_published_at: Some(false),
        ..PrefilterInput::default()
    });
    for reason in &pf.reasons {
        if PREFILTER_HARD_FAIL_REASONS.contains(&reason.as_str()) {
            det_hard_fail_reasons.push(format!("deterministic:{reason}"));
        }
    }

    if re_is_match(&EXPLICIT_PAYWALL_PHRASE_RE, source_text) {
        det_hard_fail_reasons.push(String::from("deterministic:explicit_paywall_snippet"));
    }

    if re_is_match(&MULTI_DRUG_ROUNDUP_TITLE_RE, &input.title) {
        det_hard_fail_reasons.push(String::from("deterministic:multi_drug_omnibus_roundup"));
    }

    if re_is_match(&NEGATIVE_PRIMARY_ENDPOINT_RE, source_text)
        && !re_is_match(&NON_INFERIORITY_CONFIRMED_RE, source_text)
        && !re_is_match(&POSITIVE_COPRIMARY_OR_APPROVAL_RE, source_text)
    {
        det_hard_fail_reasons.push(String::from(
            "deterministic:negative_primary_endpoint_in_source",
        ));
    }

    let (verified_stage, flags) = resolve_verified_evidence_stage(
        source_text,
        &input.external_url,
        &input.model_output,
        input.evidence_stage_hint,
    );
    if verified_stage != input.model_output.evidence_stage {
        warnings.push(format!(
            "stage_downgraded:{}->{}",
            input.model_output.evidence_stage.as_str(),
            verified_stage.as_str()
        ));
    }

    // Pass 6 (`0273c97`): evaluate survival benefit strictly on `title + raw_text` without
    // `registered_primary_outcomes` so CT.gov registered OS measures never bypass the surrogate cap.
    let raw_primary_clinical = format!("{}\n{}", input.title, input.raw_text);
    let primary_clinical_text = raw_primary_clinical.trim();

    let cohort_size = extract_largest_cohort_size(source_text);
    let (has_median_gap, max_gap_months) = extract_max_median_duration_gap_months(source_text);
    let (max_pct, max_gain_pts) = extract_max_percentage_or_gain(source_text);
    let best_hr = extract_best_hazard_ratio(source_text);
    let has_survival_benefit = has_verified_survival_benefit(primary_clinical_text);
    let has_clinical_efficacy = re_is_match(&CLINICAL_EFFICACY_ENDPOINT_RE, source_text);

    // 1. Deterministic evidence_stage_score (0..=25)
    let mut code_stage_score: i32;
    match verified_stage {
        EvidenceStage::FdaApproval => {
            if flags.is_shortage_or_safety {
                code_stage_score = 20;
                if input.model_output.primary_source_url.contains("fda.gov")
                    || input.model_output.primary_source_url.contains("gov.uk")
                    || input
                        .model_output
                        .primary_source_url
                        .contains("ema.europa.eu")
                {
                    code_stage_score += 2;
                }
            } else {
                code_stage_score = 22;
                if flags.is_phase3 || has_survival_benefit {
                    code_stage_score += 2;
                }
                if cohort_size >= 100 || flags.is_randomized {
                    code_stage_score += 1;
                }
            }
        }
        EvidenceStage::SupportiveCareGuideline => {
            if flags.is_guideline {
                code_stage_score = 20;
                if flags.is_randomized || flags.is_phase3 || cohort_size >= 200 {
                    code_stage_score += 2;
                }
                if has_clinical_efficacy {
                    code_stage_score += 1;
                }
            } else if flags.is_shortage_or_safety {
                code_stage_score = 20;
                if has_clinical_efficacy {
                    code_stage_score += 1;
                }
            } else if flags.is_phase3 || flags.is_randomized {
                code_stage_score = 20;
                if cohort_size >= 100 {
                    code_stage_score += 2;
                }
                if has_clinical_efficacy {
                    code_stage_score += 2;
                }
            } else if flags.is_phase2 || cohort_size >= 60 {
                code_stage_score = 17;
                if has_clinical_efficacy {
                    code_stage_score += 2;
                }
            } else {
                code_stage_score = 13;
            }
        }
        EvidenceStage::Phase3Trial => {
            code_stage_score = 19;
            if flags.is_randomized {
                code_stage_score += 2;
            }
            // Pass 6 (`0273c97`): cohort_size == 0 must NOT earn the >= 200-patient +2 bonus.
            if cohort_size >= 200 {
                code_stage_score += 2;
            }
            if has_survival_benefit || has_clinical_efficacy {
                code_stage_score += 2;
            }
        }
        EvidenceStage::Phase2Trial => {
            if cohort_size > 0 && cohort_size < 25 && !flags.is_randomized {
                code_stage_score = 13;
            } else {
                code_stage_score = 16;
                if flags.is_randomized {
                    code_stage_score += 2;
                }
                if cohort_size >= 80 {
                    code_stage_score += 2;
                }
                if has_clinical_efficacy {
                    code_stage_score += 1;
                }
            }
        }
        EvidenceStage::RealWorldOutcomes => {
            let is_systematic_or_large =
                cohort_size >= 500 || re_is_match(&SYSTEMATIC_OR_META_RE, source_text);
            code_stage_score = if is_systematic_or_large && has_clinical_efficacy {
                16
            } else {
                12
            };
            if is_systematic_or_large && has_survival_benefit {
                code_stage_score += 1;
            }
        }
        EvidenceStage::Phase1Trial => {
            code_stage_score = if cohort_size >= 40 && max_pct >= 30.0 && flags.is_phase2 {
                13
            } else {
                9
            };
        }
    }
    let clamped_code_stage = clamp_score(code_stage_score);

    // 2. Deterministic human_relevance_score (0..=25)
    let mut code_relevance: i32 = 12;
    let has_patient_presence = re_is_match(&PATIENT_PRESENCE_RE, source_text);
    if has_patient_presence
        || flags.is_regulatory_approval
        || flags.is_shortage_or_safety
        || flags.is_guideline
    {
        code_relevance += 3;
    }
    if flags.is_randomized
        || flags.is_regulatory_approval
        || flags.is_shortage_or_safety
        || flags.is_guideline
    {
        code_relevance += 3;
    }
    if has_clinical_efficacy
        || flags.is_supportive
        || flags.is_shortage_or_safety
        || flags.is_regulatory_approval
    {
        code_relevance += 3;
    }
    if re_is_match(&DISEASE_SPECIFIER_RE, source_text) || cohort_size >= 100 {
        code_relevance += 2;
    }
    if re_is_match(&SAFETY_OR_DOSING_RE, source_text) || flags.is_shortage_or_safety {
        code_relevance += 2;
    }
    if re_is_match(&PK_OR_BIOMARKER_ONLY_RE, source_text)
        && !has_survival_benefit
        && !flags.is_regulatory_approval
        && !flags.is_randomized
        && max_pct < 20.0
    {
        code_relevance -= 5;
    }
    if cohort_size > 0
        && cohort_size < 25
        && !flags.is_regulatory_approval
        && !flags.is_shortage_or_safety
        && !flags.is_guideline
    {
        code_relevance -= 4;
    }
    if input.model_output.cancer_tag == CancerTag::OtherAndMultiCancer
        && !flags.is_supportive
        && !flags.is_guideline
        && !flags.is_shortage_or_safety
        && !flags.is_regulatory_approval
        && !has_patient_presence
    {
        code_relevance -= 3;
    }
    let clamped_code_relevance = clamp_score(code_relevance);

    // 3. Deterministic readability_score (0..=25)
    let mut code_readability: i32 = 24;
    let raw_patient_body = format!(
        "{} {}",
        input.model_output.layer1, input.model_output.layer2
    );
    let patient_body = raw_patient_body.trim();
    let sentence_count = count_readability_sentences(patient_body);
    let body_words = count_words(patient_body) as f64;
    let avg_words = if sentence_count > 0 {
        body_words / (sentence_count as f64)
    } else {
        body_words
    };
    if avg_words > 28.0 {
        code_readability -= 5;
    } else if avg_words > 23.0 {
        code_readability -= 3;
    }
    if count_words(&input.model_output.layer1) > 65 || count_words(&input.model_output.layer2) < 10
    {
        code_readability -= 3;
    }

    let unexplained_acronyms =
        count_unexplained_draft_acronyms(patient_body, &input.model_output.headline);
    if unexplained_acronyms >= 4 {
        code_readability -= 8;
        warnings.push(format!(
            "readability:unexplained_acronyms:{unexplained_acronyms}"
        ));
    } else if unexplained_acronyms >= 2 {
        code_readability -= 4;
        warnings.push(format!(
            "readability:unexplained_acronyms:{unexplained_acronyms}"
        ));
    } else if unexplained_acronyms == 1 {
        code_readability -= 1;
    }

    let untranslated_jargon = re_find_all(&UNTRANSLATED_JARGON_RE, patient_body).len();
    if untranslated_jargon >= 2 {
        code_readability -= 4;
    } else if untranslated_jargon == 1 {
        code_readability -= 2;
    }
    let clamped_code_readability = clamp_score(code_readability);

    // 4. Deterministic constructive_hope_score (0..=25)
    let mut code_hope: i32 = 17;
    if flags.is_regulatory_approval
        || flags.is_guideline
        || flags.is_shortage_or_safety
        || flags.is_supportive
        || has_survival_benefit
    {
        code_hope += 3;
    }
    if max_gap_months >= 3.0
        || max_gain_pts >= 10.0
        || best_hr.is_some_and(|hr| hr <= 0.72)
        || (!flags.is_randomized && max_pct >= 40.0)
    {
        code_hope += 2;
    }
    if !input.model_output.study_context.trim().is_empty()
        && count_words(&input.model_output.layer2) >= 15
    {
        code_hope += 2;
    }

    // ESMO-MCBS style marginal surrogate cap (`<= 14`):
    let is_surrogate_only_marginal_gain = !flags.is_regulatory_approval
        && !flags.is_guideline
        && !flags.is_shortage_or_safety
        && !flags.is_supportive
        && !has_survival_benefit
        && re_is_match(&SURROGATE_ONLY_RE, source_text)
        && ((has_median_gap && max_gap_months < 3.0 && best_hr.is_none_or(|hr| hr >= 0.78))
            || (!has_median_gap && !flags.is_randomized && max_pct > 0.0 && max_pct < 20.0));

    if is_surrogate_only_marginal_gain {
        code_hope = code_hope.min(14);
        warnings.push(String::from("marginal_surrogate_magnitude_cap"));
    }

    if (verified_stage == EvidenceStage::Phase1Trial
        || verified_stage == EvidenceStage::RealWorldOutcomes)
        && !flags.is_regulatory_approval
        && !flags.is_supportive
        && cohort_size > 0
        && cohort_size < 40
    {
        code_hope = code_hope.min(15);
        warnings.push(String::from("early_small_cohort_hope_cap"));
    }
    let clamped_code_hope = clamp_score(code_hope);

    let hard_fail_triggered =
        input.model_output.hard_fail_triggered || !det_hard_fail_reasons.is_empty();

    let model_self_scores = EditorialSubscores::new(
        input.model_output.evidence_stage_score,
        input.model_output.human_relevance_score,
        input.model_output.readability_score,
        input.model_output.constructive_hope_score,
    );

    let code_scores = EditorialSubscores::new(
        clamped_code_stage,
        clamped_code_relevance,
        clamped_code_readability,
        clamped_code_hope,
    );

    let final_stage_score = model_self_scores
        .evidence_stage_score
        .min(code_scores.evidence_stage_score);
    let final_relevance_score = model_self_scores
        .human_relevance_score
        .min(code_scores.human_relevance_score);
    let final_readability_score = model_self_scores
        .readability_score
        .min(code_scores.readability_score);
    let final_hope_score = model_self_scores
        .constructive_hope_score
        .min(code_scores.constructive_hope_score);

    let final_scores = EditorialSubscores::new(
        final_stage_score,
        final_relevance_score,
        final_readability_score,
        final_hope_score,
    );

    if final_stage_score < model_self_scores.evidence_stage_score
        || final_hope_score < model_self_scores.constructive_hope_score
        || final_relevance_score < model_self_scores.human_relevance_score
        || final_readability_score < model_self_scores.readability_score
    {
        warnings.push(format!(
            "score_clamped:model={}->final={}",
            model_self_scores.composite_score, final_scores.composite_score
        ));
    }

    let mut combined_hard_fail_reasons = input.model_output.hard_fail_reasons.clone();
    combined_hard_fail_reasons.extend(det_hard_fail_reasons);

    let gate_passed = passes_editorial_gate(
        final_stage_score,
        final_relevance_score,
        final_readability_score,
        final_hope_score,
        hard_fail_triggered,
    );

    let deterministic_audit_note = format_deterministic_audit_note(
        &input.model_output,
        verified_stage,
        final_scores,
        model_self_scores,
        &warnings,
        &combined_hard_fail_reasons,
    );

    let base_reasoning = input.model_output.reasoning.trim();
    let formatted_rationale = match &deterministic_audit_note {
        Some(note) if base_reasoning.is_empty() => note.clone(),
        Some(note) => format!("{base_reasoning} {note}"),
        None => input.model_output.reasoning.clone(),
    };

    EditorialScores {
        evidence_stage: verified_stage,
        evidence_stage_score: final_stage_score,
        human_relevance_score: final_relevance_score,
        readability_score: final_readability_score,
        constructive_hope_score: final_hope_score,
        composite_score: final_scores.composite_score,
        model_self_scores,
        code_scores,
        hard_fail_triggered,
        hard_fail_reasons: combined_hard_fail_reasons,
        warnings,
        passes_editorial_gate: gate_passed,
        deterministic_audit_note,
        formatted_rationale,
    }
}
