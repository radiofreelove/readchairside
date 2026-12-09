//! Deterministic ingestion prefilter (`_shared/prefilter.ts` port).
//!
//! Enforces oncology/supportive-care topic relevance on general feeds, word-boundary
//! separation of human clinical cohorts from preclinical animal/in-vitro markers,
//! editorial exclusions (protocols, errata, commentaries, recalls, press wires,
//! hub/index/roundup pages, STAT+ paywalls, epidemiology scare headlines, hospital promos),
//! minimum 40-word substantive body threshold, and recency windows (`30d` standard, `90d` guidelines).

use url::Url;

use crate::regex_util::{CompiledRegex, define_regex, re_find_all, re_is_match, re_replace_all};

/// Candidate fields evaluated by [`prefilter`].
#[derive(Debug, Clone, Default)]
pub struct PrefilterInput<'a> {
    pub title: &'a str,
    pub url: &'a str,
    pub text: &'a str,
    pub source_name: Option<&'a str>,
    pub feed_url: Option<&'a str>,
    pub is_general_feed: Option<bool>,
    pub published_at: Option<&'a str>,
    pub require_published_at: Option<bool>,
    pub now: Option<&'a str>,
    pub is_guideline: Option<bool>,
}

/// Deterministic prefilter verdict and rejection reason codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefilterResult {
    pub keep: bool,
    pub reasons: Vec<String>,
}

define_regex!(
    PRESS_WIRE_HOST_RE,
    r"(?i)(?:^|\.)(prnewswire\.com|businesswire\.com|globenewswire\.com|eurekalert\.org|accesswire\.com)$"
);
define_regex!(
    PRESS_WIRE_URL_FALLBACK_RE,
    r"(?i)(?-u:\b)(prnewswire|businesswire|globenewswire|eurekalert|accesswire)(?-u:\b)"
);
define_regex!(
    ARCHIVE_HOST_RE,
    r"(?i)(?:^|\.)(archive-it\.org|web\.archive\.org)$"
);
define_regex!(
    ARCHIVE_URL_FALLBACK_RE,
    r"(?i)(?-u:\b)(?:archive-it\.org|web\.archive\.org)(?-u:\b)"
);
define_regex!(
    FDA_HUB_PATH_RE,
    r"(?i)(?:^|/)(?:(?:ongoing|verified-clinical-benefit|withdrawn|other)-cancer-accelerated-approvals|oncology-cancerhematologic-malignancies-approval-notifications)/?$"
);
define_regex!(
    GOV_UK_COLLECTIONS_PATH_RE,
    r"(?i)/government/collections(?:/|$)"
);

define_regex!(
    ROUNDUP_MEETING_HIGHLIGHTS_RE,
    r"(?i)(?-u:\b)meeting\s+highlights\s+from\s+the(?-u:\b).*(?-u:\b)(?:committee|chmp|prac|cat|comp)(?-u:\b)"
);
define_regex!(
    ROUNDUP_INTERVIEW_RE,
    r"(?i)(?-u:\b)(?:a\s+conversation\s+with|q\s*&\s*a\s+with|interview\s+with)(?-u:\b)"
);
define_regex!(
    ROUNDUP_REFLECTIONS_RE,
    r"(?i)(?-u:\b)(?:reflections\s+on\s+progress|top\s+priorities\s+from|year\s+in\s+review)(?-u:\b)"
);
define_regex!(
    ROUNDUP_DIRECTOR_RE,
    r"(?i)(?-u:\b)(?:swears\s+in|sworn\s+in\s+as\s+director|named\s+director\s+of|appointed\s+director)(?-u:\b)"
);
define_regex!(
    ROUNDUP_FUNDING_RE,
    r"(?i)(?-u:\b)(?:funding\s+opportunity|doubles\s+.*\s+research\s+funding|grant\s+awards?\s+announced)(?-u:\b)"
);
define_regex!(ROUNDUP_MEDSAFETYWEEK_RE, r"(?i)#medsafetyweek(?-u:\b)");
define_regex!(
    ROUNDUP_REGULATORY_PROCESS_RE,
    r"(?i)(?-u:\b)(?:regulatory\s+sandbox\s+for\s+ai|work[-\s]sharing\s+initiatives?|innovative\s+devices\s+access\s+pathway|use\s+of\s+real[-\s]world\s+data\s+in\s+clinical\s+studies\s+to\s+support\s+regulatory\s+decisions)(?-u:\b)"
);

