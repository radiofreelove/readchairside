# Phase 6 cutover checklist: `chairside` to `readchairside`

This runbook moves production from the Flutter, Deno, and Edge Function stack in `radiofreelove/chairside` to the pure-Rust and native SwiftUI stack in `radiofreelove/readchairside`. Both repositories point at the same Supabase project, so the order of steps matters: at no point should both repositories run scheduled ingest or vet jobs at the same time.

Every step can be done from an iPhone or iPad through the GitHub, Cloudflare, Supabase, and App Store Connect web dashboards. No Mac is required; macOS work runs on GitHub Actions runners.

For day-to-day operation after cutover, see [Operations and workflows](OPERATIONS_AND_WORKFLOWS.md). Background on each system is in [Architecture](ARCHITECTURE.md), [Clinical validation and pipeline](CLINICAL_VALIDATION_AND_PIPELINE.md), [Privacy and security](PRIVACY_AND_SECURITY.md), and [iOS accessibility and UniFFI](IOS_ACCESSIBILITY_AND_UNIFFI.md).

## Before you start

- [ ] `Chairside CI` is green on `main` in `readchairside`, including the `ios-verify` job (XcodeGen project, XCTest, XCUITest at AX5 plus 1.4x comfort, and the unsigned Release build).
- [ ] Repository secrets exist in `readchairside` (Settings, Secrets and variables, Actions):
  - Pipeline: `SUPABASE_URL`, `SUPABASE_SERVICE_ROLE_KEY`, `GEMINI_API_KEY`, and optionally `NCBI_API_KEY`.
    - `GEMINI_API_KEY` is required for live `chairside-pipeline vet`. Copy it from the legacy Supabase Edge Function secrets (Supabase dashboard, Edge Functions, Secrets) into the `readchairside` GitHub Actions secrets. Copy the optional `GEMINI_MODEL` and `LLM_PAID_ZERO_RETENTION` too if the legacy project set them; leave `LLM_PAID_ZERO_RETENTION` unset unless the model contract guarantees zero retention. `LLM_API_KEY` is accepted as a fallback name for the key.
    - The `Preflight Pipeline Configuration` step warns during `dry_run = true` dispatches that include `vet` when neither `GEMINI_API_KEY` nor `LLM_API_KEY` is set, and fails a live run that includes `vet` before anything is built.
  - iOS release: `SUPABASE_URL`, `SUPABASE_ANON_KEY`, `APPLE_TEAM_ID`, `APP_STORE_CONNECT_KEY_ID`, `APP_STORE_CONNECT_ISSUER_ID`, and `APP_STORE_CONNECT_PRIVATE_KEY` (the full contents of an App Store Connect API `.p8` key with the **Admin** role, or its base64). With an Admin key the workflow uses automatic cloud signing, so no Mac, `.p12`, or provisioning profile is needed.
    - Optional manual override: `APPLE_DISTRIBUTION_CERTIFICATE_BASE64`, `APPLE_DISTRIBUTION_CERTIFICATE_PASSWORD`, and `APPLE_PROVISIONING_PROFILE_BASE64` (an App Store profile for `com.readchairside.app`). Set all three to use the original manual signing flow, or none of them; setting only some fails the run.
    - Automatic signing archives with a development certificate that Xcode creates on the runner. The workflow records existing development certificates before archiving and revokes only the new one this runner created when the run ends, so repeated releases never hit Apple's certificate limit. Apple generally needs at least one registered iPhone or iPad (Certificates, Identifiers & Profiles, Devices) before it will issue the development profile; the snapshot step warns when none is registered.
  - Cloudflare deploy: `CLOUDFLARE_API_TOKEN` (Workers Scripts edit plus Workers Routes edit for `readchairside.com`), `CLOUDFLARE_ACCOUNT_ID`, `SUPABASE_URL`, and `SUPABASE_ANON_KEY`. The Deploy Cloudflare workflow passes only the two public Supabase values into its build, where `chairside-site-gen` writes them to `dist_site/admin/config.js` and narrows the `/admin/*` `connect-src` to the exact Supabase origin. The same `SUPABASE_URL` and `SUPABASE_ANON_KEY` secrets serve the pipeline, iOS release, and Cloudflare deploy workflows.
  - Supabase's opaque `sb_publishable_...` and `sb_secret_...` API keys are supported alongside the legacy `eyJ...` JWT keys: put the publishable key in `SUPABASE_ANON_KEY` and the secret key in `SUPABASE_SERVICE_ROLE_KEY`. The pipeline, the Worker, and the iOS app send an `sb_*` key only on the `apikey` header, because hosted PostgREST and Auth answer `401` when one arrives as `Authorization: Bearer`; legacy JWT keys keep sending both headers. Never put an `sb_secret_...` key in `SUPABASE_ANON_KEY`.
- [ ] The service-role key is stored only as a GitHub Actions secret for the cron pipeline and as a Cloudflare Worker runtime secret. It must never appear in `ios/`, an xcconfig, Info.plist, the iOS release workflow, or the Deploy Cloudflare workflow.

