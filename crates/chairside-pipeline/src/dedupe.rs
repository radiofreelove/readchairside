//! Canonical URL deduplication, study ID extraction (`DOI`, `NCT`, `PMID`), multi-source
//! clustering (study IDs + drug/trial title similarity), authority ranking, license-tier
//! classification, 14-day TDM purge scheduling, and topic/cancer-tag pre-classification.

use std::collections::BTreeSet;

use chairside_types::{
    AuthorityTier, CancerTag, EvidenceStage, ExtractedStudyIds, IngestStatus, Jurisdiction,
    LicenseTier,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use sha2::{Digest, Sha256};
use url::Url;

use crate::regex_util::{
    CompiledRegex, define_regex, re_captures_all, re_captures_first, re_find_all, re_is_match,
    re_replace_all,
};

const PEER_REVIEWED_HOST_SUFFIXES: &[&str] = &[
    "pubmed.ncbi.nlm.nih.gov",
    "pmc.ncbi.nlm.nih.gov",
    "europepmc.org",
    "doi.org",
    "dx.doi.org",
    "nejm.org",
    "thelancet.com",
    "jamanetwork.com",
    "bmj.com",
    "ascopubs.org",
    "annalsofoncology.org",
    "ashpublications.org",
    "nature.com",
    "cochranelibrary.com",
];

const NCI_SOCIETY_HOST_SUFFIXES: &[&str] = &[
    "cancer.gov",
    "esmo.org",
    "asco.org",
    "mascc.org",
    "nccn.org",
    "clinicaltrials.gov",
    "ema.europa.eu",
    "gov.uk",
    "nice.org.uk",
    "health-products.canada.ca",
    "recalls-rappels.canada.ca",
    "canada.ca",
];

const PUBLIC_DOMAIN_HOST_SUFFIXES: &[&str] = &[
    "fda.gov",
    "cancer.gov",
    "clinicaltrials.gov",
    "ema.europa.eu",
    "gov.uk",
    "nice.org.uk",
    "canada.ca",
    "cdc.gov",
];

define_regex!(
    TRACKING_PARAM_RE,
    r"(?i)^(?:utm_|fbclid$|gclid$|ref$|mc_cid$|mc_eid$|ocid$|dclid$|igshid$|yclid$)"
);
define_regex!(DOI_RE, r"10\.[0-9]{4,9}/[-._;()/:A-Za-z0-9]+");
define_regex!(NCT_RE, r"(?i)(?-u:\b)NCT[0-9]{8}(?-u:\b)");
define_regex!(
    PMID_URL_RE,
    r"(?i)(?:pubmed\.ncbi\.nlm\.nih\.gov|ncbi\.nlm\.nih\.gov/pubmed)/([0-9]{5,10})"
);
define_regex!(
    PMID_EUROPE_PMC_RE,
    r"(?i)europepmc\.org/article/MED/([0-9]{5,10})"
);
define_regex!(
    PMID_LABEL_RE,
    r"(?i)(?-u:\b)PMID\s*:?\s*([0-9]{5,10})(?-u:\b)"
);
define_regex!(
    XML_REF_BLOCK_RE,
    r"(?is)<(?:ref-list|ReferenceList|Ref|back|bibliography)(?-u:\b)[^>]*>.*?</(?:ref-list|ReferenceList|Ref|back|bibliography)>"
);
define_regex!(
    HTML_REF_CONTAINER_RE,
    r#"(?is)<(?:section|div|aside)(?-u:\b)[^>]*(?-u:\b)(?:id|class)\s*=\s*["'][^"']*(?-u:\b)(?:references|bibliography|footnotes|related-articles|related-trials|citation-list)(?-u:\b)[^"']*["'][^>]*>.*?</(?:section|div|aside)>"#
);
define_regex!(
    SECTION_STOP_RE,
    r"(?i)(?:(?:\r?\n)\s*(?:#{1,6}\s*)?(?:Discussion|References|Bibliography|Selected\s+References|Further\s+Reading|Acknowledgements?|Supplementary(?:\s+Material)?|Related\s+(?:Trials|Articles|Resources|Links)|Footnotes)(?-u:\b)\s*(?:\r?\n|:|\z)|<h[1-6](?-u:\b)[^>]*>\s*(?:Discussion|References|Bibliography|Selected\s+References|Further\s+Reading|Acknowledgements?|Supplementary(?:\s+Material)?|Related\s+(?:Trials|Articles|Resources|Links)|Footnotes)(?-u:\b)[\s\S]{0,40}?</h[1-6]>|(?:\.\s+|\s)(?:Selected\s+References|References|Bibliography|Further\s+Reading|Related\s+(?:Trials|Articles|Resources|Links)|Footnotes)\s*:)"
);
define_regex!(
    METADATA_LABEL_PREFIX_RE,
    r"(?i)(?:^|[\r\n|]|\.\s+)(?:Primary\s+DOI|DOI|PMID|PMCID|Trial\s+Registration|ClinicalTrials\.gov(?:\s+Identifier)?|Registry)\s*:\s*"
);
define_regex!(METADATA_SENTENCE_END_RE, r"\.\s+[A-Za-z]|\.\s*\z");
define_regex!(
    COMPARATIVE_CITATION_CLAUSE_RE,
    r"(?i)(?-u:\b)(?:building\s+on|unlike|prior\s+to|previously\s+(?:reported|shown)\s+in|in\s+an?\s+(?:earlier|previous|prior|historical)|following\s+(?:the\s+)?(?:earlier|previous|prior)|compared\s+with\s+(?:the\s+)?(?:historical|earlier|previous|prior))\s+[^.;\n]{0,160}"
);
define_regex!(US_FDA_SOURCE_RE, r"(?i)(?-u:\b)(?:u\.?s\.?\s*)?fda(?-u:\b)");
define_regex!(
    PEER_REVIEWED_SOURCE_RE,
    r"(?i)(?-u:\b)(?:pubmed|europe\s*pmc|cochrane|nejm|lancet|jama|bmj|nature|annals\s+of\s+oncology|journal\s+of\s+clinical\s+oncology)(?-u:\b)"
);
define_regex!(
    NCI_SOCIETY_SOURCE_RE,
    r"(?i)(?-u:\b)(?:nci|esmo|asco|mascc|nccn|clinicaltrials\.gov|ema|mhra|nice|health\s+canada)(?-u:\b)"
);
define_regex!(
    PERMISSIVE_OA_LICENSE_RE,
    r"(?i)(?:creativecommons\.org/licenses/by(?:-sa)?(?:/|\z)|creativecommons\.org/publicdomain/|(?-u:\b)cc[ -]?by(?:-sa)?(?-u:\b)|(?-u:\b)cc[ -]?0(?-u:\b)|(?-u:\b)public\s+domain(?-u:\b))"
);
define_regex!(
    RESTRICTIVE_CC_MODIFIER_RE,
    r"(?i)(?-u:\b)by[ -]?(?:nc|nd)(?-u:\b)|(?-u:\b)(?:nc|nd)(?-u:\b)|[-/](?:nc|nd)(?:(?-u:\b)|[-/]|\z)|(?-u:\b)non[ -]?commercial(?-u:\b)|(?-u:\b)no[ -]?deriv(?:ative)?s?(?-u:\b)"
);

// Numbered trial code extractor for cross-outlet title clustering (e.g. KEYNOTE-522,
// CheckMate 816, DESTINY-Breast04, TROPION-Lung01, EV-302, MARIPOSA-2, CheckMate-9DW).
define_regex!(
    NUMBERED_TRIAL_CODE_RE,
    r"(?i)(?-u:\b)(keynote|checkmate|destiny|tropion|impower|imbrave|imvigor|emerald|mariposa|monarch|monaleesa|paloma|olympia|olympiad|profound|propel|talapro|codebreak|krystal|libretto|chrysalis|asc4first|ascemble|majestic|cartitude|karmma|zuma|magnetis|innovate|mirasol|ruby|duet|nrg|swog|ecog|calgb|alliance|eortc|jbr)[-\s]?([a-z]{0,10}[0-9]{1,4}[a-z]{0,2})(?-u:\b)"
);
define_regex!(
    DRUG_INN_TOKEN_RE,
    r"(?i)^[a-z]{4,}(?:mab|nib|ciclib|parib|lutamide|tecan|platin|taxel|zomib|toclax|rasib|sertib|rafenib|metinib|tinib|vedotin|deruxtecan|govitecan|ozogamicin|emtansine|soravtansine|mafodotin|ciloleucel|cabtagene|axicabtagene|lisocabtagene|idecabtagene|tisagenlecleucel|tarlatamab|epcoritamab|glofitamab|mosunetuzumab|teclistamab|talquetamab|elranatamab|blinatumomab|amivantamab|datopotamab|sacituzumab|trastuzumab|pembrolizumab|nivolumab|durvalumab|atezolizumab|cemiplimab|dostarlimab|ipilimumab|tremelimumab|relatlimab|osimertinib|lorlatinib|alectinib|sotorasib|adagrasib|capivasertib|inavolisib|elacestrant|ribociclib|abemaciclib|palbociclib|olaparib|niraparib|rucaparib|talazoparib|enzalutamide|apalutamide|darolutamide|belzutifan|vorasidenib|revumenib|asciminib|pirtobrutinib|zanubrutinib|acalabrutinib|venetoclax|daratumumab|isatuximab|lenalidomide|pomalidomide|cisplatin|carboplatin|oxaliplatin|paclitaxel|docetaxel|doxorubicin|fluorouracil|capecitabine|irinotecan|gemcitabine|methotrexate|olanzapine|aprepitant|fosaprepitant|netupitant|palonosetron|ondansetron|pegfilgrastim|filgrastim)$"
);
define_regex!(TITLE_WORD_TOKEN_RE, r"[A-Za-z0-9]+");

// Topic / cancer-tag heuristic classifiers (13 canonical categories).
define_regex!(
    SUPPORTIVE_CARE_TOPIC_RE,
    r"(?i)(?-u:\b)(supportive\s+care|palliative|antiemetic|nausea|vomiting|emesis|cinv|febrile\s+neutropenia|mucositis|neuropathy|lymphedema|cancer[-\s]related\s+fatigue|cachexia|anorexia|bone\s+health|radiation\s+dermatitis|xerostomia|dyspnea|cancer\s+pain|breakthrough\s+pain|olanzapine|aprepitant|ondansetron|palonosetron|pegfilgrastim|filgrastim|mascc)(?-u:\b)"
);
define_regex!(
    BREAST_TOPIC_RE,
    r"(?i)(?-u:\b)(breast\s+cancer|breast\s+carcinoma|tnbc|triple[-\s]negative\s+breast|her2[-\s](?:positive|negative|low)\s+breast|hormone\s+receptor[-\s]positive\s+breast|mammary\s+carcinoma)(?-u:\b)"
);
define_regex!(
    LUNG_TOPIC_RE,
    r"(?i)(?-u:\b)(lung\s+cancer|nsclc|sclc|non[-\s]small[-\s]cell\s+lung|small[-\s]cell\s+lung|mesothelioma|pulmonary\s+carcinoma|thoracic\s+oncology)(?-u:\b)"
);
define_regex!(
    COLORECTAL_GI_TOPIC_RE,
    r"(?i)(?-u:\b)(colorectal|colon\s+cancer|rectal\s+cancer|gastric\s+cancer|gastroesophageal|esophageal\s+cancer|oesophageal|pancreatic\s+cancer|hepatocellular|liver\s+cancer|cholangiocarcinoma|biliary\s+tract|anal\s+cancer|gastrointestinal\s+stromal|gist)(?-u:\b)"
);
define_regex!(
    BLOOD_MARROW_TOPIC_RE,
    r"(?i)(?-u:\b)(leuk(?:a)?emia|lymphoma|multiple\s+myeloma|myelodysplastic|myelofibrosis|myeloproliferative|aml|cll|cml|all\s+leukemia|dlbcl|hodgkin|waldenstrom|stem\s+cell\s+transplant|graft[-\s]versus[-\s]host|gvhd|hematologic\s+malignanc)(?-u:\b)"
);
define_regex!(
    PROSTATE_TOPIC_RE,
    r"(?i)(?-u:\b)(prostate\s+cancer|prostatic\s+carcinoma|mcrpc|nmcrpc|mhspc|castration[-\s]resistant\s+prostate|metastatic\s+hormone[-\s]sensitive\s+prostate)(?-u:\b)"
);
define_regex!(
    GYNECOLOGIC_TOPIC_RE,
    r"(?i)(?-u:\b)(ovarian\s+cancer|endometrial\s+cancer|cervical\s+cancer|uterine\s+cancer|vulvar\s+cancer|fallopian\s+tube|peritoneal\s+carcinoma|gynecologic\s+cancer)(?-u:\b)"
);
define_regex!(
    MELANOMA_TOPIC_RE,
    r"(?i)(?-u:\b)(melanoma|merkel\s+cell\s+carcinoma|cutaneous\s+squamous\s+cell|basal\s+cell\s+carcinoma)(?-u:\b)"
);
define_regex!(
    KIDNEY_BLADDER_TOPIC_RE,
    r"(?i)(?-u:\b)(renal\s+cell\s+carcinoma|kidney\s+cancer|urothelial\s+carcinoma|bladder\s+cancer|upper\s+tract\s+urothelial)(?-u:\b)"
);
define_regex!(
    BRAIN_CNS_TOPIC_RE,
    r"(?i)(?-u:\b)(glioblastoma|glioma|astrocytoma|oligodendroglioma|meningioma|medulloblastoma|ependymoma|brain\s+tumou?r|brain\s+metastas|cns\s+lymphoma)(?-u:\b)"
);
define_regex!(
    HEAD_NECK_TOPIC_RE,
    r"(?i)(?-u:\b)(head\s+and\s+neck|hnscc|oropharyngeal|nasopharyngeal|laryngeal\s+cancer|hypopharyngeal|oral\s+cavity\s+cancer|salivary\s+gland|thyroid\s+cancer)(?-u:\b)"
);
define_regex!(
    SARCOMA_TOPIC_RE,
    r"(?i)(?-u:\b)(sarcoma|osteosarcoma|liposarcoma|leiomyosarcoma|synovial\s+sarcoma|ewing\s+sarcoma|rhabdomyosarcoma|chondrosarcoma|desmoid\s+tumou?r)(?-u:\b)"
);

define_regex!(
    REGULATORY_APPROVAL_HEURISTIC_RE,
    r"(?i)(?-u:\b)(fda\s+approves|fda\s+granted\s+(?:regular\s+|accelerated\s+|traditional\s+)?approval|ema\s+recommends|european\s+commission\s+approves|mhra\s+approves|health\s+canada\s+authori[sz]es|notice\s+of\s+compliance)(?-u:\b)"
);
define_regex!(
    GUIDELINE_HEURISTIC_RE,
    r"(?i)(?-u:\b)(clinical\s+practice\s+guideline|supportive\s+care\s+guideline|asco\s+guideline|esmo\s+guideline|mascc\s+guideline|nice\s+(?:guidance|technology\s+appraisal))(?-u:\b)"
);
define_regex!(
    PHASE_3_HEURISTIC_RE,
    r"(?i)(?-u:\b)phase\s*(?:3|iii)(?-u:\b)"
);
define_regex!(
    PHASE_2_HEURISTIC_RE,
    r"(?i)(?-u:\b)phase\s*(?:2|ii)(?-u:\b)"
);
define_regex!(PHASE_1_HEURISTIC_RE, r"(?i)(?-u:\b)phase\s*(?:1|i)(?-u:\b)");

/// Returns all static regexes declared in `dedupe.rs` for compile-time unit test verification.
#[doc(hidden)]
#[must_use]
pub fn all_dedupe_regexes() -> Vec<&'static CompiledRegex> {
    vec![
        &TRACKING_PARAM_RE,
        &DOI_RE,
        &NCT_RE,
        &PMID_URL_RE,
        &PMID_EUROPE_PMC_RE,
        &PMID_LABEL_RE,
        &XML_REF_BLOCK_RE,
        &HTML_REF_CONTAINER_RE,
        &SECTION_STOP_RE,
        &METADATA_LABEL_PREFIX_RE,
        &METADATA_SENTENCE_END_RE,
        &COMPARATIVE_CITATION_CLAUSE_RE,
        &US_FDA_SOURCE_RE,
        &PEER_REVIEWED_SOURCE_RE,
        &NCI_SOCIETY_SOURCE_RE,
        &PERMISSIVE_OA_LICENSE_RE,
        &RESTRICTIVE_CC_MODIFIER_RE,
        &NUMBERED_TRIAL_CODE_RE,
        &DRUG_INN_TOKEN_RE,
        &TITLE_WORD_TOKEN_RE,
        &SUPPORTIVE_CARE_TOPIC_RE,
        &BREAST_TOPIC_RE,
        &LUNG_TOPIC_RE,
        &COLORECTAL_GI_TOPIC_RE,
        &BLOOD_MARROW_TOPIC_RE,
        &PROSTATE_TOPIC_RE,
        &GYNECOLOGIC_TOPIC_RE,
        &MELANOMA_TOPIC_RE,
        &KIDNEY_BLADDER_TOPIC_RE,
        &BRAIN_CNS_TOPIC_RE,
        &HEAD_NECK_TOPIC_RE,
        &SARCOMA_TOPIC_RE,
        &REGULATORY_APPROVAL_HEURISTIC_RE,
        &GUIDELINE_HEURISTIC_RE,
        &PHASE_3_HEURISTIC_RE,
        &PHASE_2_HEURISTIC_RE,
        &PHASE_1_HEURISTIC_RE,
    ]
}

