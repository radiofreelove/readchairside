# Clinical validation and pipeline

This guide walks through how a public oncology record becomes a reviewed Chairside story: which sources are read, which deterministic checks run before and after the language model, and how published stories are re-checked every week. It covers three crates:

- [`chairside-types`](../crates/chairside-types): the shared enums, payloads, and limits.
- [`chairside-validator`](../crates/chairside-validator): the prefilter, post-validator, scorer, and rubric gate.
- [`chairside-pipeline`](../crates/chairside-pipeline): the `ingest`, `vet`, and `check-retractions` CLI.

Related guides: [Architecture](ARCHITECTURE.md), [Privacy and security](PRIVACY_AND_SECURITY.md), [Operations and workflows](OPERATIONS_AND_WORKFLOWS.md).

## Contents

- [Pipeline overview](#pipeline-overview)
- [Shared types](#shared-types)
- [Source registry](#source-registry)
- [Outbound HTTP safety](#outbound-http-safety)
- [Prefilter and freshness](#prefilter-and-freshness)
- [Deduplication and authority promotion](#deduplication-and-authority-promotion)
- [Pre-LLM trial integrity checks](#pre-llm-trial-integrity-checks)
- [Copyright and data minimization](#copyright-and-data-minimization)
- [Post-validation](#post-validation)
- [Deterministic scoring and the rubric gate](#deterministic-scoring-and-the-rubric-gate)
- [Weekly retraction sweep](#weekly-retraction-sweep)
- [Test coverage](#test-coverage)

## Pipeline overview

```mermaid
flowchart TD
  A["26 active sources in 4 lanes"] --> B["safe_fetch: HTTPS, SSRF-safe DNS, 3 redirect hops max"]
  B --> C["Parse RSS, Atom, JSON, XML, or HTML"]
  C --> D["prefilter(): topic, human cohort, exclusions, 40 words, 30d or 90d"]
  D -->|"keep"| E["dedupe_for_candidate(): url:sha256 and story_cluster_key"]
  D -->|"reject"| R1["not persisted"]
  E --> F["raw_candidates: pending_vet"]
  F --> G["vet: Crossref, Europe PMC, ClinicalTrials.gov v2"]
  G -->|"withdrawn, suspended, futility terminated, retracted"| Q["quarantined_auto with hard fail"]
  G --> H{"license_tier = restricted and free-tier LLM?"}
  H -->|"yes, CT.gov results >= 40 words"| I["ground on public-domain ClinicalTrials.gov text"]
  H -->|"yes, no public results"| J["free_tier_closed_access_manual_draft (no LLM call)"]
  H -->|"no"| K["Science Editor LLM with untrusted_candidate_data"]
  I --> K
  K --> L["normalize_llm_draft_typography"]
  L --> M["evaluate_candidate_deterministically: min(code, model) scores"]
  M --> N["validate_draft: style, limits, grounding"]
  N --> O{"passes_editorial_gate and valid?"}
  O -->|"yes"| P["stories: in_review"]
  O -->|"no"| Q
  J --> Q
```

The CLI usage string in [`main.rs`](../crates/chairside-pipeline/src/main.rs):

```text
chairside-pipeline ingest [--dry-run]
chairside-pipeline vet [--batch-size 12] [--dry-run] [--requeue-vet-failed] [--requeue-max-age-days 30]
chairside-pipeline check-retractions [--batch-size 400] [--dry-run]
chairside-pipeline all [--batch-size 12] [--dry-run]
```

`--dry-run` performs every read and every check but sends zero Supabase `POST`, `PATCH`, or RPC writes. Each subcommand prints a JSON summary that [`cron-pipeline.yml`](../.github/workflows/cron-pipeline.yml) copies into the job summary.

## Shared types

[`chairside-types`](../crates/chairside-types/src/lib.rs) is the only definition of the clinical vocabulary. PostgreSQL enums, the validator, the pipeline, the admin Worker, `admin/app.js`, and the iOS app all use the same values.

| Enum | Count | Values |
| --- | --- | --- |
| `CancerTag` | 13 | `Breast`, `Lung`, `Colorectal & GI`, `Blood & Marrow`, `Prostate`, `Gynecologic`, `Melanoma`, `Kidney & Bladder`, `Brain & CNS`, `Head & Neck`, `Sarcoma`, `Other & Multi-Cancer`, `Supportive Care` |
| `EvidenceStage` | 6 | `fda_approval`, `phase_3_trial`, `phase_2_trial`, `phase_1_trial`, `real_world_outcomes`, `supportive_care_guideline` |
| `Jurisdiction` | 5 | `US_FDA`, `GLOBAL_TRIAL`, `EU_EMA`, `UK_MHRA`, `HEALTH_CANADA` |
| `ApprovalPathway` | 3 | `regular`, `accelerated`, `not_applicable` |
| `EditorialStatus` | 6 | `quarantined_auto`, `in_review`, `published`, `rejected_human`, `archived`, `vet_failed` |
| `RetractionStatus` | 4 | `clear`, `flagged`, `retracted`, `withdrawn` |
| `LicenseTier` | 3 | `public_domain`, `open_access`, `restricted` |
| `AuthorityTier` | 4 | `us_fda` (100), `peer_reviewed_journal` (80), `nci_society` (60), `secondary` (40) |
| `IngestStatus` | 8 | includes `pending_vet`, `vetted_pass`, `vetted_fail`, `skipped_duplicate`, `vet_failed` |

Field limits come from `DEFAULT_FIELD_LIMITS` in [`editorial.rs`](../crates/chairside-types/src/editorial.rs):

| Field | Max words | Max sentences |
| --- | --- | --- |
| `badge` | 12 | none |
| `headline` | 24 | 1 |
| `layer1` (`why_it_matters`) | 100 | 4 |
| `layer2` (`layer_two_body`) | 160 | 6 |
| `study_context` | 140 | 5 |
| `correction_note` | 80 | none |

## Source registry

`default_verified_source_registry()` in [`sources.rs`](../crates/chairside-pipeline/src/sources.rs) lists the 26 active ingestion sources, mirroring the active ingestion rows in [`supabase/seed/0001_sources_and_sample_stories.sql`](../supabase/seed/0001_sources_and_sample_stories.sql). Live runs read `public.sources`; `--dry-run` without a configured `SUPABASE_URL` falls back to this registry.

### Lane 1: regulatory and safety (12 sources)

| Source | Kind | Jurisdiction |
| --- | --- | --- |
| FDA Oncology / Hematologic Approval Notifications | `html` | `US_FDA` |
| FDA Biologics RSS | `rss` | `US_FDA` |
| FDA Press Releases RSS | `rss` | `US_FDA` |
| FDA MedWatch Safety Alerts RSS | `rss` | `US_FDA` |
| openFDA Drug Approvals API | `api` | `US_FDA` |
| openFDA Drug Shortages API | `api` | `US_FDA` |
| European Medicines Agency (EMA) New Human Medicines & News RSS | `rss` | `EU_EMA` |
| EMA New Human Medicines (EPAR) | `rss` | `EU_EMA` |
| Health Canada Health Product Alerts & Recalls | `rss` | `HEALTH_CANADA` |
| UK MHRA Drug Safety Update Atom Feed | `atom` | `UK_MHRA` |
| UK MHRA Oncology & Safety Search API | `api` | `UK_MHRA` |
| UK MHRA Drug Safety Update JSON API | `gov_uk_search_api` | `UK_MHRA` |

### Lane 2: peer-reviewed literature (7 sources)

| Source | Kind |
| --- | --- |
| PubMed Tier 1A Completed Cochrane Oncology & Supportive Care Reviews | `pubmed_query` |
| PubMed Tier 1B Clinical Oncology Journals | `pubmed_query` |
| PubMed Tier 1C Supportive Care Journals | `pubmed_query` |
| PubMed Tier 1B-Epub Clinical Oncology Ahead-of-Print | `pubmed_query` |
| PubMed Tier 1C-Epub Supportive Care Ahead-of-Print | `pubmed_query` |
| NCBI PMC Open-Access Oncology & Supportive Care | `pubmed_query` (`db=pmc`) |
| Europe PMC Open Access Oncology API | `europe_pmc_query` |

All five PubMed queries use `reldate=45` and `datetype=edat` and restrict to `"Humans"[MeSH]`. NCBI requests are spaced at 380 ms without `NCBI_API_KEY` and 125 ms with it.

### Lane 3: trial results registry (1 source)

`ClinicalTrials.gov Completed Phase 3 API` queries `https://clinicaltrials.gov/api/v2/studies` with `query.cond=cancer`, `AREA[Phase]PHASE3 AND AREA[HasResults]true`, sorted by `ResultsFirstPostDate:desc`.

### Lane 4: public-health institutes and oncology societies (6 sources)

NCI Cancer Currents RSS, NCI News Releases RSS, NCI Cancer Health Disparities & Survivorship Blog RSS, NCI Center for Global Health Oncology Blog RSS, ESMO Oncology News RSS, and MASCC Supportive Care RSS. ESMO and MASCC carry `requires_primary_doi = true`: `apply_society_primary_doi_policy` drops any society news item without a DOI or PMID and replaces the item URL with the `https://doi.org/...` or PubMed link, so the candidate points at the primary study rather than the news post.

### Reference and retired rows

The seed also holds rows that are not ingestion feeds. `FDA Verified Clinical Benefit Cancer Approvals`, `FDA Withdrawn Cancer Accelerated Approvals`, and `openFDA Drug Label Enrichment API` are `source_kind = 'reference'` rows consumed by enrichment and the retraction sweep. `Health Canada Notice of Compliance (NOC) API` (an unpaginated 23.34 MB dump) and `NICE Oncology Technology Appraisals` (WAF 403) are kept with `active = false`.

### Fetch health telemetry

Migration [`0008_pipeline_audit_fixes.sql`](../supabase/migrations/0008_pipeline_audit_fixes.sql) added `last_attempted_at`, `last_fetch_status`, `last_fetch_error`, and `consecutive_failures` to `public.sources`. Ingest updates them on every live run, and the `/admin/` Sources Health tab shows failing sources and the 30-day `vet_failed` count.

## Outbound HTTP safety

[`http.rs`](../crates/chairside-pipeline/src/http.rs) wraps `reqwest` (with `rustls`) so that no source, redirect, or enrichment link can reach a private network.

- **Scheme.** `validate_public_https_url` rejects anything but `https://`, on the initial URL and on every redirect hop.
- **DNS pinning.** `SsrfSafeDnsResolver` implements `reqwest::dns::Resolve`. It resolves the host, then rejects the request if any returned address is private or reserved, before a TCP or TLS socket opens. Blocked ranges include loopback, RFC 1918, link-local and cloud metadata (`169.254.169.254`), carrier-grade NAT (`100.64.0.0/10`), multicast, broadcast, unspecified, unique-local IPv6 (`fc00::/7`), and IPv4-mapped, IPv4-compatible, and NAT64 IPv6 forms of private IPv4 addresses.
- **Redirects.** `safe_fetch` follows redirects one hop at a time (`redirect = manual`), revalidates each `Location`, and stops after `DEFAULT_MAX_REDIRECTS = 3`. The default timeout is 15 s (`DEFAULT_REQUEST_TIMEOUT_MS = 15_000`).
- **Identification.** Requests send `ChairsideEditorial/1.0 (+https://readchairside.com; mailto=editorial@readchairside.com)` so Crossref, Europe PMC, and NCBI can place the pipeline in their polite pools.
- **FDA edge handling.** `fetch_fda_with_akamai_retry` sends browser-compatible headers to `www.fda.gov`, keeps every redirect on `fda.gov` or a subdomain, and retries once after 1,500 ms on HTTP 401, 403, 429, or 5xx. Detail-page fetches are spaced at `FDA_DETAIL_FETCH_SPACING_MS = 300`. `api.fda.gov` is excluded from this path because it is a JSON API, not the Akamai-fronted site.
- **Bot walls.** `is_html_bot_wall` detects HTML challenge pages served where XML or JSON was expected, so they are counted as fetch errors instead of being parsed as content.

## Prefilter and freshness

`prefilter()` in [`prefilter.rs`](../crates/chairside-validator/src/prefilter.rs) runs on every parsed item before it is stored. It returns `keep` plus a list of reason codes.

| Reason code | Rule |
| --- | --- |
| `paywalled_stat_plus` | STAT+ paywall title |
| `paywall_or_stub_snippet` | paywall teaser text or fewer than 40 substantive words |
| `hospital_promotional_marketing` | hospital promotion language |
| `press_wire` | PR Newswire, Business Wire, GlobeNewswire, EurekAlert, or Accesswire host |
| `blocked_index_or_roundup` | FDA hub pages, GOV.UK collections, archive hosts, multi-drug roundup titles |
| `epidemiology_scare_headline` | population-risk scare headline |
| `blocked_protocol` | trial protocol rather than results |
| `blocked_erratum`, `blocked_commentary`, `blocked_recall` | errata, commentaries, and recall notices |
| `non_oncology_general_feed` | a general feed item with no oncology or supportive-care topic match |
| `preclinical_title`, `preclinical_no_human_markers` | animal or cell-line markers without human-cohort markers |
| `missing_published_date`, `invalid_future_published_date` | missing date, or a date more than 60 days in the future |
| `stale_item_over_30d`, `stale_guideline_over_90d` | freshness window exceeded |

The human-cohort check uses word-boundary regexes (`(?-u:\b)`) on the title first, then on the title plus body. A title that mentions mice and patients passes; a title that mentions only xenografts fails.

The freshness window is 30 days, or 90 days when the source is flagged `is_guideline` or the text matches guideline, consensus statement, Cochrane, or systematic review. The same windows are enforced again at vet time (`check_candidate_freshness_for_vet`) and in SQL by `public.expire_stale_pending_candidates()`, which the `vet` command calls before claiming work.

## Deduplication and authority promotion

[`dedupe.rs`](../crates/chairside-pipeline/src/dedupe.rs) gives every candidate two keys:

- `dedupe_key = url:<sha256>` of the canonicalized URL, which blocks exact re-ingestion.
- `story_cluster_key`, chosen in priority order: `cluster:doi:...`, then `cluster:nct:...`, then `cluster:pmid:...`, then `cluster:url:<sha256>`.

When a candidate joins an existing cluster, `resolve_cluster_winner` decides which record represents the study:

1. Peers that already failed (`vetted_fail`, `vet_failed`, `rejected_prefilter`, `skipped_duplicate`) never suppress a new candidate.
2. A higher `authority_rank` wins: `us_fda` (100) > `peer_reviewed_journal` (80) > `nci_society` (60) > `secondary` (40).
3. On a tie, the more open `LicenseTier` wins: `public_domain` > `open_access` > `restricted`.

`titles_represent_same_story` catches the same study reported without shared identifiers, using numbered trial codes such as `KEYNOTE-522`, shared oncology drug names, and clinical-token Jaccard similarity between titles. Conflicting study identifiers always mean different stories.

## Pre-LLM trial integrity checks

`vet_candidate` in [`vet.rs`](../crates/chairside-pipeline/src/vet.rs) runs integrity checks before any model call, using [`integrity.rs`](../crates/chairside-pipeline/src/integrity.rs).

1. **Crossref and Retraction Watch.** `check_crossref_integrity` fetches `https://api.crossref.org/works/{doi}?mailto=editorial@readchairside.com` and marks the DOI compromised when `updated-by` or `update-to` contains a retraction, withdrawal, expression of concern, or removal, or when `relation.is-retracted-by` is present. Lookup failures become warnings, not passes.
2. **Europe PMC PMID-to-NCT linkage.** `resolve_nct_ids_from_pmid` queries the Europe PMC Annotations API for accession numbers and accepts only annotations from the title, abstract, trial registration, or metadata sections. NCT numbers cited in references or discussion are ignored, so a paper that merely cites a trial is not linked to it.
3. **ClinicalTrials.gov v2.** `fetch_clinical_trial_study_and_integrity` reads `overallStatus`, `whyStopped`, registered `primaryOutcomes`, and the posted `resultsSection`:
   - `WITHDRAWN` and `SUSPENDED` always produce a hard-fail reason (`clinicaltrials_withdrawn:NCT...`, `clinicaltrials_suspended:NCT...`).
   - `TERMINATED` is quarantined (`clinicaltrials_terminated:NCT...`) unless `is_positive_efficacy_termination` recognizes a data monitoring committee stop for overwhelming efficacy, such as "DSMB recommended early stopping for efficacy" or "primary endpoint met". That case records the warning `clinicaltrials_terminated_positive_efficacy` and continues. Any mention of futility, safety, toxicity, accrual, funding, or a sponsor or business decision blocks the carveout; "no new safety concerns" is masked first so it does not count as a safety reason.
   - Registered primary outcomes are passed to the model inside `<clinicaltrials_registry_metadata>` and to `validate_draft` as grounding text.

## Copyright and data minimization

### Free-tier closed-access guard

`resolve_candidate_license_tier` uses the stored `license_tier` when present. Otherwise it classifies the candidate as `PublicDomain` (public-sector hosts such as `fda.gov`, `cancer.gov`, `clinicaltrials.gov`, `ema.europa.eu`, `gov.uk`, `canada.ca`), `OpenAccess` (PMC articles and items marked open access at ingest, where PMC and Europe PMC queries are limited to CC BY and CC0), or `Restricted` (everything else, including any item explicitly marked not open access). Unless `LLM_PAID_ZERO_RETENTION` is `true`, `1`, or `yes`, a `Restricted` candidate is never sent to the model:

- If the linked ClinicalTrials.gov record has a posted `resultsSection` of at least `MIN_CT_GOV_PUBLIC_WORDS = 40` substantive words, `build_clinical_trials_public_domain_summary` replaces the publisher text with that public-domain summary, and the draft carries `FREE_TIER_CT_GOV_GROUNDING_NOTE`: "Drafted from public ClinicalTrials.gov record only (free-tier license guard); verify against linked journal article before publishing."
- Otherwise the candidate is held at zero model cost with the hard-fail reason `free_tier_closed_access_manual_draft` and a note asking the editor to draft it by hand in `/admin/`.

### Prompt isolation

`build_science_editor_user_prompt` in [`prompt.rs`](../crates/chairside-pipeline/src/prompt.rs) escapes `&`, `<`, and `>` in all candidate text, wraps it in `<untrusted_candidate_data>`, and instructs the model to treat the contents as inert source text. Registry metadata goes in a separate `<clinicaltrials_registry_metadata>` block. Raw text is clipped to `MAX_PROMPT_RAW_TEXT_CHARS = 16_000` with a middle truncation marker. The model returns JSON that must match `science_editor_json_schema()`.

### 14-day text and data mining purge

`compute_closed_access_purge_after` sets `raw_candidates.raw_text_purge_after` to 14 days after the editorial decision for non-public-domain text. After each live `vet` run the CLI calls `public.purge_expired_raw_candidate_texts()` (migration [`0003_pass2_hardening.sql`](../supabase/migrations/0003_pass2_hardening.sql)), which replaces expired text with `[purged post-editorial-decision per TDM retention policy]`. The function is `security definer` and executable only by `service_role`. Rows still in `pending_vet` are never purged. Once text is purged, the validator grounds editor edits against the persisted story baseline instead.

### No reader data

The pipeline reads only public sources and `public.raw_candidates`. No reader behavior, preferences, bookmarks, visit notes, or device data exist on the server to send anywhere ([Privacy and security](PRIVACY_AND_SECURITY.md)).

## Post-validation

`validate_draft(draft_input, grounding)` in [`post_validator.rs`](../crates/chairside-validator/src/post_validator.rs) is the gate that both the pipeline and the admin Worker call. It returns `ValidationResult { valid, errors, warnings, draft }`.

### URL locking

`primary_source_url` is replaced with `raw_candidates.external_url` before any check. `is_verbatim_https_primary_source_url` requires byte-for-byte equality with a valid `https://` URL, so a draft cannot swap hosts, strip queries, or add fragments. A changed input URL produces the warning `primary_source_url_relocked_to_raw_candidate`.

### Banned stems

`check_banned_stems` evaluates 12 rules in a fixed order (`BANNED_STEM_LABELS`) and reports each as `{field}:banned_word:{label}`.

| Label | Matches | Clinical exceptions |
| --- | --- | --- |
| `cure` | cure, cured, cures, curing | none |
| `miracle` | miracle, miracles, miraculous | none |
| `breakthrough` | breakthrough, breakthroughs | followed by pain (including cancer pain), nausea, emesis, seizure(s), bleeding, infection(s), or hemolysis; followed by "therapy designation"; "FDA breakthrough therapy" |
| `game_changer` | game changer(s), game-changing | none |
| `magic_bullet` | magic bullet(s) | none |
| `silver_bullet` | silver bullet(s) | none |
| `war_on_cancer` | war on cancer | none |
| `fighting` | fight, fights, fighting, fighter(s) | "infection-fighting" or "infection fighting" followed by white blood cell(s) or neutrophil(s) |
| `battling` | battle, battles, battled, battling | none |
| `warrior` | warrior(s) | none |
| `lose_the_battle` | lose, lost, or losing followed by the, their, her, or his battle | none |
| `revolutionary` | revolutionary | none |

### Typography and placeholders

`check_style_and_banned_stems` also rejects `!` (`exclamation_mark`), em and en dashes `U+2014` and `U+2013` (`em_or_en_dash`), curly quotes `U+2018`, `U+2019`, `U+201C`, `U+201D` (`curly_quotes`), and unreplaced manual-draft placeholders such as `[TBD]` or "manual draft required". Model output is first passed through `normalize_llm_draft_typography`, which converts these characters to plain ASCII, so the check catches what an editor types by hand.

### Word and sentence budgets

Each field is checked against `DEFAULT_FIELD_LIMITS` (table in [Shared types](#shared-types)). `validate_correction_note` enforces a non-empty note of at most 80 words with the same style and stem checks.

### Numeric grounding

Every number in the draft must appear in the grounding text: the candidate title and raw text (or ClinicalTrials.gov text, or the persisted baseline after a purge), registered primary outcomes, and `editor_grounding_notes`. Before comparison, both sides are normalized:

- leading-dot decimals (`.68` to `0.68`), thousands commas (`1,074` to `1074`), and trailing zero decimals (`24.0` to `24`);
- Roman and Arabic phase and stage numerals with `a`, `b`, `c` sub-labels and ranges (`Phase II/III`, `stage 3b`);
- number words, and `half` admitted as `50` or `0.5` only when it describes a patient or cohort proportion (never `half-life`);
- `95% CI` masked so confidence-interval percentages are not treated as efficacy claims.

Units are bound: percentages must match source percentages, hazard ratios must match source hazard ratios, and durations must match the same unit (`month`, `week`, `year`). A hazard-ratio complement, `100 * (1 - HR)` (for example 32 for HR 0.68), is accepted only in a sentence that carries relative-risk or `HR` framing. Errors take the form `layer1:ungrounded_percentage:32` or `study_context:ungrounded_hazard_ratio:0.70`.

### Endpoint attribution and comparators

Numbers are attributed to an endpoint family per sentence (`OS`, `PFS`, `EFS`, `RESPONSE`, `SAFETY_AE`), so a PFS median cannot be presented as overall survival. Comparator pairs (`X vs Y`) must co-occur in the same or adjacent source sentence (`unpaired_comparator_numbers`), and "extended to X from Y" style claims must not invert direction (`inverted_comparator_direction`).

### Absolute metric pairing and headline scope

If the draft uses relative-reduction or `HR` framing anywhere, it must also state an absolute metric (`missing_absolute_metric_for_relative_reduction`). If the headline or Layer 1 uses that framing, Layer 1 itself must contain the absolute metric (`missing_absolute_metric_in_layer1_for_relative_reduction`), so the first paragraph a reader sees is self-contained. Headlines that bundle several therapies are rejected as `omnibus_multi_therapy_headline`.

## Deterministic scoring and the rubric gate

`evaluate_candidate_deterministically` in [`editorial_scorer.rs`](../crates/chairside-validator/src/editorial_scorer.rs) computes four code subscores from the source text, each clamped to `0..=25`:

- `evidence_stage_score` from the verified evidence stage (the model's claimed stage can be downgraded);
- `human_relevance_score` from patient presence, randomization, clinical efficacy or safety content, disease specificity, and cohort size (with deductions for biomarker-only or very small studies);
- `readability_score` from average sentence length, Layer 1 and Layer 2 length, unexplained acronyms, and untranslated jargon;
- `constructive_hope_score` from regulatory status, guideline or safety relevance, survival benefit, and effect size.

The final subscore is `min(code_score, model_score)` for each dimension, so the model can lower a score but never raise it above what the source supports.

### Overall survival verification

`has_verified_survival_benefit` splits the source into clinical sentences and returns `true` only if one sentence shows a positive, mature OS result: a positive verb, a longer median versus comparator, an `HR` below 0.95, or a higher survival rate. Before matching, Latin "per os" (oral dosing) is rewritten to "by mouth" and lowercase `os` is removed, so "administered per os" is never read as overall survival. Sentences are skipped when they are negated, immature or not reached, list secondary endpoints, have `HR >= 0.95`, `p >= 0.05`, or a confidence interval crossing 1.

### Score caps

- **Marginal surrogate cap (ESMO-MCBS style).** `constructive_hope_score` is capped at 14 when the source reports only surrogate endpoints (PFS, ORR), the median gain is under 3.0 months with no `HR` or `HR >= 0.78` (or, for single-arm studies, a response rate under 20 percent), and there is no verified OS benefit, regulatory approval, guideline, safety or shortage alert, or supportive-care quality-of-life benefit. The warning is `marginal_surrogate_magnitude_cap`.
- **Early small cohort cap.** Phase 1 and real-world studies with fewer than 40 participants are capped at 15 unless they are regulatory or supportive-care items (`early_small_cohort_hope_cap`).

### The gate

`passes_editorial_gate` in [`lib.rs`](../crates/chairside-validator/src/lib.rs) is a `const fn`:

```rust
composite >= 76            // MIN_COMPOSITE_SCORE
    && evidence_stage_score >= 15   // MIN_EVIDENCE_STAGE_SCORE
    && constructive_hope_score >= 18 // MIN_CONSTRUCTIVE_HOPE_SCORE
    && !hard_fail_triggered
```

Any subscore above 25 also fails. With the hope cap at 14, a marginal surrogate-only result cannot reach the review queue through the automated path.

### Audit rationale

When code verification changes the model's output, `format_deterministic_audit_note` appends a suffix such as:

```text
[Deterministic audit: stage phase_3_trial -> phase_2_trial; scores clamped 88 -> 80 (hope 22 -> 14: marginal_surrogate_magnitude_cap); hard-fail deterministic:...]
```

Editors see the suffix in the review card, so every downgrade is explained.

### Vet run limits

| Constant | Value |
| --- | --- |
| `DEFAULT_VET_BATCH_SIZE` | 12 candidates per run |
| `MAX_CANDIDATES_PER_RUN` | 25 LLM calls |
| `MAX_DETERMINISTIC_PER_RUN` | 150 candidates including zero-cost holds |
| `DEFAULT_LLM_PACE_DELAY_MS` | 4,000 ms between model calls |
| `MAX_VET_WALL_CLOCK_MS` | 120,000 ms |
| `MAX_VET_ATTEMPTS` | 3 attempts before `vet_failed` |
| `DEFAULT_LLM_MODEL` | `gemini-3.5-flash-lite` (overridable with `GEMINI_MODEL` or `LLM_MODEL`) |

## Weekly retraction sweep

`run_check_retractions` in [`retractions.rs`](../crates/chairside-pipeline/src/retractions.rs) sweeps published `clear` stories (default batch 400, maximum 500, 8 concurrent workers) across four channels:

1. **HTTPS liveness.** `HEAD`, falling back to a ranged `GET` on 405, 403, or 501 (FDA shortage `.cfm` pages use a plain `GET`). HTTP 404, 410, 451, an HTTPS-to-HTTP downgrade, or a redirect into a blocked address flags the story.
2. **Crossref and Retraction Watch.** The same `check_crossref_integrity` used at vet time, plus DOI resolution and backfill into `raw_candidates` when a story lacks one.
3. **PubMed and Europe PMC.** Batch `efetch` reads `Retracted Publication`, `Expression of Concern`, `Withdrawn`, `RetractionIn`, and `ExpressionOfConcernIn`; Europe PMC `isRetracted == "Y"` is checked as a second source.
4. **Regulatory status.** The FDA Withdrawn Cancer Accelerated Approvals table is parsed with `scraper` (with the Akamai retry), openFDA Drug Shortages is checked for `Resolved` shortages, and ClinicalTrials.gov status is rechecked with the same DSMB-aware rules.

`match_fda_withdrawn_approval` matches by exact normalized URL, or by drug name plus indication tokens. NSCLC and SCLC are disambiguated: the phrase "non-small cell lung cancer" is masked before searching for "small cell", so a withdrawal for small cell lung cancer does not flag a non-small cell story and the reverse.

A compromised story is set to `retraction_status = 'flagged'` with `retraction_checked_at`, and the evidence is written to the audit trail. Flagged stories disappear from `public.published_stories` immediately, because the view and RLS policy require `retraction_status = 'clear'`. An editor then resolves the flag ([Operations and workflows](OPERATIONS_AND_WORKFLOWS.md#handling-retraction-flagged-stories)).

## Test coverage

`cargo test --workspace --locked` runs 93 Rust tests. The clinical crates account for most of them:

| Test target | Tests |
| --- | --- |
| `chairside-validator` unit tests | 2 |
| [`post_validator_parity.rs`](../crates/chairside-validator/tests/post_validator_parity.rs) | 18 |
| [`prefilter_and_scorer_parity.rs`](../crates/chairside-validator/tests/prefilter_and_scorer_parity.rs) | 15 |
| [`pass6_regressions.rs`](../crates/chairside-validator/tests/pass6_regressions.rs) | 8 |
| `chairside-pipeline` unit tests | 2 |
| [`pipeline_parity.rs`](../crates/chairside-pipeline/tests/pipeline_parity.rs) | 10 |
| `chairside-types` unit tests | 5 |

Many of these tests are table-driven and assert dozens of cases each (for example every banned-stem exception and every survival-sentence pattern). The pipeline tests run against an in-memory `HttpTransport` and a recording Supabase store, so they cover parsing, SSRF rejection, the free-tier guard, the DSMB carveout, and the purge RPC without network access.