## Step 1: 48-hour `dry_run` comparison

Goal: prove the Rust pipeline makes the same editorial decisions as the Deno Edge Functions before it is allowed to write.

1. [ ] In `readchairside`, run **Actions, Chairside Cron Pipeline, Run workflow** with `command = all` and `dry_run = true`. Confirm the run log shows `dryRun: true` and zero Supabase `POST`, `PATCH`, or RPC writes.
2. [ ] Repeat the dispatch at least every 6 hours for 48 hours (8 or more runs), while `chairside` keeps running its normal crons.
3. [ ] For each window, compare the `readchairside` dry-run summary with what `chairside` actually wrote to `public.raw_candidates` and `public.stories` in the same window:
   - [ ] Sources processed and per-source error counts match `public.sources` fetch health telemetry.
   - [ ] The same candidates pass the human-cohort prefilter and freshness windows (30 days standard, 90 days for guidelines, Cochrane, and systematic reviews).
   - [ ] `url:<sha256>` and `story_cluster_key` deduplication pick the same primary authority winner.
   - [ ] Vet outcomes agree on `passes_editorial_gate` (composite 76 or more, evidence stage 15 or more, constructive hope 18 or more, no hard fail) and on `vet_failed` routing.
   - [ ] No closed-access (`license_tier = 'restricted'`) prose is sent to a free-tier model.
4. [ ] Record any disagreement as an issue and resolve it before Step 3. A disagreement where Rust is stricter is acceptable; one where Rust is looser blocks the cutover.

## Step 2: Cloudflare Worker secrets and route verification

1. [ ] Set the Worker secrets once (Cloudflare dashboard, Workers and Pages, `readchairside`, Settings, Variables and Secrets, type **Secret**):
   - `SUPABASE_URL` (must start with `https://`)
   - `SUPABASE_ANON_KEY`
   - `SUPABASE_SERVICE_ROLE_KEY`
   - Optional: `ADMIN_ALLOWED_ORIGIN` (defaults to `https://readchairside.com`). Leave `ADMIN_REQUIRE_MFA` unset so TOTP `aal2` stays enforced.
