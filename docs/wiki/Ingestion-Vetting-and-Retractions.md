# Ingestion, vetting and retractions

`chairside-pipeline` is a Rust CLI that runs on GitHub Actions. It has three jobs: bring in candidate records (`ingest`), turn them into reviewed-ready drafts or quarantine them (`vet`), and re-check what is already published (`check-retractions`). Full reference: [`docs/CLINICAL_VALIDATION_AND_PIPELINE.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/CLINICAL_VALIDATION_AND_PIPELINE.md).

```text
chairside-pipeline ingest [--dry-run]
chairside-pipeline vet [--batch-size 12] [--dry-run] [--requeue-vet-failed] [--requeue-max-age-days 30]
chairside-pipeline check-retractions [--batch-size 400] [--dry-run]
chairside-pipeline all [--batch-size 12] [--dry-run]
```

At cutover the schedules are: ingest every 6 hours, vet hourly at 20 past, and the retraction sweep on Sundays at 04:00 UTC.

## The 26 sources

| Lane | Count | Sources |
| --- | --- | --- |
| Regulatory and safety | 12 | FDA oncology approvals (HTML), FDA Biologics, Press Releases, and MedWatch RSS, openFDA Drug Approvals and Drug Shortages APIs, EMA news and EPAR RSS, Health Canada alerts and recalls, UK MHRA Drug Safety Update Atom, MHRA oncology search API, MHRA Drug Safety Update JSON API |
| Peer-reviewed literature | 7 | PubMed tiers 1A (Cochrane), 1B (clinical oncology), 1C (supportive care), 1B-Epub, 1C-Epub; NCBI PMC open access; Europe PMC open access |
| Trial results registry | 1 | ClinicalTrials.gov v2, completed Phase 3 with posted results |
| Institutes and societies | 6 | NCI Cancer Currents, NCI News Releases, NCI CRCHD blog, NCI Global Health blog, ESMO news, MASCC |

ESMO and MASCC items are kept only when they link a DOI or PMID, and the candidate URL is replaced with the primary study link. The registry lives in [`sources.rs`](https://github.com/radiofreelove/readchairside/blob/main/crates/chairside-pipeline/src/sources.rs) and mirrors the active rows of the [seed SQL](https://github.com/radiofreelove/readchairside/blob/main/supabase/seed/0001_sources_and_sample_stories.sql), which also holds three `reference` rows and two retired sources.

## Safe fetching

- `https://` only, checked on the first URL and on every redirect hop, with at most 3 hops and a 15 s timeout.
- `SsrfSafeDnsResolver` resolves the host and rejects private, loopback, link-local, metadata (`169.254.169.254`), carrier-grade NAT, multicast, unique-local IPv6, and IPv4-mapped private addresses before any socket opens.
- A polite `User-Agent` with `mailto=editorial@readchairside.com` for Crossref, Europe PMC, and NCBI. NCBI calls are spaced 380 ms (125 ms with an API key).
- `www.fda.gov` gets browser-compatible headers, stays on `fda.gov` through redirects, retries once after 1,500 ms on 401, 403, 429, or 5xx, and spaces detail pages 300 ms apart.

## Prefilter

Every item passes `prefilter()` before it is stored. It rejects paywall teasers and stubs under 40 substantive words, hospital promotions, press wires, hub and roundup pages, epidemiology scare headlines, protocols, errata, commentaries, recalls, off-topic items from general feeds, and animal or cell-line studies without human-cohort markers (word-boundary matching). Items older than 30 days are dropped, or 90 days for guidelines, consensus statements, Cochrane, and systematic reviews. See [Clinical Validation and Scoring](Clinical-Validation-and-Scoring) for the full reason-code list.

## Deduplication

- `dedupe_key = url:<sha256>` of the canonical URL stops exact repeats.
- `story_cluster_key` groups reports of the same study by DOI, then NCT, then PMID, then URL.
- Inside a cluster the higher authority wins: `us_fda` (100) > `peer_reviewed_journal` (80) > `nci_society` (60) > `secondary` (40). Ties go to the more open license: public domain > open access > restricted. Failed peers never block a new candidate.
- Title matching on trial codes (for example `KEYNOTE-522`) and drug names catches the same study without shared identifiers.

## Vetting

```mermaid
flowchart TD
  A["pending_vet candidate"] --> B["Crossref: retraction, withdrawal, expression of concern"]
  B --> C["Europe PMC: PMID to NCT (title, abstract, registration only)"]
  C --> D["ClinicalTrials.gov v2: status, whyStopped, primary outcomes, results"]
  D -->|"WITHDRAWN, SUSPENDED, non-efficacy TERMINATED"| Q["quarantined_auto"]
  D --> E{"restricted license and free-tier model?"}
  E -->|"CT.gov results >= 40 words"| F["draft from public-domain registry text"]
  E -->|"no public results"| G["free_tier_closed_access_manual_draft, no model call"]
  E -->|"no"| H["model call with untrusted_candidate_data"]
  F --> H
  H --> I["score, validate, gate"]
  I -->|"pass"| R["in_review"]
  I -->|"fail"| Q
```

- **DSMB carveout.** A `TERMINATED` trial stopped early for overwhelming efficacy (for example "DSMB recommended early stopping for efficacy") continues with a warning. Any mention of futility, safety, toxicity, accrual, funding, or a sponsor decision blocks the carveout.
- **Prompt isolation.** Candidate text is XML-escaped and wrapped in `<untrusted_candidate_data>`; registry data goes in `<clinicaltrials_registry_metadata>`. The model must return JSON matching a fixed schema.
- **Limits per run.** 12 candidates by default, at most 25 model calls and 150 candidates in total, 4,000 ms between model calls, 120 s wall clock. After 3 failed attempts a candidate becomes `vet_failed`.
- **Housekeeping.** Each run first calls `expire_stale_pending_candidates()` and, after live runs, `purge_expired_raw_candidate_texts()` (the 14-day text purge).

## Weekly retraction sweep

Published `clear` stories (400 per run by default, 8 at a time) are checked through four channels:

1. **HTTPS liveness** with `HEAD`, falling back to a ranged `GET`; 404, 410, 451, an HTTP downgrade, or an unsafe redirect flags the story.
2. **Crossref and Retraction Watch**, with DOI backfill.
3. **PubMed `efetch` and Europe PMC** retraction, withdrawal, and expression-of-concern markers.
4. **Regulators and registries**: the FDA Withdrawn Cancer Accelerated Approvals table, openFDA shortage resolution, and ClinicalTrials.gov status.

FDA withdrawal matching separates NSCLC from SCLC by masking "non-small cell" before looking for "small cell". A flagged story leaves the public feed at once, because readers only see `retraction_status = 'clear'`. Editors resolve flags as described in [Operations and Cutover Runbook](Operations-and-Cutover-Runbook).
