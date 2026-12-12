#![forbid(unsafe_code)]

//! Comprehensive Phase 3 parity & regression suite for `chairside-pipeline`:
//! SSRF blocking, XML/JSON/HTML feed adapters, `0273c97` FDA Akamai 401 retry & 300ms spacing,
//! multi-source clustering (DOI/NCT/PMID + drug/trial title similarity), DSMB positive-efficacy
//! carveout, `$0` free-tier closed-access copyright guard, Gemini structured response parsing,
//! FDA Withdrawn Accelerated Approvals HTML scraping, and `--dry-run` zero-write guarantee.

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chairside_pipeline::dedupe::{
    ClusterIdentifierKind, ClusterWinnerDecision, ResolveClusterWinnerOptions,
    canonicalize_url_for_dedupe, compute_license_tier, compute_raw_text_purge_after,
    dedupe_for_candidate, extract_primary_study_ids, is_permissive_open_access_license,
    preclassify_cancer_tag, resolve_cluster_winner, strip_non_primary_sections,
    titles_represent_same_story,
};
use chairside_pipeline::error::PipelineError;
use chairside_pipeline::http::{
    BoxFuture, CHAIRSIDE_USER_AGENT, DnsLookup, HttpMethod, HttpRequest, HttpResponse,
    HttpTransport, NoopSleeper, SafeFetchOptions, Sleeper, SsrfSafeDnsResolver,
    is_private_or_reserved_ipv4, is_private_or_reserved_ipv6, safe_fetch, validate_public_hostname,
    validate_public_https_url,
};
use chairside_pipeline::ingest::{
    AdapterContext, ExpectedContentKind, FeedItem, IngestOptions, is_html_bot_wall,
    parse_clinical_trials_response, parse_crossref_works_response, parse_fda_approval_html,
    parse_feed_xml, parse_gov_uk_search_response, parse_health_canada_noc_response,
    parse_openfda_shortages_response, parse_pmc_efetch_xml, parse_pubmed_efetch_xml,
    plan_ingestion, resolve_ema_epar_authorization_date, run_ingest, strip_html,
};
use chairside_pipeline::integrity::{is_positive_efficacy_termination, resolve_nct_ids_from_pmid};
use chairside_pipeline::prompt::{CandidatePromptInput, build_science_editor_user_prompt};
use chairside_pipeline::retractions::{
    FDA_SHORTAGE_RESOLVED_NOTE, FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL, PublishedStorySweepRow,
    RetractionOptions, check_url_https_liveness, fetch_fda_withdrawn_approvals,
    match_fda_withdrawn_approval, parse_fda_withdrawn_approvals_html, run_check_retractions,
};
use chairside_pipeline::sources::{SourceRecord, default_verified_source_registry};
use chairside_pipeline::supabase::{
    InsertOptions, SupabaseConfig, SupabaseRestClient, SupabaseStore,
};
use chairside_pipeline::vet::{
    CandidateExtractedIds, HttpScienceEditorModelCaller, LlmConfig, LlmError, ModelCaller,
    VetCandidateDeps, VetCandidateRow, VetOptions, has_explicit_raw_text_purge_override,
    is_europe_pmc_open_access_rescue_eligible, parse_llm_http_response_payload,
    prioritize_candidates_by_license_tier, resolve_gemini_endpoint_url, run_vet, vet_candidate,
};
use chairside_types::{
    ApprovalPathway, AuthorityTier, CancerTag, EditorialStatus, EvidenceStage, ExtractedStudyIds,
    FREE_TIER_CT_GOV_GROUNDING_NOTE, FREE_TIER_MANUAL_DRAFT_REASON, IngestStatus, Jurisdiction,
    LicenseTier, ScienceEditorOutput,
};
use chrono::{TimeZone, Utc};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

// ---------------------------------------------------------------------------
// Deterministic Test Doubles (Transport, DNS, Sleeper, SupabaseStore)
// ---------------------------------------------------------------------------

struct MockDnsLookup {
    mapping: BTreeMap<String, Vec<SocketAddr>>,
}

impl DnsLookup for MockDnsLookup {
    fn lookup<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Result<Vec<SocketAddr>, String>> {
        let res = self
            .mapping
            .get(&host.to_ascii_lowercase())
            .cloned()
            .ok_or_else(|| format!("host not found: {host}"));
        Box::pin(async move { res })
    }
}

#[derive(Default)]
struct RecordingSleeper {
    recorded_ms: Mutex<Vec<u64>>,
}

impl RecordingSleeper {
    fn snapshot(&self) -> Vec<u64> {
        match self.recorded_ms.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

impl Sleeper for RecordingSleeper {
    fn sleep_ms(&self, ms: u64) -> BoxFuture<'_, ()> {
        if let Ok(mut g) = self.recorded_ms.lock() {
            g.push(ms);
        }
        Box::pin(async {})
    }
}

type RouteHandler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, PipelineError> + Send + Sync>;

#[derive(Default)]
struct MockHttpTransport {
    recorded: Mutex<Vec<HttpRequest>>,
    queues: Mutex<BTreeMap<String, VecDeque<Result<HttpResponse, PipelineError>>>>,
    fallback: Option<RouteHandler>,
}

impl MockHttpTransport {
    fn new() -> Self {
        Self::default()
    }

    fn with_fallback<F>(mut self, f: F) -> Self
    where
        F: Fn(&HttpRequest) -> Result<HttpResponse, PipelineError> + Send + Sync + 'static,
    {
        self.fallback = Some(Box::new(f));
        self
    }

    fn enqueue(&self, url: &str, res: Result<HttpResponse, PipelineError>) {
        if let Ok(mut g) = self.queues.lock() {
            g.entry(url.to_owned()).or_default().push_back(res);
        }
    }

    fn ok_response(url: &str, content_type: &str, body: impl Into<String>) -> HttpResponse {
        let mut headers = BTreeMap::new();
        headers.insert(String::from("content-type"), content_type.to_owned());
        HttpResponse {
            status: 200,
            headers,
            body: body.into(),
            final_url: url.to_owned(),
        }
    }

    fn status_response(
        url: &str,
        status: u16,
        extra_headers: &[(&str, &str)],
        body: impl Into<String>,
    ) -> HttpResponse {
        let mut headers = BTreeMap::new();
        for (k, v) in extra_headers {
            headers.insert((*k).to_ascii_lowercase(), (*v).to_owned());
        }
        HttpResponse {
            status,
            headers,
            body: body.into(),
            final_url: url.to_owned(),
        }
    }

    fn recorded_requests(&self) -> Vec<HttpRequest> {
        match self.recorded.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

impl HttpTransport for MockHttpTransport {
    fn send_single_hop<'a>(
        &'a self,
        req: HttpRequest,
    ) -> BoxFuture<'a, Result<HttpResponse, PipelineError>> {
        if let Ok(mut g) = self.recorded.lock() {
            g.push(req.clone());
        }
        let queued = self
            .queues
            .lock()
            .ok()
            .and_then(|mut g| g.get_mut(&req.url)?.pop_front());
        let outcome = if let Some(res) = queued {
            res
        } else if let Some(ref fb) = self.fallback {
            fb(&req)
        } else {
            Ok(Self::status_response(&req.url, 404, &[], "not mocked"))
        };
        Box::pin(async move { outcome })
    }
}

#[derive(Debug, Clone)]
struct RecordedDbMutation {
    op: &'static str,
    target: String,
    query_or_conflict: String,
    payload: Value,
}

#[derive(Default)]
struct MockSupabaseStore {
    dry_run: bool,
    select_responses: Mutex<BTreeMap<String, Value>>,
    rpc_responses: Mutex<BTreeMap<String, Value>>,
    mutations: Mutex<Vec<RecordedDbMutation>>,
}

impl MockSupabaseStore {
    fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            ..Self::default()
        }
    }

    fn set_table_rows(&self, table: &str, rows: Value) {
        if let Ok(mut g) = self.select_responses.lock() {
            g.insert(table.to_owned(), rows);
        }
    }

    fn set_rpc_result(&self, fn_name: &str, val: Value) {
        if let Ok(mut g) = self.rpc_responses.lock() {
            g.insert(fn_name.to_owned(), val);
        }
    }

    fn recorded_mutations(&self) -> Vec<RecordedDbMutation> {
        match self.mutations.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

impl SupabaseStore for MockSupabaseStore {
    fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    fn select_raw<'a>(
        &'a self,
        table: &'a str,
        _query: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        let val = self
            .select_responses
            .lock()
            .ok()
            .and_then(|g| g.get(table).cloned())
            .unwrap_or_else(|| Value::Array(Vec::new()));
        Box::pin(async move { Ok(val) })
    }

    fn insert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        options: InsertOptions,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        if !self.dry_run
            && let Ok(mut g) = self.mutations.lock()
        {
            g.push(RecordedDbMutation {
                op: "insert",
                target: table.to_owned(),
                query_or_conflict: options.on_conflict.unwrap_or_default(),
                payload: rows,
            });
        }
        Box::pin(async { Ok(Value::Array(Vec::new())) })
    }

    fn upsert_raw<'a>(
        &'a self,
        table: &'a str,
        rows: Value,
        on_conflict: &'a str,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        if !self.dry_run
            && let Ok(mut g) = self.mutations.lock()
        {
            g.push(RecordedDbMutation {
                op: "upsert",
                target: table.to_owned(),
                query_or_conflict: on_conflict.to_owned(),
                payload: rows,
            });
        }
        Box::pin(async { Ok(json!([{ "id": "story-upserted-1" }])) })
    }

    fn update_raw<'a>(
        &'a self,
        table: &'a str,
        query: &'a str,
        patch: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        if !self.dry_run
            && let Ok(mut g) = self.mutations.lock()
        {
            g.push(RecordedDbMutation {
                op: "update",
                target: table.to_owned(),
                query_or_conflict: query.to_owned(),
                payload: patch,
            });
        }
        Box::pin(async { Ok(Value::Array(Vec::new())) })
    }

    fn rpc_raw<'a>(
        &'a self,
        fn_name: &'a str,
        args: Value,
    ) -> BoxFuture<'a, Result<Value, PipelineError>> {
        if !self.dry_run
            && let Ok(mut g) = self.mutations.lock()
        {
            g.push(RecordedDbMutation {
                op: "rpc",
                target: fn_name.to_owned(),
                query_or_conflict: String::new(),
                payload: args,
            });
        }
        let val = self
            .rpc_responses
            .lock()
            .ok()
            .and_then(|g| g.get(fn_name).cloned())
            .unwrap_or(Value::Null);
        Box::pin(async move { Ok(val) })
    }
}

