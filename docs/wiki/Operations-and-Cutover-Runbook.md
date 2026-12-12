# Operations and cutover runbook

Everything here can be done from an iPhone or iPad through the GitHub, Cloudflare, Supabase, and App Store Connect web dashboards. macOS work runs on GitHub Actions `macos-15` runners. Full guides: [`docs/OPERATIONS_AND_WORKFLOWS.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/OPERATIONS_AND_WORKFLOWS.md) and [`docs/CUTOVER_CHECKLIST.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/CUTOVER_CHECKLIST.md).

## Workflows

| Workflow | Trigger | Purpose |
| --- | --- | --- |
| Chairside CI (`ci.yml`) | Push to `main`, pull requests | `rust-verify` (fmt, Clippy, wasm32 check, Rust tests, `dist_site --verify`, `worker-build`, UniFFI bindings, domain hygiene, iOS resource checks) and `ios-verify` on `macos-15` (XCFramework, XcodeGen, XCTest and XCUITest, single-image linkage, unsigned Release bundle checks) |
| Chairside Cron Pipeline (`cron-pipeline.yml`) | Manual dispatch; schedules commented out until cutover | `ingest` every 6 hours, `vet` hourly at 20 past, `check-retractions` Sundays 04:00 UTC |
| Deploy Cloudflare (`deploy-cloudflare.yml`) | Manual dispatch, `dry_run` defaults to true | Build, verify, deploy, smoke-test the site and Worker |
| Release iOS (`release-ios.yml`) | Manual dispatch or a `v*` tag | Automatic App Store Connect API signing (or optional manual `.p12`), signed archive, bundle checks, TestFlight upload |
| Sync Wiki (`sync-wiki.yml`) | Push to `main` touching `docs/wiki/**`; manual dispatch | Mirrors `docs/wiki/*.md` into this wiki |

All workflows use `actions/checkout@v7`, which supports the SHA-256 object format used by the repository and the wiki.

## Secrets

| Secret | Used by |
| --- | --- |
| `SUPABASE_URL` | Cron Pipeline, Deploy Cloudflare, Release iOS |
| `SUPABASE_ANON_KEY` | Deploy Cloudflare, Release iOS |
| `SUPABASE_SERVICE_ROLE_KEY` | Cron Pipeline only (and the Worker runtime, set in Cloudflare) |
| `GEMINI_API_KEY` (required for live `vet`; `LLM_API_KEY` is accepted as a fallback name) | Cron Pipeline `vet` |
| `GEMINI_MODEL`, `GEMINI_API_URL` (optional) | Cron Pipeline `vet` |
| `LLM_PAID_ZERO_RETENTION` (optional) | Cron Pipeline `vet`; leave unset unless the model contract guarantees zero retention |
| `NCBI_API_KEY` (optional) | `ingest`, `check-retractions` |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | Deploy Cloudflare |
| App Store Connect API key (`APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`, `APP_STORE_CONNECT_PRIVATE_KEY`, **Admin** role) and `APPLE_TEAM_ID` | Release iOS (required) |
| `APPLE_DISTRIBUTION_CERTIFICATE_BASE64`, `APPLE_DISTRIBUTION_CERTIFICATE_PASSWORD`, `APPLE_PROVISIONING_PROFILE_BASE64` | Release iOS, optional manual signing override (all three or none) |

Copy `GEMINI_API_KEY`, plus `GEMINI_MODEL` and `LLM_PAID_ZERO_RETENTION` if the legacy project set them, from the legacy Supabase Edge Function secrets into the `readchairside` GitHub Actions secrets. The cron preflight warns on `dry_run = true` dispatches that include `vet` when neither `GEMINI_API_KEY` nor `LLM_API_KEY` is set, and fails a live run that includes `vet`.

Supabase's opaque `sb_publishable_...` and `sb_secret_...` API keys are supported alongside the legacy `eyJ...` JWT keys: put the publishable key in `SUPABASE_ANON_KEY` and the secret key in `SUPABASE_SERVICE_ROLE_KEY`. The pipeline, the Worker, and the iOS app send an `sb_*` key only on the `apikey` header, because hosted PostgREST and Auth answer `401` when one arrives as `Authorization: Bearer`; legacy JWT keys keep sending both headers. Never put an `sb_secret_...` key in `SUPABASE_ANON_KEY`.

With an **Admin** App Store Connect API key, the `.p12` certificate and provisioning-profile secrets are optional: Release iOS signs automatically in the cloud, so no Mac is needed. It revokes only the temporary development certificate its own runner created, never a pre-existing or distribution certificate. Apple generally needs at least one registered iPhone or iPad before it issues the development profile used for the archive; the workflow warns when none is registered.

The service-role key never goes into `ios/`, an xcconfig, `Info.plist`, the iOS release workflow, or the Deploy Cloudflare workflow.

## Daily editorial review

Open `https://readchairside.com/admin/`, sign in with Email OTP, and verify the TOTP code. Reads work at `aal1`; every write requires `aal2`.

1. **Pending Review:** compare each draft with its primary source. Edits are re-validated on the server. Put any figure that appears only in the full paper into `editor_grounding_notes` so grounding can find it.
2. **Approve** publishes into an edition date. The database refuses a seventh clear story for that date (`EDITION_CAP_REACHED`) and holds two slots for supportive-care drafts while they are waiting.
3. **Reject** drafts that should not run; **Archive** removes a published story.
4. **Quarantined (Auto):** **Rescue** a draft the automatic gate was too strict on, or **Dismiss all quarantined**.
5. A second editor acting on a stale copy is refused on `expected_updated_at`; reload and retry.

