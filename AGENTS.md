# AGENTS.md - Chairside (`readchairside`) Contributor and Agent Guardrails

Every human contributor and automated coding agent modifying `radiofreelove/readchairside` must uphold the architecture boundaries and clinical, privacy, accessibility, and code-safety invariants below before opening a pull request or pushing to `main`.

---

## 1. Architecture Boundaries (iOS-Only + Pure-Rust + Stage A Supabase)

`readchairside` is the pure-Rust and native SwiftUI iOS/iPadOS rebuild of Chairside (`https://readchairside.com`, bundle ID `com.readchairside.app`, editorial desk `editorial@readchairside.com`).

- **Zero Android, zero Flutter/Dart, zero Deno Edge Functions:** Never introduce Android projects, Gradle/Kotlin files, Flutter/Dart packages, or Deno/TypeScript Supabase Edge Functions into this repository.
- **Stage A Supabase (`supabase/`):** Retains the live PostgreSQL schema and migrations (`0001_initial_schema.sql` through `0008_pipeline_audit_fixes.sql` byte-identical to `chairside`), fail-closed Row Level Security, the 23-column `public.published_stories` (`security_invoker = true`) reader view and column-level `SELECT` privilege lockdown, `public.editor_allowlist`, GoTrue Email OTP & TOTP `aal2` multi-factor authentication, `public.admin_transition_story`, `public.requeue_vet_failed_candidates`, `public.expire_stale_pending_candidates`, `public.purge_expired_raw_candidate_texts`, and `public.sources` fetch health telemetry.
- **`crates/chairside-types` & `crates/chairside-validator`:** Single Rust source of clinical, editorial, rubric, palette, glossary, and validation truth shared across every backend, build-time, and iOS target.
- **`crates/chairside-site-gen` (`site/`, `admin/` -> `dist_site/`):** Generates zero-JavaScript public HTML pages (`/`, `/privacy`, `/editorial-standards` enforced under `script-src 'none'`) and bundles the static `/admin/` Clinical Review Workbench ("The Editor") with strict Cloudflare security headers (`site/_headers`).
- **`crates/chairside-pipeline`:** Native Rust CLI (`ingest`, `vet`, `retractions`) running directly inside GitHub Actions cron against Supabase Postgres/PostgREST — replacing all Deno cron Edge Functions.
- **`crates/chairside-admin-api`:** Stateless HTTPS Cloudflare Worker (`workers-rs`, `wasm32-unknown-unknown`) serving same-origin `/api/admin/*`, enforcing GoTrue JWT verification, `public.editor_allowlist` membership, and TOTP `aal2` MFA on all writes, re-running `chairside-validator` server-side, and executing transitions atomically via `public.admin_transition_story`.
- **`crates/chairside-core` + `ios/`:** Synchronous `UniFFI` Rust core (`ChairsideCore.xcframework` wrapped by `ChairsideCoreKit`) powering an XcodeGen-generated native SwiftUI iOS/iPadOS application (`com.readchairside.app`).

---

## 2. Zero-PII and Apple "Data Not Collected" Privacy Invariants

1. **Single unparameterized feed request:** The iOS client (`chairside-core`) must issue exactly one unparameterized `GET /rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360` request with `apikey` and `Authorization: Bearer <SUPABASE_ANON_KEY>` headers only (opaque `sb_publishable_` / `sb_secret_` keys send `apikey` only, with no `Authorization` header, because hosted PostgREST rejects them as Bearer tokens). Never append `cancer_tag`, filter selections, search queries, saved story IDs, nod state, or device identifiers to any URL, HTTP header, or RPC payload.
2. **100% on-device filtering and `UserDefaults` `v1` key compatibility:** Topic filtering (`All Cancer Advances`, the 13 `cancer_tag` categories, and `Saved`) runs strictly in memory on-device. Preserve exact `NSUserDefaults` `v1` keys and JSON wire compatibility (with seamless read-fallback migration from legacy `flutter.`-prefixed `NSUserDefaults` keys when present):
   - `chairside_comfort_preferences_v1` (`{paperMode, textScale, thumbAlignment, cancerTag}`, plus legacy pipe-delimited fallback and `GI` -> `Colorectal & GI` / `Blood` -> `Blood & Marrow` aliases)
   - `chairside_nodded_ids_v1` (100% local Quiet Nod acknowledgments)
   - `chairside_saved_ids_v1` ("Save for my oncologist" bookmark IDs)
   - `chairside_saved_snapshots_v1` (offline saved story snapshots and per-story clinic questions)
   - `chairside_visit_note_v1` (local clinic visit notes)
   - Temporary offline edition cache stored separately as `chairside_cached_edition_v2.json` in the iOS app Caches/temporary directory (excluded from iCloud Backup), automatically purging any legacy `chairside_cached_edition_v1` entry from `NSUserDefaults`.