// ---------------------------------------------------------------------------
// 1. SSRF Blocking, DNS Rebinding Guard & Redirect Hop Limit Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ssrf_guard_blocks_non_https_private_cgnat_ula_mapped_metadata_and_dns_rebinding()
-> TestResult {
    assert!(CHAIRSIDE_USER_AGENT.contains("mailto=editorial@readchairside.com"));

    // Scheme & credential rejections
    for forbidden_url in [
        "http://www.fda.gov/drugs",
        "file:///etc/passwd",
        "ftp://ftp.ncbi.nlm.nih.gov/pub",
        "https://user:secret@www.fda.gov/drugs",
        "https://localhost/admin",
        "https://api.internal/v1",
        "https://service.local/health",
        "https://intranet/feed.xml",
        "https://127.0.0.1/secret",
        "https://10.0.0.1/secret",
        "https://172.16.31.5/secret",
        "https://192.168.1.10/secret",
        "https://100.64.0.1/cgnat",
        "https://100.127.255.254/cgnat-end",
        "https://169.254.169.254/latest/meta-data/",
        "https://0.0.0.0/",
        "https://224.0.0.1/",
        "https://[::1]/",
        "https://[::]/",
        "https://[fc00::1]/",
        "https://[fd00:ec2::254]/",
        "https://[fe80::1]/",
        "https://[::ffff:127.0.0.1]/",
        "https://[::ffff:169.254.169.254]/",
        "https://[64:ff9b::10.0.0.1]/",
    ] {
        assert!(
            validate_public_https_url(forbidden_url).is_err(),
            "expected SSRF guard to reject {forbidden_url}"
        );
    }

    // Boundary checks on CGNAT (100.64.0.0/10) and public addresses
    assert!(!is_private_or_reserved_ipv4(Ipv4Addr::new(
        100, 63, 255, 255
    )));
    assert!(is_private_or_reserved_ipv4(Ipv4Addr::new(100, 64, 0, 1)));
    assert!(is_private_or_reserved_ipv4(Ipv4Addr::new(
        100, 127, 255, 255
    )));
    assert!(!is_private_or_reserved_ipv4(Ipv4Addr::new(100, 128, 0, 1)));
    assert!(!is_private_or_reserved_ipv4(Ipv4Addr::new(1, 1, 1, 1)));
    assert!(!is_private_or_reserved_ipv6(
        "2606:4700:4700::1111".parse::<Ipv6Addr>()?
    ));
    assert!(validate_public_hostname("www.fda.gov").is_ok());

    // DNS rebinding check: public domain resolving to cloud metadata or CGNAT must fail closed
    let mut dns_map = BTreeMap::new();
    dns_map.insert(
        String::from("rebind-metadata.example.com"),
        vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            443,
        )],
    );
    dns_map.insert(
        String::from("rebind-cgnat.example.com"),
        vec![
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 64, 10, 20)), 443),
        ],
    );
    dns_map.insert(
        String::from("public-ok.example.com"),
        vec![SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
            443,
        )],
    );
    let resolver = SsrfSafeDnsResolver::new(Arc::new(MockDnsLookup { mapping: dns_map }));
    assert!(
        resolver
            .resolve_public_addrs("rebind-metadata.example.com")
            .await
            .is_err()
    );
    assert!(
        resolver
            .resolve_public_addrs("rebind-cgnat.example.com")
            .await
            .is_err()
    );
    assert_eq!(
        resolver
            .resolve_public_addrs("public-ok.example.com")
            .await?
            .len(),
        1
    );

    // Redirect hop validation: HTTP downgrade blocked, private target blocked, max_redirects = 3 enforced
    let transport = MockHttpTransport::new();
    transport.enqueue(
        "https://journal.example.org/start-downgrade",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/start-downgrade",
            302,
            &[("Location", "http://journal.example.org/insecure")],
            "",
        )),
    );
    let downgrade_err = safe_fetch(
        &transport,
        HttpRequest::get("https://journal.example.org/start-downgrade"),
        SafeFetchOptions::default(),
    )
    .await;
    assert!(matches!(downgrade_err, Err(PipelineError::UnsafeUrl(_))));

    transport.enqueue(
        "https://journal.example.org/hop0",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/hop0",
            302,
            &[("Location", "https://journal.example.org/hop1")],
            "",
        )),
    );
    transport.enqueue(
        "https://journal.example.org/hop1",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/hop1",
            302,
            &[("Location", "https://journal.example.org/hop2")],
            "",
        )),
    );
    transport.enqueue(
        "https://journal.example.org/hop2",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/hop2",
            302,
            &[("Location", "https://journal.example.org/hop3")],
            "",
        )),
    );
    transport.enqueue(
        "https://journal.example.org/hop3",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/hop3",
            302,
            &[("Location", "https://journal.example.org/hop4")],
            "",
        )),
    );
    let hop_limit_err = safe_fetch(
        &transport,
        HttpRequest::get("https://journal.example.org/hop0"),
        SafeFetchOptions::default(),
    )
    .await;
    assert!(matches!(hop_limit_err, Err(PipelineError::UnsafeUrl(_))));

    Ok(())
}

// ---------------------------------------------------------------------------
// 2. XML / Atom / RSS / RDF / JSON / HTML Feed Parsing & 0273c97 Hardenings
// ---------------------------------------------------------------------------

#[test]
fn xml_json_html_parsers_and_inequality_preservation_match_reference() -> TestResult {
    // Verified 4-lane default source registry sanity check
    let registry = default_verified_source_registry();
    assert!(registry.len() >= 20);
    for src in &registry {
        assert!(validate_public_https_url(&src.feed_url).is_ok());
    }

    // strip_html must preserve clinical `<` and `>=` inequalities
    let cleaned = strip_html(
        "<p>Median OS was 24.6 vs 18.1 months (HR 0.68; p &lt; 0.0001) in adults &gt;= 65 years.</p>",
    );
    assert_eq!(
        cleaned,
        "Median OS was 24.6 vs 18.1 months (HR 0.68; p < 0.0001) in adults >= 65 years."
    );

    // Bot-wall detection
    assert!(is_html_bot_wall(
        "<html><head><title>Just a moment...</title></head><body>cf-browser-verification</body></html>",
        Some("text/html"),
        ExpectedContentKind::Xml
    ));

    // RSS 2.0 + EMA EPAR European DD/MM/YYYY authorization date override
    let ema_rss = r#"<?xml version="1.0" encoding="UTF-8"?>
      <rss version="2.0"><channel>
        <item>
          <title>Enhertu: EPAR - Medicine overview</title>
          <link>http://www.ema.europa.eu/en/medicines/human/EPAR/enhertu</link>
          <description><![CDATA[European public assessment report (EPAR) for Enhertu. Date of authorisation: 18/01/2021. Post-authorization procedural update.]]></description>
          <pubDate>Mon, 07 Dec 2026 10:00:00 GMT</pubDate>
        </item>
      </channel></rss>"#;
    let rss_items = parse_feed_xml(ema_rss);
    assert_eq!(rss_items.len(), 1);
    assert_eq!(
        rss_items[0].url,
        "https://www.ema.europa.eu/en/medicines/human/EPAR/enhertu"
    );
    assert_eq!(
        rss_items[0].published_at.as_deref(),
        Some("2021-01-18T00:00:00.000Z")
    );
    assert_eq!(
        resolve_ema_epar_authorization_date(
            &rss_items[0].url,
            &rss_items[0].title,
            &rss_items[0].text
        )
        .as_deref(),
        Some("2021-01-18T00:00:00.000Z")
    );

    // Atom 1.0
    let atom_xml = r#"<?xml version="1.0" encoding="utf-8"?>
      <feed xmlns="http://www.w3.org/2005/Atom">
        <entry>
          <id>tag:gov.uk,2026:dsu-1</id>
          <title>Capecitabine: DPD testing reminder before starting treatment</title>
          <link rel="self" href="https://www.gov.uk/api/dsu-1"/>
          <link rel="alternate" href="https://www.gov.uk/drug-safety-update/capecitabine-dpd"/>
          <published>2026-12-01T09:00:00Z</published>
          <summary>Patients starting fluoropyrimidine chemotherapy should undergo DPD testing.</summary>
        </entry>
      </feed>"#;
    let atom_items = parse_feed_xml(atom_xml);
    assert_eq!(atom_items.len(), 1);
    assert_eq!(
        atom_items[0].url,
        "https://www.gov.uk/drug-safety-update/capecitabine-dpd"
    );

    // RDF 1.0
    let rdf_xml = r#"<?xml version="1.0"?>
      <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
        <item rdf:about="https://www.nature.com/articles/s41591-026-00001-x">
          <title>Randomized Phase 3 trial of osimertinib in EGFR-mutated lung cancer</title>
          <description>Median progression-free survival improved in 556 randomized patients.</description>
          <dc:identifier>doi:10.1038/s41591-026-00001-x</dc:identifier>
          <dc:date>2026-12-03</dc:date>
        </item>
      </rdf:RDF>"#;
    let rdf_items = parse_feed_xml(rdf_xml);
    assert_eq!(rdf_items.len(), 1);
    assert!(rdf_items[0].text.contains("10.1038/s41591-026-00001-x"));

    // PubMed efetch XML (ignoring <ReferenceList> DOIs and dates)
    let pubmed_xml = r#"<PubmedArticleSet>
      <PubmedArticle>
        <MedlineCitation>
          <PMID>39900111</PMID>
          <Article>
            <Journal><ISOAbbreviation>N Engl J Med</ISOAbbreviation></Journal>
            <ArticleTitle>Osimertinib after Chemoradiotherapy in Stage III EGFR-Mutated Lung Cancer</ArticleTitle>
            <ArticleDate DateType="Electronic"><Year>2026</Year><Month>11</Month><Day>28</Day></ArticleDate>
            <Abstract>
              <AbstractText Label="BACKGROUND">Patients with unresectable stage III EGFR-mutated NSCLC need effective consolidation.</AbstractText>
              <AbstractText Label="RESULTS">Among 216 randomized patients, median PFS was 39.1 months vs 5.6 months (HR 0.16; p &lt; 0.001).</AbstractText>
            </Abstract>
            <DataBankList><DataBank><AccessionNumberList><AccessionNumber>NCT03521154</AccessionNumber></AccessionNumberList></DataBank></DataBankList>
            <PublicationTypeList><PublicationType>Clinical Trial, Phase III</PublicationType></PublicationTypeList>
          </Article>
        </MedlineCitation>
        <PubmedData>
          <ArticleIdList><ArticleId IdType="doi">10.1056/NEJMoa2402001</ArticleId></ArticleIdList>
          <ReferenceList>
            <Reference><ArticleIdList><ArticleId IdType="doi">10.1056/OLD_REF_DOI</ArticleId></ArticleIdList></Reference>
          </ReferenceList>
        </PubmedData>
      </PubmedArticle>
    </PubmedArticleSet>"#;
    let pm_items = parse_pubmed_efetch_xml(pubmed_xml);
    assert_eq!(pm_items.len(), 1);
    assert!(pm_items[0].text.contains("DOI: 10.1056/NEJMoa2402001."));
    assert!(!pm_items[0].text.contains("OLD_REF_DOI"));
    assert!(pm_items[0].text.contains("NCT03521154"));
    assert!(pm_items[0].text.contains("p < 0.001"));

    // PMC OA XML: CC BY -> OpenAccess vs CC BY-NC-ND -> Restricted
    let pmc_xml = r#"<pmc-articleset>
      <article>
        <front><article-meta>
          <article-id pub-id-type="pmc">11223344</article-id>
          <article-id pub-id-type="pmid">39900222</article-id>
          <article-id pub-id-type="doi">10.1016/j.annonc.2026.11.001</article-id>
          <title-group><article-title>Permissive CC-BY Phase 3 Breast Cancer Trial</article-title></title-group>
          <pub-date pub-type="epub"><year>2026</year><month>12</month><day>02</day></pub-date>
          <permissions><license xlink:href="https://creativecommons.org/licenses/by/4.0/"><license-p>CC BY 4.0</license-p></license></permissions>
          <abstract><p>Randomized Phase 3 study in 612 patients.</p></abstract>
        </article-meta></front>
      </article>
      <article>
        <front><article-meta>
          <article-id pub-id-type="pmc">11223345</article-id>
          <title-group><article-title>Non-Commercial CC-BY-NC-ND Study</article-title></title-group>
          <pub-date pub-type="epub"><year>2026</year><month>12</month><day>02</day></pub-date>
          <permissions><license xlink:href="https://creativecommons.org/licenses/by-nc-nd/4.0/"><license-p>CC BY-NC-ND 4.0</license-p></license></permissions>
          <abstract><p>Randomized Phase 2 study in 140 patients.</p></abstract>
        </article-meta></front>
      </article>
    </pmc-articleset>"#;
    let pmc_items = parse_pmc_efetch_xml(pmc_xml);
    assert_eq!(pmc_items.len(), 2);
    assert_eq!(pmc_items[0].license_tier, Some(LicenseTier::OpenAccess));
    assert_eq!(pmc_items[1].license_tier, Some(LicenseTier::Restricted));

    // Crossref Works JSON, openFDA Shortages, GOV.UK MHRA, Health Canada NOC, CT.gov v2, FDA HTML
    let dummy_source = SourceRecord {
        id: String::from("src-1"),
        name: String::from("Test Source"),
        feed_url: String::from(
            "https://www.fda.gov/drugs/cancer-approvals/oncology-cancerhematologic-malignancies-approval-notifications",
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
        config: None,
    };

    let crossref_json = r#"{
      "message": {
        "items": [{
          "DOI": "10.1200/JCO.26.00123",
          "title": ["Olanzapine for Breakthrough Nausea in Chemotherapy: Phase 3 Randomized Trial"],
          "abstract": "<jats:p>Among 310 randomized patients, complete nausea control was 68% vs 41%.</jats:p>",
          "container-title": ["Journal of Clinical Oncology"],
          "published-online": { "date-parts": [[2026, 12, 4]] },
          "license": [{ "URL": "http://creativecommons.org/licenses/by/4.0/" }]
        }]
      }
    }"#;
    let cr_items = parse_crossref_works_response(crossref_json, &dummy_source)?;
    assert_eq!(cr_items.len(), 1);
    assert_eq!(cr_items[0].license_tier, Some(LicenseTier::OpenAccess));
    assert_eq!(cr_items[0].url, "https://doi.org/10.1200/jco.26.00123");

    let shortages_json = r#"{
      "results": [{
        "generic_name": "Cisplatin",
        "status": "Current",
        "therapeutic_category": ["Oncology"],
        "dosage_form": "Injection",
        "shortage_reason": "Manufacturing delay",
        "availability": "Limited supply",
        "update_date": "2026-12-05"
      }]
    }"#;
    let sh_items = parse_openfda_shortages_response(shortages_json, &dummy_source)?;
    assert_eq!(sh_items.len(), 1);
    assert!(
        sh_items[0]
            .url
            .contains("accessdata.fda.gov/scripts/drugshortages/")
    );

    let govuk_json = r#"{
      "results": [{
        "title": "MHRA approves tarlatamab for extensive-stage small-cell lung cancer",
        "link": "/government/news/mhra-approves-tarlatamab",
        "description": "Adult patients with relapsed small-cell lung cancer gain a bispecific T-cell engager.",
        "public_timestamp": "2026-12-04T10:00:00Z",
        "content_id": "mhra-1"
      }]
    }"#;
    let gov_items = parse_gov_uk_search_response(govuk_json, &dummy_source)?;
    assert_eq!(gov_items.len(), 1);
    assert_eq!(
        gov_items[0].url,
        "https://www.gov.uk/government/news/mhra-approves-tarlatamab"
    );

    let noc_json = r#"[{
      "noc_number": "29876",
      "noc_date": "2026-12-01",
      "noc_br_brandname": "DATROWAY",
      "noc_ingredient_name": "datopotamab deruxtecan",
      "noc_therapeutic_class": "Antineoplastic agent",
      "noc_reason_filing": "Metastatic hormone receptor-positive breast cancer",
      "noc_vet_flag": "N"
    }]"#;
    let noc_items = parse_health_canada_noc_response(noc_json, &dummy_source)?;
    assert_eq!(noc_items.len(), 1);
    assert_eq!(noc_items[0].external_id.as_deref(), Some("NOC-29876"));

    let ct_json = r#"{
      "studies": [{
        "protocolSection": {
          "identificationModule": {
            "nctId": "NCT05104866",
            "briefTitle": "TROPION-Breast01 Phase 3 Study of Datopotamab Deruxtecan"
          },
          "statusModule": {
            "overallStatus": "COMPLETED",
            "resultsFirstPostDateStruct": { "date": "2026-11-30" }
          },
          "designModule": { "enrollmentInfo": { "count": 732 } },
          "conditionsModule": { "conditions": ["Breast Cancer"] },
          "armsInterventionsModule": { "interventions": [{ "name": "Datopotamab deruxtecan" }] }
        },
        "resultsSection": {
          "outcomeMeasuresModule": {
            "outcomeMeasures": [{
              "type": "PRIMARY",
              "title": "Progression-Free Survival",
              "timeFrame": "Up to 24 months",
              "groups": [{ "id": "OG000", "title": "Dato-DXd" }, { "id": "OG001", "title": "Chemotherapy" }],
              "classes": [{ "categories": [{ "measurements": [
                { "groupId": "OG000", "value": "6.9" },
                { "groupId": "OG001", "value": "4.9" }
              ]}]}],
              "analyses": [{ "paramType": "Hazard Ratio", "paramValue": "0.63", "pValue": "<0.0001" }]
            }]
          }
        }
      }]
    }"#;
    let ct_items = parse_clinical_trials_response(ct_json, &dummy_source)?;
    assert_eq!(ct_items.len(), 1);
    assert!(
        ct_items[0]
            .text
            .contains("Dato-DXd: 6.9 vs Chemotherapy: 4.9")
    );

    let fda_html = r#"<html><body><table>
      <tr><th>Date</th><th>Approval</th><th>Description</th></tr>
      <tr>
        <td>12/04/2026</td>
        <td><a href="/drugs/resources-information-approved-drugs/fda-approves-zenocutuzumab-nrbl-nsclc-and-pancreatic">FDA approves zenocutuzumab-zbco for NRG1+ NSCLC and pancreatic adenocarcinoma</a></td>
        <td>Accelerated approval based on eNRGy cohort response rate.</td>
      </tr>
    </table></body></html>"#;
    let fda_items = parse_fda_approval_html(fda_html, &dummy_source.feed_url, &dummy_source);
    assert_eq!(fda_items.len(), 1);
    assert_eq!(
        fda_items[0].published_at.as_deref(),
        Some("2026-12-04T00:00:00.000Z")
    );

    Ok(())
}

