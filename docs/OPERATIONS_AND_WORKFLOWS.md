# Operations and workflows

This is the maintainer guide for running Chairside day to day. Everything here can be done from an iPhone or iPad through the GitHub, Cloudflare, Supabase, and App Store Connect web dashboards; macOS work runs on GitHub-hosted `macos-15` runners, so no local Mac is needed.

Related guides: [Architecture](ARCHITECTURE.md), [Clinical validation and pipeline](CLINICAL_VALIDATION_AND_PIPELINE.md), [Privacy and security](PRIVACY_AND_SECURITY.md), and the one-time [cutover checklist](CUTOVER_CHECKLIST.md).

## Contents

- [Maintenance model](#maintenance-model)
- [GitHub Actions workflows](#github-actions-workflows)
- [Repository secrets](#repository-secrets)
- [Daily editorial review in /admin/](#daily-editorial-review-in-admin)
- [Handling retraction-flagged stories](#handling-retraction-flagged-stories)
- [Handling vet_failed candidates](#handling-vet_failed-candidates)
- [Adding or auditing a source](#adding-or-auditing-a-source)
- [Releasing the iOS app](#releasing-the-ios-app)
- [Deploying the website and Worker](#deploying-the-website-and-worker)
- [Publishing the wiki](#publishing-the-wiki)
- [Local verification](#local-verification)
- [Troubleshooting](#troubleshooting)

## Maintenance model

| Task | Where | Needs a Mac? |
| --- | --- | --- |
| Edit code and docs | GitHub web editor or a cloud coding session | No |
| Rust format, Clippy, tests, site build | `Chairside CI` on `ubuntu-latest` | No |
| iOS build, XCTest, XCUITest, Release bundle checks | `Chairside CI` `ios-verify` job on `macos-15` | No |
| TestFlight upload | `Release iOS` on `macos-15` | No |
| Website and admin API deploy | `Deploy Cloudflare` | No |
| Ingest, vet, retraction sweep | `Chairside Cron Pipeline` | No |
| Editorial review | `https://readchairside.com/admin/` in Safari | No |
| Database inspection | Supabase dashboard SQL editor | No |

The Xcode project is generated from [`ios/project.yml`](../ios/project.yml) by XcodeGen on the runner, so there is no `.xcodeproj` to keep in sync by hand.

## GitHub Actions workflows

| Workflow | File | Trigger | What it does |
| --- | --- | --- | --- |
| Chairside CI | [`ci.yml`](../.github/workflows/ci.yml) | Push to `main`, pull requests | `rust-verify`: fmt, Clippy, wasm32 check, 93 Rust tests, `dist_site` build and verify, `worker-build`, UniFFI bindings check, domain hygiene, iOS resource checks. `ios-verify`: XCFramework, XcodeGen, XCTest and XCUITest on the most compact iPhone simulator, single-image linkage, unsigned Release bundle checks |
| Chairside Cron Pipeline | [`cron-pipeline.yml`](../.github/workflows/cron-pipeline.yml) | Manual dispatch (`command`, `dry_run`); schedules commented out until cutover | `ingest` every 6 hours (`0 */6 * * *`), `vet` hourly at 20 past (`20 * * * *`), `check-retractions` Sundays 04:00 UTC (`0 4 * * 0`) |
| Deploy Cloudflare | [`deploy-cloudflare.yml`](../.github/workflows/deploy-cloudflare.yml) | Manual dispatch (`dry_run`) | Rust gates, `dist_site` build with the exact Supabase origin, `wrangler deploy`, smoke tests |
| Release iOS | [`release-ios.yml`](../.github/workflows/release-ios.yml) | Manual dispatch (`build_number`) or a `v*` tag | Ephemeral keychain, automatic App Store Connect API signing (or optional manual `.p12`), Rust gates, XcodeGen, signed archive, bundle checks, IPA export, TestFlight upload, cleanup |
| Sync Wiki | [`sync-wiki.yml`](../.github/workflows/sync-wiki.yml) | Push to `main` touching `docs/wiki/**` or the workflow file; manual dispatch | Mirrors `docs/wiki/*.md` into `readchairside.wiki.git` |

Every workflow checks out with `actions/checkout@v7`, which is required because the repository and its wiki use the SHA-256 Git object format.

The cron workflow uses a single concurrency group (`chairside-cron-pipeline`, no cancel-in-progress), so an `ingest` and a `vet` run never overlap. Each step prints a JSON summary into the job summary page. A dispatch with `dry_run = true` and no `SUPABASE_URL` secret runs against the built-in source registry offline.

## Repository secrets

Set these under Settings, Secrets and variables, Actions. The [cutover checklist](CUTOVER_CHECKLIST.md#before-you-start) lists them per workflow.

| Secret | Workflows |
| --- | --- |
| `SUPABASE_URL` | Cron Pipeline, Deploy Cloudflare, Release iOS |
| `SUPABASE_ANON_KEY` | Deploy Cloudflare, Release iOS |
| `SUPABASE_SERVICE_ROLE_KEY` | Cron Pipeline only |
| `GEMINI_API_KEY` (required for live `vet`; `LLM_API_KEY` is accepted as a fallback name) | Cron Pipeline `vet` |
| `GEMINI_MODEL`, `GEMINI_API_URL` (optional, or the `LLM_MODEL` and `LLM_API_URL` equivalents) | Cron Pipeline `vet` |
| `LLM_PAID_ZERO_RETENTION` (optional) | Cron Pipeline `vet`; leave unset unless the model contract guarantees zero retention |
| `NCBI_API_KEY` (optional) | Cron Pipeline `ingest` and `check-retractions` |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | Deploy Cloudflare |
| `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`, `APP_STORE_CONNECT_PRIVATE_KEY` (an **Admin** role `.p8` key), `APPLE_TEAM_ID` | Release iOS (required) |
| `APPLE_DISTRIBUTION_CERTIFICATE_BASE64`, `APPLE_DISTRIBUTION_CERTIFICATE_PASSWORD`, `APPLE_PROVISIONING_PROFILE_BASE64` (optional; all three or none) | Release iOS manual signing override |

Supabase's opaque `sb_publishable_...` and `sb_secret_...` API keys are supported alongside the legacy `eyJ...` JWT keys: put the publishable key in `SUPABASE_ANON_KEY` and the secret key in `SUPABASE_SERVICE_ROLE_KEY`. The pipeline, the Worker, and the iOS app send an `sb_*` key only on the `apikey` header, because hosted PostgREST and Auth answer `401` when one arrives as `Authorization: Bearer`; legacy JWT keys keep sending both headers. Never put an `sb_secret_...` key in `SUPABASE_ANON_KEY`.

The three `.p12` and provisioning-profile secrets are optional when `APP_STORE_CONNECT_PRIVATE_KEY` belongs to an App Store Connect API key with the **Admin** role: the workflow then signs automatically in the cloud (`-allowProvisioningUpdates` with the API key on both `xcodebuild archive` and `-exportArchive`), which needs no Mac.

Copy `GEMINI_API_KEY`, and the optional `GEMINI_MODEL` and `LLM_PAID_ZERO_RETENTION` if the legacy project set them, from the legacy Supabase Edge Function secrets (Supabase dashboard, Edge Functions, Secrets) into the `readchairside` GitHub Actions secrets before the cutover. The cron workflow's `Preflight Pipeline Configuration` step checks for `GEMINI_API_KEY` or `LLM_API_KEY` whenever `vet` will run: it prints a warning on `dry_run = true` dispatches and fails a live run before the build starts.

The Worker's runtime secrets (`SUPABASE_URL`, `SUPABASE_ANON_KEY`, `SUPABASE_SERVICE_ROLE_KEY`, optional `ADMIN_ALLOWED_ORIGIN`) are set in the Cloudflare dashboard, not in GitHub.

## Daily editorial review in /admin/

The workbench at `https://readchairside.com/admin/` ([`admin/index.html`](../admin/index.html), [`admin/app.js`](../admin/app.js)) has five tabs: **Pending Review**, **Quarantined (Auto)**, **Retraction Flagged**, **Published**, and **Sources Health**. Append `?demo=1` to explore it offline with sample data; demo mode never contacts Supabase.

1. Sign in with Email OTP, then verify your TOTP code. Reads work at `aal1`; every write requires `aal2`.
2. Open **Pending Review** (`status = in_review`). Each card shows the draft, the primary source link, the Science Editor rationale, and any `[Deterministic audit: ...]` suffix explaining a downgrade.
3. Check the draft against the primary source. Edit if needed; every save is re-validated server-side with the same `validate_draft` the pipeline uses. If you add a number that is only in the full paper, put the supporting sentence in `editor_grounding_notes` so the grounding check can find it.
4. **Approve** to publish into an edition date. The database refuses a seventh clear story for the same date (`EDITION_CAP_REACHED`) and holds up to two slots for supportive-care stories while supportive drafts are waiting.
5. **Reject** drafts that should not run. Use **Archive** to remove a published story.
6. Review **Quarantined (Auto)** occasionally. **Rescue** moves a quarantined draft into review when the automated gate was too strict; **Dismiss all quarantined** clears the backlog.

If two editors act on the same story, the second write fails on `expected_updated_at`. Reload and try again.

### Manual drafts for closed-access papers

A candidate held with `free_tier_closed_access_manual_draft` was never sent to the model, because its text is closed access and the model endpoint is free tier. Read the paper through your own access, write the story by hand, and include the key figures in `editor_grounding_notes`. See [Copyright and data minimization](CLINICAL_VALIDATION_AND_PIPELINE.md#copyright-and-data-minimization).

## Handling retraction-flagged stories

The weekly `check-retractions` run sets `retraction_status = 'flagged'` when a primary source disappears, Crossref or PubMed reports a retraction, withdrawal, or expression of concern, the FDA withdraws the accelerated approval, an openFDA shortage resolves, or a linked trial is withdrawn, suspended, or terminated for a non-efficacy reason. The story leaves the public feed immediately because `public.published_stories` shows only `clear` rows. Readers who saved it keep their offline snapshot with an "inactive" banner.

In **Retraction Flagged**:

1. Open the story and read the evidence recorded by the sweep: the card lists its reason codes (for example `retraction_sweep:crossref_updated_by_notice`), and the full record is in `public.curation_audit_logs`.
2. Check the primary source and the retraction notice yourself.
3. Choose one action:
   - **Confirm retraction or withdrawal** (`confirm_retraction`): choose the outcome (`retracted` or `withdrawn`) and write an audit note or a `correction_note` (at most 80 words; the database refuses the action when both are empty). A published story is archived.
   - **Verified clear** (`clear_retraction_flag`): use this for false positives such as a temporary 404 or a page that moved. An audit note is required. The story returns to `clear` and reappears in the feed; add a correction note only if the content changed.
4. For a resolved FDA shortage, either publish an update or archive the original story.

## Handling vet_failed candidates

A candidate moves to `vet_failed` after `MAX_VET_ATTEMPTS = 3` failed attempts, for example when the model repeatedly blocks the content or returns invalid JSON. It stays out of the queue so it cannot stall later runs.

- **From the workbench:** **Sources Health** shows the 30-day `vet_failed` count and a **Requeue failed vet candidates (30d)** button. It calls `public.requeue_vet_failed_candidates(30)` through the Worker, which resets matching rows to `pending_vet` with zero attempts.
- **From Actions:** the CLI supports `vet --requeue-vet-failed --requeue-max-age-days N` (clamped to 1 to 90 days). The scheduled workflow does not pass this flag, so requeueing is always a deliberate choice.

Only requeue after fixing the cause (for example a model or quota change). A candidate that fails three more times returns to `vet_failed`.

## Adding or auditing a source

### Auditing

Open **Sources Health** in the workbench, or run in the Supabase SQL editor:

```sql
select name, source_kind, active, last_attempted_at, last_fetch_status,
       consecutive_failures, left(last_fetch_error, 120) as last_error
from public.sources
order by consecutive_failures desc, name;
```

A source with a rising `consecutive_failures` count usually moved its feed, started a bot wall, or changed format. Check the URL in a browser before changing anything.

### Adding

1. Confirm the source is a primary public record (regulator, registry, peer-reviewed index, national institute, or oncology society) and not a press wire, hospital promotion, or aggregator; the prefilter rejects those anyway.
2. Pick a `source_kind` the schema allows (migration `0004`): `api`, `rss`, `atom`, `html`, `reference`, `pubmed_query`, `europe_pmc_query`, `gov_uk_search_api`, or `pmc_oa_query`. Standard RSS and Atom feeds use the generic XML parser. A new JSON API or HTML page needs a dedicated adapter in [`ingest.rs`](../crates/chairside-pipeline/src/ingest.rs) (see the dispatch in `fetch_feed_items`).
3. Add the row to [`supabase/seed/0001_sources_and_sample_stories.sql`](../supabase/seed/0001_sources_and_sample_stories.sql) and to `default_verified_source_registry()` in [`sources.rs`](../crates/chairside-pipeline/src/sources.rs), so dry runs and tests see it. Set `jurisdiction`, `is_general_feed` (for mixed-topic feeds, which then need an oncology topic match), and `requires_primary_doi` for society news that must link a primary study.
4. Run `cargo test --workspace --locked`; the pipeline tests require every registry URL to pass `validate_public_https_url`.
5. After merge, insert the row into the live `public.sources` table, then dispatch **Chairside Cron Pipeline** with `command = ingest` and `dry_run = true` and read the per-source summary.

To retire a source, set `active = false` rather than deleting it, so existing `raw_candidates` keep their foreign key.

## Releasing the iOS app

1. Make sure `Chairside CI` is green on `main`, including `ios-verify`.
2. Run **Actions, Release iOS, Run workflow**. Leave `build_number` empty to use 100 plus the run number, unless that would not exceed the highest build already in App Store Connect.
3. The workflow validates that `SUPABASE_URL` is `https://` and the anon key is set, picks automatic signing (no manual secrets) or manual signing (all three manual secrets), archives, re-checks the bundle (no `sample_edition.json`, privacy manifest present), exports the IPA, uploads it to TestFlight with `xcrun altool`, and deletes the ephemeral keychain, signing files, and API key. With automatic signing it also revokes the temporary development certificate the runner created, and only that one: [`tools/asc_dev_certificates.py`](../tools/asc_dev_certificates.py) snapshots development certificates before the archive and, at cleanup, revokes a certificate only if it is new and held in the runner's keychain. Pre-existing and distribution certificates are never touched.
4. Test on a device through TestFlight, then submit for review in App Store Connect. Keep the App Privacy answer at **Data Not Collected**.

## Deploying the website and Worker

1. Run **Actions, Deploy Cloudflare, Run workflow** with `dry_run = true`. This runs the Rust gates, builds `dist_site` with the real Supabase origin, checks that `/admin/` `connect-src` names that exact origin, and runs `wrangler deploy --dry-run`.
2. Run it again with `dry_run = false`. The workflow deploys, then checks that `/`, `/privacy`, and `/editorial-standards` return 200 with `script-src 'none'` and that an unauthenticated `/api/admin/stories` is refused: 401 or 403 from the Worker, or a 302 or 303 from Cloudflare Access whose `Location` is the `https://<team>.cloudflareaccess.com/cdn-cgi/access/login/` page (a 200 or any other redirect target fails the run).
3. To roll back, use the Cloudflare dashboard: Workers and Pages, `readchairside`, Deployments, choose the previous version, Rollback.

After cutover you can uncomment the `push: main` trigger in `deploy-cloudflare.yml` so every verified push deploys.

## Publishing the wiki

The GitHub Wiki is generated from [`docs/wiki/`](wiki/Home.md) in this repository. Edit pages there, not in the wiki web editor: [`sync-wiki.yml`](../.github/workflows/sync-wiki.yml) runs on every push to `main` that changes `docs/wiki/**`, clones `https://github.com/radiofreelove/readchairside.wiki.git` with the workflow's `GITHUB_TOKEN` (`permissions: contents: write`), mirrors the `*.md` files, and pushes only if something changed. Pages deleted from `docs/wiki/` are deleted from the wiki on the next sync.

The wiki repository already exists and uses SHA-256 objects like the main repository. Always clone it; never `git init` a replacement, which would default to SHA-1 and be rejected.

## Local verification

These are the same gates CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo run --locked -p chairside-site-gen -- --out-dir dist_site --verify
python3 -I tools/verify_ios_resources.py
```

Optional, on Linux: `./tools/build_ios_xcframework.sh --bindings-only` to inspect the generated Swift bindings. On a Mac: `brew install xcodegen`, `./tools/build_ios_xcframework.sh`, then `(cd ios && xcodegen generate)`.

## Troubleshooting

| Symptom | Likely cause | Where to look |
| --- | --- | --- |
| Cron step prints "SUPABASE_URL secret is not configured" | Secret missing; live runs are skipped on purpose | Repository secrets |
| `vet` summary shows `rateLimitedDeferred` or `upstreamDeferred` | Model quota or outage; candidates stay `pending_vet` | Next hourly run retries them |
| Many `stale_item_over_30d` reasons | Source publishes late or the run was paused | Freshness windows in the [pipeline guide](CLINICAL_VALIDATION_AND_PIPELINE.md#prefilter-and-freshness) |
| FDA sources failing with 401 or 403 | Akamai edge challenge | One retry is built in; check again on the next run before changing the source |
| Editor gets `mfa_aal2_required` | Signed in without completing TOTP | Sign out and complete the second factor |
| Editor gets `not_allowlisted` | No active row in `public.editor_allowlist` for that user ID and email | Supabase SQL editor (service role) |
| Approve fails with `EDITION_CAP_REACHED` | Six clear stories already in that edition | Choose another edition date |
| `ios-verify` fails on duplicate UniFFI symbols | Rust core linked into the app and the test bundle | `project.yml` test target dependencies |
| Live cron run fails in preflight with "Live vet requires GEMINI_API_KEY" | Neither `GEMINI_API_KEY` nor `LLM_API_KEY` is set in `readchairside` | Repository secrets |
| Editor sees "Your Cloudflare Access session expired" | Cloudflare Access redirected `/api/admin/stories` to its login page | Reload `/admin/` and sign in through Access again |
| Deploy fails "connect-src is not narrowed" | `SUPABASE_URL` secret missing or not `https://` | Repository secrets |