define_regex!(PAYWALL_STAT_PLUS_RE, r"(?i)^\s*stat\+\s*:");

define_regex!(
    GENERAL_FEED_SOURCE_RE,
    r"(?i)(?-u:\b)(fda\s+press\s+releases|fda\s+biologics|fda\s+medwatch|openfda\s+drug\s+approvals|european\s+medicines\s+agency|uk\s+mhra|nice(?-u:\b)|npr(?-u:\b)|stat\s+news|press\s+releases)(?-u:\b)"
);
define_regex!(
    GENERAL_FEED_URL_RE,
    r"(?i)(fda\.gov/.*(?:press-releases|biologics|medwatch)|api\.fda\.gov/drug/drugsfda\.json|ema\.europa\.eu|gov\.uk/drug-safety-update|nice\.org\.uk/guidance|recalls-rappels\.canada\.ca|feeds\.npr\.org|statnews\.com/category/(?:biotech|pharma|in-the-lab))"
);

define_regex!(
    pub ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE,
    r"(?i)(?-u:\b)(cancers?|oncolog(?:y|ic|ist|ists)|tumou?rs?|[a-z]*(?:carcinomas?|sarcomas?|blastomas?|gliomas?|mesotheliomas?|astrocytomas?|ependymomas?|meningiomas?|melanomas?|lymphomas?|myelomas?)|leuk(?:a)?emias?|neoplasms?|metastat(?:ic|is)|metastases|chemotherap(?:y|ies)|immunotherap(?:y|ies)|radiotherap(?:y|ies)|radiation\s+therapy|antibody[-\s]drug\s+conjugates?|car[-\s]?t|graft[-\s]versus[-\s]host|gvhd|myelodysplast(?:ic|ia)|myelofibrosis|supportive\s+care|palliative\s+care|chemotherapy[-\s]induced|febrile\s+neutropenia|antiemetic|mucositis|lymphedema|antineoplastic|hematolog(?:y|ic)\s+malignanc(?:y|ies)|solid\s+tumou?rs?|stem\s+cell\s+transplants?)(?-u:\b)"
);

define_regex!(PRECLIN_MICE_RE, r"(?i)(?-u:\b)mice(?-u:\b)");
define_regex!(PRECLIN_MOUSE_RE, r"(?i)(?-u:\b)mouse(?-u:\b)");
define_regex!(PRECLIN_MURINE_RE, r"(?i)(?-u:\b)murine(?-u:\b)");
define_regex!(PRECLIN_XENOGRAFT_RE, r"(?i)(?-u:\b)xenografts?(?-u:\b)");
define_regex!(PRECLIN_RATS_RE, r"(?i)(?-u:\b)rats?(?-u:\b)");
define_regex!(PRECLIN_CELL_LINES_RE, r"(?i)(?-u:\b)cell\s+lines?(?-u:\b)");
define_regex!(PRECLIN_ORGANOIDS_RE, r"(?i)(?-u:\b)organoids?(?-u:\b)");
define_regex!(PRECLIN_IN_VITRO_RE, r"(?i)(?-u:\b)in\s+vitro(?-u:\b)");
define_regex!(PRECLIN_PRECLINICAL_RE, r"(?i)(?-u:\b)preclinical(?-u:\b)");
define_regex!(
    PRECLIN_PETRI_DISH_RE,
    r"(?i)(?-u:\b)petri\s+dish(?:es)?(?-u:\b)"
);