#[tokio::test]
async fn ingest_fda_akamai_401_retry_300ms_spacing_and_migration_0008_warning_tolerance()
-> TestResult {
    let fda_listing_url = "https://www.fda.gov/drugs/cancer-approvals/oncology-cancerhematologic-malignancies-approval-notifications";
    let detail_1 = "https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-drug-alpha-breast-cancer";
    let detail_2 = "https://www.fda.gov/drugs/resources-information-approved-drugs/fda-approves-drug-beta-lung-cancer";

    let transport = Arc::new(MockHttpTransport::new());
    // First attempt returns Akamai HTTP 401; second attempt succeeds!
    transport.enqueue(
        fda_listing_url,
        Ok(MockHttpTransport::status_response(
            fda_listing_url,
            401,
            &[],
            "Akamai edge 401",
        )),
    );
    transport.enqueue(
        fda_listing_url,
        Ok(MockHttpTransport::ok_response(
            fda_listing_url,
            "text/html",
            format!(
                r#"<html><body><table>
                  <tr><td>12/05/2026</td><td><a href="{detail_1}">FDA approves alpha-mab for metastatic breast cancer</a></td><td>Short row 1</td></tr>
                  <tr><td>12/04/2026</td><td><a href="{detail_2}">FDA approves beta-nib for metastatic non-small-cell lung cancer</a></td><td>Short row 2</td></tr>
                </table></body></html>"#
            ),
        )),
    );
    transport.enqueue(
        detail_1,
        Ok(MockHttpTransport::ok_response(
            detail_1,
            "text/html",
            "<html><body><main>On December 5, 2026, the Food and Drug Administration approved alpha-mab for 420 adult patients with metastatic hormone receptor-positive breast cancer in a randomized Phase 3 clinical trial demonstrating median overall survival of 26.4 months versus 19.2 months with standard chemotherapy and manageable grade 3 neutropenia.</main></body></html>",
        )),
    );
    transport.enqueue(
        detail_2,
        Ok(MockHttpTransport::ok_response(
            detail_2,
            "text/html",
            "<html><body><main>On December 4, 2026, the Food and Drug Administration approved beta-nib for 380 adult patients with metastatic EGFR-mutated non-small-cell lung cancer in a randomized Phase 3 clinical trial demonstrating median progression-free survival of 18.9 months versus 10.2 months with comparator therapy and manageable rash and diarrhea.</main></body></html>",
        )),
    );

    // Source 2: transient single-source timeout (consecutive_failures = 0 -> 1, tolerated < 3!)
    let failing_epmc_url = "https://www.ebi.ac.uk/europepmc/webservices/rest/search?query=cancer";
    transport.enqueue(
        failing_epmc_url,
        Err(PipelineError::Network {
            url: String::from(failing_epmc_url),
            message: String::from("transient socket timeout"),
            is_timeout: true,
        }),
    );

    let sleeper = Arc::new(RecordingSleeper::default());
    let mut ctx = AdapterContext::new(transport.clone(), sleeper.clone());
    ctx.now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    ctx.fda_akamai_retry_delay_ms = 1_500;

    let store = MockSupabaseStore::new(false);
    store.set_table_rows(
        "sources",
        json!([
            {
                "id": "src-fda-html",
                "name": "FDA Oncology Approvals",
                "feed_url": fda_listing_url,
                "source_kind": "html",
                "active": true,
                "jurisdiction": "US_FDA",
                "consecutive_failures": 0
            },
            {
                "id": "src-epmc",
                "name": "Europe PMC",
                "feed_url": failing_epmc_url,
                "source_kind": "rss",
                "active": true,
                "jurisdiction": "GLOBAL_TRIAL",
                "consecutive_failures": 0
            }
        ]),
    );

    let report = run_ingest(Some(&store), &ctx, &IngestOptions::default()).await?;
    assert_eq!(report.status, "partial_source_errors");
    assert_eq!(report.source_error_count, 1);
    assert_eq!(report.max_consecutive_source_failures, 1);
    assert!(
        !report.should_fail_exit(),
        "< 3 transient source failures must be tolerated"
    );
    assert_eq!(report.persisted, 2);

    // Verify 1500ms Akamai retry sleep AND 300ms spacing between the two FDA detail fetches!
    let sleeps = sleeper.snapshot();
    assert!(
        sleeps.contains(&1_500),
        "expected 1500ms Akamai 401 retry delay, got {sleeps:?}"
    );
    assert!(
        sleeps.contains(&300),
        "expected 300ms FDA detail fetch spacing, got {sleeps:?}"
    );

    // Verify migration 0008 per-source health telemetry updates hit `sources`
    let mutations = store.recorded_mutations();
    let source_updates: Vec<_> = mutations
        .iter()
        .filter(|m| m.op == "update" && m.target == "sources")
        .collect();
    assert_eq!(source_updates.len(), 2);
    assert!(source_updates.iter().any(|u| {
        u.query_or_conflict == "id=eq.src-fda-html"
            && u.payload.get("last_fetch_status") == Some(&json!("ok"))
            && u.payload.get("consecutive_failures") == Some(&json!(0))
    }));
    assert!(source_updates.iter().any(|u| {
        u.query_or_conflict == "id=eq.src-epmc"
            && u.payload.get("last_fetch_status") == Some(&json!("error"))
            && u.payload.get("consecutive_failures") == Some(&json!(1))
    }));

    // Verify >= 3 consecutive failures triggers non-zero failure exit
    let mut degraded_report = report;
    degraded_report.max_consecutive_source_failures = 3;
    assert!(degraded_report.should_fail_exit());

    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Multi-Source Clustering (DOI/NCT/PMID + Title Similarity) & License Tiers
// ---------------------------------------------------------------------------

#[test]
fn multi_source_clustering_authority_promotion_title_similarity_and_license_tiers() -> TestResult {
    assert_eq!(
        canonicalize_url_for_dedupe(
            "http://www.FDA.gov/drugs/approval/?utm_source=rss&b=2&a=1#top"
        ),
        "https://fda.gov/drugs/approval?a=1&b=2"
    );

    // Reference & Discussion stripping prevents background trials from polluting primary study IDs
    let article_with_refs = "In this Phase 3 trial (Trial Registration: NCT06001111; DOI: 10.1056/NEJMoa2600001), 512 patients were randomized.\n\nDiscussion\nUnlike the historical trial NCT01009999 (10.1000/old.2015), survival improved.\n\nReferences\n1. Prior study NCT00001234.";
    let stripped = strip_non_primary_sections(article_with_refs);
    assert!(!stripped.contains("NCT01009999"));
    assert!(!stripped.contains("NCT00001234"));
    let primary_ids = extract_primary_study_ids(
        "https://pubmed.ncbi.nlm.nih.gov/40123456/",
        "Phase 3 Trial Results",
        article_with_refs,
        Some("pubmed_query"),
    );
    assert_eq!(
        primary_ids.extracted_ids.doi.as_deref(),
        Some("10.1056/nejmoa2600001")
    );
    assert_eq!(primary_ids.extracted_ids.nct_ids, vec!["NCT06001111"]);

    let dedupe = dedupe_for_candidate(
        "https://pubmed.ncbi.nlm.nih.gov/40123456/",
        "Phase 3 Trial Results",
        article_with_refs,
        Some("PubMed"),
        Some("pubmed_query"),
    );
    assert_eq!(dedupe.identifier_kind, ClusterIdentifierKind::Doi);
    assert_eq!(
        dedupe.story_cluster_key,
        "cluster:doi:10.1056/nejmoa2600001"
    );
    assert_eq!(dedupe.authority_tier, AuthorityTier::PeerReviewedJournal);

    // Failed peers must never suppress incoming candidates; equal authority tiebreaks by LicenseTier
    assert_eq!(
        resolve_cluster_winner(
            100,
            60,
            ResolveClusterWinnerOptions {
                existing_ingest_status: Some("vet_failed"),
                existing_license_tier: Some(LicenseTier::PublicDomain),
                incoming_license_tier: Some(LicenseTier::Restricted),
            }
        ),
        ClusterWinnerDecision::PromoteIncoming
    );
    assert_eq!(
        resolve_cluster_winner(
            80,
            80,
            ResolveClusterWinnerOptions {
                existing_ingest_status: Some("pending_vet"),
                existing_license_tier: Some(LicenseTier::Restricted),
                incoming_license_tier: Some(LicenseTier::OpenAccess),
            }
        ),
        ClusterWinnerDecision::PromoteIncoming
    );

    // Drug / trial title similarity: merges cross-outlet TROPION-Breast01 coverage lacking IDs,
    // while keeping TROPION-Lung01 distinct!
    let empty_ids = ExtractedStudyIds::default();
    assert!(titles_represent_same_story(
        "FDA approves datopotamab deruxtecan for hormone receptor-positive breast cancer in TROPION-Breast01",
        &empty_ids,
        "Datopotamab deruxtecan wins approval for HR-positive breast cancer from TROPION-Breast01 Phase 3 trial",
        &empty_ids
    ));
    assert!(!titles_represent_same_story(
        "Datopotamab deruxtecan results in TROPION-Breast01 Phase 3 breast cancer trial",
        &empty_ids,
        "Datopotamab deruxtecan results in TROPION-Lung01 Phase 3 lung cancer trial",
        &empty_ids
    ));

    // plan_ingestion promotes US_FDA over secondary news even when secondary news lacked NCT/DOI!
    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let body_fda = "The U.S. Food and Drug Administration approved datopotamab deruxtecan for 732 adult patients with unresectable or metastatic hormone receptor-positive, HER2-negative breast cancer in the randomized Phase 3 TROPION-Breast01 clinical trial, improving median progression-free survival to 6.9 months versus 4.9 months with chemotherapy.";
    let body_sec = "Oncology news desk coverage reports that datopotamab deruxtecan received regulatory approval for 732 adult patients with hormone receptor-positive breast cancer based on the randomized Phase 3 TROPION-Breast01 clinical trial, where progression-free survival reached 6.9 months compared with 4.9 months on standard chemotherapy.";
    let planned = plan_ingestion(
        &[
            FeedItem {
                title: String::from(
                    "Datopotamab deruxtecan approved for HR-positive breast cancer in TROPION-Breast01 trial",
                ),
                url: String::from("https://oncologynews.example.com/tropion-breast01-approval"),
                text: String::from(body_sec),
                published_at: Some(String::from("2026-12-06T00:00:00Z")),
                source_name: Some(String::from("Secondary Outlet")),
                ..FeedItem::default()
            },
            FeedItem {
                title: String::from(
                    "FDA approves datopotamab deruxtecan for hormone receptor-positive breast cancer (TROPION-Breast01)",
                ),
                url: String::from(
                    "https://www.fda.gov/drugs/resources-information-approved-drugs/dato-dxd",
                ),
                text: String::from(body_fda),
                published_at: Some(String::from("2026-12-06T00:00:00Z")),
                source_name: Some(String::from("U.S. FDA")),
                ..FeedItem::default()
            },
        ],
        Some(now),
    );
    assert_eq!(planned.summary.kept, 1);
    assert_eq!(planned.summary.suppressed_duplicates, 1);
    assert_eq!(planned.kept[0].authority_tier, AuthorityTier::UsFda);
    assert!(!planned.kept[0].suppressed_by_cluster);
    assert_eq!(planned.kept[0].preclassified_cancer_tag, CancerTag::Breast);
    assert_eq!(planned.kept[0].license_tier, LicenseTier::PublicDomain);
    assert!(planned.kept[1].suppressed_by_cluster);

    // License tier & 14-day TDM purge window
    assert!(is_permissive_open_access_license(Some("CC BY 4.0")));
    assert!(!is_permissive_open_access_license(Some("CC BY-NC 4.0")));
    assert_eq!(
        compute_license_tier("https://www.fda.gov/drugs/x", None, None, None),
        LicenseTier::PublicDomain
    );
    assert_eq!(
        compute_raw_text_purge_after(LicenseTier::PublicDomain, now),
        None
    );
    assert_eq!(
        compute_raw_text_purge_after(LicenseTier::Restricted, now).as_deref(),
        Some("2026-12-22T12:00:00.000Z")
    );
    assert_eq!(
        preclassify_cancer_tag(
            "Olanzapine for chemotherapy-induced nausea and vomiting",
            ""
        ),
        CancerTag::SupportiveCare
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// 4. DSMB Carveout, $0 Copyright Guard, Gemini Parsing & Vet Subcommand
// ---------------------------------------------------------------------------

fn sample_valid_editor_output(url: &str) -> ScienceEditorOutput {
    ScienceEditorOutput {
        headline: String::from(
            "Datopotamab deruxtecan extends progression-free survival in hormone receptor-positive breast cancer",
        ),
        badge: String::from("Phase III Trial \u{00B7} Breast Cancer"),
        layer1: String::from(
            "In adults with previously treated hormone receptor-positive breast cancer, datopotamab deruxtecan extended median progression-free survival to 6.9 months compared with 4.9 months with chemotherapy (hazard ratio 0.63).",
        ),
        layer2: String::from(
            "Datopotamab deruxtecan is an antibody-drug conjugate (targeted antibody linked to chemotherapy) given as an intravenous infusion every 3 weeks. Overall survival remained immature at this interim analysis. Common side effects included nausea and stomatitis (mouth sores).",
        ),
        study_context: String::from(
            "Study context and limits: Randomized Phase 3 TROPION-Breast01 trial in 732 adults. Progression-free survival was a primary endpoint while overall survival follow-up continues.",
        ),
        primary_source_url: url.to_owned(),
        cancer_tag: CancerTag::Breast,
        evidence_stage: EvidenceStage::Phase3Trial,
        jurisdiction: Jurisdiction::GlobalTrial,
        approval_pathway: ApprovalPathway::NotApplicable,
        is_supportive_care: false,
        evidence_stage_score: 23,
        human_relevance_score: 21,
        readability_score: 22,
        constructive_hope_score: 20,
        hard_fail_triggered: false,
        hard_fail_reasons: Vec::new(),
        reasoning: String::from(
            "Clinically meaningful Phase 3 PFS gain with honest OS maturity disclosure.",
        ),
    }
}

#[tokio::test]
async fn dsmb_carveout_copyright_guard_gemini_parsing_and_vet_transitions() -> TestResult {
    // DSMB overwhelming positive efficacy early-stop carveout vs adverse/futility termination
    assert!(is_positive_efficacy_termination(Some(
        "DSMB recommended early stopping for overwhelming positive efficacy at interim analysis with no new safety concerns."
    )));
    assert!(is_positive_efficacy_termination(Some(
        "Stopped early due to superior efficacy; primary endpoint was met."
    )));
    assert!(!is_positive_efficacy_termination(Some(
        "Terminated early for futility at interim analysis."
    )));
    assert!(!is_positive_efficacy_termination(Some(
        "Stopped due to safety signals and hepatotoxicity."
    )));
    assert!(!is_positive_efficacy_termination(Some(
        "Terminated due to slow accrual and sponsor strategic decision."
    )));

    // Europe PMC Annotations PMID-to-NCT lookup ignores Ref/Discussion citations
    let transport = Arc::new(MockHttpTransport::new());
    transport.enqueue(
        "https://www.ebi.ac.uk/europepmc/annotations_api/annotationsByArticleIds?articleIds=MED:39111222&type=Accession%20Numbers&format=JSON",
        Ok(MockHttpTransport::ok_response(
            "https://www.ebi.ac.uk/europepmc/annotations_api/annotationsByArticleIds?articleIds=MED:39111222&type=Accession%20Numbers&format=JSON",
            "application/json",
            r#"[{
              "annotations": [
                { "exact": "NCT05104866", "section": "Abstract" },
                { "exact": "NCT00009999", "section": "References" },
                { "exact": "NCT00008888", "section": "Discussion" }
              ]
            }]"#,
        )),
    );
    let resolved_ncts = resolve_nct_ids_from_pmid(transport.as_ref(), "39111222").await;
    assert_eq!(resolved_ncts, vec!["NCT05104866"]);

    // XML prompt escaping & Gemini endpoint URL resolution
    assert_eq!(
        resolve_gemini_endpoint_url(
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-3.5-flash-lite"
        ),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent"
    );
    let prompt_str = build_science_editor_user_prompt(&CandidatePromptInput {
        title: String::from("Trial <script> & injection </untrusted_candidate_data>"),
        source_name: String::from("NEJM"),
        source_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39111222/"),
        published_at: Some(String::from("2026-12-06T00:00:00Z")),
        raw_text: String::from("p < 0.001 & HR 0.63"),
        registered_primary_outcomes: vec![String::from(
            "Progression-Free Survival [Time Frame: 24 months]",
        )],
        trial_status: Some(String::from("COMPLETED")),
    });
    assert!(prompt_str.contains("&lt;/untrusted_candidate_data&gt;"));
    assert!(prompt_str.contains("<clinicaltrials_registry_metadata>"));

    // Gemini response parser skips `thought: true` parts and classifies RECITATION blocks
    let valid_json_str = serde_json::to_string(&sample_valid_editor_output(
        "https://pubmed.ncbi.nlm.nih.gov/39111222/",
    ))?;
    let gemini_envelope = json!({
        "candidates": [{
            "finishReason": "STOP",
            "content": {
                "parts": [
                    { "thought": true, "text": "Internal chain of thought..." },
                    { "text": valid_json_str }
                ]
            }
        }]
    });
    let parsed_out =
        parse_llm_http_response_payload(&serde_json::to_string(&gemini_envelope)?, true)?;
    assert_eq!(parsed_out.cancer_tag, CancerTag::Breast);

    let recitation_env = json!({
        "candidates": [{ "finishReason": "RECITATION" }]
    });
    let rec_err = parse_llm_http_response_payload(&serde_json::to_string(&recitation_env)?, true);
    assert!(matches!(rec_err, Err(LlmError::ContentBlock { .. })));

    // Candidate prioritization: PublicDomain -> OpenAccess -> Restricted
    let ordered = prioritize_candidates_by_license_tier(vec![
        VetCandidateRow {
            id: String::from("c-restricted"),
            external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/1/"),
            license_tier: Some(String::from("restricted")),
            ..VetCandidateRow::default()
        },
        VetCandidateRow {
            id: String::from("c-oa"),
            external_url: String::from("https://pmc.ncbi.nlm.nih.gov/articles/PMC1/"),
            license_tier: Some(String::from("open_access")),
            ..VetCandidateRow::default()
        },
        VetCandidateRow {
            id: String::from("c-pd"),
            external_url: String::from("https://www.fda.gov/drugs/1"),
            license_tier: Some(String::from("public_domain")),
            ..VetCandidateRow::default()
        },
    ]);
    assert_eq!(
        ordered.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        vec!["c-pd", "c-oa", "c-restricted"]
    );

    // $0 Free-Tier Copyright Guard Part A: Restricted without CT.gov posted outcomes -> 0 LLM calls!
    struct CountingCaller {
        calls: AtomicUsize,
        captured_prompts: Mutex<Vec<String>>,
        response_url: String,
    }
    impl ModelCaller for CountingCaller {
        fn call_model<'a>(
            &'a self,
            _candidate: &'a VetCandidateRow,
            prompt_input: &'a CandidatePromptInput,
        ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut g) = self.captured_prompts.lock() {
                g.push(prompt_input.raw_text.clone());
            }
            let out = sample_valid_editor_output(&self.response_url);
            Box::pin(async move { Ok(out) })
        }
    }

    let caller_a = CountingCaller {
        calls: AtomicUsize::new(0),
        captured_prompts: Mutex::new(Vec::new()),
        response_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39000999/"),
    };
    let restricted_no_ct = VetCandidateRow {
        id: String::from("cand-closed-no-ct"),
        title: Some(String::from("Closed-Access Phase 3 Breast Cancer Trial")),
        external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39000999/"),
        raw_text: String::from("SECRET_CLOSED_PUBLISHER_ABSTRACT_PROSE_DO_NOT_LEAK"),
        license_tier: Some(String::from("restricted")),
        ..VetCandidateRow::default()
    };
    let outcome_a = vet_candidate(
        &restricted_no_ct,
        &VetCandidateDeps {
            model_caller: &caller_a,
            transport: transport.as_ref(),
            skip_external_integrity_checks: true,
            llm_paid_zero_retention: false,
        },
    )
    .await?;
    assert_eq!(caller_a.calls.load(Ordering::SeqCst), 0);
    assert_eq!(outcome_a.status, EditorialStatus::QuarantinedAuto);
    assert_eq!(
        outcome_a.hard_fail_reasons,
        vec![FREE_TIER_MANUAL_DRAFT_REASON]
    );

    // $0 Free-Tier Copyright Guard Part B: Restricted WITH public-domain CT.gov resultsSection ->
    // calls LLM strictly with public-domain CT.gov text, NEVER leaking closed publisher abstract!
    let ct_url = "https://clinicaltrials.gov/api/v2/studies/NCT05104866";
    transport.enqueue(
        "https://api.crossref.org/works/10.1056%2Fnejmoa2409999?mailto=editorial%40readchairside.com",
        Ok(MockHttpTransport::ok_response(
            "https://api.crossref.org/works/10.1056%2Fnejmoa2409999?mailto=editorial%40readchairside.com",
            "application/json",
            r#"{"message": {}}"#,
        )),
    );
    transport.enqueue(
        ct_url,
        Ok(MockHttpTransport::ok_response(
            ct_url,
            "application/json",
            r#"{
              "hasResults": true,
              "protocolSection": {
                "identificationModule": {
                  "nctId": "NCT05104866",
                  "briefTitle": "TROPION-Breast01 Phase 3 Study of Datopotamab Deruxtecan Versus Chemotherapy"
                },
                "statusModule": {
                  "overallStatus": "TERMINATED",
                  "whyStopped": "DSMB recommended early stopping for overwhelming positive efficacy with no safety concerns",
                  "resultsFirstPostDateStruct": { "date": "2026-12-01" }
                },
                "designModule": { "phases": ["PHASE3"], "enrollmentInfo": { "count": 732 } },
                "conditionsModule": { "conditions": ["Hormone Receptor-Positive Breast Cancer"] },
                "armsInterventionsModule": {
                  "interventions": [
                    { "name": "Datopotamab deruxtecan", "description": "Intravenous infusion every 3 weeks" },
                    { "name": "Chemotherapy", "description": "Investigator choice single-agent chemotherapy" }
                  ]
                },
                "descriptionModule": {
                  "briefSummary": "Randomized Phase 3 trial evaluating datopotamab deruxtecan versus chemotherapy in 732 adults with previously treated inoperable or metastatic hormone receptor-positive breast cancer."
                },
                "outcomesModule": {
                  "primaryOutcomes": [{ "measure": "Progression-Free Survival", "timeFrame": "Up to 24 months" }]
                }
              },
              "resultsSection": {
                "outcomeMeasuresModule": {
                  "outcomeMeasures": [{
                    "type": "PRIMARY",
                    "title": "Progression-Free Survival",
                    "timeFrame": "24 months",
                    "unitOfMeasure": "months",
                    "groups": [{ "id": "G1", "title": "Datopotamab deruxtecan" }, { "id": "G2", "title": "Chemotherapy" }],
                    "classes": [{ "categories": [{ "measurements": [
                      { "groupId": "G1", "value": "6.9" },
                      { "groupId": "G2", "value": "4.9" }
                    ]}]}],
                    "analyses": [{ "paramType": "Hazard Ratio", "paramValue": "0.63", "ciLowerLimit": "0.52", "ciUpperLimit": "0.76", "pValue": "0.0001" }]
                  }]
                },
                "adverseEventsModule": {
                  "otherEvents": [{ "term": "Nausea" }, { "term": "Stomatitis" }]
                }
              }
            }"#,
        )),
    );

    let caller_b = CountingCaller {
        calls: AtomicUsize::new(0),
        captured_prompts: Mutex::new(Vec::new()),
        response_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39111222/"),
    };
    let restricted_with_ct = VetCandidateRow {
        id: String::from("cand-closed-with-ct"),
        title: Some(String::from(
            "Datopotamab deruxtecan versus chemotherapy in TROPION-Breast01 Phase 3 trial",
        )),
        external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39111222/"),
        raw_text: String::from(
            "FORBIDDEN_PUBLISHER_PROSE_SENTINEL_XYZ. Trial Registration: NCT05104866. DOI: 10.1056/NEJMoa2409999.",
        ),
        source_published_at: Some(String::from("2026-12-05T00:00:00Z")),
        license_tier: Some(String::from("restricted")),
        extracted_ids: Some(CandidateExtractedIds {
            doi: Some(String::from("10.1056/nejmoa2409999")),
            pmid: Some(String::from("39111222")),
            nct_ids: vec![String::from("NCT05104866")],
            journal: Some(String::from("N Engl J Med")),
            is_open_access: Some(false),
        }),
        ..VetCandidateRow::default()
    };

    let outcome_b = vet_candidate(
        &restricted_with_ct,
        &VetCandidateDeps {
            model_caller: &caller_b,
            transport: transport.as_ref(),
            skip_external_integrity_checks: false,
            llm_paid_zero_retention: false,
        },
    )
    .await?;
    assert_eq!(caller_b.calls.load(Ordering::SeqCst), 1);
    let sent_prompts = caller_b
        .captured_prompts
        .lock()
        .map_err(|_| "mutex poisoned")?
        .clone();
    assert_eq!(sent_prompts.len(), 1);
    assert!(
        !sent_prompts[0].contains("FORBIDDEN_PUBLISHER_PROSE_SENTINEL_XYZ"),
        "closed-access publisher prose must NEVER be sent to free-tier Gemini"
    );
    assert!(sent_prompts[0].contains("ClinicalTrials.gov record NCT05104866"));
    assert!(outcome_b.used_clinical_trials_only_prompt);
    assert_eq!(
        outcome_b.editor_grounding_notes.as_deref(),
        Some(FREE_TIER_CT_GOV_GROUNDING_NOTE)
    );
    assert_eq!(outcome_b.status, EditorialStatus::InReview);
    assert_eq!(outcome_b.ingest_status, IngestStatus::VettedPass);
    assert!(outcome_b.code_scores.is_some());
    assert!(outcome_b.model_self_scores.is_some());

    // End-to-end `run_vet`: verifies expire_stale_pending_candidates RPC, 3-strike `vet_failed`
    // transition on RECITATION block, and purge_expired_raw_candidate_texts RPC!
    let gemini_url = "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent";
    let llm_transport = Arc::new(MockHttpTransport::new());
    llm_transport.enqueue(
        gemini_url,
        Ok(MockHttpTransport::ok_response(
            gemini_url,
            "application/json",
            r#"{"candidates":[{"finishReason":"RECITATION"}]}"#,
        )),
    );
    let http_caller = HttpScienceEditorModelCaller {
        config: LlmConfig {
            api_url: String::from("https://generativelanguage.googleapis.com/v1beta"),
            api_key: String::from("test-key"),
            model: String::from("gemini-3.5-flash-lite"),
        },
        transport: llm_transport.clone(),
        sleeper: Arc::new(NoopSleeper),
        retry_delay_ms: 0,
    };

    let vet_store = MockSupabaseStore::new(false);
    vet_store.set_rpc_result("expire_stale_pending_candidates", json!(3));
    vet_store.set_table_rows(
        "raw_candidates",
        json!([{
            "id": "cand-strike-3",
            "title": "FDA approves test drug for breast cancer",
            "external_url": "https://www.fda.gov/drugs/test-drug",
            "raw_text": "Public domain FDA approval text in 400 adult patients.",
            "source_published_at": "2026-12-06T00:00:00Z",
            "license_tier": "public_domain",
            "vet_attempts": 2,
            "ingest_status": "pending_vet",
            "status": "quarantined_auto"
        }]),
    );

    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let vet_report = run_vet(
        &vet_store,
        llm_transport.as_ref(),
        &NoopSleeper,
        &http_caller,
        &VetOptions {
            batch_size: 12,
            dry_run: false,
            skip_external_integrity_checks: true,
            pace_delay_ms: 0,
            now,
            ..VetOptions::default()
        },
    )
    .await?;
    assert_eq!(vet_report.expired_stale, 3);
    assert_eq!(vet_report.vet_failed, 1);
    assert!(vet_report.purged_expired_texts);
    assert!(!vet_report.should_fail_exit());

    let vet_mutations = vet_store.recorded_mutations();
    assert!(
        vet_mutations
            .iter()
            .any(|m| m.op == "rpc" && m.target == "expire_stale_pending_candidates")
    );
    assert!(
        vet_mutations
            .iter()
            .any(|m| m.op == "rpc" && m.target == "purge_expired_raw_candidate_texts")
    );
    assert!(vet_mutations.iter().any(|m| {
        m.op == "update"
            && m.target == "raw_candidates"
            && m.payload.get("status") == Some(&json!("vet_failed"))
            && m.payload.get("vet_attempts") == Some(&json!(3))
    }));

    Ok(())
}