fn host_matches(hostname: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|suffix| {
        hostname == *suffix
            || (hostname.len() > suffix.len()
                && hostname.ends_with(suffix)
                && hostname.as_bytes()[hostname.len() - suffix.len() - 1] == b'.')
    })
}

/// Computes lowercase hexadecimal SHA-256 of `input`.
#[must_use]
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        let hi = char::from_digit(u32::from(b >> 4), 16).unwrap_or('0');
        let lo = char::from_digit(u32::from(b & 0x0f), 16).unwrap_or('0');
        hex.push(hi);
        hex.push(lo);
    }
    hex
}

/// Normalizes a raw URL to `https://`, removes fragment and tracking parameters, sorts remaining
/// query parameters alphabetically by key, lowercases hostname, and strips trailing slashes.
#[must_use]
pub fn normalize_https_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let Ok(mut parsed) = Url::parse(trimmed) else {
        let upgraded = if trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        {
            format!("https://{}", &trimmed[7..])
        } else {
            trimmed.to_owned()
        };
        return upgraded.trim_end_matches('/').to_ascii_lowercase();
    };

    if parsed.scheme() == "http" {
        let _ = parsed.set_scheme("https");
    }
    parsed.set_fragment(None);

    let mut pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| !re_is_match(&TRACKING_PARAM_RE, k))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.sort_by(|(a, _), (b, _)| a.cmp(b));

    if pairs.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(pairs);
    }

    let path = parsed.path().to_owned();
    if path.len() > 1 {
        let trimmed_path = path.trim_end_matches('/');
        let normalized_path = if trimmed_path.is_empty() {
            "/"
        } else {
            trimmed_path
        };
        parsed.set_path(normalized_path);
    }

    parsed.to_string().trim_end_matches('/').to_owned()
}

