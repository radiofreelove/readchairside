//! Source registry models matching `public.sources` (including migration `0008` fetch health
//! telemetry columns) and the canonical multi-lane verified oncology source configuration catalog.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Canonical row shape of `public.sources` (`0001_initial_schema.sql` through `0008_pipeline_audit_fixes.sql`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRecord {
    pub id: String,
    pub name: String,
    pub feed_url: String,
    pub source_kind: String,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub is_general_feed: bool,
    #[serde(default)]
    pub is_guideline: bool,
    #[serde(default)]
    pub jurisdiction: Option<String>,
    #[serde(default)]
    pub requires_primary_doi: Option<bool>,
    #[serde(default)]
    pub last_fetched_at: Option<String>,
    #[serde(default)]
    pub last_attempted_at: Option<String>,
    #[serde(default)]
    pub last_fetch_status: Option<String>,
    #[serde(default)]
    pub last_fetch_error: Option<String>,
    #[serde(default)]
    pub consecutive_failures: Option<i32>,
    #[serde(default)]
    pub config: Option<Value>,
}

const fn default_true() -> bool {
    true
}

impl SourceRecord {
    /// Reads a string property from `self.config`.
    #[must_use]
    pub fn config_str(&self, key: &str) -> Option<&str> {
        self.config.as_ref()?.get(key)?.as_str()
    }

    /// Reads a boolean property from `self.config`.
    #[must_use]
    pub fn config_bool(&self, key: &str) -> Option<bool> {
        self.config.as_ref()?.get(key)?.as_bool()
    }

    /// Reads an integer property from `self.config`.
    #[must_use]
    pub fn config_i64(&self, key: &str) -> Option<i64> {
        self.config.as_ref()?.get(key)?.as_i64()
    }

    /// Returns `true` when `requires_primary_doi` is enabled on the row or in `config`.
    #[must_use]
    pub fn effective_requires_primary_doi(&self) -> bool {
        self.requires_primary_doi == Some(true)
            || self.config_bool("requires_primary_doi") == Some(true)
    }
}