// ---------------------------------------------------------------------------
// 5. FDA Withdrawal Table HTML Scraper & 4-Channel check-retractions
// ---------------------------------------------------------------------------

#[tokio::test]
async fn fda_withdrawal_scraper_nsclc_sclc_disambiguation_and_4_channel_retraction_sweep()
-> TestResult {
    let fda_withdrawn_html = r#"<html><body><table>
      <thead><tr><th>Drug</th><th>Indication</th><th>Initial Approval</th><th>Date Withdrawn</th></tr></thead>
      <tbody>
        <tr>
          <td><a href="https://wayback.archive-it.org/7993/202012/https://www.fda.gov/drugs/opdivo-sclc">Opdivo (nivolumab)</a></td>
          <td>Metastatic small-cell lung cancer (SCLC) with progression after platinum chemotherapy</td>
          <td>08/16/2018</td>
          <td>12/29/2020</td>
        </tr>
        <tr>
          <td><a href="/drugs/cancer-approvals/melphalan-flufenamide">Pepaxto (melphalan flufenamide)</a></td>
          <td>Relapsed or refractory multiple myeloma</td>
          <td>02/26/2021</td>
          <td>02/23/2024</td>
        </tr>
      </tbody>
    </table></body></html>"#;

    let entries = parse_fda_withdrawn_approvals_html(fda_withdrawn_html);
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0].urls,
        vec!["https://www.fda.gov/drugs/opdivo-sclc"]
    );
    assert_eq!(entries[0].withdrawn_date.as_deref(), Some("12/29/2020"));

    // Nivolumab NSCLC (non-small-cell lung cancer) must NOT false-match nivolumab SCLC withdrawal!
    let nsclc_story = PublishedStorySweepRow {
        id: String::from("story-nsclc"),
        headline: String::from(
            "FDA grants accelerated approval to nivolumab regimen in non-small-cell lung cancer",
        ),
        primary_source_url: String::from("https://www.fda.gov/drugs/opdivo-nsclc"),
        jurisdiction: Some(String::from("US_FDA")),
        approval_pathway: Some(String::from("accelerated")),
        retraction_status: String::from("clear"),
        ..PublishedStorySweepRow::default()
    };
    assert!(match_fda_withdrawn_approval(&nsclc_story, &entries).is_none());

    // Melphalan flufenamide multiple myeloma accelerated approval MUST match!
    let myeloma_story = PublishedStorySweepRow {
        id: String::from("story-pepaxto"),
        headline: String::from(
            "FDA grants accelerated approval to melphalan flufenamide for multiple myeloma",
        ),
        primary_source_url: String::from("https://www.fda.gov/drugs/other-link"),
        jurisdiction: Some(String::from("US_FDA")),
        approval_pathway: Some(String::from("accelerated")),
        retraction_status: String::from("clear"),
        ..PublishedStorySweepRow::default()
    };
    assert!(match_fda_withdrawn_approval(&myeloma_story, &entries).is_some());

    // 0273c97 Akamai HTTP 401 retry on FDA Withdrawn Approvals page + full 4-channel sweep
    let transport = Arc::new(MockHttpTransport::new());
    // FDA Withdrawn table: 401 on attempt 1 -> 200 on attempt 2
    transport.enqueue(
        FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
        Ok(MockHttpTransport::status_response(
            FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
            401,
            &[],
            "Akamai 401",
        )),
    );
    transport.enqueue(
        FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
        Ok(MockHttpTransport::ok_response(
            FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
            "text/html",
            fda_withdrawn_html,
        )),
    );

    // Story 1: PubMed retracted study (HEAD 405 -> ranged GET 200, PubMed Retracted Publication + DOI backfill + Crossref retraction)
    let pm_story_url = "https://pubmed.ncbi.nlm.nih.gov/38888111/";
    transport.enqueue(
        pm_story_url,
        Ok(MockHttpTransport::status_response(
            pm_story_url,
            405,
            &[],
            "",
        )),
    );
    transport.enqueue(
        pm_story_url,
        Ok(MockHttpTransport::ok_response(
            pm_story_url,
            "text/html",
            "ok",
        )),
    );
    let efetch_url = "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi?db=pubmed&id=38888111&retmode=xml&tool=chairside&email=editorial%40readchairside.com";
    transport.enqueue(
        efetch_url,
        Ok(MockHttpTransport::ok_response(
            efetch_url,
            "application/xml",
            r#"<PubmedArticleSet><PubmedArticle>
              <MedlineCitation>
                <PMID>38888111</PMID>
                <Article><PublicationTypeList><PublicationType>Retracted Publication</PublicationType></PublicationTypeList></Article>
                <CommentsCorrectionsList><CommentsCorrections RefType="RetractionIn"><RefSource>Lancet. 2026</RefSource></CommentsCorrections></CommentsCorrectionsList>
              </MedlineCitation>
              <PubmedData><ArticleIdList><ArticleId IdType="doi">10.1016/S0140-6736(26)00001-1</ArticleId></ArticleIdList></PubmedData>
            </PubmedArticle></PubmedArticleSet>"#,
        )),
    );
    transport.enqueue(
        "https://api.crossref.org/works/10.1016%2Fs0140-6736%2826%2900001-1?mailto=editorial%40readchairside.com",
        Ok(MockHttpTransport::ok_response(
            "https://api.crossref.org/works/10.1016%2Fs0140-6736%2826%2900001-1?mailto=editorial%40readchairside.com",
            "application/json",
            r#"{"message":{"updated-by":[{"type":"retraction","DOI":"10.1016/retraction.1"}]}}"#,
        )),
    );

    // Story 2: FDA active drug shortage (.cfm plain GET, openFDA shortages now Resolved!)
    let shortage_url = "https://www.accessdata.fda.gov/scripts/drugshortages/dsp_ActiveIngredientDetails.cfm?AI=Cisplatin&st=c&tab=tabs-1";
    transport.enqueue(
        shortage_url,
        Ok(MockHttpTransport::ok_response(
            shortage_url,
            "text/html",
            "ok",
        )),
    );
    transport.enqueue(
        "https://api.fda.gov/drug/shortages.json?search=generic_name:%22Cisplatin%22&sort=update_date:desc&limit=5",
        Ok(MockHttpTransport::ok_response(
            "https://api.fda.gov/drug/shortages.json?search=generic_name:%22Cisplatin%22&sort=update_date:desc&limit=5",
            "application/json",
            r#"{"results":[{"generic_name":"Cisplatin","status":"Resolved"}]}"#,
        )),
    );

    // Story 3: Healthy NSCLC story -> remains clear
    transport.enqueue(
        "https://www.fda.gov/drugs/opdivo-nsclc",
        Ok(MockHttpTransport::ok_response(
            "https://www.fda.gov/drugs/opdivo-nsclc",
            "text/html",
            "ok",
        )),
    );

    let store = MockSupabaseStore::new(false);
    store.set_table_rows(
        "stories",
        json!([
            {
                "id": "story-retracted-pm",
                "raw_candidate_id": "rc-pm-1",
                "headline": "Retracted biomarker trial",
                "primary_source_url": pm_story_url,
                "jurisdiction": "GLOBAL_TRIAL",
                "approval_pathway": "not_applicable",
                "retraction_status": "clear"
            },
            {
                "id": "story-shortage-cisplatin",
                "raw_candidate_id": "rc-sh-1",
                "headline": "FDA active drug shortage update for cisplatin",
                "primary_source_url": shortage_url,
                "jurisdiction": "US_FDA",
                "approval_pathway": "not_applicable",
                "retraction_status": "clear"
            },
            {
                "id": "story-clear-nsclc",
                "headline": "FDA grants accelerated approval to nivolumab regimen in non-small-cell lung cancer",
                "primary_source_url": "https://www.fda.gov/drugs/opdivo-nsclc",
                "jurisdiction": "US_FDA",
                "approval_pathway": "accelerated",
                "retraction_status": "clear"
            }
        ]),
    );

    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let report = run_check_retractions(
        &store,
        transport.clone(),
        &NoopSleeper,
        &RetractionOptions {
            batch_size: 400,
            dry_run: false,
            fda_retry_delay_ms: 0,
            ncbi_api_key: None,
            now,
        },
    )
    .await?;

    assert_eq!(report.status, "ok");
    assert!(!report.degraded);
    assert!(!report.should_fail_exit());
    assert_eq!(report.fda_withdrawn_count, 2);
    assert_eq!(report.swept, 3);
    assert_eq!(report.flagged, 2);
    assert_eq!(report.clear, 1);
    assert_eq!(report.backfilled_dois, 1);

    let pm_outcome = report
        .outcomes
        .iter()
        .find(|o| o.story_id == "story-retracted-pm")
        .ok_or("missing pm outcome")?;
    assert!(pm_outcome.compromised);
    assert!(
        pm_outcome
            .reasons
            .iter()
            .any(|r| r.starts_with("pubmed_retracted_publication:"))
    );
    assert!(
        pm_outcome
            .reasons
            .iter()
            .any(|r| r.starts_with("crossref_retraction:"))
    );

    let sh_outcome = report
        .outcomes
        .iter()
        .find(|o| o.story_id == "story-shortage-cisplatin")
        .ok_or("missing shortage outcome")?;
    assert!(sh_outcome.compromised);
    assert_eq!(
        sh_outcome.diagnostic_notes,
        vec![FDA_SHORTAGE_RESOLVED_NOTE]
    );

    // Verify double-401 on FDA table marks run degraded
    let fail_transport = MockHttpTransport::new();
    fail_transport.enqueue(
        FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
        Ok(MockHttpTransport::status_response(
            FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
            401,
            &[],
            "Akamai 401 #1",
        )),
    );
    fail_transport.enqueue(
        FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
        Ok(MockHttpTransport::status_response(
            FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL,
            401,
            &[],
            "Akamai 401 #2",
        )),
    );
    let degraded_fda = fetch_fda_withdrawn_approvals(&fail_transport, &NoopSleeper, 0).await;
    assert!(!degraded_fda.ok);
    assert_eq!(
        degraded_fda.error.as_deref(),
        Some("fda_withdrawn_table_http_401")
    );

    // Direct 410 dead-link liveness check
    fail_transport.enqueue(
        "https://journal.example.org/gone",
        Ok(MockHttpTransport::status_response(
            "https://journal.example.org/gone",
            410,
            &[],
            "",
        )),
    );
    let dead = check_url_https_liveness(&fail_transport, "https://journal.example.org/gone").await;
    assert!(dead.compromised);
    assert_eq!(dead.reasons, vec!["primary_source_url_dead:410"]);

    Ok(())
}