/// Canonicalizes a URL for `dedupe_key` hashing by stripping any leading `www.` host prefix.
#[must_use]
pub fn canonicalize_url_for_dedupe(raw_url: &str) -> String {
    let normalized = normalize_https_url(raw_url);
    let Ok(mut parsed) = Url::parse(&normalized) else {
        if let Some(rest) = normalized.strip_prefix("https://www.") {
            return format!("https://{rest}");
        }
        return normalized;
    };

    if let Some(host) = parsed.host_str().map(str::to_ascii_lowercase)
        && let Some(stripped) = host.strip_prefix("www.")
        && !stripped.is_empty()
    {
        let _ = parsed.set_host(Some(stripped));
    }

    parsed.to_string().trim_end_matches('/').to_owned()
}

fn clean_extracted_doi(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '>', '"', '\''])
        .to_owned()
}

/// Extracts the first lowercase DOI (`10.xxxx/...`) from `text`, stripping trailing punctuation.
#[must_use]
pub fn extract_doi(text: &str) -> Option<String> {
    let first = re_find_all(&DOI_RE, text).into_iter().next()?;
    let cleaned = clean_extracted_doi(first.as_str());
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Extracts all unique lowercase DOIs in discovery order from `text`.
#[must_use]
pub fn extract_all_dois(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for m in re_find_all(&DOI_RE, text) {
        let cleaned = clean_extracted_doi(m.as_str());
        if !cleaned.is_empty() && seen.insert(cleaned.clone()) {
            out.push(cleaned);
        }
    }
    out
}

/// Extracts all unique uppercase ClinicalTrials.gov `NCT########` identifiers sorted ascending.
#[must_use]
pub fn extract_all_nct_ids(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for m in re_find_all(&NCT_RE, text) {
        set.insert(m.as_str().to_ascii_uppercase());
    }
    set.into_iter().collect()
}

/// Extracts the lexicographically first `NCT########` identifier from `text`, if any.
#[must_use]
pub fn extract_nct_id(text: &str) -> Option<String> {
    extract_all_nct_ids(text).into_iter().next()
}

/// Extracts a PubMed identifier (`PMID`) from a PubMed URL, Europe PMC `MED` URL, or `PMID:` label.
#[must_use]
pub fn extract_pmid(text: &str) -> Option<String> {
    if let Some(caps) = re_captures_first(&PMID_URL_RE, text)
        && let Some(m) = caps.get(1)
    {
        return Some(m.as_str().to_owned());
    }
    if let Some(caps) = re_captures_first(&PMID_EUROPE_PMC_RE, text)
        && let Some(m) = caps.get(1)
    {
        return Some(m.as_str().to_owned());
    }
    if let Some(caps) = re_captures_first(&PMID_LABEL_RE, text)
        && let Some(m) = caps.get(1)
    {
        return Some(m.as_str().to_owned());
    }
    None
}

/// Strips XML `<ref-list>` / `<Ref>` / `<back>`, HTML reference/footnote containers, and trailing
/// `Discussion`, `References`, `Bibliography`, `Further Reading`, `Supplementary`, or `Related Trials`
/// sections so background citations are never misattributed as the primary study ID.
#[must_use]
pub fn strip_non_primary_sections(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let no_xml_refs = re_replace_all(&XML_REF_BLOCK_RE, text, " ");
    let mut cleaned = re_replace_all(&HTML_REF_CONTAINER_RE, &no_xml_refs, " ").into_owned();

    for m in re_find_all(&SECTION_STOP_RE, &cleaned) {
        if m.start() >= 40 {
            cleaned.truncate(m.start());
            break;
        }
    }
    cleaned
}

fn extract_structured_metadata_lines(stripped_text: &str) -> Vec<String> {
    let Some(prefix_re) = METADATA_LABEL_PREFIX_RE.as_ref() else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    let mut cursor = 0usize;

    while cursor < stripped_text.len() {
        let Some(m) = prefix_re.find_at(stripped_text, cursor) else {
            break;
        };
        let value_start = m.end();
        let rest = &stripped_text[value_start..];

        let mut end_rel = rest.find(['\r', '\n', '|']).unwrap_or(rest.len());

        if let Some(sent_re) = METADATA_SENTENCE_END_RE.as_ref()
            && let Some(sent_m) = sent_re.find(&rest[..end_rel])
        {
            end_rel = sent_m.start();
        }

        let full_end = value_start + end_rel;
        let segment = stripped_text[m.start()..full_end].trim();
        if !segment.is_empty() {
            parts.push(segment.to_owned());
        }

        cursor = if full_end > m.start() {
            full_end
        } else {
            m.end()
        };
    }

    parts
}

/// Extracts raw `{ doi, pmid, nct_ids }` across the full text without section stripping.
#[must_use]
pub fn extract_study_ids(text: &str) -> ExtractedStudyIds {
    ExtractedStudyIds {
        doi: extract_doi(text),
        pmid: extract_pmid(text),
        nct_ids: extract_all_nct_ids(text),
    }
}

/// Result of primary-study identifier extraction (`_shared/dedupe.ts` `extractPrimaryStudyIds`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryStudyIdsResult {
    pub extracted_ids: ExtractedStudyIds,
    pub ambiguous_multi_nct_prose: bool,
}

