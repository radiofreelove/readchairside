# Privacy and security

This document is the threat model for Chairside. It maps every network hop, every piece of stored state, and every database privilege, and it names the source file that enforces each control. The design goal is simple to state: the server never learns anything about an individual reader, and only allowlisted editors with two-factor authentication can change what readers see.

Related guides: [Architecture](ARCHITECTURE.md), [Clinical validation and pipeline](CLINICAL_VALIDATION_AND_PIPELINE.md), [iOS accessibility and UniFFI](IOS_ACCESSIBILITY_AND_UNIFFI.md), [Operations and workflows](OPERATIONS_AND_WORKFLOWS.md).

## Contents

- [Assets and adversaries](#assets-and-adversaries)
- [Network hop inventory](#network-hop-inventory)
- [Client zero-PII design](#client-zero-pii-design)
- [On-device storage inventory](#on-device-storage-inventory)
- [Database privileges](#database-privileges)
- [Editorial authentication and authorization](#editorial-authentication-and-authorization)
- [Route-scoped content security policy](#route-scoped-content-security-policy)
- [Secrets inventory](#secrets-inventory)
- [Residual risks](#residual-risks)

## Assets and adversaries

| Asset | Why it matters | Primary control |
| --- | --- | --- |
| A reader's diagnosis filter, saved stories, nods, clinic questions, visit notes | Health information about an identifiable device | Never leaves the device |
| Published story content | Medical claims shown to patients | Validator, human review, `aal2` writes, weekly retraction sweep |
| Editorial queue and audit columns | Unreviewed drafts, reviewer identities | RLS, column-level grants, service-role-only RPCs |
| Service-role key | Bypasses RLS | Held only by GitHub Actions and the Worker runtime |
| Editor accounts | Can publish | Email OTP, TOTP `aal2`, `editor_allowlist`, exact-origin CSRF checks |

Adversaries considered: a passive network observer, a malicious or compromised source feed (prompt injection, SSRF redirects), an anonymous internet client calling PostgREST or the Worker directly, a cross-site page attempting CSRF against a signed-in editor, and a stolen editor password without the second factor.

## Network hop inventory

```mermaid
flowchart LR
  App["iOS app"] -->|"1. GET /rest/v1/published_stories (anon key)"| PostgREST["Supabase PostgREST"]
  Browser["Any browser"] -->|"2. GET /, /privacy, /editorial-standards"| Assets["Cloudflare Static Assets"]
  Editor["Editor browser"] -->|"3. GET /admin/*"| Assets
  Editor -->|"4. Email OTP and TOTP"| GoTrue["Supabase GoTrue"]
  Editor -->|"5. /api/admin/* (Bearer JWT)"| Worker["chairside-admin-api"]
  Worker -->|"6. /auth/v1/user, /rest/v1, /rest/v1/rpc (service_role)"| PostgREST
  Pipeline["chairside-pipeline"] -->|"7. public feeds and APIs (HTTPS, SSRF-safe)"| Sources["26 public sources"]
  Pipeline -->|"8. /rest/v1 and RPCs (service_role)"| PostgREST
  Pipeline -->|"9. public text only"| LLM["LLM endpoint"]
```

| Hop | Data sent | Data received | Identifiers |
| --- | --- | --- | --- |
| 1 | Fixed URL, `apikey` header, plus `Authorization: Bearer <anon key>` for legacy JWT anon keys only | Up to 360 clear published stories, 23 columns | None; ephemeral session, no cookies |
| 2 | Static `GET` | HTML and CSS | None; zero JavaScript |
| 3 | Static `GET` | Workbench HTML, CSS, JS, `config.js` | None |
| 4 | Editor email, OTP, TOTP code | GoTrue session | Editor account |
| 5 | Editor JWT, story edits | Queue data | Editor account |
| 6 | Service-role key, validated writes | Rows | Editor user ID recorded as `reviewed_by` |
| 7 | Polite-pool `User-Agent` with `editorial@readchairside.com` | Public records | Project contact only |
| 8 | Service-role key, candidates and drafts | Rows | None |
| 9 | Public or public-domain scientific text | JSON draft | None |

No hop carries reader behavior. There is no analytics SDK, crash beacon, advertising identifier, push service, or WebSocket co-presence client in the app or the site.

## Client zero-PII design

### One fixed request

`chairside-core` builds the only request the app makes. The path and query are a compile-time constant in [`feed_engine.rs`](../crates/chairside-core/src/feed_engine.rs):

```rust
pub const PUBLISHED_STORIES_FEED_PATH_AND_QUERY: &str =
    "/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360";
```

`build_published_stories_feed_request` returns a `FeedRequestSpec` with that URL, the `apikey` value, the `Authorization: Bearer` value (empty for opaque `sb_publishable_...` keys, which hosted PostgREST rejects as Bearer tokens, so `EditionClient` omits the header), and `FEED_HTTP_TIMEOUT_SECONDS = 12`. The function takes the Supabase base URL and anon key only; it has no parameter through which a filter, saved ID, nod, search string, or device identifier could reach the URL or headers.

[`EditionClient.swift`](../ios/ChairsideApp/Core/EditionClient.swift) sends it with an ephemeral `URLSession`: `httpCookieAcceptPolicy = .never`, `httpShouldSetCookies = false`, `httpCookieStorage = nil`, `urlCache = nil`, `urlCredentialStorage = nil`, and `reloadIgnoringLocalAndRemoteCacheData`. It rejects any non-`https` URL before sending.

### All personalization stays on the device

Diagnosis filtering (`All Cancer Advances`, the 13 `cancer_tag` categories, and `Saved`), the six-story session cap, Quiet Nods, saved stories, clinic questions, and visit notes are computed in memory by `chairside-core` (`filter_feed_session`, `filter_feed_calm_batch`, `toggle_saved_story`, `set_saved_story_question`) and stored in `UserDefaults`. The server receives the same request from every reader.

`public.send_quiet_nod(uuid, text)` exists in the schema from the old app, but migration [`0002_hardening.sql`](../supabase/migrations/0002_hardening.sql) revokes `EXECUTE` from `public`, `anon`, and `authenticated`. Nods are local only.

### Release fail-fast

`AppConfiguration.validateFeedRequest` in [`AppConfiguration.swift`](../ios/ChairsideApp/App/AppConfiguration.swift) requires `SUPABASE_URL` to start with `https://` and `SUPABASE_ANON_KEY` to be non-empty and free of unsubstituted `$(...)` placeholders. A Release build with invalid configuration shows an honest configuration or offline state. It never substitutes `assets/fixtures/sample_edition.json`:

- `LaunchOptions.parse` honors `-UITestSampleEdition` only inside `#if DEBUG`.
- CI builds an unsigned Release app and fails if `sample_edition.json` is in the bundle or if the string `-UITestSampleEdition` appears in the Release binary ([`ci.yml`](../.github/workflows/ci.yml)).
- [`release-ios.yml`](../.github/workflows/release-ios.yml) repeats the bundle check on the signed archive.
- XCTest covers the validator in [`ReleaseConfigurationTests.swift`](../ios/ChairsideAppTests/ReleaseConfigurationTests.swift).

### Privacy manifest

[`PrivacyInfo.xcprivacy`](../ios/ChairsideApp/PrivacyInfo.xcprivacy) declares `NSPrivacyTracking = false`, an empty `NSPrivacyTrackingDomains`, an empty `NSPrivacyCollectedDataTypes`, and one accessed API category: `NSPrivacyAccessedAPICategoryUserDefaults` with reason `CA92.1` (data accessible only to the app itself). [`tools/verify_ios_resources.py`](../tools/verify_ios_resources.py) checks these values on Linux in every CI run, so the App Store label stays **Data Not Collected**.

### No clock or filesystem calls in the Rust core

`chairside-core` contains no `std::time`, `std::fs`, `std::net`, or `async` code. Dates are parsed by the pure [`utc_date.rs`](../crates/chairside-core/src/utc_date.rs) parser, and functions that need the current time (such as `is_edition_cache_stale`) take an ISO-8601 `now` string from Swift. Keeping `SystemTime`, `Instant`, and file metadata calls out of the static library keeps it free of Apple Required Reason API symbols that trigger `ITMS-91053` warnings, so the privacy manifest only has to declare `UserDefaults`.

## On-device storage inventory

| Key or file | Contents | Location |
| --- | --- | --- |
| `chairside_comfort_preferences_v1` | `{paperMode, textScale, thumbAlignment, cancerTag}` | `UserDefaults` |
| `chairside_nodded_ids_v1` | Story IDs acknowledged with a Quiet Nod | `UserDefaults` |
| `chairside_saved_ids_v1` | Story IDs saved for the oncologist | `UserDefaults` |
| `chairside_saved_snapshots_v1` | Offline copies of saved stories and per-story clinic questions | `UserDefaults` |
| `chairside_visit_note_v1` | General visit note (removed when blank) | `UserDefaults` |
| `chairside_cached_edition_v2.json` | Last successful edition, for offline reading | Caches directory, `isExcludedFromBackup = true`, written atomically |
| `flutter.chairside_*_v1`, `chairside_cached_edition_v1` | Legacy keys from the Flutter app | Merged into the `v1` keys on first launch, then removed |

Nothing in this table is sent anywhere. The visit-prep export uses the system share sheet, so the reader chooses where a summary goes.

## Database privileges

The migrations in [`supabase/migrations`](../supabase/migrations) fail closed: every table has RLS enabled, and anonymous access is granted only where named.

| Object | `anon` / `authenticated` | `service_role` | Defined in |
| --- | --- | --- | --- |
| `public.stories` | Column-level `SELECT` on the 23 reader columns, rows limited by policy `stories_public_read_published` to `status = 'published' AND retraction_status = 'clear'` | Full | `0001`, `0002`, `0003` |
| `public.published_stories` (view, `security_invoker = true`) | `SELECT` | Full | `0003` |
| `public.raw_candidates`, `public.curation_audit_logs`, `public.sources` | None | Full | `0001` |
| `public.editor_allowlist` | `authenticated` may read only its own row (`auth.uid() = user_id`); `INSERT`, `UPDATE`, `DELETE` revoked | Full | `0002` |
| `public.send_quiet_nod(uuid, text)` | `EXECUTE` revoked | n/a | `0002` |
| `public.admin_transition_story(...)` | `EXECUTE` revoked | `EXECUTE` | `0003` to `0005` |
| `public.purge_expired_raw_candidate_texts()` | `EXECUTE` revoked | `EXECUTE` | `0003` |
| `public.requeue_vet_failed_candidates(integer)` | `EXECUTE` revoked | `EXECUTE` | `0008` |
| `public.expire_stale_pending_candidates(timestamptz)` | `EXECUTE` revoked | `EXECUTE` | `0008` |

Because the view uses `security_invoker = true`, it runs with the caller's privileges and policies; the view cannot widen access. The audit columns `raw_candidate_id`, `reviewed_by`, `reviewed_at`, `archived_at`, `retraction_checked_at`, and `editor_grounding_notes` are not in the column grant, so `anon` cannot select them even by querying `public.stories` directly.

`public.admin_transition_story` is the only path for editorial state changes. It requires `p_actor_user_id` and `p_expected_updated_at`, takes a transaction-scoped advisory lock per edition date before counting, refuses an approval that would exceed 6 clear published stories (`EDITION_CAP_REACHED`), and reserves up to 2 slots for supportive-care stories when supportive drafts are waiting in review. A stale `expected_updated_at` makes the call fail instead of overwriting a concurrent edit.

## Editorial authentication and authorization

The `/admin/` workbench signs editors in with Supabase GoTrue Email OTP and a TOTP factor. Every `/api/admin/*` request then passes through [`handler.rs`](../crates/chairside-admin-api/src/handler.rs) in this order:

```mermaid
flowchart TD
  R["Request to /api/admin/*"] --> C{"Origin and Sec-Fetch-Site allowed?"}
  C -->|"no"| X1["403 origin_not_allowed"]
  C -->|"yes"| S{"Body <= 256 KiB?"}
  S -->|"no"| X2["413 payload_too_large"]
  S -->|"yes"| B{"Bearer JWT present and unexpired?"}
  B -->|"no"| X3["401"]
  B -->|"yes"| U{"GoTrue /auth/v1/user accepts token, email confirmed?"}
  U -->|"no"| X4["401 or 403"]
  U -->|"yes"| A{"Row in editor_allowlist, same user_id and email, active?"}
  A -->|"no or lookup error"| X5["403 not_allowlisted or 503"]
  A -->|"yes"| W{"Write action?"}
  W -->|"no"| OK1["read queue"]
  W -->|"yes"| M{"JWT aal = aal2 for this sub?"}
  M -->|"no"| X6["403 mfa_aal2_required"]
  M -->|"yes"| V["validate_draft or validate_correction_note"]
  V --> T["admin_transition_story(expected_updated_at)"]
```

Details that matter:

- **CSRF.** `evaluate_cors_and_csrf` in [`auth.rs`](../crates/chairside-admin-api/src/auth.rs) compares `Origin` against `ADMIN_ALLOWED_ORIGIN` (default `https://readchairside.com`) by exact string match. Any request with a non-matching `Origin` is blocked. A `Sec-Fetch-Site` value other than `same-origin` or `none` is blocked unless the `Origin` matched. `Access-Control-Allow-Origin` is echoed only for an exact match, with `Vary: Origin`.
- **Identity.** The JWT is never trusted on its own: the Worker asks GoTrue for the user behind the token, then requires a confirmed email.
- **Allowlist.** `verify_allowlist` in [`supabase.rs`](../crates/chairside-admin-api/src/supabase.rs) fails closed. A missing row, a mismatched `user_id` or email, an inactive flag, an HTTP error, or an unparseable response all deny access.
- **MFA.** `build_auth_status` treats the session as `aal2` only when the JWT's `sub` equals the verified user ID and its `aal` claim is `aal2`. Every mutating action requires it. `ADMIN_REQUIRE_MFA` exists for local testing and should stay unset in production.
- **Server-side validation.** The Worker re-runs `validate_draft` with `editor_grounding_notes` and the persisted baseline, and `validate_correction_note` for corrections, so a modified browser cannot publish text that the pipeline would reject.
- **Optimistic concurrency.** Writes carry `expected_updated_at`; the SQL function rejects stale writes.

## Route-scoped content security policy

[`site/_headers`](../site/_headers) sets global headers (`X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: strict-origin-when-cross-origin`, a `Permissions-Policy` that disables camera, geolocation, and microphone, and same-origin COOP and CORP) and two route-specific policies.

| Routes | Policy |
| --- | --- |
| `/`, `/index.html`, `/privacy`, `/editorial-standards` and their variants | `default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'; upgrade-insecure-requests` |
| `/admin`, `/admin/*` | `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src 'self' <exact Supabase origin>; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'; upgrade-insecure-requests`, plus `X-Robots-Tag: noindex, nofollow, noarchive`, `Cache-Control: no-store, max-age=0`, and `Referrer-Policy: no-referrer` |

The committed file carries `connect-src 'self' https://*.supabase.co` as the fallback. When `SUPABASE_URL` is set at build time, `chairside-site-gen` narrows it to the exact project origin, and [`deploy-cloudflare.yml`](../.github/workflows/deploy-cloudflare.yml) fails the deploy if the wildcard survives. The workbench script [`admin/app.js`](../admin/app.js) builds the DOM with `createElement` and `textContent` and contains zero `innerHTML` assignments, so story text from the database is never parsed as HTML.

`chairside-site-gen --verify` ([`verify.rs`](../crates/chairside-site-gen/src/verify.rs)) fails the build if a public page contains a `<script>` tag, if a referenced asset is missing or its hash differs, or if `_headers` drifts from the expected policies. The deploy workflow smoke-tests the live site for `script-src 'none'` on all three public routes and checks that an unauthenticated `/api/admin/stories` is refused with a 401 or 403 from the Worker, or with a 302 or 303 from Cloudflare Access to its `https://<team>.cloudflareaccess.com/cdn-cgi/access/login/` page. A 200 or any other redirect target fails the run.

## Secrets inventory

| Secret | Stored in | Used by | Never in |
| --- | --- | --- | --- |
| `SUPABASE_SERVICE_ROLE_KEY` | GitHub Actions secret; Cloudflare Worker runtime secret | Cron pipeline; admin Worker | `ios/`, xcconfig, Info.plist, Release iOS workflow, Deploy Cloudflare workflow |
| `SUPABASE_URL`, `SUPABASE_ANON_KEY` | GitHub Actions secrets; Worker runtime secrets | Pipeline, Worker, site build (`admin/config.js`), iOS build settings | n/a (public values, protected by RLS) |
| `GEMINI_API_KEY` or `LLM_API_KEY` | GitHub Actions secret | `vet` | Any client |
| `NCBI_API_KEY` (optional) | GitHub Actions secret | `ingest`, `check-retractions` | Any client |
| `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ACCOUNT_ID` | GitHub Actions secrets | Deploy Cloudflare | Any client |
| App Store Connect and signing secrets | GitHub Actions secrets | Release iOS (ephemeral keychain, removed in a cleanup step) | Repository |

`tools/verify_ios_resources.py` also scans `ios/` for JWT-shaped strings and literal Supabase project URLs, and `ios/Config/Secrets.xcconfig` is git-ignored for local builds.

## Residual risks

- **Supabase as the single data store.** A compromise of the Supabase project or the service-role key would expose editorial data and allow content changes. It would not expose reader data, because none is stored.
- **Network metadata.** Supabase and Cloudflare see the reader's IP address and request time for the single feed `GET`, as any HTTPS server would. The request contents are identical for every reader.
- **LLM provider retention.** On free tiers only public or public-domain text is sent. Setting `LLM_PAID_ZERO_RETENTION=true` should be paired with a contract that guarantees zero retention.
- **Editor workstation.** A signed-in editor browser with an `aal2` session can publish. GoTrue access tokens expire and the Worker rejects expired tokens; each publish is still limited by the validator and the edition cap.