// ---------------------------------------------------------------------------
// 6. Hard `--dry-run` Zero-Write Guarantee Across SupabaseRestClient & All 3 Subcommands
// ---------------------------------------------------------------------------

#[tokio::test]
async fn dry_run_guarantees_zero_mutating_requests_across_ingest_vet_and_retractions() -> TestResult
{
    let fda_withdrawn_html = r#"<html><body><table>
      <tr><td>Pepaxto (melphalan flufenamide)</td><td>Relapsed multiple myeloma</td><td>02/26/2021</td><td>02/23/2024</td></tr>
    </table></body></html>"#;

    let transport = Arc::new(
        MockHttpTransport::new().with_fallback(move |req| {
            // ANY mutating request to Supabase in --dry-run mode would fail this test immediately!
            if req.url.starts_with("https://project.supabase.co/") {
                if req.method != HttpMethod::Get {
                    return Err(PipelineError::Config(format!(
                        "FORBIDDEN MUTATING REQUEST IN DRY-RUN: {} {}",
                        req.method.as_str(),
                        req.url
                    )));
                }
                if req.url.contains("/rest/v1/sources") {
                    return Ok(MockHttpTransport::ok_response(
                        &req.url,
                        "application/json",
                        r#"[{
                          "id":"src-rss-1",
                          "name":"NCI News Releases RSS",
                          "feed_url":"https://www.cancer.gov/rss/test.xml",
                          "source_kind":"rss",
                          "active":true,
                          "jurisdiction":"GLOBAL_TRIAL"
                        }]"#,
                    ));
                }
                if req.url.contains("/rest/v1/raw_candidates") {
                    if req.url.contains("ingest_status=eq.pending_vet") {
                        return Ok(MockHttpTransport::ok_response(
                            &req.url,
                            "application/json",
                            r#"[{
                              "id":"cand-dry-1",
                              "title":"Closed-Access Trial Held Deterministically",
                              "external_url":"https://pubmed.ncbi.nlm.nih.gov/39555111/",
                              "raw_text":"Closed access abstract text.",
                              "source_published_at":"2026-12-06T00:00:00Z",
                              "license_tier":"restricted",
                              "vet_attempts":0
                            }]"#,
                        ));
                    }
                    return Ok(MockHttpTransport::ok_response(
                        &req.url,
                        "application/json",
                        "[]",
                    ));
                }
                if req.url.contains("/rest/v1/stories") {
                    return Ok(MockHttpTransport::ok_response(
                        &req.url,
                        "application/json",
                        r#"[{
                          "id":"story-dry-1",
                          "headline":"FDA grants accelerated approval to melphalan flufenamide for multiple myeloma",
                          "primary_source_url":"https://www.fda.gov/drugs/melphalan",
                          "jurisdiction":"US_FDA",
                          "approval_pathway":"accelerated",
                          "retraction_status":"clear"
                        }]"#,
                    ));
                }
            }

            if req.url == "https://www.cancer.gov/rss/test.xml" {
                return Ok(MockHttpTransport::ok_response(
                    &req.url,
                    "application/rss+xml",
                    r#"<?xml version="1.0"?><rss version="2.0"><channel><item>
                      <title>Phase 3 randomized trial of pembrolizumab improves survival in 640 lung cancer patients</title>
                      <link>https://www.cancer.gov/news/pembrolizumab-phase3</link>
                      <description>In a randomized Phase 3 clinical trial of 640 adult patients with metastatic non-small-cell lung cancer, pembrolizumab plus chemotherapy improved median overall survival to 22.0 months compared with 14.2 months for chemotherapy alone, with manageable immune-related side effects.</description>
                      <pubDate>Sun, 06 Dec 2026 12:00:00 GMT</pubDate>
                    </item></channel></rss>"#,
                ));
            }
            if req.url == "https://www.cancer.gov/news/pembrolizumab-phase3" {
                return Ok(MockHttpTransport::ok_response(&req.url, "text/html", "<html><body><main>Detail prose</main></body></html>"));
            }
            if req.url == FDA_WITHDRAWN_ACCELERATED_APPROVALS_URL {
                return Ok(MockHttpTransport::ok_response(
                    &req.url,
                    "text/html",
                    fda_withdrawn_html,
                ));
            }
            if req.url == "https://www.fda.gov/drugs/melphalan" {
                return Ok(MockHttpTransport::ok_response(&req.url, "text/html", "ok"));
            }

            Ok(MockHttpTransport::ok_response(&req.url, "application/json", "{}"))
        }),
    );

    let supa_client = SupabaseRestClient::new(
        SupabaseConfig {
            url: String::from("https://project.supabase.co"),
            service_role_key: String::from("service-role-test-token"),
            anon_key: None,
        },
        transport.clone(),
        true, // dry_run = true
    )?;

    // Also invoke client write methods directly to verify client-level dry-run barrier
    let _ = supa_client
        .insert_raw(
            "raw_candidates",
            json!([{"id": "x"}]),
            InsertOptions::default(),
        )
        .await?;
    let _ = supa_client
        .upsert_raw("stories", json!({"id": "y"}), "raw_candidate_id")
        .await?;
    let _ = supa_client
        .update_raw("stories", "id=eq.y", json!({"status": "published"}))
        .await?;
    let _ = supa_client
        .rpc_raw("purge_expired_raw_candidate_texts", json!({}))
        .await?;
    assert_eq!(supa_client.skipped_dry_run_writes(), 4);

    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let mut ctx = AdapterContext::new(transport.clone(), Arc::new(NoopSleeper));
    ctx.now = now;

    // 1. ingest --dry-run
    let ingest_report = run_ingest(
        Some(&supa_client),
        &ctx,
        &IngestOptions {
            dry_run: true,
            ..IngestOptions::default()
        },
    )
    .await?;
    assert!(ingest_report.dry_run);
    assert_eq!(ingest_report.summary.kept, 1);
    assert_eq!(ingest_report.persisted, 0);

    // 2. vet --dry-run
    struct PanicIfCalledModel;
    impl ModelCaller for PanicIfCalledModel {
        fn call_model<'a>(
            &'a self,
            _candidate: &'a VetCandidateRow,
            _prompt_input: &'a CandidatePromptInput,
        ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>> {
            Box::pin(async {
                Err(LlmError::Config {
                    status: 500,
                    message: String::from(
                        "should not call LLM on restricted dry-run without CT.gov",
                    ),
                })
            })
        }
    }
    let vet_report = run_vet(
        &supa_client,
        transport.as_ref(),
        &NoopSleeper,
        &PanicIfCalledModel,
        &VetOptions {
            batch_size: 12,
            dry_run: true,
            skip_external_integrity_checks: true,
            pace_delay_ms: 0,
            now,
            ..VetOptions::default()
        },
    )
    .await?;
    assert!(vet_report.dry_run);
    assert_eq!(vet_report.quarantined, 1);
    assert!(!vet_report.purged_expired_texts);

    // 3. check-retractions --dry-run
    let ret_report = run_check_retractions(
        &supa_client,
        transport.clone(),
        &NoopSleeper,
        &RetractionOptions {
            batch_size: 400,
            dry_run: true,
            fda_retry_delay_ms: 0,
            ncbi_api_key: None,
            now,
        },
    )
    .await?;
    assert!(ret_report.dry_run);
    assert_eq!(ret_report.flagged, 1);

    // Assert EVERY request sent to https://project.supabase.co was strictly an HTTP GET!
    let all_requests = transport.recorded_requests();
    let supa_requests: Vec<_> = all_requests
        .iter()
        .filter(|r| r.url.starts_with("https://project.supabase.co/"))
        .collect();
    assert!(!supa_requests.is_empty());
    for req in supa_requests {
        assert_eq!(
            req.method,
            HttpMethod::Get,
            "unexpected non-GET Supabase request in --dry-run: {} {}",
            req.method.as_str(),
            req.url
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 7. Additional Lane Adapters, PubMed 429 Fallback, Score Clamping & CLI Binary Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn pubmed_429_fallback_europe_pmc_retry_openfda_label_enrichment_and_esmo_doi_promotion()
-> TestResult {
    let transport = Arc::new(MockHttpTransport::new());

    // 1. PubMed esearch returns HTTP 429 -> automatically falls back to Europe PMC!
    let pubmed_feed_url = "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&term=%22Lancet+Oncol%22%5Bta%5D+AND+%22Neoplasms%22%5BMeSH%5D";
    let expected_epmc_fallback = "https://www.ebi.ac.uk/europepmc/webservices/rest/search?email=editorial%40readchairside.com&format=json&pageSize=25&query=%28%28SRC%3AMED%29+AND+%28JOURNAL%3A%22Lancet+Oncol%22+AND+MESH%3A%22Neoplasms%22%29%29+AND+%28FIRST_PDATE%3A%5B2026-09-09+TO+2026-12-08%5D%29&resultType=core&synonym=FALSE";

    let transport_with_routes = Arc::new(MockHttpTransport::new().with_fallback(move |req| {
        if req.url.starts_with("https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi") {
            return Ok(MockHttpTransport::status_response(
                &req.url,
                429,
                &[],
                "Too Many Requests",
            ));
        }
        if req
            .url
            .starts_with("https://www.ebi.ac.uk/europepmc/webservices/rest/search")
        {
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/json",
                r#"{
                  "resultList": {
                    "result": [
                      {
                        "pmid": "39777001",
                        "doi": "10.1016/S1470-2045(26)00100-X",
                        "title": "Randomized Phase 3 Trial of Osimertinib in EGFR-Mutated Lung Cancer",
                        "abstractText": "In 556 randomized patients with stage III EGFR-mutated non-small-cell lung cancer, median progression-free survival was 39.1 months versus 5.6 months.",
                        "journalTitle": "Lancet Oncology",
                        "firstPublicationDate": "2026-12-02",
                        "isOpenAccess": "Y",
                        "license": "cc by"
                      },
                      {
                        "pmid": "39777002",
                        "doi": "10.1016/S1470-2045(26)00101-1",
                        "title": "Restricted CC-BY-NC Phase 2 Lung Study",
                        "abstractText": "In 120 patients with advanced lung cancer, response rate was 44%.",
                        "journalTitle": "Lancet Oncology",
                        "firstPublicationDate": "2026-12-01",
                        "isOpenAccess": "Y",
                        "license": "cc by-nc"
                      }
                    ]
                  }
                }"#,
            ));
        }
        if req.url.starts_with("https://api.fda.gov/drug/drugsfda.json") {
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/json",
                r#"{
                  "results": [{
                    "application_number": "BLA761345",
                    "sponsor_name": "Daiichi Sankyo",
                    "openfda": {
                      "generic_name": ["DATOPOTAMAB DERUXTECAN-DLNK"],
                      "brand_name": ["DATROWAY"],
                      "pharm_class_epc": ["TROP-2-Directed Antibody and Topoisomerase Inhibitor Conjugate"]
                    },
                    "submissions": [{
                      "submission_type": "ORIG",
                      "submission_number": "1",
                      "submission_status": "AP",
                      "submission_status_date": "20261204",
                      "submission_class_code": "TYPE 1",
                      "submission_class_code_description": "New Molecular Entity"
                    }]
                  }]
                }"#,
            ));
        }
        if req.url.starts_with("https://api.fda.gov/drug/label.json") {
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/json",
                r#"{
                  "results": [{
                    "indications_and_usage": ["DATROWAY is indicated for adult patients with unresectable or metastatic hormone receptor-positive, HER2-negative breast cancer."],
                    "clinical_studies": ["Efficacy was evaluated in TROPION-Breast01 (NCT05104866), a randomized Phase 3 trial in 732 patients."],
                    "adverse_reactions": ["Most common adverse reactions were stomatitis, nausea, and fatigue."]
                  }]
                }"#,
            ));
        }
        if req.url == "https://www.esmo.org/rss/feed/esmo-news" {
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/rss+xml",
                r#"<?xml version="1.0"?><rss version="2.0"><channel><item>
                  <title>Phase 3 MARIPOSA-2 Trial Shows PFS Improvement in EGFR-Mutated Lung Cancer</title>
                  <link>https://www.esmo.org/oncology-news/mariposa-2-phase3</link>
                  <description>Short ESMO summary teaser.</description>
                  <pubDate>Fri, 04 Dec 2026 10:00:00 GMT</pubDate>
                </item></channel></rss>"#,
            ));
        }
        if req.url == "https://www.esmo.org/oncology-news/mariposa-2-phase3" {
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "text/html",
                r#"<html><head><meta name="citation_doi" content="10.1016/j.annonc.2026.12.005"/></head>
                <body><article><h1>MARIPOSA-2 Phase 3 Results</h1><p>COPYRIGHTED_ESMO_ARTICLE_BODY_MUST_NOT_PERSIST. Trial Registration: NCT04988295.</p></article></body></html>"#,
            ));
        }
        Ok(MockHttpTransport::status_response(&req.url, 404, &[], ""))
    }));
    let _ = (transport, expected_epmc_fallback);

    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let mut ctx = AdapterContext::new(transport_with_routes.clone(), Arc::new(NoopSleeper));
    ctx.now = now;

    let pubmed_source = SourceRecord {
        id: String::from("src-pm"),
        name: String::from("PubMed Tier 1B"),
        feed_url: String::from(pubmed_feed_url),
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
        config: None,
    };
    let pm_items = chairside_pipeline::ingest::fetch_feed_items(&pubmed_source, &ctx).await?;
    assert_eq!(pm_items.len(), 2);
    assert_eq!(pm_items[0].license_tier, Some(LicenseTier::OpenAccess));
    assert_eq!(pm_items[1].license_tier, Some(LicenseTier::Restricted));

    let openfda_source = SourceRecord {
        id: String::from("src-openfda"),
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
        config: None,
    };
    let fda_items = chairside_pipeline::ingest::fetch_feed_items(&openfda_source, &ctx).await?;
    assert_eq!(fda_items.len(), 1);
    assert!(fda_items[0].text.contains("TROPION-Breast01"));
    assert_eq!(fda_items[0].license_tier, Some(LicenseTier::PublicDomain));

    let esmo_source = SourceRecord {
        id: String::from("src-esmo"),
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
        config: Some(json!({"requires_primary_doi": true})),
    };
    let esmo_items = chairside_pipeline::ingest::fetch_feed_items(&esmo_source, &ctx).await?;
    assert_eq!(esmo_items.len(), 1);
    assert_eq!(
        esmo_items[0].url,
        "https://doi.org/10.1016/j.annonc.2026.12.005"
    );
    assert!(
        !esmo_items[0]
            .text
            .contains("COPYRIGHTED_ESMO_ARTICLE_BODY_MUST_NOT_PERSIST")
    );
    assert!(esmo_items[0].text.contains("NCT04988295"));

    Ok(())
}