/// Extracts study IDs strictly from the URL, title, structured metadata lines, and first 2,500
/// characters of primary body text (excluding comparative citation clauses and references).
#[must_use]
pub fn extract_primary_study_ids(
    url: &str,
    title: &str,
    text: &str,
    _source_kind: Option<&str>,
) -> PrimaryStudyIdsResult {
    let stripped_text = strip_non_primary_sections(text);
    let structured_parts = extract_structured_metadata_lines(&stripped_text);

    let mut structured_segments = Vec::with_capacity(2 + structured_parts.len());
    if !url.is_empty() {
        structured_segments.push(url);
    }
    if !title.is_empty() {
        structured_segments.push(title);
    }
    for part in &structured_parts {
        structured_segments.push(part.as_str());
    }
    let structured_context = structured_segments.join(" ");

    let lead_slice: String = stripped_text.chars().take(2500).collect();
    let lead_text = re_replace_all(&COMPARATIVE_CITATION_CLAUSE_RE, &lead_slice, " ");

    let structured_dois = extract_all_dois(&structured_context);
    let doi = if let Some(first_doi) = structured_dois.into_iter().next() {
        Some(first_doi)
    } else {
        let lead_dois = extract_all_dois(&lead_text);
        if lead_dois.len() == 1 {
            lead_dois.into_iter().next()
        } else {
            None
        }
    };

    let pmid = extract_pmid(&structured_context).or_else(|| extract_pmid(&lead_text));

    let structured_ncts = extract_all_nct_ids(&structured_context);
    let (nct_ids, ambiguous_multi_nct_prose) = if !structured_ncts.is_empty() {
        (structured_ncts, false)
    } else {
        let lead_ncts = extract_all_nct_ids(&lead_text);
        let ambiguous = lead_ncts.len() >= 2;
        (lead_ncts, ambiguous)
    };

    PrimaryStudyIdsResult {
        extracted_ids: ExtractedStudyIds { doi, pmid, nct_ids },
        ambiguous_multi_nct_prose,
    }
}

