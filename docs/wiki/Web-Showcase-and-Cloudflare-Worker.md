# Web showcase and Cloudflare Worker

`readchairside.com` is one Cloudflare Worker named `readchairside`. Static assets from `dist_site/` serve the public pages and the `/admin/` workbench, and the Worker code runs first only for `/api/admin/*`. Full details: [`docs/ARCHITECTURE.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/ARCHITECTURE.md) and [`docs/PRIVACY_AND_SECURITY.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/PRIVACY_AND_SECURITY.md).

## Request routing

```mermaid
flowchart LR
    Browser["Browser"] --> Edge["Cloudflare edge: readchairside.com"]
    Edge -->|"/, /privacy, /editorial-standards"| Assets["Static Assets: dist_site/"]
    Edge -->|"/admin/ (HTML, app.js, config.js)"| Assets
    Edge -->|"/api/admin/* (run_worker_first)"| Worker["chairside-admin-api (wasm32)"]
    Worker -->|"GET /auth/v1/user"| GoTrue["Supabase GoTrue"]
    Worker -->|"PostgREST and admin_transition_story RPC"| PG["Supabase Postgres"]
```

## Public pages

[`chairside-site-gen`](https://github.com/radiofreelove/readchairside/tree/main/crates/chairside-site-gen) renders three public routes (`PUBLIC_ZERO_JS_ROUTES`): `/`, `/privacy`, and `/editorial-standards`. The home page is `index.html`; `/privacy` and `/editorial-standards` are each written as both `route/index.html` and `route.html`, and `--verify` checks that each pair is byte-identical.

- **Zero JavaScript.** No `<script>` tags, no inline `<style>`, no `style=` attributes, no `on*=` handlers. The verifier rejects any of them.
- **Offline assets only.** Fonts come from `assets/fonts/` and are served from `/fonts/` with a one-year immutable cache. CSS `url()` references to external hosts are rejected.
- **Cache busting.** Every local asset reference carries `?v=<digest>`; the verifier recomputes the SHA-256 digest of each file on disk and fails on a mismatch or a missing file.
- **Navigation integrity.** Every internal link must match a generated route.
- **Identity hygiene.** Every page must carry the canonical origin `https://readchairside.com` and the editorial contact; superseded domain variants, preview domains (`pages.dev`, `workers.dev`, `netlify.app`, `vercel.app`), and `localhost` addresses fail the build.

### Daylight palette

The website uses its own light "daylight gallery" palette in [`site/styles.css`](https://github.com/radiofreelove/readchairside/blob/main/site/styles.css), separate from the four in-app palettes. The canvas is `#faf7f2`, and the stylesheet documents its contrast ratios: ink `#1A211C` at 15.4:1 on the canvas, secondary ink `#4A4F4A` at 7.0:1 or more on every light surface, and control borders `#7A7368` at 3.9:1 or more. The stylesheet must still declare the Warm Dark (`#1A1715`) and Warm Paper (`#EFE8DC`) canvas tokens, each page carries the Warm Dark `theme-color`, and `#fff` or `#ffffff` literals are rejected. See [iOS Accessibility and UniFFI](iOS-Accessibility-and-UniFFI) for the in-app palettes.

### Static files

| File | Purpose |
| --- | --- |
| `site/_headers` | Security headers and route-scoped CSP (rendered into `dist_site/_headers` with the exact Supabase origin) |
| `site/_redirects` | `/admin /admin/ 301` |
| `site/robots.txt` | Disallows `/admin/` and `/admin` |
| `site/favicon.png`, `site/icons/Icon-192.png`, `Icon-512.png`, `Icon-maskable-192.png`, `Icon-maskable-512.png` | Opaque icons |

## Headers and content security policy

Every route gets `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: strict-origin-when-cross-origin`, a `Permissions-Policy` that disables camera, geolocation, and microphone, and same-origin COOP and CORP.

| Routes | Policy |
| --- | --- |
| `/`, `/index.html`, `/privacy` and variants, `/editorial-standards` and variants | `default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'; upgrade-insecure-requests` |
| `/admin`, `/admin/*` | `script-src 'self'`, `connect-src 'self'` plus the exact Supabase origin, `form-action 'self'`, and the same `'none'` defaults; plus `X-Robots-Tag: noindex, nofollow, noarchive`, `Cache-Control: no-store, max-age=0`, and `Referrer-Policy: no-referrer` |

The checked-in `site/_headers` uses `https://*.supabase.co` as a fallback. The generator narrows it to the configured `SUPABASE_URL` origin, and the Deploy Cloudflare workflow fails if the deployed bundle still contains the wildcard.

## The Editor (`/admin/`)

The Clinical Review Workbench is a static page with two external scripts: `/admin/config.js` (generated, holds the public Supabase URL and anon key) and `/admin/app.js`. The verifier requires both, rejects inline script bodies, and rejects any HTML sink (`innerHTML`, `outerHTML`, `insertAdjacentHTML`, `setHTMLUnsafe`, `document.write`) in the JavaScript. The workbench signs in with Supabase Email OTP and TOTP and calls the same-origin `/api/admin/stories`.

Tabs: Pending Review, Quarantined (Auto), Retraction Flagged, Published, and Sources Health. Adding `?demo=1` loads sample data without contacting Supabase.

## Admin API Worker

[`chairside-admin-api`](https://github.com/radiofreelove/readchairside/tree/main/crates/chairside-admin-api) is built with `workers-rs` 0.9.0 for `wasm32-unknown-unknown`. It holds no state between requests. Each request to `/api/admin/stories` passes these checks in order, and the first failure ends the request:

1. Origin allowlist (`ADMIN_ALLOWED_ORIGIN`, default `https://readchairside.com`); a foreign `Origin` gets `403 origin_not_allowed`.
2. The path must be `/api/admin/stories` (otherwise 404), and the method must be `GET`, `POST`, or `PATCH` (`OPTIONS` answers the preflight before any check).
3. Body no larger than 256 KiB (`413 payload_too_large`).
4. A Bearer JWT is present (`401 missing_bearer_token`) and not expired (`401 token_expired`).
5. GoTrue `GET /auth/v1/user` confirms the user, and the email is confirmed.
6. The user is an active row in `public.editor_allowlist` (fails closed).
7. For writes, the session is TOTP `aal2` (`403 mfa_aal2_required`). This holds even before a factor is enrolled, unless `ADMIN_REQUIRE_MFA` is set to `false`.

Write actions re-run `chairside-validator` (`validate_draft` with `editor_grounding_notes`, and `validate_correction_note`) and then call `public.admin_transition_story` with `expected_updated_at`, so a stale edit is rejected. The database function enforces the edition cap of six clear published stories per `edition_date` and the two-slot supportive-care reserve. The action list is in [Operations and Cutover Runbook](Operations-and-Cutover-Runbook#daily-editorial-review).

## Wrangler configuration

From [`wrangler.jsonc`](https://github.com/radiofreelove/readchairside/blob/main/wrangler.jsonc):

| Setting | Value |
| --- | --- |
| `name` | `readchairside` |
| `compatibility_date` | `2026-12-01` |
| `workers_dev`, `preview_urls` | `false`, `false` |
| `routes` | `readchairside.com` with `custom_domain: true` |
| `build.command` | `chairside-site-gen --out-dir dist_site --verify`, then `worker-build --release` |
| `assets.directory` | `./dist_site`, binding `ASSETS` |
| `assets.html_handling` | `auto-trailing-slash` |
| `assets.not_found_handling` | `none` |
| `assets.run_worker_first` | `["/api/admin/*"]` |
| `observability` | Logs at sampling rate 1, traces at 0.05 |

## Deployment

[Deploy Cloudflare](https://github.com/radiofreelove/readchairside/blob/main/.github/workflows/deploy-cloudflare.yml) is manual and defaults to `dry_run = true`. It runs the Rust gates, checks the credentials, builds and verifies `dist_site`, confirms that `admin/config.js` carries the real Supabase URL and that the `/admin/` `connect-src` names the exact origin, then runs `wrangler deploy` (or `deploy --dry-run`). A real deploy ends with smoke tests: `/`, `/privacy`, and `/editorial-standards` must return 200 with `script-src 'none'` in the CSP, and an unauthenticated `GET /api/admin/stories` must be refused with 401 or 403 from the Worker, or with a 302 or 303 from Cloudflare Access to `https://<team>.cloudflareaccess.com/cdn-cgi/access/login/`. A 200 or any other redirect target fails the run.

The service-role key never passes through GitHub Actions for this workflow; it is a Worker runtime secret only.