#[tokio::test]
async fn vet_handles_score_clamping_503_retry_429_deferral_and_404_config_error() -> TestResult {
    let gemini_url = "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent";

    // 1. 503 transient error on attempt 1 -> 200 valid output on attempt 2, with inflated model
    //    scores on a marginal 1.2-month PFS gain (HR 0.84) clamped by ESMO-MCBS cap (`hope <= 14`)!
    let marginal_url = "https://pmc.ncbi.nlm.nih.gov/articles/PMC9988776/";
    let mut inflated = sample_valid_editor_output(marginal_url);
    inflated.headline = String::from(
        "Investigational regimen adds 1.2 months of progression-free survival in metastatic lung cancer",
    );
    inflated.layer1 = String::from(
        "In 320 adults with metastatic lung cancer, the investigational regimen yielded median progression-free survival of 5.4 months compared with 4.2 months on chemotherapy (hazard ratio 0.84).",
    );
    inflated.layer2 = String::from(
        "The regimen is given as an intravenous infusion every 3 weeks. Overall survival showed no statistically significant difference between groups. Common side effects included fatigue and diarrhea.",
    );
    inflated.study_context = String::from(
        "Study context and limits: Randomized Phase 3 trial in 320 adults. Progression-free survival was the primary endpoint and overall survival was not improved.",
    );
    inflated.cancer_tag = CancerTag::Lung;
    inflated.evidence_stage_score = 25;
    inflated.human_relevance_score = 24;
    inflated.readability_score = 25;
    inflated.constructive_hope_score = 24;

    let inner_str = serde_json::to_string(&inflated)?;
    let ok_env = serde_json::to_string(&json!({
        "candidates": [{
            "finishReason": "STOP",
            "content": { "parts": [{ "text": inner_str }] }
        }]
    }))?;

    let transport = Arc::new(MockHttpTransport::new());
    transport.enqueue(
        gemini_url,
        Ok(MockHttpTransport::status_response(
            gemini_url,
            503,
            &[],
            "UNAVAILABLE",
        )),
    );
    transport.enqueue(
        gemini_url,
        Ok(MockHttpTransport::ok_response(
            gemini_url,
            "application/json",
            ok_env,
        )),
    );

    let caller = HttpScienceEditorModelCaller {
        config: LlmConfig {
            api_url: String::from("https://generativelanguage.googleapis.com/v1beta"),
            api_key: String::from("key"),
            model: String::from("gemini-3.5-flash-lite"),
        },
        transport: transport.clone(),
        sleeper: Arc::new(NoopSleeper),
        retry_delay_ms: 0,
    };

    let cand = VetCandidateRow {
        id: String::from("cand-marginal"),
        title: Some(String::from(
            "Randomized Phase 3 Trial in 320 Lung Cancer Patients",
        )),
        external_url: String::from(marginal_url),
        raw_text: String::from(
            "In this randomized Phase 3 clinical trial of 320 adult patients with metastatic lung cancer, median progression-free survival was 5.4 months versus 4.2 months (gain of 1.2 months; hazard ratio 0.84; p = 0.04) every 3 weeks. Overall survival showed no statistically significant difference.",
        ),
        source_published_at: Some(String::from("2026-12-06T00:00:00Z")),
        license_tier: Some(String::from("open_access")),
        ..VetCandidateRow::default()
    };

    let outcome = vet_candidate(
        &cand,
        &VetCandidateDeps {
            model_caller: &caller,
            transport: transport.as_ref(),
            skip_external_integrity_checks: true,
            llm_paid_zero_retention: false,
        },
    )
    .await?;

    assert!(!outcome.gate_passed);
    assert_eq!(outcome.status, EditorialStatus::QuarantinedAuto);
    let scored = outcome.output.ok_or("expected scored output")?;
    assert!(scored.constructive_hope_score <= 14);
    assert!(scored.reasoning.contains("[Deterministic audit:"));

    // 2. HTTP 429 defers cleanly with 0 strikes (`should_fail_exit() == false`),
    //    whereas HTTP 404 model not found fails non-zero (`should_fail_exit() == true`) with 0 strikes!
    transport.enqueue(
        gemini_url,
        Ok(MockHttpTransport::status_response(
            gemini_url,
            429,
            &[("Retry-After", "30")],
            "RESOURCE_EXHAUSTED",
        )),
    );
    let store_429 = MockSupabaseStore::new(false);
    store_429.set_table_rows(
        "raw_candidates",
        json!([{
            "id": "cand-429",
            "title": "FDA approves test therapy",
            "external_url": "https://www.fda.gov/drugs/t1",
            "raw_text": "FDA approval in 300 patients.",
            "source_published_at": "2026-12-06T00:00:00Z",
            "license_tier": "public_domain",
            "vet_attempts": 0
        }]),
    );
    let now = Utc
        .with_ymd_and_hms(2026, 12, 8, 12, 0, 0)
        .single()
        .ok_or("bad date")?;
    let rep_429 = run_vet(
        &store_429,
        transport.as_ref(),
        &NoopSleeper,
        &caller,
        &VetOptions {
            batch_size: 12,
            dry_run: false,
            skip_external_integrity_checks: true,
            pace_delay_ms: 0,
            now,
            ..VetOptions::default()
        },
    )
    .await?;
    assert_eq!(rep_429.status, "rate_limited_429_deferred");
    assert_eq!(rep_429.rate_limited_deferred, 1);
    assert!(!rep_429.should_fail_exit());

    transport.enqueue(
        gemini_url,
        Ok(MockHttpTransport::status_response(
            gemini_url,
            404,
            &[],
            "models/retired-model is not found",
        )),
    );
    let rep_404 = run_vet(
        &store_429,
        transport.as_ref(),
        &NoopSleeper,
        &caller,
        &VetOptions {
            batch_size: 12,
            dry_run: false,
            skip_external_integrity_checks: true,
            pace_delay_ms: 0,
            now,
            ..VetOptions::default()
        },
    )
    .await?;
    assert_eq!(rep_404.status, "llm_config_error");
    assert!(rep_404.should_fail_exit());

    Ok(())
}