3. **Keep `public.send_quiet_nod` locked down:** Never re-grant `EXECUTE` on `public.send_quiet_nod(uuid, text)` to `public`, `anon`, or `authenticated` (`supabase/migrations/0002_hardening.sql`), and never add analytics SDKs, crash beacons, advertising IDs, telemetry endpoints, or WebSocket co-presence clients.
4. **iOS privacy manifest (`PrivacyInfo.xcprivacy`):** Keep `NSPrivacyTracking = false`, empty `NSPrivacyCollectedDataTypes`, and `NSPrivacyAccessedAPICategoryUserDefaults` reason `CA92.1`. Keep the home-screen app label discreetly set to `Chairside` with zero medical or oncology words on the home screen.
5. **Release fail-fast safety:** Release builds must fail fast when `SUPABASE_URL` (must start with `https://`) or `SUPABASE_ANON_KEY` is missing or invalid. Offline or corrupt network responses in Release builds must surface an honest retry/offline state and **never** fall back silently to `assets/fixtures/sample_edition.json` (`sample_edition.json` is strictly for automated tests and `#if DEBUG` SwiftUI previews).
6. **Zero user data to AI:** Automated language-model drafting runs offline inside `chairside-pipeline` exclusively on public scientific metadata and regulatory notices. Never transmit reader behavior, preferences, bookmarks, visit notes, or device metadata to any LLM or third-party API.
7. **Canonical domain and identifier hygiene:** Never introduce superseded `.ai` or bare `.app` domain variants. Canonical identifiers are `https://readchairside.com`, `com.readchairside.app`, and `editorial@readchairside.com`.

---

## 3. Clinical Pipeline and `chairside-validator` Invariants

1. **Primary `https://` URLs locked verbatim:** `chairside-validator` must lock `primary_source_url` verbatim to `raw_candidates.external_url` and enforce valid `https://` URLs (`stories_primary_source_url_https_check`).
2. **Schema, RLS, and 13-tag enum parity:**
   - Keep `public.published_stories` (`security_invoker = true`, 23 safe reader columns) and public RLS restricted to `status = 'published' AND retraction_status = 'clear'`, keeping internal audit columns (`raw_candidate_id`, `reviewed_by`, `reviewed_at`, `archived_at`, `retraction_checked_at`, `editor_grounding_notes`) unqueryable by `anon` and `authenticated`.
   - Keep the 13 `cancer_tag` values identical across PostgreSQL migrations, `chairside-types`, `chairside-validator`, `chairside-pipeline`, `admin/app.js`, and iOS UI (`Breast`, `Lung`, `Colorectal & GI`, `Blood & Marrow`, `Prostate`, `Gynecologic`, `Melanoma`, `Kidney & Bladder`, `Brain & CNS`, `Head & Neck`, `Sarcoma`, `Other & Multi-Cancer`, `Supportive Care`), alongside locked `evidence_stage` (6), `jurisdiction` (5), `approval_pathway` (3), `editorial_status` (6, including `vet_failed`), and `retraction_status` (4) enums.
3. **Pre-vetting clinical integrity and deduplication:**
   - Preserve word-boundary human-cohort prefiltering (blocking animal/cell-line-only studies, uncompleted protocols, errata, commentaries, non-clinical administrative pieces, commercial press wires, hub/index/multi-drug roundup pages, epidemiology scare headlines, hospital promos, and paywall teasers) and freshness windows (`30d` standard, `90d` guidelines/Cochrane/systematic reviews).
   - Preserve canonical `url:<sha256>` deduplication and study-identifier (`DOI`, `NCT`, `PMID`) cluster deduplication (`story_cluster_key`) with primary-authority promotion (`us_fda` > `peer_reviewed_journal` > `nci_society` > `secondary`).
   - Preserve Crossref / Retraction Watch DOI integrity checks, Europe PMC PMID-to-NCT lookup, ClinicalTrials.gov v2 status and primary-outcome verification (quarantining `TERMINATED` and `WITHDRAWN` trials and injecting `<clinicaltrials_registry_metadata>`), and XML-escaped `<untrusted_candidate_data>` prompt isolation.