Worker actions: `edit`, `approve` (alias `publish`), `reject`, `archive` (alias `unpublish`), `rescue_quarantine`, `confirm_retraction` (alias `retract`), `clear_retraction_flag`, `dismiss_all_quarantined`, `requeue_vet_failed`.

A candidate held as `free_tier_closed_access_manual_draft` was never sent to the model. Write it by hand from your own access to the paper and record the key figures in `editor_grounding_notes`.

## Retraction-flagged stories

The weekly sweep flags a story when its primary source disappears, Crossref or PubMed reports a retraction, withdrawal, or expression of concern, the FDA withdraws the accelerated approval, an openFDA shortage resolves, or a linked trial is withdrawn, suspended, or terminated for a non-efficacy reason. A flagged story leaves the public feed at once.

- **Confirm** (`confirm_retraction`): choose `retracted` or `withdrawn` and write an audit note or a `correction_note` (80 words at most). The database refuses the action if both are empty.
- **Verified clear** (`clear_retraction_flag`): for false positives such as a moved page. An audit note is required.

Evidence is on the card as reason codes and in full in `public.curation_audit_logs`. See [Ingestion, Vetting and Retractions](Ingestion-Vetting-and-Retractions).

## vet_failed candidates

After three failed vet attempts a candidate becomes `vet_failed` and leaves the queue. Fix the cause first, then requeue from **Sources Health** (calls `public.requeue_vet_failed_candidates(30)`) or with `vet --requeue-vet-failed --requeue-max-age-days N` (1 to 90). The scheduled workflow never requeues on its own.

## Releases

- **iOS:** with CI green, run **Release iOS**. It checks the `https://` Supabase URL and anon key, chooses automatic API signing or the manual `.p12` override, archives, confirms there is no `sample_edition.json` and the privacy manifest is present, uploads to TestFlight, and deletes the ephemeral keychain and signing files. Keep the App Privacy answer at **Data Not Collected**.
- **Website and Worker:** run **Deploy Cloudflare** with `dry_run = true`, then `false`. Roll back from the Cloudflare dashboard (Workers and Pages, `readchairside`, Deployments). See [Web Showcase and Cloudflare Worker](Web-Showcase-and-Cloudflare-Worker).

## Publishing this wiki

Edit pages in [`docs/wiki/`](https://github.com/radiofreelove/readchairside/tree/main/docs/wiki), not in the wiki editor. `sync-wiki.yml` clones `readchairside.wiki.git` with the workflow token, mirrors the Markdown files (deleting pages removed from `docs/wiki/`), and pushes only when something changed. The wiki already exists with SHA-256 objects: always clone it, never `git init` a replacement.

## Cutover summary

The cutover moves production from `radiofreelove/chairside` (Flutter, Deno Edge Functions) to this repository. Both share one Supabase project, so the two must never run scheduled jobs at the same time.

```mermaid
flowchart TD
    S0["Before you start: CI green, secrets set"] --> S1["Step 1: 48-hour dry_run comparison"]
    S1 --> S2["Step 2: Worker secrets, free the domain, deploy"]
    S2 --> S3["Step 3: switch schedulers, delete Deno functions"]
    S3 --> S4["Step 4: TestFlight upgrade test, App Store"]
```

1. **Dry-run comparison.** Dispatch the cron pipeline with `command = all` and `dry_run = true` at least every 6 hours for 48 hours and compare decisions with what `chairside` wrote. A case where Rust is looser blocks the cutover.
2. **Cloudflare.** Set the Worker runtime secrets, run Deploy Cloudflare with `dry_run = true`, then remove `readchairside.com` (and `www.readchairside.com` if bound) from the legacy Pages project `chairside-site` under **Custom domains**, so the `readchairside` Worker can bind the hostname. Right after, on the `readchairside.com` zone, create a Redirect Rule (**Rules, Redirect Rules**) that sends hostname `www.readchairside.com` to `concat("https://readchairside.com", http.request.uri.path)` with a 301 and the query string preserved, and confirm `www` still has a proxied DNS record (if not, add a proxied `AAAA` record `www` with the value `100::`), so `https://www.readchairside.com/` keeps redirecting after `chairside-site` detaches. Run the deploy with `dry_run = false` right after. The smoke test accepts 401 or 403 from the Worker, or a 302 or 303 to the Cloudflare Access login page, for an unauthenticated `/api/admin/stories`. The Cloudflare Access policies on `readchairside.com/admin*` and `/api/admin*` stay active, because Access binds to the hostname and path. Do not delete `chairside-site` until rollback is no longer needed.
3. **Schedulers.** Disable the `chairside` cron, wait for in-flight runs, uncomment the `readchairside` schedules, run once by hand, then delete the four Deno functions and the old cron secret. Confirm `public.send_quiet_nod` still has no `EXECUTE` grant for `public`, `anon`, or `authenticated`.
4. **iOS.** Install the new build over the Flutter build with real data, confirm every preference, nod, saved story, clinic question, and visit note migrated, test offline and the largest text sizes, then submit for review.

**Rollback:** re-enable the old cron and redeploy the Deno functions (only before they are deleted); roll the Worker back to a previous deployment, or move the custom domain back to `chairside-site`; pause a phased App Store release.