define_regex!(
    HUMAN_PHASE_TRIAL_RE,
    r"(?i)(?-u:\b)phase\s+(?:i{1,3}|iv|[1-4])(?:\s*/\s*(?:i{1,3}|iv|[1-4]))?\s+(?:clinical\s+|randomized\s+|randomised\s+|double[-\s]blind\s+|open[-\s]label\s+|multicenter\s+|multi-center\s+|multicentre\s+)?(?:trial|study|studies|cohort|results|data)(?-u:\b)"
);
define_regex!(
    HUMAN_RANDOMIZED_TRIAL_RE,
    r"(?i)(?-u:\b)(?:randomized|randomised)\s+(?:controlled\s+|double[-\s]blind\s+|open[-\s]label\s+|phase\s+(?:i{1,3}|iv|[1-4])\s+)?(?:trial|study)(?-u:\b)"
);
define_regex!(
    HUMAN_MULTICENTER_TRIAL_RE,
    r"(?i)(?-u:\b)(?:multicenter|multi-center|multicentre)\s+(?:clinical\s+)?(?:trial|study)(?-u:\b)"
);
define_regex!(
    HUMAN_COUNT_PATIENTS_RE,
    r"(?i)(?-u:\b)[0-9][0-9,]*\s+(?:adult\s+|pediatric\s+|enrolled\s+|randomized\s+|randomised\s+|eligible\s+|evaluable\s+|treated\s+)?patients(?-u:\b)"
);
define_regex!(
    HUMAN_ENROLLED_COUNT_RE,
    r"(?i)(?-u:\b)(?:enrolled|randomized|randomised|treated|evaluated|recruited)\s+[0-9][0-9,]*\s+(?:adult\s+|pediatric\s+)?patients(?-u:\b)"
);
define_regex!(
    HUMAN_PATIENTS_ASSIGNED_RE,
    r"(?i)(?-u:\b)patients\s+(?:were\s+)?(?:enrolled|randomized|randomised|assigned|treated)(?-u:\b)"
);
define_regex!(
    HUMAN_FDA_APPROVES_RE,
    r"(?i)(?-u:\b)fda\s+(?:approves?|approved|grants?\s+(?:accelerated\s+|regular\s+|traditional\s+)?approval|cleared)(?-u:\b)"
);
define_regex!(
    HUMAN_INTL_REGULATOR_RE,
    r"(?i)(?-u:\b)(?:ema|mhra|health\s+canada)\s+(?:approves?|approved|recommends?\s+approval)(?-u:\b)"
);
define_regex!(
    HUMAN_GUIDELINE_RE,
    r"(?i)(?-u:\b)(?:clinical\s+practice\s+guideline|asco\s+guideline|esmo\s+guideline|nccn\s+guideline|mascc\s+guideline)(?-u:\b)"
);
define_regex!(HUMAN_NCT_RE, r"(?i)(?-u:\b)nct[0-9]{8}(?-u:\b)");