/// Returns the canonical Pass 4 multi-lane verified oncology & supportive-care source registry
/// (`supabase/seed/0001_sources_and_sample_stories.sql`), used for `--dry-run` offline fallback
/// and parity tests across all 4 clinical ingestion lanes:
/// 1. Regulatory & Safety (`US_FDA`, `openFDA`, `EU_EMA`, `HEALTH_CANADA`, `UK_MHRA`)
/// 2. Peer-Reviewed Literature (`PubMed`, `NCBI PMC OA`, `Europe PMC`, `Crossref`)
/// 3. Clinical Trial Results Registry (`ClinicalTrials.gov v2`)
/// 4. Public-Health Institutes & Oncology Societies (`NCI`, `ESMO`, `MASCC`)
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn default_verified_source_registry() -> Vec<SourceRecord> {
    vec![
        // Lane 1: Peer-Reviewed Literature (PubMed, NCBI PMC OA, Europe PMC)
        SourceRecord {
            id: String::from("src-pubmed-1a-cochrane"),
            name: String::from(
                "PubMed Tier 1A Completed Cochrane Oncology & Supportive Care Reviews",
            ),
            feed_url: String::from(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%22Cochrane%20Database%20Syst%20Rev%22%5Bta%5D%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%22Humans%22%5BMeSH%5D%20NOT%20%22protocol%22%5Bti%5D%20NOT%20%22withdrawn%22%5Bti%5D",
            ),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"tier": "1A", "reldate": 45, "reldate_days": 45, "datetype": "edat"}),
            ),
        },
        SourceRecord {
            id: String::from("src-pubmed-1b-clinical"),
            name: String::from("PubMed Tier 1B Clinical Oncology Journals"),
            feed_url: String::from(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D",
            ),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"tier": "1B", "reldate": 45, "reldate_days": 45, "datetype": "edat"}),
            ),
        },
        SourceRecord {
            id: String::from("src-pubmed-1c-supportive"),
            name: String::from("PubMed Tier 1C Supportive Care Journals"),
            feed_url: String::from(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28%22Neoplasms%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Agents%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Antineoplastic%20Combined%20Chemotherapy%20Protocols%2Fadverse%20effects%22%5BMeSH%5D%20OR%20%22Chemotherapy-Induced%20Febrile%20Neutropenia%22%5BMeSH%5D%29%20AND%20%28%22Randomized%20Controlled%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20II%22%5Bpt%5D%20OR%20%22Clinical%20Trial%2C%20Phase%20III%22%5Bpt%5D%20OR%20%22Practice%20Guideline%22%5Bpt%5D%20OR%20%22Guideline%22%5Bpt%5D%20OR%20%22Systematic%20Review%22%5Bpt%5D%20OR%20%22Meta-Analysis%22%5Bpt%5D%29%20AND%20%22Humans%22%5BMeSH%5D",
            ),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"tier": "1C", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}),
            ),
        },
        SourceRecord {
            id: String::from("src-pubmed-1b-epub"),
            name: String::from("PubMed Tier 1B-Epub Clinical Oncology Ahead-of-Print"),
            feed_url: String::from(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22N%20Engl%20J%20Med%22%5Bta%5D%20OR%20%22Lancet%22%5Bta%5D%20OR%20%22JAMA%22%5Bta%5D%20OR%20%22BMJ%22%5Bta%5D%20OR%20%22Lancet%20Oncol%22%5Bta%5D%20OR%20%22J%20Clin%20Oncol%22%5Bta%5D%20OR%20%22JAMA%20Oncol%22%5Bta%5D%20OR%20%22Ann%20Oncol%22%5Bta%5D%20OR%20%22Blood%22%5Bta%5D%20OR%20%22Lancet%20Haematol%22%5Bta%5D%20OR%20%22Nat%20Med%22%5Bta%5D%20OR%20%22J%20Natl%20Compr%20Canc%20Netw%22%5Bta%5D%20OR%20%22J%20Natl%20Cancer%20Inst%22%5Bta%5D%20OR%20%22CA%20Cancer%20J%20Clin%22%5Bta%5D%20OR%20%22J%20Thorac%20Oncol%22%5Bta%5D%20OR%20%22Neuro%20Oncol%22%5Bta%5D%20OR%20%22Eur%20J%20Cancer%22%5Bta%5D%20OR%20%22Blood%20Adv%22%5Bta%5D%20OR%20%22J%20Immunother%20Cancer%22%5Bta%5D%20OR%20%22Nat%20Cancer%22%5Bta%5D%20OR%20%22NEJM%20Evid%22%5Bta%5D%20OR%20%22ESMO%20Open%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22JCO%20Glob%20Oncol%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22carcinoma%22%5Btiab%5D%20OR%20%22leukemia%22%5Btiab%5D%20OR%20%22lymphoma%22%5Btiab%5D%20OR%20%22myeloma%22%5Btiab%5D%20OR%20%22melanoma%22%5Btiab%5D%20OR%20%22sarcoma%22%5Btiab%5D%20OR%20%22glioma%22%5Btiab%5D%20OR%20%22tumor%22%5Btiab%5D%20OR%20%22tumour%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22immunotherapy%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29",
            ),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"tier": "1B-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat"}),
            ),
        },
        SourceRecord {
            id: String::from("src-pubmed-1c-epub"),
            name: String::from("PubMed Tier 1C-Epub Supportive Care Ahead-of-Print"),
            feed_url: String::from(
                "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=pub_date&reldate=45&datetype=edat&retmax=25&term=%28%22Support%20Care%20Cancer%22%5Bta%5D%20OR%20%22J%20Pain%20Symptom%20Manage%22%5Bta%5D%20OR%20%22JCO%20Oncol%20Pract%22%5Bta%5D%20OR%20%22Oncol%20Nurs%20Forum%22%5Bta%5D%20OR%20%22Clin%20J%20Oncol%20Nurs%22%5Bta%5D%20OR%20%22BMJ%20Support%20Palliat%20Care%22%5Bta%5D%20OR%20%22J%20Palliat%20Med%22%5Bta%5D%20OR%20%22Palliat%20Med%22%5Bta%5D%20OR%20%22J%20Cancer%20Surviv%22%5Bta%5D%20OR%20%22Psychooncology%22%5Bta%5D%29%20AND%20%28publisher%5Bsb%5D%20OR%20inprocess%5Bsb%5D%29%20AND%20%28%22cancer%22%5Btiab%5D%20OR%20%22oncology%22%5Btiab%5D%20OR%20%22chemotherapy%22%5Btiab%5D%20OR%20%22radiation%22%5Btiab%5D%20OR%20%22palliative%22%5Btiab%5D%20OR%20%22supportive%20care%22%5Btiab%5D%20OR%20%22survivorship%22%5Btiab%5D%20OR%20%22neutropenia%22%5Btiab%5D%20OR%20%22nausea%22%5Btiab%5D%20OR%20%22neuropathy%22%5Btiab%5D%20OR%20%22pain%22%5Btiab%5D%20OR%20%22fatigue%22%5Btiab%5D%29%20AND%20%28%22randomized%22%5Btiab%5D%20OR%20%22randomised%22%5Btiab%5D%20OR%20%22phase%202%22%5Btiab%5D%20OR%20%22phase%20II%22%5Btiab%5D%20OR%20%22phase%203%22%5Btiab%5D%20OR%20%22phase%20III%22%5Btiab%5D%20OR%20%22clinical%20trial%22%5Btiab%5D%20OR%20%22systematic%20review%22%5Btiab%5D%20OR%20%22meta-analysis%22%5Btiab%5D%20OR%20%22guideline%22%5Btiab%5D%29",
            ),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"tier": "1C-Epub", "lane": "epub_ahead_of_print", "reldate": 45, "reldate_days": 45, "datetype": "edat", "is_supportive_care": true}),
            ),
        },
        SourceRecord {
            id: String::from("src-pmc-oa"),
            name: String::from("NCBI PMC Open-Access Oncology & Supportive Care"),
            feed_url: String::from("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi"),
            source_kind: String::from("pubmed_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({
                "adapter": "pmc_oa_query",
                "db": "pmc",
                "reldate": 45,
                "reldate_days": 45,
                "datetype": "edat",
                "retmax": 15,
                "open_access_only": true,
                "license_filter": "(\"cc by license\"[Filter] OR \"cc0 license\"[Filter])",
                "journals": [
                    "Lancet Oncol", "J Clin Oncol", "JAMA Oncol", "Ann Oncol", "Nat Med",
                    "NEJM Evid", "ESMO Open", "JCO Oncol Pract", "J Immunother Cancer",
                    "Blood Adv", "Support Care Cancer", "J Pain Symptom Manage"
                ]
            })),
        },
        SourceRecord {
            id: String::from("src-europe-pmc"),
            name: String::from("Europe PMC Open Access Oncology API"),
            feed_url: String::from(
                "https://www.ebi.ac.uk/europepmc/webservices/rest/search?synonym=FALSE&query=(SRC%3AMED)%20AND%20(OPEN_ACCESS%3AY)%20AND%20(LICENSE%3A%22cc%20by%22%20OR%20LICENSE%3A%22cc0%22)%20AND%20(PUB_TYPE%3A%22Randomized%20Controlled%20Trial%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20III%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%2C%20Phase%20II%22%20OR%20PUB_TYPE%3A%22Clinical%20Trial%22%20OR%20PUB_TYPE%3A%22Practice%20Guideline%22%20OR%20PUB_TYPE%3A%22Guideline%22)%20AND%20(TITLE%3A(cancer%20OR%20carcinoma%20OR%20oncology%20OR%20tumor%20OR%20tumour%20OR%20leukemia%20OR%20leukaemia%20OR%20lymphoma%20OR%20myeloma%20OR%20melanoma%20OR%20sarcoma%20OR%20glioma%20OR%20chemotherapy%20OR%20immunotherapy%20OR%20%22supportive%20care%22%20OR%20palliative))",
            ),
            source_kind: String::from("europe_pmc_query"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({
                "open_access_only": true,
                "synonym": false,
                "query_filter": "OPEN_ACCESS:Y",
                "query": "(SRC:MED) AND (OPEN_ACCESS:Y) AND (LICENSE:\"cc by\" OR LICENSE:\"cc0\") AND (PUB_TYPE:\"Randomized Controlled Trial\" OR PUB_TYPE:\"Clinical Trial, Phase III\" OR PUB_TYPE:\"Clinical Trial, Phase II\" OR PUB_TYPE:\"Clinical Trial\" OR PUB_TYPE:\"Practice Guideline\" OR PUB_TYPE:\"Guideline\") AND (TITLE:(cancer OR carcinoma OR oncology OR tumor OR tumour OR leukemia OR leukaemia OR lymphoma OR myeloma OR melanoma OR sarcoma OR glioma OR chemotherapy OR immunotherapy OR \"supportive care\" OR palliative))",
                "pubmed_fallback": true,
                "result_type": "core",
                "page_size": 25
            })),
        },
        // Lane 2: Regulatory & Safety (FDA, openFDA, EMA, Health Canada, UK MHRA)
        SourceRecord {
            id: String::from("src-fda-oncology-html"),
            name: String::from("FDA Oncology / Hematologic Approval Notifications"),
            feed_url: String::from(
                "https://www.fda.gov/drugs/cancer-approvals/oncology-cancerhematologic-malignancies-approval-notifications",
            ),
            source_kind: String::from("html"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"page_type": "fda_oncology_approvals"})),
        },
        SourceRecord {
            id: String::from("src-fda-biologics-rss"),
            name: String::from("FDA Biologics RSS"),
            feed_url: String::from(
                "https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/biologics/rss.xml",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({})),
        },
        SourceRecord {
            id: String::from("src-fda-press-rss"),
            name: String::from("FDA Press Releases RSS"),
            feed_url: String::from(
                "https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/press-releases/rss.xml",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({})),
        },
        SourceRecord {
            id: String::from("src-fda-medwatch-rss"),
            name: String::from("FDA MedWatch Safety Alerts RSS"),
            feed_url: String::from(
                "https://www.fda.gov/about-fda/contact-fda/stay-informed/rss-feeds/medwatch/rss.xml",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"safety_alerts": true})),
        },
        SourceRecord {
            id: String::from("src-openfda-approvals"),
            name: String::from("openFDA Drug Approvals API"),
            feed_url: String::from("https://api.fda.gov/drug/drugsfda.json"),
            source_kind: String::from("api"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({
                "application_prefixes": ["NDA", "BLA"],
                "submission_types": ["ORIG", "SUPPL"],
                "submission_status": "AP",
                "enrichment_endpoint": "https://api.fda.gov/drug/label.json"
            })),
        },
        SourceRecord {
            id: String::from("src-openfda-shortages"),
            name: String::from("openFDA Drug Shortages API"),
            feed_url: String::from(
                "https://api.fda.gov/drug/shortages.json?sort=update_date:desc&limit=100",
            ),
            source_kind: String::from("api"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"is_supportive_care": true, "topic": "drug_shortages"})),
        },
        SourceRecord {
            id: String::from("src-ema-news-rss"),
            name: String::from("European Medicines Agency (EMA) New Human Medicines & News RSS"),
            feed_url: String::from("https://www.ema.europa.eu/en/news.xml"),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("EU_EMA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"regulator": "EMA"})),
        },
        SourceRecord {
            id: String::from("src-ema-epar-rss"),
            name: String::from("EMA New Human Medicines (EPAR)"),
            feed_url: String::from("https://www.ema.europa.eu/en/human-medicine-new.xml"),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("EU_EMA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"regulator": "EMA", "feed_type": "epar_new_human_medicines"})),
        },
        SourceRecord {
            id: String::from("src-health-canada-alerts"),
            name: String::from("Health Canada Health Product Alerts & Recalls"),
            feed_url: String::from(
                "https://recalls-rappels.canada.ca/en/feed/health-products-alerts-recalls",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("HEALTH_CANADA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"regulator": "Health Canada", "safety_alerts": true})),
        },
        SourceRecord {
            id: String::from("src-mhra-atom"),
            name: String::from("UK MHRA Drug Safety Update Atom Feed"),
            feed_url: String::from("https://www.gov.uk/drug-safety-update.atom"),
            source_kind: String::from("atom"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("UK_MHRA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"regulator": "MHRA", "safety_alerts": true})),
        },
        SourceRecord {
            id: String::from("src-mhra-oncology-search"),
            name: String::from("UK MHRA Oncology & Safety Search API"),
            feed_url: String::from(
                "https://www.gov.uk/api/search.json?q=cancer+OR+oncology+OR+tumour+OR+leukaemia+OR+lymphoma+OR+myeloma+OR+carcinoma&filter_organisations=medicines-and-healthcare-products-regulatory-agency&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp",
            ),
            source_kind: String::from("api"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("UK_MHRA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"adapter": "gov_uk_search_api", "regulator": "MHRA"})),
        },
        SourceRecord {
            id: String::from("src-mhra-dsu-search"),
            name: String::from("UK MHRA Drug Safety Update JSON API"),
            feed_url: String::from(
                "https://www.gov.uk/api/search.json?filter_format=drug_safety_update&order=-public_timestamp&count=15&fields=title,link,description,public_timestamp",
            ),
            source_kind: String::from("gov_uk_search_api"),
            active: true,
            is_general_feed: true,
            is_guideline: false,
            jurisdiction: Some(String::from("UK_MHRA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"adapter": "gov_uk_search_api", "regulator": "MHRA"})),
        },
        // Lane 3: ClinicalTrials.gov v2 Completed Phase 3 Results
        SourceRecord {
            id: String::from("src-ctgov-phase3"),
            name: String::from("ClinicalTrials.gov Completed Phase 3 API"),
            feed_url: String::from("https://clinicaltrials.gov/api/v2/studies"),
            source_kind: String::from("api"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({
                "active_ingestion": true,
                "nct_verification": true
            })),
        },
        // Lane 4: NCI Public-Health & Oncology Societies (ESMO, MASCC)
        SourceRecord {
            id: String::from("src-nci-currents"),
            name: String::from("NCI Cancer Currents RSS"),
            feed_url: String::from(
                "https://www.cancer.gov/publishedcontent/rss/news-events/cancer-currents-blog.rss",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({})),
        },
        SourceRecord {
            id: String::from("src-nci-news"),
            name: String::from("NCI News Releases RSS"),
            feed_url: String::from(
                "https://www.cancer.gov/publishedcontent/rss/syndication/rss/ncinewsreleases.rss",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({})),
        },
        SourceRecord {
            id: String::from("src-nci-crchd"),
            name: String::from("NCI Cancer Health Disparities & Survivorship Blog RSS"),
            feed_url: String::from(
                "https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/crchd/blog.rss",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("US_FDA")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"publisher": "NCI", "is_supportive_care": true})),
        },
        SourceRecord {
            id: String::from("src-nci-cgh"),
            name: String::from("NCI Center for Global Health Oncology Blog RSS"),
            feed_url: String::from(
                "https://www.cancer.gov/PublishedContent/RSS/about-nci/organization/cgh/blog.rss",
            ),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(false),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"publisher": "NCI"})),
        },
        SourceRecord {
            id: String::from("src-esmo-news"),
            name: String::from("ESMO Oncology News RSS"),
            feed_url: String::from("https://www.esmo.org/rss/feed/esmo-news"),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("EU_EMA")),
            requires_primary_doi: Some(true),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(json!({"discovery_signal_only": true, "requires_primary_doi": true})),
        },
        SourceRecord {
            id: String::from("src-mascc-news"),
            name: String::from("MASCC Supportive Care RSS"),
            feed_url: String::from("https://mascc.org/feed/"),
            source_kind: String::from("rss"),
            active: true,
            is_general_feed: false,
            is_guideline: false,
            jurisdiction: Some(String::from("GLOBAL_TRIAL")),
            requires_primary_doi: Some(true),
            last_fetched_at: None,
            last_attempted_at: None,
            last_fetch_status: None,
            last_fetch_error: None,
            consecutive_failures: Some(0),
            config: Some(
                json!({"discovery_signal_only": true, "requires_primary_doi": true, "is_supportive_care": true}),
            ),
        },
    ]
}