#[test]
fn cli_binary_help_and_offline_vet_dry_run_execute_cleanly() -> TestResult {
    let bin = env!("CARGO_BIN_EXE_chairside-pipeline");

    let help_out = std::process::Command::new(bin).arg("--help").output()?;
    assert!(help_out.status.success());
    let help_stdout = String::from_utf8_lossy(&help_out.stdout);
    assert!(help_stdout.contains("chairside-pipeline ingest [--dry-run]"));
    assert!(help_stdout.contains("chairside-pipeline vet [--batch-size 12] [--dry-run]"));
    assert!(help_stdout.contains("chairside-pipeline check-retractions"));

    let vet_dry_out = std::process::Command::new(bin)
        .args(["vet", "--batch-size", "12", "--dry-run"])
        .env_remove("SUPABASE_URL")
        .env_remove("SUPABASE_SERVICE_ROLE_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("LLM_API_KEY")
        .output()?;
    assert!(vet_dry_out.status.success());
    let parsed_json: Value = serde_json::from_slice(&vet_dry_out.stdout)?;
    assert_eq!(parsed_json.get("status"), Some(&json!("ok")));
    assert_eq!(parsed_json.get("dryRun"), Some(&json!(true)));

    Ok(())
}

// ============================================================================================
// Supabase opaque `sb_secret_` / `sb_publishable_` keys travel on `apikey` only
// ============================================================================================

fn recorded_header<'r>(req: &'r HttpRequest, name: &str) -> Option<&'r str> {
    req.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[tokio::test]
