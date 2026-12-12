# Chairside (`readchairside`)

Chairside ([readchairside.com](https://readchairside.com), iOS/iPadOS bundle identifier `com.readchairside.app`) is a calm, finite, zero-tracking oncology research and supportive-care reader built for people sitting in chemotherapy infusion chairs.

> **Editorial and Medical Notice:** Chairside is an independent public-interest software and science-editorial project maintained by `the Editor` (`editorial@readchairside.com`). Chairside is not a medical device, does not diagnose, treat, cure, or prevent any medical condition, and does not provide personalized medical advice. Always discuss published studies, clinical trials, and side effects with your oncologist or care team before making any care decisions.

---

## Architecture Overview (iOS-Only + Pure-Rust + Stage A Supabase)

`readchairside` consolidates clinical validation, feed ingestion, static site generation, editorial administration, and client business logic into a single Rust workspace paired with a native SwiftUI iOS/iPadOS client (zero Android, zero Flutter/Dart, zero Deno Edge Functions):

1. **Stage A Supabase Postgres, Fail-Closed RLS, and GoTrue MFA (`supabase/`)**
   - Preserves 100% schema compatibility with the live Chairside database via verbatim migrations [`0001_initial_schema.sql`](supabase/migrations/0001_initial_schema.sql) through [`0008_pipeline_audit_fixes.sql`](supabase/migrations/0008_pipeline_audit_fixes.sql) and [`supabase/config.toml`](supabase/config.toml) (with Deno Edge Function blocks removed).
   - Retains fail-closed Row Level Security, the 23-column `public.published_stories` (`security_invoker = true`) public reader view with column-level `SELECT` privilege lockdown (`status = 'published' AND retraction_status = 'clear'`), `public.send_quiet_nod` revocation, `public.editor_allowlist`, GoTrue Email OTP and TOTP `aal2` MFA, atomic `public.admin_transition_story`, `public.requeue_vet_failed_candidates`, `public.expire_stale_pending_candidates`, `public.purge_expired_raw_candidate_texts`, and `public.sources` fetch health telemetry.

2. **Shared Clinical & Editorial Source of Truth (`crates/chairside-types`, `crates/chairside-validator`)**
   - `chairside-types` defines canonical clinical enums (13 `cancer_tag` categories, `evidence_stage`, `jurisdiction`, `approval_pathway`, `editorial_status`, `retraction_status`, `license_tier`), story/edition payloads, glossary terms (`assets/clinical/clinical_terms.json`), and the 4 WCAG-verified warm color palettes.
   - `chairside-validator` enforces deterministic clinical and editorial validation across both automated vetting and human workbench edits: verbatim `https://` source URL locking, all 12 banned hype/martial stem rules, straight-quote and zero-exclamation/zero-dash typography checks, strict word/sentence budgets, normalized numeric/phase/stage/HR-complement/duration/comparator grounding, sentence-level endpoint family attribution (`OS`, `PFS`, `EFS`, `RESPONSE`, `SAFETY_AE`), mandatory absolute efficacy metric pairing (including Layer 1 self-containment), deterministic OS survival / marginal surrogate score ceilings, and the code-enforced rubric gate (`composite >= 76`, `evidence_stage >= 15`, `constructive_hope >= 18`, `hard_fail_triggered == false`).

3. **Zero-JS Public Site & Static Editorial Workbench (`crates/chairside-site-gen`, `site/`, `admin/`)**
   - Produces zero-JavaScript public HTML pages (`/`, `/privacy`, `/editorial-standards`) protected by `Content-Security-Policy: default-src 'none'; script-src 'none'; ...` in [`site/_headers`](site/_headers), alongside brand icons (`site/favicon.png`, `site/icons/*`) and `robots.txt` (`Disallow: /admin/`).
   - Bundles `/admin/` ("The Editor"), the authenticated Clinical Review Workbench supporting offline `?demo=1` inspection and live Supabase GoTrue Email OTP + TOTP `aal2` sign-in.

4. **Native Rust Clinical Ingestion & Vetting CLI (`crates/chairside-pipeline`)**
   - Runs directly inside GitHub Actions cron (`ingest`, `vet`, `retractions`) without Deno Edge Function wall-clock constraints.
   - Enforces word-boundary human-cohort prefiltering, freshness windows (`30d` standard, `90d` guidelines/Cochrane/systematic reviews), `url:<sha256>` and `DOI`/`NCT`/`PMID` cluster deduplication with primary-authority promotion, Crossref/Retraction Watch DOI integrity checks, Europe PMC PMID-to-NCT lookup, ClinicalTrials.gov v2 status/primary-outcome verification, XML-escaped `<untrusted_candidate_data>` prompt boundaries, the `$0` free-tier closed-access copyright guard (`free_tier_closed_access_manual_draft`), and 14-day post-decision TDM abstract purging.

5. **Stateless Cloudflare Worker Admin API (`crates/chairside-admin-api`)**
   - Compiles to `wasm32-unknown-unknown` via `workers-rs` to serve same-origin `/api/admin/*` endpoints.
   - Verifies Supabase GoTrue JWTs, `public.editor_allowlist` membership, and TOTP `aal2` MFA on every write, re-runs `chairside-validator` server-side (incorporating `editor_grounding_notes`), and executes atomic editorial decisions through `public.admin_transition_story` with `expected_updated_at` optimistic concurrency.

6. **Synchronous `UniFFI` Rust Core & Native SwiftUI iOS/iPadOS App (`crates/chairside-core`, `ios/`)**
   - `chairside-core` exposes synchronous `UniFFI` bindings (`ChairsideCoreKit`) for zero-PII edition parsing, on-device diagnosis/Saved filtering, deterministic glossary matching, saved story snapshot reconciliation, and local comfort/visit-prep state.
   - `ios/` (generated via XcodeGen for `com.readchairside.app`) renders bundled offline typography (`assets/fonts/SourceSerif4.ttf`, `AtkinsonHyperlegibleNext.ttf`, `AtkinsonHyperlegibleMono.ttf`), 4 glare-free warm palettes, one-handed bottom thumb-bar ergonomics, VoiceOver semantics, and `3.1x` Dynamic Type reflow down to `320x568` points.

---

## Locked Privacy, Clinical, and UX Invariants

- **Zero PII & Apple `Data Not Collected`:** Single unparameterized `GET /rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360` request; zero user accounts, analytics SDKs, advertising IDs, crash beacons, or WebSocket co-presence; `public.send_quiet_nod` revoked from `public`, `anon`, and `authenticated`; `PrivacyInfo.xcprivacy` sets `NSPrivacyTracking = false` with `CA92.1` (`UserDefaults`).
- **`NSUserDefaults` `v1` Key Compatibility:** Preserves `chairside_comfort_preferences_v1`, `chairside_nodded_ids_v1`, `chairside_saved_ids_v1`, `chairside_saved_snapshots_v1`, and `chairside_visit_note_v1` (with seamless legacy `flutter.` prefix migration fallback), while storing the offline cache at `chairside_cached_edition_v2.json` in the app Caches/temporary directory excluded from iCloud Backup.
- **Release Fail-Fast Safety:** Release builds require valid `https://` `SUPABASE_URL` and `SUPABASE_ANON_KEY` and never fall back silently to [`assets/fixtures/sample_edition.json`](assets/fixtures/sample_edition.json) (reserved strictly for automated tests and `#if DEBUG` previews).
- **Finite Session Cap `6` & Supportive-Care Reserve:** Every reading session caps at `6` stories ending on `EndOfFeedCard` ("You're all caught up for today. Rest easy."), and each `edition_date` caps at `6` clear published stories with dynamic `2`-slot supportive-care reservation.
- **Four Warm Palettes (Zero `#FFFFFF`, Zero Hospital Blue):** `Warm Dark` (`#1A1715` canvas, `#24201D` card, `#2E2925` well), `Warm Paper` (`#EFE8DC` canvas, `#F8F3EB` card, `#E6DEC9` well), `Warm Dark High Contrast`, and `Warm Paper High Contrast` — all meeting `primaryText >= 7.0:1`, `secondaryText >= 6.5:1` on canvas, and `controlBorder >= 3.0:1` (WCAG 2.2 SC 1.4.11).
- **Infusion-Chair Ergonomics & `3.1x` Dynamic Type:** Offline bundled fonts only (`assets/fonts/`), `>= 52pt` action pills, `>= 56pt` left/right-handed bottom thumb-bar controls, zero interactive controls in the top 25% masthead zone, and overflow-free layout at `3.1x` Dynamic Type on `320x568` viewports.

See [`AGENTS.md`](AGENTS.md) for full contributor guardrails and enforcement rules.

---

## Repository Layout

```text
.
├── AGENTS.md                  # Non-negotiable architectural, privacy, clinical, and UX guardrails
├── Cargo.toml                 # Rust 2024 workspace with strict safety & Clippy lints
├── Cargo.lock                 # Locked workspace dependency graph
├── rust-toolchain.toml        # Pinned stable Rust toolchain (rustfmt, clippy, wasm32-unknown-unknown)
├── wrangler.jsonc             # Cloudflare Workers Static Assets (./dist_site) + /api/admin/* routing
├── crates/
│   ├── chairside-types/       # Canonical clinical enums, models, glossary types, and palette tokens
│   ├── chairside-validator/   # Deterministic numeric/HR/OS grounding, 12 banned stems, rubric gates
│   ├── chairside-site-gen/    # Zero-JS public HTML + /admin/ static bundle generator
│   ├── chairside-pipeline/    # Native Rust GitHub Actions CLI (ingest, vet, retractions)
│   ├── chairside-admin-api/   # Cloudflare Worker (workers-rs) for /api/admin/*
│   └── chairside-core/        # Synchronous UniFFI Rust core for iOS/iPadOS
├── assets/
│   ├── clinical/              # clinical_terms.json (30 plain-English oncology glossary definitions)
│   ├── fixtures/              # sample_edition.json (automated tests & #if DEBUG previews only)
│   ├── fonts/                 # SourceSerif4, AtkinsonHyperlegibleNext, AtkinsonHyperlegibleMono + OFL.txt
│   └── icons/                 # Verified opaque RGB iOS AppIcon.appiconset PNGs
├── site/                      # Public zero-JS copy, styles, favicons/icons, robots.txt, and _headers CSP
├── admin/                     # Clinical Review Workbench ("The Editor") static baseline
├── ios/
│   ├── project.yml            # XcodeGen spec (the .xcodeproj is generated, never committed)
│   ├── Config/                # Chairside.xcconfig (build-time Supabase URL/anon key, version)
│   ├── ChairsideApp/          # Swift 6 SwiftUI app: App/, Core/, Design/, Views/, Resources/
│   ├── ChairsideAppTests/     # XCTest: v1 + flutter. migration, v2 cache, Release fail-fast
│   ├── ChairsideAppUITests/   # XCUITest: AX5 + 1.4x reflow, save/question persistence, labels
│   └── Packages/
│       └── ChairsideCoreKit/  # Swift 6 Package wrapping ChairsideCore.xcframework + UniFFI Swift bindings
├── docs/
│   └── CUTOVER_CHECKLIST.md   # Phase 6 switchover runbook (dry run, Worker, crons, TestFlight)
├── tools/
│   ├── build_ios_xcframework.sh # Deterministic Apple XCFramework + Swift 6 UniFFI bindings builder
│   ├── pick_ios_simulator.py  # CI helper: most compact available iPhone simulator
│   └── verify_ios_resources.py # Linux checks: privacy manifest, Info.plist, icons, project spec
└── supabase/
    ├── config.toml            # Stage A Supabase project configuration (zero Deno Edge Functions)
    ├── migrations/            # 0001_initial_schema.sql .. 0008_pipeline_audit_fixes.sql (verbatim)
    └── seed/                  # 0001_sources_and_sample_stories.sql
```

---

## Local Verification

Ensure stable Rust with `rustfmt`, `clippy`, and `wasm32-unknown-unknown` is installed (configured automatically via [`rust-toolchain.toml`](rust-toolchain.toml)), then run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo run --locked -p chairside-site-gen -- --out-dir dist_site --verify
./tools/build_ios_xcframework.sh --bindings-only
python3 tools/verify_ios_resources.py
```

### iOS app (macOS, or GitHub Actions without a Mac)

The Xcode project is generated from [`ios/project.yml`](ios/project.yml) and is never committed. The `ios-verify` job in [`.github/workflows/ci.yml`](.github/workflows/ci.yml) builds it on a `macos-15` runner on every push and pull request: it builds `ChairsideCore.xcframework`, runs `xcodegen generate`, runs XCTest and XCUITest on the most compact iPhone simulator available, and builds an unsigned Release app to confirm that `sample_edition.json` is excluded. On a Mac:

```bash
brew install xcodegen
./tools/build_ios_xcframework.sh
(cd ios && xcodegen generate)
open ios/Chairside.xcodeproj
```

For a local build against a live Supabase project, create the git-ignored `ios/Config/Secrets.xcconfig` with `CHAIRSIDE_SUPABASE_URL = https:/$()/<project-ref>.supabase.co` and `CHAIRSIDE_SUPABASE_ANON_KEY = <anon key>`. Only the public anon key belongs in the app.

### Release and deploy workflows

- [`release-ios.yml`](.github/workflows/release-ios.yml): signed archive, App Store Connect IPA export, and TestFlight upload (manual dispatch or `v*` tag).
- [`deploy-cloudflare.yml`](.github/workflows/deploy-cloudflare.yml): `wrangler deploy` of `dist_site/` and the admin Worker (manual dispatch until cutover).
- [`cron-pipeline.yml`](.github/workflows/cron-pipeline.yml): `chairside-pipeline` ingest, vet, and retractions (schedules enabled at cutover).

See [`docs/CUTOVER_CHECKLIST.md`](docs/CUTOVER_CHECKLIST.md) for the switchover order.

---

## License

- Software source code, Rust crates, SQL migrations, stylesheets, and build/CI configurations are licensed under the [MIT License](LICENSE).
- Bundled offline fonts under [`assets/fonts/`](assets/fonts/) are licensed under the SIL Open Font License 1.1 ([`assets/fonts/OFL.txt`](assets/fonts/OFL.txt)).