define_regex!(
    PROTOCOL_TITLE_RE,
    r"(?i)(?-u:\b)(study\s+protocol|trials?\s+in\s+progress|protocol\s+for\s+a(?-u:\b)|cochrane\s+protocol)(?-u:\b)|\(\s*protocol\s*\)"
);
define_regex!(
    PROTOCOL_BODY_RE,
    r"(?i)(?-u:\b)(?:this\s+(?:article|paper|manuscript|publication)\s+(?:describes|presents|outlines|reports)\s+(?:the\s+)?(?:study|trial)\s+protocol|(?:study|trial)\s+protocol\s*(?::|for\s+(?:a|an|the)\s+(?:randomized|randomised|phase|multicenter|multi-center|multicentre|clinical|prospective|open-label|double-blind|pragmatic))|protocol\s+for\s+(?:a|an)\s+(?:randomized|randomised|phase|multicenter|multi-center|multicentre|clinical|cochrane|systematic)|trials?\s+in\s+progress)(?-u:\b)"
);
define_regex!(
    ERRATUM_TITLE_RE,
    r"(?i)(?-u:\b)(erratum|errata|corrigendum|retraction\s+note|expression\s+of\s+concern|author\s+correction|publisher\s+correction|published\s+erratum)(?-u:\b)|^\s*retracted\s*:"
);
define_regex!(
    COMMENTARY_TITLE_RE,
    r"(?i)(?-u:\b)(commentary|editorial|viewpoint|opinion|correspondence|letter\s+to\s+the\s+editor|in\s+reply|podcast|webinar|obituary|book\s+review)(?-u:\b)|^\s*perspective\s*:|:\s*(?:a\s+)?perspective(?-u:\b)"
);
define_regex!(
    RECALL_TITLE_RE,
    r"(?i)(?-u:\b)(voluntary\s+recall|recalls?|class\s+i+\s+recall|warning\s+letter|import\s+alert|counterfeit|contaminated|outbreak\s+investigation)(?-u:\b)"
);
define_regex!(
    SCARE_HEADLINE_RE,
    r"(?i)(?-u:\b)(increases?\s+(?:the\s+)?risk\s+of\s+cancer|linked\s+to\s+(?:higher\s+)?cancer\s+risk|causes?\s+cancer|cancer[-\s]causing)(?-u:\b)"
);
define_regex!(
    PAYWALL_SNIPPET_RE,
    r"(?i)(?-u:\b)(purchase\s+access|subscribe\s+to\s+read\s+full|subscribe\s+to\s+continue\s+reading|buy\s+this\s+article|rent\s+or\s+buy\s+this\s+article|get\s+full\s+access\s+to\s+this\s+article|sign\s+in\s+to\s+(?:read|view)\s+(?:the\s+)?full|log\s+in\s+to\s+(?:read|view)\s+(?:the\s+)?full|you\s+do\s+not\s+currently\s+have\s+access|institutional\s+access\s+required)(?-u:\b)"
);
define_regex!(
    HOSPITAL_MARKETING_RE,
    r"(?i)(?-u:\b)(schedule\s+an\s+appointment\s+at|ranked\s+#\s*1\s+cancer\s+center|ranked\s+no\.?\s*1\s+cancer\s+center|call\s+our\s+clinic\s+today|request\s+an\s+appointment\s+(?:at|with)\s+our|book\s+a\s+consultation\s+(?:at|with)\s+our|our\s+award[-\s]winning\s+cancer\s+center)(?-u:\b)"
);
define_regex!(
    GUIDELINE_RE,
    r"(?i)(?-u:\b)(guideline|guidelines|practice\s+guideline|consensus\s+statement|cochrane\s+(?:review|database)|systematic\s+review)(?-u:\b)"
);

define_regex!(SUBSTANTIVE_URL_RE, r"(?i)https?://\S+");
define_regex!(SUBSTANTIVE_WORD_RE, r"[a-zA-Z0-9]+(?:[-'.][a-zA-Z0-9]+)*");

fn index_or_roundup_title_patterns() -> [&'static CompiledRegex; 7] {
    [
        &ROUNDUP_MEETING_HIGHLIGHTS_RE,
        &ROUNDUP_INTERVIEW_RE,
        &ROUNDUP_REFLECTIONS_RE,
        &ROUNDUP_DIRECTOR_RE,
        &ROUNDUP_FUNDING_RE,
        &ROUNDUP_MEDSAFETYWEEK_RE,
        &ROUNDUP_REGULATORY_PROCESS_RE,
    ]
}