4. **`$0` free-tier closed-access copyright guard & 14-day TDM purge:**
   - When running against free-tier LLM endpoints without paid zero-retention enterprise terms, never transmit closed-access (`license_tier = 'restricted'`) publisher prose to the model: ground strictly from public-domain ClinicalTrials.gov results (`>= 40` words with `FREE_TIER_CT_GOV_GROUNDING_NOTE`) when available, or record `free_tier_closed_access_manual_draft` without calling the LLM.
   - Schedule non-public-domain `raw_text` for automatic purge 14 days after editorial decision via `public.purge_expired_raw_candidate_texts()`.
5. **Deterministic scoring ceiling, OS survival cap, and rubric gate:**
   - Compute deterministic code subscores (`0..=25` each) and cap model self-scores via `min(code_score, model_score)`.
   - Enforce `has_verified_survival_benefit` sentence-level parsing (rejecting immature, non-significant, secondary-only, or negated OS claims) and the ESMO-MCBS marginal surrogate cap (`constructive_hope_score <= 14` when surrogate PFS/ORR gain is `< 3.0` months and `HR >= 0.78` with no verified OS benefit, regulatory approval, guideline, safety/shortage alert, or supportive-care QoL benefit).
   - Enforce `passes_editorial_gate` in Rust code: `composite_score >= 76`, `evidence_stage_score >= 15`, `constructive_hope_score >= 18`, and `hard_fail_triggered == false`.
6. **12 banned stems, punctuation hygiene, and field limits:**
   - Enforce all 12 banned hype/martial stem rules: `cure`, `miracle`, `breakthrough` (preserving clinical breakthrough pain/nausea/emesis/seizures/bleeding/infections/hemolysis and FDA Breakthrough Therapy Designation exceptions), `game_changer`, `magic_bullet`, `silver_bullet`, `war_on_cancer`, `fighting` (preserving `infection-fighting white blood cells / neutrophils`), `battling`, `warrior`, `lose_the_battle`, and `revolutionary`.
   - Reject exclamation marks (`!`), em/en dashes (`\u{2014}`, `\u{2013}`), curly quotes (`\u{2018}`, `\u{2019}`, `\u{201C}`, `\u{201D}`), unreplaced manual-draft placeholders, and omnibus multi-therapy headlines.
   - Enforce word and sentence limits: `badge` (12 words), `headline` (24 words, 1 sentence), `layer1` / `why_it_matters` (100 words, 4 sentences), `layer2` / `layer_two_body` (160 words, 6 sentences), `study_context` (140 words, 5 sentences), and `correction_note` (80 words).
7. **Numeric, HR, duration, comparator, and OS/endpoint grounding:**
   - Normalize leading-dot decimals, thousands commas, trailing `.0` decimals, Roman/Arabic Phase and Stage numerals with `a`/`b`/`c` sub-labels, number words, cohort-scoped `half` (`50` / `0.5` excluded from `half-life`), and mask `95% CI` before percentage grounding.
   - Permit hazard ratio complement numbers (`(1 - HR) * 100`) only inside sentences carrying explicit relative-risk or `HR` framing.
   - Enforce unit-bound matching (`%`, `HR`, durations), sentence-level endpoint family attribution (`OS`, `PFS`, `EFS`, `RESPONSE`, `SAFETY_AE` — preventing PFS numbers from being attributed to OS), comparator pair (`X vs Y`) co-occurrence and superiority direction checks, and mandatory absolute efficacy metric pairing (including Layer 1 self-containment) whenever relative risk reduction or `HR` framing appears.
8. **Edition cap `6`, supportive-care reserve, and MFA-protected admin writes:**
   - `chairside-admin-api` must verify GoTrue JWT validity, `public.editor_allowlist` membership, and `aal2` TOTP MFA on every mutating action, re-run `chairside-validator` (`validate_draft` with `editor_grounding_notes`, plus `validate_correction_note`), and invoke `public.admin_transition_story` with `expected_updated_at` optimistic concurrency (enforcing max `6` clear published stories per `edition_date` and dynamic `2`-slot supportive-care reservation).