/// Classifies a source into Chairside's 4-tier authority hierarchy
/// (`us_fda` 100 > `peer_reviewed_journal` 80 > `nci_society` 60 > `secondary` 40).
#[must_use]
pub fn classify_source_authority(
    url: &str,
    source_name: Option<&str>,
    source_kind: Option<&str>,
) -> AuthorityTier {
    let normalized = normalize_https_url(url);
    let hostname = Url::parse(&normalized)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    let bare_host = hostname.strip_prefix("www.").unwrap_or(&hostname);

    let s_name = source_name.unwrap_or("");
    let s_kind = source_kind.unwrap_or("");

    if bare_host == "fda.gov"
        || bare_host.ends_with(".fda.gov")
        || re_is_match(&US_FDA_SOURCE_RE, s_name)
    {
        return AuthorityTier::UsFda;
    }

    if matches!(s_kind, "pubmed_query" | "europe_pmc_query" | "pmc_oa_query")
        || host_matches(bare_host, PEER_REVIEWED_HOST_SUFFIXES)
        || re_is_match(&PEER_REVIEWED_SOURCE_RE, s_name)
    {
        return AuthorityTier::PeerReviewedJournal;
    }

    if host_matches(bare_host, NCI_SOCIETY_HOST_SUFFIXES)
        || re_is_match(&NCI_SOCIETY_SOURCE_RE, s_name)
    {
        return AuthorityTier::NciSociety;
    }

    AuthorityTier::Secondary
}

/// Kind of identifier backing a candidate's `story_cluster_key`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterIdentifierKind {
    Doi,
    Nct,
    Pmid,
    Url,
}

impl ClusterIdentifierKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Doi => "doi",
            Self::Nct => "nct",
            Self::Pmid => "pmid",
            Self::Url => "url",
        }
    }
}