fn preclinical_patterns() -> [&'static CompiledRegex; 10] {
    [
        &PRECLIN_MICE_RE,
        &PRECLIN_MOUSE_RE,
        &PRECLIN_MURINE_RE,
        &PRECLIN_XENOGRAFT_RE,
        &PRECLIN_RATS_RE,
        &PRECLIN_CELL_LINES_RE,
        &PRECLIN_ORGANOIDS_RE,
        &PRECLIN_IN_VITRO_RE,
        &PRECLIN_PRECLINICAL_RE,
        &PRECLIN_PETRI_DISH_RE,
    ]
}

fn human_cohort_patterns() -> [&'static CompiledRegex; 10] {
    [
        &HUMAN_PHASE_TRIAL_RE,
        &HUMAN_RANDOMIZED_TRIAL_RE,
        &HUMAN_MULTICENTER_TRIAL_RE,
        &HUMAN_COUNT_PATIENTS_RE,
        &HUMAN_ENROLLED_COUNT_RE,
        &HUMAN_PATIENTS_ASSIGNED_RE,
        &HUMAN_FDA_APPROVES_RE,
        &HUMAN_INTL_REGULATOR_RE,
        &HUMAN_GUIDELINE_RE,
        &HUMAN_NCT_RE,
    ]
}

#[cfg(test)]
pub(crate) fn all_prefilter_regexes() -> Vec<&'static CompiledRegex> {
    let mut all = vec![
        &PRESS_WIRE_HOST_RE,
        &PRESS_WIRE_URL_FALLBACK_RE,
        &ARCHIVE_HOST_RE,
        &ARCHIVE_URL_FALLBACK_RE,
        &FDA_HUB_PATH_RE,
        &GOV_UK_COLLECTIONS_PATH_RE,
        &PAYWALL_STAT_PLUS_RE,
        &GENERAL_FEED_SOURCE_RE,
        &GENERAL_FEED_URL_RE,
        &ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE,
        &PROTOCOL_TITLE_RE,
        &PROTOCOL_BODY_RE,
        &ERRATUM_TITLE_RE,
        &COMMENTARY_TITLE_RE,
        &RECALL_TITLE_RE,
        &SCARE_HEADLINE_RE,
        &PAYWALL_SNIPPET_RE,
        &HOSPITAL_MARKETING_RE,
        &GUIDELINE_RE,
        &SUBSTANTIVE_URL_RE,
        &SUBSTANTIVE_WORD_RE,
    ];
    all.extend(index_or_roundup_title_patterns());
    all.extend(preclinical_patterns());
    all.extend(human_cohort_patterns());
    all
}

/// Counts non-URL substantive lexical words matching `_shared/prefilter.ts`.
#[must_use]
pub fn count_substantive_words(text: &str) -> usize {
    let without_urls = re_replace_all(&SUBSTANTIVE_URL_RE, text, " ");
    re_find_all(&SUBSTANTIVE_WORD_RE, &without_urls).len()
}

fn is_press_wire_url(raw_url: &str) -> bool {
    if let Ok(parsed) = Url::parse(raw_url.trim())
        && let Some(host) = parsed.host_str()
        && re_is_match(&PRESS_WIRE_HOST_RE, host)
    {
        return true;
    }
    re_is_match(&PRESS_WIRE_URL_FALLBACK_RE, raw_url)
}

fn is_blocked_index_or_roundup_url(raw_url: &str) -> bool {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        if let Some(host) = parsed.host_str()
            && re_is_match(&ARCHIVE_HOST_RE, host)
        {
            return true;
        }
        let path = parsed.path();
        return re_is_match(&FDA_HUB_PATH_RE, path)
            || re_is_match(&GOV_UK_COLLECTIONS_PATH_RE, path);
    }
    let path_only = trimmed.split(['?', '#']).next().unwrap_or("");
    re_is_match(&ARCHIVE_URL_FALLBACK_RE, trimmed)
        || re_is_match(&FDA_HUB_PATH_RE, path_only)
        || re_is_match(&GOV_UK_COLLECTIONS_PATH_RE, path_only)
}