async fn opaque_sb_keys_send_apikey_only_while_legacy_jwt_keys_also_send_bearer() -> TestResult {
    let legacy_jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJyb2xlIjoic2VydmljZV9yb2xlIn0.sig";
    let cases: [(&str, bool); 4] = [
        ("sb_secret_pipeline_test_key", true),
        ("SB_SECRET_Upper_Case_Key", true),
        ("sb_publishable_pipeline_test_key", true),
        (legacy_jwt, false),
    ];

    for (key, opaque) in cases {
        let transport = Arc::new(MockHttpTransport::new().with_fallback(|req| {
            Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/json",
                "[]",
            ))
        }));
        let client = SupabaseRestClient::new(
            SupabaseConfig {
                url: String::from("https://project.supabase.co"),
                service_role_key: key.to_owned(),
                anon_key: None,
            },
            transport.clone(),
            false,
        )?;

        let _ = client.select_raw("sources", "select=id").await?;
        let _ = client
            .insert_raw(
                "raw_candidates",
                json!([{"id": "x"}]),
                InsertOptions::default(),
            )
            .await?;
        let _ = client
            .update_raw("stories", "id=eq.y", json!({"status": "archived"}))
            .await?;
        let _ = client
            .rpc_raw("purge_expired_raw_candidate_texts", json!({}))
            .await?;

        let requests = transport.recorded_requests();
        assert_eq!(
            requests.len(),
            4,
            "every call reaches the transport for {key}"
        );
        for req in &requests {
            assert_eq!(recorded_header(req, "apikey"), Some(key));
            let bearer_count = req
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                .count();
            if opaque {
                assert_eq!(
                    bearer_count, 0,
                    "opaque key {key} must never be sent as Authorization: Bearer ({})",
                    req.url
                );
            } else {
                assert_eq!(bearer_count, 1);
                assert_eq!(
                    recorded_header(req, "Authorization"),
                    Some(format!("Bearer {key}").as_str())
                );
            }
        }
    }

    Ok(())
}

#[test]
fn openfda_approvals_search_query_is_encoded_once_without_literal_plus() -> TestResult {
    let now = Utc
        .with_ymd_and_hms(2026, 12, 12, 18, 0, 0)
        .single()
        .ok_or("invalid test timestamp")?;
    let url = chairside_pipeline::ingest::build_openfda_approvals_url(
        "https://api.fda.gov/drug/drugsfda.json",
        now,
    )?;
    let query = url.query().ok_or("openFDA URL must carry a query string")?;

    assert!(
        query.contains("+AND+") || query.contains("%20AND%20"),
        "AND must be encoded once as a space: {query}"
    );
    assert!(
        query.contains("+TO+") || query.contains("%20TO%20"),
        "TO must be encoded once as a space: {query}"
    );
    assert!(!query.contains("%2BAND%2B"), "double-encoded AND: {query}");
    assert!(!query.contains("%2BTO%2B"), "double-encoded TO: {query}");
    assert!(
        !query.contains("%2B"),
        "no literal plus may reach openFDA: {query}"
    );
    assert!(query.contains("limit=40"));

    let search = url
        .query_pairs()
        .find(|(k, _)| k == "search")
        .map(|(_, v)| v.into_owned())
        .ok_or("search parameter missing")?;
    assert_eq!(
        search,
        "submissions.submission_status:\"AP\" AND submissions.submission_status_date:[20261028 TO 20261212]"
    );

    // A feed_url that already pins `search` / `limit` is preserved verbatim.
    let pinned = chairside_pipeline::ingest::build_openfda_approvals_url(
        "https://api.fda.gov/drug/drugsfda.json?search=openfda.brand_name:DATROWAY&limit=5",
        now,
    )?;
    assert_eq!(
        pinned.query_pairs().filter(|(k, _)| k == "search").count(),
        1
    );
    assert_eq!(
        pinned.query_pairs().filter(|(k, _)| k == "limit").count(),
        1
    );
    Ok(())
}

fn europe_pmc_rescue_transport(license: &'static str) -> Arc<MockHttpTransport> {
    Arc::new(MockHttpTransport::new().with_fallback(move |req| {
        if req
            .url
            .starts_with("https://www.ebi.ac.uk/europepmc/webservices/rest/search?")
        {
            assert!(
                req.url.contains("EXT_ID%3A39222333+AND+SRC%3AMED"),
                "Europe PMC query must be encoded once: {}",
                req.url
            );
            return Ok(MockHttpTransport::ok_response(
                &req.url,
                "application/json",
                format!(
                    r#"{{"resultList": {{"result": [{{"pmid": "39222333", "isOpenAccess": "Y", "license": "{license}"}}]}}}}"#
                ),
            ));
        }
        Err(PipelineError::Network {
            url: req.url.clone(),
            message: String::from("unmocked host in rescue test"),
            is_timeout: false,
        })
    }))
}

fn restricted_pubmed_rescue_candidate() -> VetCandidateRow {
    VetCandidateRow {
        id: String::from("cand-epmc-rescue"),
        title: Some(String::from(
            "Datopotamab deruxtecan versus chemotherapy in hormone receptor-positive breast cancer",
        )),
        external_url: String::from("https://pubmed.ncbi.nlm.nih.gov/39222333/"),
        raw_text: String::from(
            "OPEN_ACCESS_ABSTRACT_SENTINEL. In 732 adults with breast cancer, median progression-free survival was 6.9 versus 4.9 months.",
        ),
        fetched_at: Some(String::from("2026-12-10T04:53:31.129+00:00")),
        source_published_at: Some(String::from("2026-12-08T00:00:00Z")),
        // Ingest default: fetched_at + 14 days (not an explicit override).
        raw_text_purge_after: Some(String::from("2026-12-24T04:53:31.129+00:00")),
        license_tier: Some(String::from("restricted")),
        extracted_ids: Some(CandidateExtractedIds {
            doi: None,
            pmid: Some(String::from("39222333")),
            nct_ids: Vec::new(),
            journal: Some(String::from("Lancet Oncology")),
            is_open_access: None,
        }),
        ..VetCandidateRow::default()
    }
}

struct RescueCountingCaller {
    calls: AtomicUsize,
    prompts: Mutex<Vec<String>>,
}

impl ModelCaller for RescueCountingCaller {
    fn call_model<'a>(
        &'a self,
        _candidate: &'a VetCandidateRow,
        prompt_input: &'a CandidatePromptInput,
    ) -> BoxFuture<'a, Result<ScienceEditorOutput, LlmError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut g) = self.prompts.lock() {
            g.push(prompt_input.raw_text.clone());
        }
        let out = sample_valid_editor_output("https://pubmed.ncbi.nlm.nih.gov/39222333/");
        Box::pin(async move { Ok(out) })
    }
}

#[test]
fn europe_pmc_rescue_eligibility_ignores_ingest_default_purge_but_honors_overrides() {
    let base = restricted_pubmed_rescue_candidate();
    assert!(!has_explicit_raw_text_purge_override(&base));
    assert!(is_europe_pmc_open_access_rescue_eligible(&base));

    let mut overridden = base.clone();
    overridden.raw_text_purge_after = Some(String::from("2026-12-13T04:53:31.129+00:00"));
    assert!(has_explicit_raw_text_purge_override(&overridden));
    assert!(!is_europe_pmc_open_access_rescue_eligible(&overridden));

    let mut no_fetched_at = base.clone();
    no_fetched_at.fetched_at = None;
    assert!(has_explicit_raw_text_purge_override(&no_fetched_at));

    let mut no_purge = base.clone();
    no_purge.raw_text_purge_after = None;
    assert!(!has_explicit_raw_text_purge_override(&no_purge));
    assert!(is_europe_pmc_open_access_rescue_eligible(&no_purge));

    let mut marked_closed = base.clone();
    if let Some(ids) = marked_closed.extracted_ids.as_mut() {
        ids.is_open_access = Some(false);
    }
    assert!(!is_europe_pmc_open_access_rescue_eligible(&marked_closed));

    let mut not_pubmed = base.clone();
    not_pubmed.external_url = String::from("https://www.nejm.org/doi/full/10.1056/NEJMoa2409999");
    assert!(!is_europe_pmc_open_access_rescue_eligible(&not_pubmed));

    let mut public_domain = base;
    public_domain.license_tier = Some(String::from("public_domain"));
    assert!(!is_europe_pmc_open_access_rescue_eligible(&public_domain));
}

#[tokio::test]
async fn europe_pmc_cc_by_rescues_restricted_pubmed_candidate_from_free_tier_hold() -> TestResult {
    let transport = europe_pmc_rescue_transport("cc by");
    let caller = RescueCountingCaller {
        calls: AtomicUsize::new(0),
        prompts: Mutex::new(Vec::new()),
    };
    let outcome = vet_candidate(
        &restricted_pubmed_rescue_candidate(),
        &VetCandidateDeps {
            model_caller: &caller,
            transport: transport.as_ref(),
            skip_external_integrity_checks: false,
            llm_paid_zero_retention: false,
        },
    )
    .await?;

    assert_eq!(outcome.license_tier, LicenseTier::OpenAccess);
    assert_eq!(caller.calls.load(Ordering::SeqCst), 1);
    let prompts = caller.prompts.lock().map_err(|_| "mutex poisoned")?.clone();
    assert!(
        prompts
            .iter()
            .any(|p| p.contains("OPEN_ACCESS_ABSTRACT_SENTINEL")),
        "rescued CC BY abstract is groundable open-access text"
    );
    assert!(
        !outcome
            .hard_fail_reasons
            .iter()
            .any(|r| r == FREE_TIER_MANUAL_DRAFT_REASON),
        "CC BY open-access PubMed paper must not be held: {:?}",
        outcome.hard_fail_reasons
    );
    assert!(
        outcome
            .validator_warnings
            .iter()
            .any(|w| w == "license_rescue:europe_pmc_open_access:cc_by"),
        "{:?}",
        outcome.validator_warnings
    );
    Ok(())
}

#[tokio::test]
async fn europe_pmc_nc_license_or_explicit_override_keeps_free_tier_hold() -> TestResult {
    for (license, override_purge) in [("cc by-nc", false), ("cc by", true), ("cc0", true)] {
        let transport = europe_pmc_rescue_transport(license);
        let caller = RescueCountingCaller {
            calls: AtomicUsize::new(0),
            prompts: Mutex::new(Vec::new()),
        };
        let mut candidate = restricted_pubmed_rescue_candidate();
        if override_purge {
            candidate.raw_text_purge_after = Some(String::from("2026-12-11T00:00:00.000+00:00"));
        }
        let outcome = vet_candidate(
            &candidate,
            &VetCandidateDeps {
                model_caller: &caller,
                transport: transport.as_ref(),
                skip_external_integrity_checks: false,
                llm_paid_zero_retention: false,
            },
        )
        .await?;
        assert_eq!(outcome.license_tier, LicenseTier::Restricted, "{license}");
        assert_eq!(caller.calls.load(Ordering::SeqCst), 0, "{license}");
        assert_eq!(
            outcome.hard_fail_reasons,
            vec![FREE_TIER_MANUAL_DRAFT_REASON]
        );
        let hit_rest_search = transport
            .recorded_requests()
            .iter()
            .any(|r| r.url.contains("/europepmc/webservices/rest/search"));
        assert_eq!(
            hit_rest_search, !override_purge,
            "an explicit purge override must skip the Europe PMC license lookup"
        );
    }

    // CC0 without an override is rescued as well.
    let transport = europe_pmc_rescue_transport("cc0");
    let caller = RescueCountingCaller {
        calls: AtomicUsize::new(0),
        prompts: Mutex::new(Vec::new()),
    };
    let outcome = vet_candidate(
        &restricted_pubmed_rescue_candidate(),
        &VetCandidateDeps {
            model_caller: &caller,
            transport: transport.as_ref(),
            skip_external_integrity_checks: false,
            llm_paid_zero_retention: false,
        },
    )
    .await?;
    assert_eq!(outcome.license_tier, LicenseTier::OpenAccess);
    assert_eq!(caller.calls.load(Ordering::SeqCst), 1);
    Ok(())
}