/// Deduplication, clustering, study-ID, and authority classification bundle for a candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DedupeResult {
    pub dedupe_key: String,
    pub story_cluster_key: String,
    pub identifier_kind: ClusterIdentifierKind,
    pub normalized_url: String,
    pub extracted_ids: ExtractedStudyIds,
    pub authority_tier: AuthorityTier,
    pub authority_rank: u8,
}

/// Computes `dedupe_key` (`url:<sha256>`), `story_cluster_key` (`cluster:doi:...` > `cluster:nct:...`
/// > `cluster:pmid:...` > `cluster:url:...`), `extracted_ids`, and `authority_tier`.
#[must_use]
pub fn dedupe_for_candidate(
    url: &str,
    title: &str,
    text: &str,
    source_name: Option<&str>,
    source_kind: Option<&str>,
) -> DedupeResult {
    let normalized_url = normalize_https_url(url);
    let dedupe_target = canonicalize_url_for_dedupe(&normalized_url);
    let url_hash = sha256_hex(&dedupe_target);
    let dedupe_key = format!("url:{url_hash}");

    let primary = extract_primary_study_ids(url, title, text, source_kind);
    let authority_tier = classify_source_authority(url, source_name, source_kind);
    let authority_rank = authority_tier.rank();

    let (story_cluster_key, identifier_kind) = if let Some(ref doi) = primary.extracted_ids.doi {
        (format!("cluster:doi:{doi}"), ClusterIdentifierKind::Doi)
    } else if !primary.extracted_ids.nct_ids.is_empty()
        && !(primary.ambiguous_multi_nct_prose
            && matches!(
                authority_tier,
                AuthorityTier::Secondary | AuthorityTier::NciSociety
            ))
    {
        (
            format!("cluster:nct:{}", primary.extracted_ids.nct_ids[0]),
            ClusterIdentifierKind::Nct,
        )
    } else if let Some(ref pmid) = primary.extracted_ids.pmid {
        (format!("cluster:pmid:{pmid}"), ClusterIdentifierKind::Pmid)
    } else {
        (
            format!("cluster:url:{url_hash}"),
            ClusterIdentifierKind::Url,
        )
    };

    DedupeResult {
        dedupe_key,
        story_cluster_key,
        identifier_kind,
        normalized_url,
        extracted_ids: primary.extracted_ids,
        authority_tier,
        authority_rank,
    }
}

/// Outcome of comparing an existing cluster peer with an incoming candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterWinnerDecision {
    PromoteIncoming,
    KeepExisting,
}

/// Optional status and license-tier context passed to [`resolve_cluster_winner`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolveClusterWinnerOptions<'a> {
    pub existing_ingest_status: Option<&'a str>,
    pub existing_license_tier: Option<LicenseTier>,
    pub incoming_license_tier: Option<LicenseTier>,
}

/// Resolves whether an incoming candidate displaces an existing peer in the same `story_cluster_key`.
///
/// - Failed/rejected peers (`vetted_fail`, `vet_failed`, `rejected_prefilter`, `skipped_duplicate`)
///   never suppress a fresh incoming candidate.
/// - Higher `authority_rank` wins (`us_fda` 100 > `peer_reviewed_journal` 80 > `nci_society` 60 > `secondary` 40).
/// - Equal `authority_rank` breaks ties by `LicenseTier` (`PublicDomain` > `OpenAccess` > `Restricted`).
#[must_use]
pub fn resolve_cluster_winner(
    existing_rank: u8,
    incoming_rank: u8,
    options: ResolveClusterWinnerOptions<'_>,
) -> ClusterWinnerDecision {
    if let Some(status_raw) = options.existing_ingest_status
        && IngestStatus::from_wire(status_raw)
            .is_some_and(IngestStatus::is_non_suppressing_cluster_peer)
    {
        return ClusterWinnerDecision::PromoteIncoming;
    }

    if incoming_rank > existing_rank {
        return ClusterWinnerDecision::PromoteIncoming;
    }

    if incoming_rank == existing_rank {
        let existing_lic = options
            .existing_license_tier
            .map_or(0, LicenseTier::authority_tiebreak_rank);
        let incoming_lic = options
            .incoming_license_tier
            .map_or(0, LicenseTier::authority_tiebreak_rank);
        if incoming_lic > existing_lic {
            return ClusterWinnerDecision::PromoteIncoming;
        }
    }

    ClusterWinnerDecision::KeepExisting
}

const TITLE_SIMILARITY_STOPWORDS: &[&str] = &[
    "a",
    "an",
    "and",
    "approves",
    "approved",
    "approval",
    "adults",
    "adult",
    "advanced",
    "agency",
    "analysis",
    "announces",
    "associated",
    "based",
    "benefit",
    "by",
    "cancer",
    "carcinoma",
    "cell",
    "clinical",
    "combination",
    "data",
    "disease",
    "drug",
    "efficacy",
    "European",
    "fda",
    "final",
    "first",
    "follow",
    "for",
    "from",
    "grants",
    "granted",
    "human",
    "in",
    "interim",
    "line",
    "locally",
    "metastatic",
    "new",
    "news",
    "of",
    "on",
    "oncology",
    "open",
    "option",
    "outcomes",
    "overall",
    "patients",
    "phase",
    "plus",
    "positive",
    "previously",
    "primary",
    "randomized",
    "randomised",
    "receptor",
    "recommends",
    "recurrent",
    "refractory",
    "regimen",
    "regular",
    "relapsed",
    "release",
    "report",
    "results",
    "review",
    "safety",
    "shows",
    "study",
    "summary",
    "survival",
    "therapy",
    "the",
    "to",
    "treated",
    "treatment",
    "trial",
    "tumor",
    "tumour",
    "tumors",
    "tumours",
    "unresectable",
    "update",
    "versus",
    "vs",
    "with",
];