/// Determines whether an item originates from a multi-specialty general feed requiring explicit oncology filtering.
#[must_use]
pub fn is_general_feed_item(input: &PrefilterInput<'_>) -> bool {
    if let Some(explicit) = input.is_general_feed {
        return explicit;
    }
    let source_label = format!(
        "{} {}",
        input.source_name.unwrap_or(""),
        input.feed_url.unwrap_or("")
    );
    re_is_match(&GENERAL_FEED_SOURCE_RE, &source_label)
        || re_is_match(&GENERAL_FEED_URL_RE, &source_label)
        || re_is_match(&GENERAL_FEED_URL_RE, input.url)
}

fn has_any_match(text: &str, patterns: &[&CompiledRegex]) -> bool {
    patterns.iter().any(|pattern| re_is_match(pattern, text))
}

const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's proleptic Gregorian days-from-Unix-epoch (`1970-01-01` -> `0`).
const fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = (year as i64) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + (day as i64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses an ISO-8601 date (`YYYY-MM-DD`) or timestamp (`YYYY-MM-DDTHH:MM:SS[.sss][Z|±HH:MM]`)
/// into Unix epoch milliseconds.
#[must_use]
pub fn parse_iso8601_utc_millis(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i32 = trimmed.get(0..4)?.parse().ok()?;
    let month: u32 = trimmed.get(5..7)?.parse().ok()?;
    let day: u32 = trimmed.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }

    let base_days = days_from_civil(year, month, day);
    let rest = trimmed.get(10..)?.trim();
    if rest.is_empty() {
        return Some(base_days.saturating_mul(86_400_000));
    }

    let time_part = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix('t'))
        .or_else(|| rest.strip_prefix(' '))?;
    if time_part.len() < 5 {
        return None;
    }
    if time_part.as_bytes().get(2) != Some(&b':') {
        return None;
    }
    let hour: u32 = time_part.get(0..2)?.parse().ok()?;
    let minute: u32 = time_part.get(3..5)?.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }

    let mut cursor = time_part.get(5..)?;
    let mut second: u32 = 0;
    let mut millis: i64 = 0;
    if let Some(after_colon) = cursor.strip_prefix(':') {
        if after_colon.len() < 2 {
            return None;
        }
        second = after_colon.get(0..2)?.parse().ok()?;
        if second > 60 {
            return None;
        }
        cursor = after_colon.get(2..)?;
        if let Some(after_dot) = cursor.strip_prefix('.') {
            let frac_digits_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
            let frac_str = after_dot.get(..frac_digits_len)?;
            if !frac_str.is_empty() {
                let mut padded = [b'0'; 3];
                for (i, b) in frac_str.bytes().take(3).enumerate() {
                    padded[i] = b;
                }
                millis = i64::from(padded[0] - b'0') * 100
                    + i64::from(padded[1] - b'0') * 10
                    + i64::from(padded[2] - b'0');
            }
            cursor = after_dot.get(frac_digits_len..)?;
        }
    }

    let tz = cursor.trim();
    let tz_offset_ms: i64 = if tz.is_empty() || tz.eq_ignore_ascii_case("Z") {
        0
    } else {
        let sign = tz.bytes().next().filter(|b| *b == b'+' || *b == b'-')?;
        let offset_body = tz.get(1..)?;
        let (off_h, off_m) = if let Some((h_str, m_str)) = offset_body.split_once(':') {
            (h_str.parse::<i64>().ok()?, m_str.parse::<i64>().ok()?)
        } else if offset_body.len() == 4 {
            (
                offset_body.get(0..2)?.parse::<i64>().ok()?,
                offset_body.get(2..4)?.parse::<i64>().ok()?,
            )
        } else {
            return None;
        };
        if off_h > 23 || off_m > 59 {
            return None;
        }
        let abs_ms = (off_h * 3600 + off_m * 60) * 1000;
        if sign == b'+' { abs_ms } else { -abs_ms }
    };

    let day_ms =
        (i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second)) * 1000 + millis;
    Some(base_days.saturating_mul(86_400_000) + day_ms - tz_offset_ms)
}