2. [ ] Run **Actions, Deploy Cloudflare, Run workflow** with `dry_run = true`. Confirm the Rust gates, `chairside-site-gen --verify`, and `wrangler deploy --dry-run` all pass.
3. [ ] Free the custom domain from the legacy Pages project. In the Cloudflare dashboard, open **Workers and Pages, `chairside-site`, Custom domains** and remove `readchairside.com` (and `www.readchairside.com` if it is bound there). This frees the hostname so the new `readchairside` Worker can bind `readchairside.com` as its custom domain (`routes` in `wrangler.jsonc`, `custom_domain: true`) when the next step deploys. Do it immediately before the next step to keep the window without a site short.
   - The Cloudflare Access policies on `readchairside.com/admin*` and `readchairside.com/api/admin*` stay active through the switch, because Access binds to the hostname and path, not to the Pages project.
   - Right after removing the domains, keep `www` redirecting. In the Cloudflare dashboard, open the `readchairside.com` zone, **Rules, Redirect Rules, Create rule**: when the incoming request's hostname equals `www.readchairside.com`, use a **Dynamic** redirect to the expression `concat("https://readchairside.com", http.request.uri.path)` with status code `301` and **Preserve query string** on. A redirect rule only runs for proxied traffic, so confirm **DNS, Records** still has a proxied (orange cloud) record for `www`. If removing the Pages custom domain left `www` without one, add a proxied `AAAA` record named `www` with the value `100::`. This keeps `https://www.readchairside.com/` answering with a 301 to `https://readchairside.com/` after `chairside-site` detaches.
   - Do not delete the `chairside-site` project. Keep it until rollback is no longer needed (see [Rollback](#rollback)).
4. [ ] Run it again with `dry_run = false`. The workflow smoke-tests the live routes; confirm it reports:
   - [ ] `https://readchairside.com/`, `/privacy`, and `/editorial-standards` return 200 with `Content-Security-Policy` containing `script-src 'none'`.
   - [ ] `https://readchairside.com/api/admin/stories` refuses an unauthenticated request: 401 or 403 from the Worker, or a 302 or 303 from Cloudflare Access to `https://<team>.cloudflareaccess.com/cdn-cgi/access/login/`. A 200 or any other redirect target fails the run.
5. [ ] By hand, on an iPhone or iPad browser:
   - [ ] `https://www.readchairside.com/` and `https://www.readchairside.com/privacy` answer with a 301 to the same path on `https://readchairside.com`.
   - [ ] `/admin/` loads The Editor, Email OTP sign-in works for an `editor_allowlist` address, and a write is refused until TOTP `aal2` is verified.
   - [ ] A test transition on a draft story succeeds once and a second submit with a stale `expected_updated_at` is rejected.
   - [ ] The Cloudflare dashboard shows the `readchairside.com` custom domain attached to the `readchairside` Worker and no `workers.dev` or preview URL enabled.
6. [ ] Optional: uncomment the `push: main` trigger in `.github/workflows/deploy-cloudflare.yml` so every verified push to `main` deploys.

## Step 3: Switch scheduled jobs and retire the Deno functions

Do these in order, in one sitting, so there is never a window with two schedulers or none.

1. [ ] In `chairside`, disable scheduled runs: **Actions, Chairside Cron Pipeline, ... menu, Disable workflow**. Then remove or comment out its `schedule:` block in a commit so it cannot be re-enabled by accident.
2. [ ] Wait for any in-flight `chairside` cron run to finish (check its Actions tab).
3. [ ] In `readchairside`, uncomment the `schedule:` block in `.github/workflows/cron-pipeline.yml` (the section marked `UNCOMMENT AT PHASE 6 CUTOVER`), commit, and push to `main`.
4. [ ] Run **Chairside Cron Pipeline** once by hand with `command = all` and `dry_run = false`. Confirm it writes, and that the next scheduled `vet` run (20 minutes past the hour) succeeds.
5. [ ] Delete the four Deno Edge Functions from the Supabase project (Supabase dashboard, Edge Functions, each function, Delete):
   - [ ] `ingest-feeds`
   - [ ] `vet-candidates`
   - [ ] `check-retractions`
   - [ ] `admin-stories`
6. [ ] Rotate `CHAIRSIDE_CRON_SECRET` out of existence: delete it from the Supabase function secrets and from the `chairside` repository secrets. Before deleting any other Supabase function secret, confirm `GEMINI_API_KEY` (and any `GEMINI_MODEL` or `LLM_PAID_ZERO_RETENTION`) already exists in the `readchairside` GitHub Actions secrets.
7. [ ] Confirm `public.send_quiet_nod(uuid, text)` still has no `EXECUTE` grant for `public`, `anon`, or `authenticated` (Supabase SQL editor: `select grantee, privilege_type from information_schema.routine_privileges where routine_name = 'send_quiet_nod';` should return no rows for those roles).

## Step 4: TestFlight upgrade verification, then App Store

1. [ ] Run **Actions, Release iOS, Run workflow**. Leave `build_number` blank unless the default (100 plus the run number) would not exceed the highest build already in App Store Connect for `com.readchairside.app`.
2. [ ] Confirm the workflow's archive check passes (https Supabase URL, non-empty anon key, no `sample_edition.json`, privacy manifest present) and the IPA uploads to TestFlight.
3. [ ] Upgrade test on a device that already has the Flutter build installed from TestFlight or the App Store, with real local data in it:
   - [ ] Before upgrading, note the palette, text size, thumb side, topic filter, nodded stories, saved stories, their clinic questions, and the visit note.
   - [ ] Install the new build over the old one (do not delete the app first).
   - [ ] On first launch there is no white flash, and every item noted above is still there (migrated from the `flutter.`-prefixed keys to the `chairside_*_v1` keys).
   - [ ] Saved stories that are no longer in the live feed still open from the offline snapshot with the inactive banner.
   - [ ] Turn on Airplane Mode and relaunch: the cached edition shows with the offline banner and a Retry button, and the app never shows sample stories.
   - [ ] At the largest accessibility text size plus the in-app 1.4x setting, nothing clips on the smallest device available, and VoiceOver reads the header, card actions, and thumb bar with distinct labels.
   - [ ] Settings, Privacy and Security, App Privacy Report shows a single domain: the Supabase project host.
4. [ ] In App Store Connect, update the listing for the new version:
   - [ ] App Privacy stays **Data Not Collected**.
   - [ ] Declare the Accessibility Nutrition Labels the app supports (VoiceOver, Larger Text, Sufficient Contrast, Dark Interface, Reduced Motion) after checking each one on device.
   - [ ] Confirm the home-screen name is `Chairside` and the screenshots and description contain no claims of cures or breakthroughs.
5. [ ] Submit the TestFlight build for App Store review. After approval, release it (phased release is recommended).
6. [ ] After release, archive `radiofreelove/chairside` (Settings, Danger Zone, Archive) once no Flutter build has been needed for one full release cycle.

## Rollback

- Pipeline: disable the `readchairside` cron workflow, re-enable the `chairside` cron workflow, and redeploy the four Deno functions from the `chairside` repository (only possible before Step 3.5, so wait one week of clean runs before deleting them if you want this option).
- Website: redeploy the previous Worker version from the Cloudflare dashboard (Deployments, previous version, Rollback). If the `readchairside` Worker itself cannot serve the site, remove the `readchairside.com` custom domain from the Worker and add it back to the `chairside-site` Pages project (Workers and Pages, `chairside-site`, Custom domains), which is why that project is kept until the new site has run cleanly.
- iOS: the App Store keeps the previous version available until the new one is released; pause a phased release in App Store Connect if a problem appears.
