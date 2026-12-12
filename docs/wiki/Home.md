# Chairside engineering wiki

Chairside ([readchairside.com](https://readchairside.com)) is a calm, finite, zero-tracking reader of oncology research and supportive-care news for people sitting in chemotherapy infusion chairs. Each edition holds at most six plain-language summaries, each tied verbatim to a primary public source and reviewed by a human editor.

> **Medical notice.** Chairside is not a medical device, does not diagnose, treat, or prevent any condition, and does not give personalized medical advice. Discuss any study or trial with your oncologist or care team.

This wiki explains how the system is built and operated. It is generated from [`docs/wiki/`](https://github.com/radiofreelove/readchairside/tree/main/docs/wiki) in the repository; the longer reference guides live in [`docs/`](https://github.com/radiofreelove/readchairside/tree/main/docs).

## Start here

| Page | Read it to learn |
| --- | --- |
| [Architecture Overview](Architecture-Overview) | Where each component runs, what crosses each trust boundary, and why the stack looks this way |
| [Ingestion, Vetting and Retractions](Ingestion-Vetting-and-Retractions) | The 26 sources, SSRF-safe fetching, deduplication, trial integrity checks, and the weekly retraction sweep |
| [Clinical Validation and Scoring](Clinical-Validation-and-Scoring) | Banned stems, numeric grounding, overall survival verification, score caps, and the rubric gate |
| [Privacy and Security Model](Privacy-and-Security-Model) | Why the server learns nothing about readers, and how editor writes are protected |
| [iOS Accessibility and UniFFI](iOS-Accessibility-and-UniFFI) | The synchronous Rust bridge, warm palettes and contrast math, infusion-chair ergonomics, VoiceOver |
| [Web Showcase and Cloudflare Worker](Web-Showcase-and-Cloudflare-Worker) | The zero-JavaScript public site, the `/admin/` workbench, and the `workers-rs` API |
| [Operations and Cutover Runbook](Operations-and-Cutover-Runbook) | Workflows, secrets, editorial review, retraction handling, releases, and the cutover |

## The system in one paragraph

A native Rust CLI on GitHub Actions reads 26 public regulatory, literature, trial-registry, and society sources, filters and deduplicates them, checks trial and retraction status, and asks a language model for a draft only when the source text may lawfully be sent. The Rust validator then checks every number, word, and claim against the source and scores the draft; only drafts that pass reach the human review queue in Supabase. Editors review in a static `/admin/` workbench backed by a Cloudflare Worker that requires an allowlisted account with TOTP two-factor authentication and re-runs the same validator. The iPhone and iPad app makes one identical request for published stories and does all personalization on the device.

## Numbers that are enforced in code

| Value | Meaning | Defined in |
| --- | --- | --- |
| 6 | Stories per reading session and per edition date | [`chairside-types`](https://github.com/radiofreelove/readchairside/blob/main/crates/chairside-types/src/lib.rs) |
| 2 | Supportive-care slots reserved per edition when drafts are waiting | `public.admin_transition_story` |
| 360 | Stories fetched by the app's single request | `PUBLISHED_STORIES_FEED_PATH_AND_QUERY` |
| 23 | Columns readable by the public | `public.published_stories` |
| 13 | Cancer categories | `CANCER_TAG_LABELS` |
| 12 | Banned hype and martial word stems | `BANNED_STEM_LABELS` |
| 76 / 15 / 18 | Minimum composite, evidence, and constructive hope scores | `passes_editorial_gate` |
| 30 / 90 days | Freshness windows for standard items and guidelines | `prefilter` |
| 14 days | Retention of non-public source text after an editorial decision | `purge_expired_raw_candidate_texts` |
| 7.0 / 6.5 / 3.0 | Minimum contrast for primary text, secondary text, and control borders | `chairside-core` palette tests |
| 52 / 56 pt | Minimum action pill and thumb-bar target heights | `DesignLayoutTokens` |
| 3.1x | Maximum effective text scale (AX5 times 1.4) | `MAX_EFFECTIVE_TEXT_SCALE` |
| 93 | Rust tests in `cargo test --workspace --locked` | all six crates |

## Repository at a glance

| Crate or target | Role |
| --- | --- |
| `chairside-types` | Shared clinical enums, payloads, limits, palettes |
| `chairside-validator` | Prefilter, post-validator, scorer, rubric gate |
| `chairside-pipeline` | `ingest`, `vet`, `check-retractions` CLI |
| `chairside-admin-api` | `/api/admin/*` Cloudflare Worker |
| `chairside-site-gen` | Zero-JS site and `/admin/` bundle |
| `chairside-core` | Synchronous UniFFI core for iOS |
| `ios/` | SwiftUI app for iPhone and iPad |
| `supabase/` | Schema, RLS, RPCs, seed |
