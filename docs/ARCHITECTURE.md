# Architecture

This document describes how Chairside is put together: which process runs where, which data crosses which boundary, and why the system uses this shape instead of the alternatives. Every crate name, constant, and path below comes from the source tree on `main`.

Related guides: [Clinical validation and pipeline](CLINICAL_VALIDATION_AND_PIPELINE.md), [Privacy and security](PRIVACY_AND_SECURITY.md), [iOS accessibility and UniFFI](IOS_ACCESSIBILITY_AND_UNIFFI.md), [Operations and workflows](OPERATIONS_AND_WORKFLOWS.md), and the [cutover checklist](CUTOVER_CHECKLIST.md).

## Contents

- [System topology](#system-topology)
- [Trust boundaries](#trust-boundaries)
- [Data flows](#data-flows)
- [Runtime components](#runtime-components)
- [Workspace dependency graph](#workspace-dependency-graph)
- [Safety and lint policy](#safety-and-lint-policy)
- [Architectural rationale](#architectural-rationale)
- [Build targets and artifacts](#build-targets-and-artifacts)

## System topology

Chairside has four runtime locations and one shared database:

| Location | What runs there | Source |
| --- | --- | --- |
| GitHub Actions (`ubuntu-latest`) | `chairside-pipeline` CLI: `ingest`, `vet`, `check-retractions` | [`crates/chairside-pipeline`](../crates/chairside-pipeline), [`cron-pipeline.yml`](../.github/workflows/cron-pipeline.yml) |
| Supabase (Stage A) | PostgreSQL schema, Row Level Security, PostgREST, GoTrue auth | [`supabase/migrations`](../supabase/migrations) |
| Cloudflare Workers | Static Assets from `dist_site/` plus the `chairside-admin-api` Worker on `/api/admin/*` | [`wrangler.jsonc`](../wrangler.jsonc), [`crates/chairside-admin-api`](../crates/chairside-admin-api) |
| iPhone and iPad | Native SwiftUI app linking `chairside-core` through UniFFI | [`ios/`](../ios), [`crates/chairside-core`](../crates/chairside-core) |

```mermaid
flowchart LR
  subgraph Lanes["4 public oncology source lanes (26 sources)"]
    L1["Regulatory and safety: FDA, openFDA, EMA, Health Canada, MHRA"]
    L2["Peer-reviewed literature: PubMed, NCBI PMC OA, Europe PMC"]
    L3["Trial results registry: ClinicalTrials.gov v2"]
    L4["Institutes and societies: NCI, ESMO, MASCC"]
  end

  subgraph GHA["GitHub Actions (ubuntu-latest)"]
    P["chairside-pipeline (ingest, vet, check-retractions)"]
    V1["chairside-validator"]
    P --> V1
  end

  subgraph SB["Supabase Stage A"]
    PG[("PostgreSQL + RLS")]
    REST["PostgREST /rest/v1"]
    AUTH["GoTrue: Email OTP + TOTP aal2"]
    REST --> PG
  end

  subgraph CF["Cloudflare Workers (readchairside.com)"]
    ASSETS["Static Assets: dist_site/ (zero-JS public pages, /admin/ workbench)"]
    API["chairside-admin-api (workers-rs, /api/admin/*)"]
    V2["chairside-validator (wasm32)"]
    API --> V2
  end

  subgraph IOS["iPhone and iPad"]
    UI["SwiftUI app (com.readchairside.app)"]
    CORE["chairside-core (UniFFI 0.33, synchronous)"]
    UI --> CORE
  end

  L1 & L2 & L3 & L4 -->|"HTTPS only, SSRF-safe DNS"| P
  P -->|"service_role: PostgREST writes and RPCs"| REST
  EDITOR(["Editor in a browser"]) -->|"GET /admin/"| ASSETS
  EDITOR -->|"sign in"| AUTH
  EDITOR -->|"Bearer JWT, same origin"| API
  API -->|"worker::Fetch, service_role"| REST
  API -->|"verify JWT and factors"| AUTH
  UI -->|"GET /rest/v1/published_stories (limit=360), anon key"| REST
```

## Trust boundaries

Each arrow above crosses a trust boundary. The table names the credential that crosses it and the control that limits it.

| Boundary | Credential | Control |
| --- | --- | --- |
| Public sources to pipeline | None | `https://` only, `SsrfSafeDnsResolver` rejects private and reserved IPs before connect, every redirect hop revalidated, `max_redirects = 3` ([`http.rs`](../crates/chairside-pipeline/src/http.rs)) |
| Pipeline to Supabase | `SUPABASE_SERVICE_ROLE_KEY` (GitHub Actions secret) | Only in [`cron-pipeline.yml`](../.github/workflows/cron-pipeline.yml); `--dry-run` performs zero writes |
| Pipeline to LLM | `GEMINI_API_KEY` or `LLM_API_KEY` | Only public scientific text is sent; closed-access prose is withheld on free tiers ([details](CLINICAL_VALIDATION_AND_PIPELINE.md#copyright-and-data-minimization)) |
| Browser to `/admin/` | None | `script-src 'self'`, `connect-src` narrowed to the exact Supabase origin, `noindex`, `no-store` ([`site/_headers`](../site/_headers)) |
| Browser to `/api/admin/*` | GoTrue access token (JWT) | Exact `Origin` and `Sec-Fetch-Site` checks, GoTrue user lookup, fail-closed `editor_allowlist`, `aal2` on writes ([`auth.rs`](../crates/chairside-admin-api/src/auth.rs)) |
| Worker to Supabase | `SUPABASE_SERVICE_ROLE_KEY` (Worker runtime secret) | Writes only through `public.admin_transition_story` and named PostgREST calls ([`supabase.rs`](../crates/chairside-admin-api/src/supabase.rs)) |
| iOS app to Supabase | Public anon key | One fixed `GET`; RLS and column-level grants expose 23 safe columns of clear, published rows only |

The full threat model is in [Privacy and security](PRIVACY_AND_SECURITY.md).

## Data flows

### Editorial lifecycle

```mermaid
sequenceDiagram
  autonumber
  participant Src as "Public source"
  participant Ing as "pipeline ingest"
  participant DB as "Supabase Postgres"
  participant Vet as "pipeline vet"
  participant LLM as "Science Editor LLM"
  participant Ed as "Editor (/admin/)"
  participant API as "chairside-admin-api"
  participant App as "iOS reader"

  Src->>Ing: "RSS, Atom, JSON API, or HTML"
  Ing->>Ing: "prefilter, freshness, url:sha256 and cluster dedupe"
  Ing->>DB: "raw_candidates (ingest_status = pending_vet)"
  Vet->>DB: "expire_stale_pending_candidates()"
  Vet->>DB: "claim pending_vet batch (12)"
  Vet->>Vet: "Crossref, Europe PMC, ClinicalTrials.gov checks"
  Vet->>LLM: "XML-escaped untrusted_candidate_data (public text only)"
  LLM-->>Vet: "structured JSON draft"
  Vet->>Vet: "validate_draft and evaluate_candidate_deterministically"
  Vet->>DB: "stories (in_review or quarantined_auto)"
  Vet->>DB: "purge_expired_raw_candidate_texts()"
  Ed->>API: "PATCH /api/admin/stories (approve, aal2)"
  API->>API: "validate_draft again, server side"
  API->>DB: "admin_transition_story(expected_updated_at)"
  App->>DB: "GET /rest/v1/published_stories"
  DB-->>App: "clear, published rows only (23 columns)"
```

### Story status machine

The `public.editorial_status` enum has six values ([`enums.rs`](../crates/chairside-types/src/enums.rs), migration `0008` added `vet_failed`). Transitions that touch published content run only inside `public.admin_transition_story`.

```mermaid
stateDiagram-v2
  [*] --> in_review: "vet passes gate"
  [*] --> quarantined_auto: "vet fails gate or hard fail"
  quarantined_auto --> in_review: "rescue_quarantine"
  in_review --> published: "approve (edition cap 6)"
  in_review --> rejected_human: "reject"
  published --> archived: "archive or confirm_retraction"
  [*] --> vet_failed: "3 vet attempts"
  vet_failed --> [*]: "requeue_vet_failed_candidates()"
```

Retraction state is a separate column (`retraction_status`: `clear`, `flagged`, `retracted`, `withdrawn`). The weekly sweep sets `flagged`; an editor resolves it with `confirm_retraction` or `clear_retraction_flag`.

## Runtime components

| Crate or target | Role | Compile target | Key invariants |
| --- | --- | --- | --- |
| [`chairside-types`](../crates/chairside-types) | Canonical enums, story and edition payloads, field limits, palette tokens | Host, `wasm32-unknown-unknown`, iOS | 13 `CancerTag` values, 23 `PUBLISHED_STORIES_COLUMNS`, `SESSION_CAP = 6`, `FEED_FETCH_LIMIT = 360` |
| [`chairside-validator`](../crates/chairside-validator) | Prefilter, post-validator, deterministic scorer, rubric gate | Host and `wasm32-unknown-unknown` | 12 banned stems, `composite >= 76`, `evidence >= 15`, `hope >= 18` |
| [`chairside-pipeline`](../crates/chairside-pipeline) | Ingest, vet, and retraction CLI (`tokio`, `reqwest` with `rustls`) | `x86_64-unknown-linux-gnu` on GitHub Actions | SSRF-safe client, free-tier copyright guard, 14-day purge |
| [`chairside-admin-api`](../crates/chairside-admin-api) | Same-origin `/api/admin/*` Worker (`worker` 0.9.0) | `wasm32-unknown-unknown` (`cdylib`) plus host `rlib` for tests | JWT, allowlist, `aal2`, CSRF, `expected_updated_at` |
| [`chairside-site-gen`](../crates/chairside-site-gen) | `maud` HTML generator and verifier for `dist_site/` | Host | Zero `<script>` on public routes, route-scoped CSP |
| [`chairside-core`](../crates/chairside-core) | UniFFI client core for iOS | `aarch64-apple-ios`, `aarch64-apple-ios-sim` (`staticlib`), host for tests | 52 synchronous exported functions, no I/O or clock calls |
| [`ios/`](../ios) | SwiftUI app generated by XcodeGen | iOS and iPadOS 17.0, Swift 6.0, strict concurrency `complete` | `com.readchairside.app`, `PrivacyInfo.xcprivacy`, bundled fonts |

The workspace is Rust edition 2024 ([`Cargo.toml`](../Cargo.toml)) on the stable toolchain with `rustfmt`, `clippy`, and the `wasm32-unknown-unknown` target ([`rust-toolchain.toml`](../rust-toolchain.toml)).

## Workspace dependency graph

Arrows point from a crate to the crates it depends on. Only workspace crates and the external crates that define each crate's role are shown; the full graph is in [`Cargo.lock`](../Cargo.lock).

```mermaid
flowchart TD
  types["chairside-types (serde)"]
  validator["chairside-validator (regex, url)"]
  pipeline["chairside-pipeline (tokio, reqwest rustls, quick-xml, scraper, sha2, chrono)"]
  admin["chairside-admin-api (worker 0.9.0 on wasm32, chrono, url)"]
  sitegen["chairside-site-gen (maud, regex, sha2, url)"]
  core["chairside-core (uniffi 0.33, unicode-segmentation)"]

  validator --> types
  pipeline --> types
  pipeline --> validator
  admin --> types
  admin --> validator
  sitegen --> types
  core --> types
```

Two properties follow from this graph:

1. `chairside-validator` is the single implementation of clinical and editorial rules. The pipeline runs it before a draft enters the review queue, and the admin Worker runs it again on every editor edit and approval, compiled to WebAssembly. There is no second copy in JavaScript or SQL.
2. `chairside-core` depends only on `chairside-types`. It does not link `reqwest`, `tokio`, `chrono`, or `regex`, which keeps the iOS static library small and free of network, clock, and filesystem code.

## Safety and lint policy

The workspace manifest sets the policy once and every crate opts in with `[lints] workspace = true`:

```toml
[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
todo = "deny"
unimplemented = "deny"
dbg_macro = "deny"
```

- `unsafe_code = "forbid"` applies to all 6 crates through the workspace lint table. Five crates also carry a crate-level `#![forbid(unsafe_code)]` attribute (`chairside-types`, `chairside-validator`, `chairside-pipeline` in both `lib.rs` and `main.rs`, `chairside-admin-api`, and `chairside-site-gen` in both `lib.rs` and `main.rs`). `chairside-core` relies on the workspace lint alone; the FFI glue that `uniffi::setup_scaffolding!()` generates comes from the `uniffi` proc macros, and the crate's own source contains no `unsafe` blocks.
- CI runs `cargo clippy --workspace --all-targets -- -D warnings`, so every Clippy warning, including the denied `unwrap_used` and `expect_used`, fails the build in library code, binaries, and tests alike. Tests use `Result`-returning functions instead of `unwrap`.
- `cargo test --workspace --locked` and `cargo check -p chairside-admin-api --target wasm32-unknown-unknown --locked` run in CI, so the lockfile is authoritative and the Worker must compile for WebAssembly on every push.

## Architectural rationale

The previous stack (`radiofreelove/chairside`) used Flutter, Deno Edge Functions, and TypeScript shared modules. The rebuild keeps the database and replaces everything around it. Each decision below names the alternative it rejected.

### Stage A Supabase instead of a new database

The live schema, RLS policies, GoTrue users, MFA factors, and editorial history already existed. Migrations `0001` through `0008` are kept byte-identical to the previous repository, so both stacks can point at the same project during cutover and the switchover is a scheduler change, not a data migration ([cutover checklist](CUTOVER_CHECKLIST.md)).

### A stateless `workers-rs` Worker instead of Deno Edge Function relays

The admin API is a thin authorization and validation layer over PostgREST and one SQL function. On Cloudflare it runs in the same origin as the static `/admin/` workbench, which removes cross-origin CORS from the browser path and lets the Worker enforce an exact `Origin` match. The Worker reaches Supabase only through `worker::Fetch` over HTTPS ([`wasm_worker.rs`](../crates/chairside-admin-api/src/wasm_worker.rs)): no raw TCP sockets, no `sqlx`, no connection pool, and no `experimental_tokio`. Every request is independent, so there is no session state to protect or drain. The target-independent core (`auth`, `handler`, `models`, `supabase`) is generic over an `HttpTransport` trait, so `cargo test` exercises routing, authentication, MFA, and validation on Linux without a Worker runtime.

### A native Rust CLI on GitHub Actions instead of cron Edge Functions

Ingest, vet, and the retraction sweep are batch jobs with many outbound requests, polite-pool pacing (NCBI 380 ms without a key, FDA detail pages 300 ms), and an LLM pace of 4,000 ms between calls. Edge Functions impose wall-clock limits that forced the old pipeline to split work into small invocations triggered by a shared secret. A GitHub Actions job runs for up to 25 minutes (`timeout-minutes: 25`), keeps its service-role key in an Actions secret, and has no public HTTP trigger at all. The CLI also accepts `--dry-run`, which made the 48-hour parity comparison in the cutover possible.

### Synchronous UniFFI 0.33 instead of hydrated WASM or a cross-platform UI toolkit

The reader app needs three things that are hard to get from a WebView or a GPU-drawn UI toolkit: system Dynamic Type up to AX5, full VoiceOver semantics including rotors and Large Content Viewer, and Apple's `Data Not Collected` privacy label with no third-party runtime. SwiftUI provides the first two natively. The business rules (feed request construction, filtering, saved-story reconciliation, glossary matching, palette contrast math, persistence formats) live in `chairside-core` so they are tested in Rust next to the validator and shared types.

The bridge is deliberately synchronous: no `async` exports, no callbacks, no shared mutable objects. Every exported type is an immutable record or enum, which UniFFI renders as a `Sendable` Swift value. CI fails if generated bindings contain `uniffiRustCallAsync` or lack `extension CompanionPalette: Sendable {}` ([`ci.yml`](../.github/workflows/ci.yml)). Swift owns concurrency (`URLSession` for the single fetch, `@MainActor` state); Rust owns pure computation. This avoids the runtime and threading questions that an async FFI or a hydrated WebAssembly module inside a WebView would raise under Swift 6 strict concurrency.

### Static, zero-JavaScript public pages

The public routes `/`, `/privacy`, and `/editorial-standards` are generated by `chairside-site-gen` with `maud` and served as static assets under `script-src 'none'`. There is nothing to hydrate, so there is no client runtime to audit and no script injection surface on the pages that make public claims about privacy and editorial standards.

## Build targets and artifacts

| Command | Output | Where it runs |
| --- | --- | --- |
| `cargo run --locked -p chairside-site-gen -- --out-dir dist_site --verify` | `dist_site/` (HTML, CSS, fonts, icons, `_headers`, `/admin/` bundle) | CI, Deploy Cloudflare, local |
| `worker-build --release --out-dir ../../build crates/chairside-admin-api` | `build/worker/shim.mjs`, `build/index.js`, `build/index_bg.wasm` | CI, `wrangler.jsonc` build command |
| `cargo build --release --locked -p chairside-pipeline` | `chairside-pipeline` binary | Chairside Cron Pipeline |
| `./tools/build_ios_xcframework.sh` | `ChairsideCore.xcframework` and Swift bindings in `ios/Packages/ChairsideCoreKit` | `macos-15` runners |
| `./tools/build_ios_xcframework.sh --bindings-only` | `libchairside_core.a` and generated Swift bindings for inspection | Linux CI |
| `xcodegen generate --spec project.yml` | `ios/Chairside.xcodeproj` (never committed) | `macos-15` runners |
