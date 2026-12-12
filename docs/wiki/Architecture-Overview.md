# Architecture overview

Chairside runs in four places around one shared database. Full reference: [`docs/ARCHITECTURE.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/ARCHITECTURE.md).

| Location | Component |
| --- | --- |
| GitHub Actions | `chairside-pipeline` CLI (`ingest`, `vet`, `check-retractions`) |
| Supabase (Stage A) | PostgreSQL with Row Level Security, PostgREST, GoTrue auth |
| Cloudflare Workers | Static Assets from `dist_site/` and the `chairside-admin-api` Worker on `/api/admin/*` |
| iPhone and iPad | SwiftUI app linking `chairside-core` through UniFFI |

## Topology

```mermaid
flowchart LR
  subgraph Lanes["4 source lanes, 26 sources"]
    L1["Regulatory and safety"]
    L2["Peer-reviewed literature"]
    L3["ClinicalTrials.gov v2"]
    L4["NCI, ESMO, MASCC"]
  end
  subgraph GHA["GitHub Actions"]
    P["chairside-pipeline"]
    V1["chairside-validator"]
    P --> V1
  end
  subgraph SB["Supabase"]
    PG[("Postgres + RLS")]
    AUTH["GoTrue: Email OTP + TOTP aal2"]
  end
  subgraph CF["Cloudflare (readchairside.com)"]
    A["Static Assets: public site + /admin/"]
    W["chairside-admin-api (workers-rs)"]
    V2["chairside-validator (wasm32)"]
    W --> V2
  end
  subgraph IOS["iPhone and iPad"]
    UI["SwiftUI"]
    C["chairside-core (UniFFI 0.33)"]
    UI --> C
  end
  Lanes -->|"HTTPS, SSRF-safe DNS"| P
  P -->|"service_role"| PG
  W -->|"worker::Fetch, service_role"| PG
  W --> AUTH
  UI -->|"GET /rest/v1/published_stories (limit=360)"| PG
```

## Trust boundaries

| Boundary | Credential | Control |
| --- | --- | --- |
| Sources to pipeline | none | HTTPS only, private IPs rejected before connect, 3 redirect hops |
| Pipeline to Supabase | service-role key in an Actions secret | `--dry-run` sends zero writes |
| Pipeline to LLM | model API key | public text only; closed access withheld on free tiers |
| Browser to `/api/admin/*` | GoTrue JWT | exact `Origin`, allowlist, `aal2` on writes |
| Worker to Supabase | service-role key as a Worker secret | writes through `admin_transition_story` |
| App to Supabase | public anon key | one fixed `GET`; RLS exposes 23 columns of clear published rows |

## Story lifecycle

```mermaid
stateDiagram-v2
  [*] --> in_review: "vet passes gate"
  [*] --> quarantined_auto: "vet fails gate"
  quarantined_auto --> in_review: "rescue_quarantine"
  in_review --> published: "approve"
  in_review --> rejected_human: "reject"
  published --> archived: "archive or confirm_retraction"
  [*] --> vet_failed: "3 attempts"
```

`retraction_status` (`clear`, `flagged`, `retracted`, `withdrawn`) is a separate column. Only `published` and `clear` rows are visible to readers.

## Workspace dependencies

```mermaid
flowchart TD
  types["chairside-types"]
  validator["chairside-validator"]
  pipeline["chairside-pipeline"]
  admin["chairside-admin-api"]
  sitegen["chairside-site-gen"]
  core["chairside-core"]
  validator --> types
  pipeline --> types
  pipeline --> validator
  admin --> types
  admin --> validator
  sitegen --> types
  core --> types
```

The validator is the only implementation of the clinical rules. The pipeline runs it before review, and the Worker runs it again, compiled to WebAssembly, on every editor edit. `chairside-core` depends only on `chairside-types`, so the iOS library has no network, clock, regex, or async runtime code.

## Safety policy

The workspace sets `unsafe_code = "forbid"` and denies Clippy `unwrap_used`, `expect_used`, `todo`, `unimplemented`, and `dbg_macro` for all six crates. Five crates also declare `#![forbid(unsafe_code)]` at the crate root; `chairside-core` relies on the workspace lint, and its UniFFI glue comes from the `uniffi` macros. CI runs Clippy with `-D warnings` over all targets, including tests.

## Why this shape

- **Keep the database.** Migrations `0001` to `0008` are byte-identical to the previous stack, so cutover is a scheduler switch, not a data migration.
- **Stateless `workers-rs` instead of Deno relays.** Same-origin API, exact-origin CSRF checks, `worker::Fetch` only (no TCP sockets, no `sqlx`), and a transport trait that lets `cargo test` cover the whole handler on Linux.
- **Native CLI on Actions instead of cron Edge Functions.** Batch work with polite pacing (NCBI 380 ms, FDA 300 ms, model 4,000 ms) fits a 25-minute job, the service-role key never sits behind a public trigger, and `--dry-run` enabled a 48-hour parity comparison.
- **Synchronous UniFFI and native SwiftUI instead of WebView or GPU UI toolkits.** SwiftUI gives AX5 Dynamic Type and full VoiceOver; immutable `Sendable` records keep Swift 6 strict concurrency simple; no async FFI runtime.
- **Zero-JavaScript public pages.** Nothing to hydrate and no script surface on the pages that state the privacy and editorial promises.

Next: [Ingestion, Vetting and Retractions](Ingestion-Vetting-and-Retractions).