fn extract_numbered_trial_codes(text: &str) -> BTreeSet<String> {
    let mut codes = BTreeSet::new();
    for caps in re_captures_all(&NUMBERED_TRIAL_CODE_RE, text) {
        if let (Some(prefix), Some(num)) = (caps.get(1), caps.get(2)) {
            codes.insert(format!(
                "{}-{}",
                prefix.as_str().to_ascii_lowercase(),
                num.as_str().to_ascii_lowercase()
            ));
        }
    }
    codes
}

fn tokenize_clinical_title(title: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut tokens = BTreeSet::new();
    let mut drugs = BTreeSet::new();
    for m in re_find_all(&TITLE_WORD_TOKEN_RE, title) {
        let lower = m.as_str().to_ascii_lowercase();
        if lower.len() < 3 {
            continue;
        }
        if re_is_match(&DRUG_INN_TOKEN_RE, &lower) {
            drugs.insert(lower.clone());
        }
        if !TITLE_SIMILARITY_STOPWORDS
            .iter()
            .any(|sw| sw.eq_ignore_ascii_case(&lower))
        {
            tokens.insert(lower);
        }
    }
    (tokens, drugs)
}

/// Computes clinical token Jaccard similarity (`0.0..=1.0`) between two story titles.
#[must_use]
pub fn compute_title_jaccard_similarity(title_a: &str, title_b: &str) -> f64 {
    let (tokens_a, _) = tokenize_clinical_title(title_a);
    let (tokens_b, _) = tokenize_clinical_title(title_b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return 0.0;
    }
    let intersection = tokens_a.intersection(&tokens_b).count();
    let union = tokens_a.union(&tokens_b).count();
    if union == 0 {
        0.0
    } else {
        #[allow(clippy::cast_precision_loss)]
        {
            (intersection as f64) / (union as f64)
        }
    }
}

fn study_ids_conflict(a: &ExtractedStudyIds, b: &ExtractedStudyIds) -> bool {
    if let (Some(doi_a), Some(doi_b)) = (&a.doi, &b.doi)
        && !doi_a.eq_ignore_ascii_case(doi_b)
    {
        return true;
    }
    if let (Some(pmid_a), Some(pmid_b)) = (&a.pmid, &b.pmid)
        && pmid_a != pmid_b
    {
        return true;
    }
    !a.nct_ids.is_empty()
        && !b.nct_ids.is_empty()
        && !a
            .nct_ids
            .iter()
            .any(|na| b.nct_ids.iter().any(|nb| na.eq_ignore_ascii_case(nb)))
}

/// Returns `true` when two candidates have non-conflicting study IDs and represent the same
/// underlying drug approval or clinical trial report based on numbered trial codes (e.g.
/// `TROPION-Breast01`, `KEYNOTE-522`) or oncology INN drug + clinical title similarity.
#[must_use]
pub fn titles_represent_same_story(
    title_a: &str,
    ids_a: &ExtractedStudyIds,
    title_b: &str,
    ids_b: &ExtractedStudyIds,
) -> bool {
    if study_ids_conflict(ids_a, ids_b) {
        return false;
    }

    let codes_a = extract_numbered_trial_codes(title_a);
    let codes_b = extract_numbered_trial_codes(title_b);
    if !codes_a.is_empty() && !codes_b.is_empty() {
        let shared_code = codes_a.intersection(&codes_b).next().is_some();
        if !shared_code {
            return false;
        }
    }

    let (tokens_a, drugs_a) = tokenize_clinical_title(title_a);
    let (tokens_b, drugs_b) = tokenize_clinical_title(title_b);
    if tokens_a.is_empty() || tokens_b.is_empty() {
        return false;
    }

    let shared_tokens = tokens_a.intersection(&tokens_b).count();
    let union_tokens = tokens_a.union(&tokens_b).count();
    #[allow(clippy::cast_precision_loss)]
    let jaccard = if union_tokens == 0 {
        0.0
    } else {
        (shared_tokens as f64) / (union_tokens as f64)
    };

    // Case 1: Both titles cite the exact same numbered trial code (e.g. TROPION-Breast01)
    // and share clinical drug/indication context.
    if !codes_a.is_empty() && codes_a.intersection(&codes_b).next().is_some() {
        let shared_drug = !drugs_a.is_empty() && drugs_a.intersection(&drugs_b).next().is_some();
        if shared_drug || jaccard >= 0.45 {
            return true;
        }
    }

    // Case 2: Both titles name the same specific oncology drug INN and share high clinical
    // title token overlap (>= 4 shared substantive tokens and Jaccard >= 0.68), with no
    // conflicting numeric tokens (such as different supplement or trial numbers).
    let shared_drug = !drugs_a.is_empty() && drugs_a.intersection(&drugs_b).next().is_some();
    if shared_drug && shared_tokens >= 4 && jaccard >= 0.68 {
        let nums_a: BTreeSet<&String> = tokens_a
            .iter()
            .filter(|t| t.bytes().any(|b| b.is_ascii_digit()))
            .collect();
        let nums_b: BTreeSet<&String> = tokens_b
            .iter()
            .filter(|t| t.bytes().any(|b| b.is_ascii_digit()))
            .collect();
        if !nums_a.is_empty() && !nums_b.is_empty() && nums_a != nums_b {
            return false;
        }
        return true;
    }

    false
}

/// Returns `true` when `license` explicitly names a permissive open-access reuse license
/// (`CC BY`, `CC BY-SA`, `CC0`, `Public Domain`) without `NC` or `ND` restrictions.
#[must_use]
pub fn is_permissive_open_access_license(license: Option<&str>) -> bool {
    let Some(raw) = license else {
        return false;
    };
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return false;
    }
    if re_is_match(&RESTRICTIVE_CC_MODIFIER_RE, &collapsed) {
        return false;
    }
    re_is_match(&PERMISSIVE_OA_LICENSE_RE, &collapsed)
}