/// Evaluates deterministic pre-LLM ingestion filters (`_shared/prefilter.ts`).
#[must_use]
pub fn prefilter(input: &PrefilterInput<'_>) -> PrefilterResult {
    let mut reasons = Vec::new();
    let title = input.title;
    let url = input.url;
    let text = input.text;
    let haystack = format!("{title} {text}");
    let haystack_trimmed = haystack.trim();

    if re_is_match(&PAYWALL_STAT_PLUS_RE, title) {
        reasons.push(String::from("paywalled_stat_plus"));
    }

    if re_is_match(&PAYWALL_SNIPPET_RE, haystack_trimmed) || count_substantive_words(text) < 40 {
        reasons.push(String::from("paywall_or_stub_snippet"));
    }

    if re_is_match(&HOSPITAL_MARKETING_RE, haystack_trimmed) {
        reasons.push(String::from("hospital_promotional_marketing"));
    }

    if is_press_wire_url(url) {
        reasons.push(String::from("press_wire"));
    }

    if is_blocked_index_or_roundup_url(url)
        || has_any_match(title, &index_or_roundup_title_patterns())
    {
        reasons.push(String::from("blocked_index_or_roundup"));
    }

    if re_is_match(&SCARE_HEADLINE_RE, title) {
        reasons.push(String::from("epidemiology_scare_headline"));
    }

    if re_is_match(&PROTOCOL_TITLE_RE, title) || re_is_match(&PROTOCOL_BODY_RE, haystack_trimmed) {
        reasons.push(String::from("blocked_protocol"));
    }

    if re_is_match(&ERRATUM_TITLE_RE, title) {
        reasons.push(String::from("blocked_erratum"));
    }

    if re_is_match(&COMMENTARY_TITLE_RE, title) {
        reasons.push(String::from("blocked_commentary"));
    }

    if re_is_match(&RECALL_TITLE_RE, title) {
        reasons.push(String::from("blocked_recall"));
    }

    if is_general_feed_item(input)
        && !re_is_match(&ONCOLOGY_OR_SUPPORTIVE_TOPIC_RE, haystack_trimmed)
    {
        reasons.push(String::from("non_oncology_general_feed"));
    }

    let preclin = preclinical_patterns();
    let human = human_cohort_patterns();
    let title_preclinical = has_any_match(title, &preclin);
    let title_human = has_any_match(title, &human);
    let haystack_preclinical = has_any_match(haystack_trimmed, &preclin);
    let haystack_human = has_any_match(haystack_trimmed, &human);

    if title_preclinical && !title_human {
        reasons.push(String::from("preclinical_title"));
    } else if haystack_preclinical && !haystack_human {
        reasons.push(String::from("preclinical_no_human_markers"));
    }

    let require_published_at = input.require_published_at.unwrap_or(true);
    let published_ms = input.published_at.and_then(parse_iso8601_utc_millis);
    if require_published_at && published_ms.is_none() {
        reasons.push(String::from("missing_published_date"));
    } else if let Some(pub_ms) = published_ms
        && let Some(now_ms) = input.now.and_then(parse_iso8601_utc_millis)
    {
        let age_days = (now_ms - pub_ms) as f64 / 86_400_000.0;
        let is_guideline =
            input.is_guideline == Some(true) || re_is_match(&GUIDELINE_RE, haystack_trimmed);
        let max_age_days = if is_guideline { 90.0 } else { 30.0 };
        if age_days < -60.0 {
            reasons.push(String::from("invalid_future_published_date"));
        } else if age_days > max_age_days {
            reasons.push(String::from(if is_guideline {
                "stale_guideline_over_90d"
            } else {
                "stale_item_over_30d"
            }));
        }
    }

    PrefilterResult {
        keep: reasons.is_empty(),
        reasons,
    }
}