---

## 4. iOS SwiftUI UX, 4 Warm Palettes, Typography, and WCAG 2.2 Invariants

1. **Finite session cap `6`:** Every edition reading session caps at `6` stories (`SESSION_CAP = 6`) and terminates on `EndOfFeedCard` ("You're all caught up for today. Rest easy."). Maintain zero interactive controls in the top 25% `QuietPresenceHeader` masthead zone ("Curated for quiet company in the chair").
2. **Four warm palettes with zero `#FFFFFF` and zero hospital blue (`b <= max(r, g) + 0.08`):**
   - **Warm Dark (default):** canvas `#1A1715`, card `#24201D`, well `#2E2925`, border `#3A332E`, controlBorder `#857B71`, primaryText `#EDE6DC`, secondaryText `#B8AFA3`, sage `#8FB996`, amber `#DFA86A`, presence `#A3BFA8`.
   - **Warm Paper:** canvas `#EFE8DC`, card `#F8F3EB`, well `#E6DEC9`, border `#D5CBB8`, controlBorder `#786E62`, primaryText `#231F1C`, secondaryText `#574E46`, sage `#2D5A3C`, amber `#8A4F17`, presence `#3E6B4E`.
   - **Warm Dark High Contrast:** canvas `#1A1715`, card `#24201D`, well `#2E2925`, border `#7D7369`, controlBorder `#A69C91`, primaryText `#F7F2EA`, secondaryText `#D4CBC0`, sage `#A6D4AD`, amber `#F0BD7E`, presence `#B5D4BA`.
   - **Warm Paper High Contrast:** canvas `#EFE8DC`, card `#F8F3EB`, well `#E6DEC9`, border `#82776B`, controlBorder `#595046`, primaryText `#171412`, secondaryText `#403932`, sage `#1C472A`, amber `#66370A`, presence `#244C32`.
   - Preserve `primaryText >= 7.0:1` across `canvas`, `card`, and `well`, `secondaryText >= 6.5:1` on `canvas`, and `controlBorder >= 3.0:1` (WCAG 2.2 SC 1.4.11 Non-text Contrast) across all three surfaces in all four palettes.
3. **Offline bundled fonts only:** Bundle `SourceSerif4.ttf`, `AtkinsonHyperlegibleNext.ttf`, `AtkinsonHyperlegibleMono.ttf`, and `OFL.txt` from `assets/fonts/`. Never add Google Fonts or runtime font network requests.
4. **Infusion-chair ergonomics, VoiceOver, and `3.1x` Dynamic Type `320x568` overflow immunity:**
   - Maintain `>= 52pt` action pill heights (`QuietNodButton`, `SaveForOncologistButton`, `AboutSafetySheet` links) and `>= 56pt` bottom thumb-bar hit targets (`BottomThumbBar`) supporting left-hand and right-hand alignment.
   - Maintain full VoiceOver semantics (headers, toggle/selection/expansion traits, unmerged card action buttons) and `accessibilityReduceMotion` animation clamping.
   - Guarantee zero horizontal or vertical clipping/overflow at `3.1x` effective Dynamic Type (`AX5` + in-app `1.0x`/`1.2x`/`1.4x` comfort scaling) down to `320x568` point viewports.
5. **Opaque icons and zero-JS public site CSP:** Keep all iOS `AppIcon.appiconset/*.png` assets opaque RGB (`color_type = 2`, no `tRNS` chunk). Public web routes (`/`, `/privacy`, `/editorial-standards`) must ship zero `<script>` tags and enforce `Content-Security-Policy: default-src 'none'; script-src 'none'; ...` in `site/_headers`.

---

## 5. Rust Safety Rules and Pre-Push Verification Gates

- **Memory and panic safety:** Workspace crates enforce `unsafe_code = "forbid"` (if `chairside-core` UniFFI scaffolding macros require generated FFI `unsafe` in Phase 5, isolate the narrow override strictly inside `crates/chairside-core` and keep `#![forbid(unsafe_code)]` on every other crate) and Clippy `deny` on `unwrap_used`, `expect_used`, `todo`, `unimplemented`, and `dbg_macro`.
- **Mandatory verification commands before every commit and push to `main`:**
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace --locked
  ```