/// Returns `true` when `raw_url` belongs to a public-domain or open regulatory domain
/// (`fda.gov`, `cancer.gov`, `clinicaltrials.gov`, `ema.europa.eu`, `gov.uk`, `nice.org.uk`,
/// `canada.ca`, `cdc.gov`).
#[must_use]
pub fn is_public_domain_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    let bare = lower.strip_prefix("www.").unwrap_or(&lower);
    host_matches(bare, PUBLIC_DOMAIN_HOST_SUFFIXES)
}

/// Computes the 3-tier copyright / TDM classification (`PublicDomain`, `OpenAccess`, `Restricted`).
#[must_use]
pub fn compute_license_tier(
    url: &str,
    explicit_tier: Option<LicenseTier>,
    is_public_domain: Option<bool>,
    is_open_access: Option<bool>,
) -> LicenseTier {
    if let Some(tier) = explicit_tier {
        return tier;
    }
    if is_public_domain == Some(true) || is_public_domain_url(url) {
        return LicenseTier::PublicDomain;
    }
    if is_open_access == Some(true) {
        return LicenseTier::OpenAccess;
    }
    LicenseTier::Restricted
}

/// Computes the 14-day TDM retention purge timestamp (`ISO-8601 UTC`) for `Restricted` items,
/// or `None` for `PublicDomain` and `OpenAccess` items (`0004_pass3_hardening.sql`).
#[must_use]
pub fn compute_raw_text_purge_after(
    tier: LicenseTier,
    basis_time: DateTime<Utc>,
) -> Option<String> {
    if tier == LicenseTier::Restricted {
        let purge_at = basis_time + ChronoDuration::days(14);
        Some(purge_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
    } else {
        None
    }
}

/// Deterministically pre-classifies a candidate into one of the 13 canonical [`CancerTag`] values.
#[must_use]
pub fn preclassify_cancer_tag(title: &str, text: &str) -> CancerTag {
    let combined = format!("{title} {text}");
    if re_is_match(&SUPPORTIVE_CARE_TOPIC_RE, title)
        || (re_is_match(&SUPPORTIVE_CARE_TOPIC_RE, &combined)
            && !re_is_match(&BREAST_TOPIC_RE, title)
            && !re_is_match(&LUNG_TOPIC_RE, title))
    {
        return CancerTag::SupportiveCare;
    }

    let title_then_body: &[(&CompiledRegex, CancerTag)] = &[
        (&BREAST_TOPIC_RE, CancerTag::Breast),
        (&LUNG_TOPIC_RE, CancerTag::Lung),
        (&COLORECTAL_GI_TOPIC_RE, CancerTag::ColorectalAndGi),
        (&BLOOD_MARROW_TOPIC_RE, CancerTag::BloodAndMarrow),
        (&PROSTATE_TOPIC_RE, CancerTag::Prostate),
        (&GYNECOLOGIC_TOPIC_RE, CancerTag::Gynecologic),
        (&MELANOMA_TOPIC_RE, CancerTag::Melanoma),
        (&KIDNEY_BLADDER_TOPIC_RE, CancerTag::KidneyAndBladder),
        (&BRAIN_CNS_TOPIC_RE, CancerTag::BrainAndCns),
        (&HEAD_NECK_TOPIC_RE, CancerTag::HeadAndNeck),
        (&SARCOMA_TOPIC_RE, CancerTag::Sarcoma),
    ];

    for (re, tag) in title_then_body {
        if re_is_match(re, title) {
            return *tag;
        }
    }
    for (re, tag) in title_then_body {
        if re_is_match(re, &combined) {
            return *tag;
        }
    }

    CancerTag::OtherAndMultiCancer
}

/// Deterministically infers an [`EvidenceStage`] heuristic from `title`, `text`, and `url`.
#[must_use]
pub fn infer_evidence_stage_heuristic(title: &str, text: &str, url: &str) -> EvidenceStage {
    let combined = format!("{title} {text}");
    if url.to_ascii_lowercase().contains("fda.gov")
        || re_is_match(&REGULATORY_APPROVAL_HEURISTIC_RE, &combined)
    {
        return EvidenceStage::FdaApproval;
    }
    if re_is_match(&GUIDELINE_HEURISTIC_RE, &combined) {
        return EvidenceStage::SupportiveCareGuideline;
    }
    if re_is_match(&PHASE_3_HEURISTIC_RE, &combined) {
        return EvidenceStage::Phase3Trial;
    }
    if re_is_match(&PHASE_2_HEURISTIC_RE, &combined) {
        return EvidenceStage::Phase2Trial;
    }
    if re_is_match(&PHASE_1_HEURISTIC_RE, &combined) {
        return EvidenceStage::Phase1Trial;
    }
    EvidenceStage::RealWorldOutcomes
}

/// Deterministically infers a [`Jurisdiction`] heuristic from `url` and optional source metadata.
#[must_use]
pub fn infer_jurisdiction_heuristic(url: &str, source_jurisdiction: Option<&str>) -> Jurisdiction {
    if let Some(raw) = source_jurisdiction
        && let Some(parsed) = Jurisdiction::from_wire(raw.trim())
    {
        return parsed;
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains("fda.gov") {
        Jurisdiction::UsFda
    } else if lower.contains("ema.europa.eu") {
        Jurisdiction::EuEma
    } else if lower.contains("gov.uk") || lower.contains("nice.org.uk") {
        Jurisdiction::UkMhra
    } else if lower.contains("canada.ca") {
        Jurisdiction::HealthCanada
    } else {
        Jurisdiction::GlobalTrial
    }
}
