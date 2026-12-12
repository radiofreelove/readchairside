# Privacy and security model

The server never learns anything about an individual reader, and only allowlisted editors with two-factor authentication can change what readers see. Full threat model: [`docs/PRIVACY_AND_SECURITY.md`](https://github.com/radiofreelove/readchairside/blob/main/docs/PRIVACY_AND_SECURITY.md).

## What the app sends

One request, identical for every reader:

```text
GET <SUPABASE_URL>/rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360
apikey: <anon key>
Authorization: Bearer <anon key>
```

The `Authorization` line is sent only for a legacy `eyJ...` JWT anon key. With an opaque `sb_publishable_...` key the request carries `apikey` alone, because hosted PostgREST rejects that key as a Bearer token.

- The path and query are a compile-time constant in `chairside-core`. The function that builds the request takes only the base URL and anon key, so there is no parameter through which a filter, saved ID, or device identifier could be added.
- The `URLSession` is ephemeral, accepts no cookies, has no URL cache and no credential storage, and rejects any non-HTTPS URL.
- There is no analytics SDK, crash reporter, advertising ID, push service, or WebSocket client.

## What stays on the device

| Key or file | Contents |
| --- | --- |
| `chairside_comfort_preferences_v1` | Palette, text scale, thumb side, topic filter |
| `chairside_nodded_ids_v1` | Quiet Nod acknowledgments |
| `chairside_saved_ids_v1` | Saved stories |
| `chairside_saved_snapshots_v1` | Offline copies of saved stories and their clinic questions |
| `chairside_visit_note_v1` | Visit note |
| `chairside_cached_edition_v2.json` | Last edition, in Caches, excluded from iCloud Backup |

`public.send_quiet_nod` exists from the previous app, but `EXECUTE` is revoked from `public`, `anon`, and `authenticated`, so nods are local only.

## App Store privacy

- `PrivacyInfo.xcprivacy`: `NSPrivacyTracking = false`, no tracking domains, no collected data types, and only `NSPrivacyAccessedAPICategoryUserDefaults` with reason `CA92.1`. The label is **Data Not Collected**.
- `chairside-core` has no `std::time`, `std::fs`, `std::net`, or async code; time-dependent functions take `now` from Swift. This keeps Required Reason API symbols (`ITMS-91053`) out of the Rust library.
- Release builds require an `https://` Supabase URL and a non-empty anon key and never show `sample_edition.json`; CI fails if that file or the DEBUG launch switch appears in a Release bundle.

## Database privileges

| Object | Public access | Writes |
| --- | --- | --- |
| `public.published_stories` view (`security_invoker = true`) | `SELECT`, 23 columns | none |
| `public.stories` | Column-level `SELECT` on the same 23 columns; RLS limits rows to `published` and `clear` | `service_role` via `admin_transition_story` |
| `raw_candidates`, `curation_audit_logs`, `sources` | none | `service_role` |
| `editor_allowlist` | an editor can read only their own row | `service_role` |
| `admin_transition_story`, `purge_expired_raw_candidate_texts`, `requeue_vet_failed_candidates`, `expire_stale_pending_candidates` | `EXECUTE` revoked | `service_role` only |

Audit columns (`raw_candidate_id`, `reviewed_by`, `reviewed_at`, `archived_at`, `retraction_checked_at`, `editor_grounding_notes`) are not granted to `anon` at all.

## Editor writes

```mermaid
flowchart TD
  R["/api/admin/* request"] --> O{"Origin exact match, Sec-Fetch-Site same-origin or none?"}
  O -->|"no"| X1["403 origin_not_allowed"]
  O -->|"yes"| J{"Bearer JWT, unexpired, accepted by GoTrue, email confirmed?"}
  J -->|"no"| X2["401 or 403"]
  J -->|"yes"| L{"Active editor_allowlist row, same user and email?"}
  L -->|"no or error"| X3["403 or 503, fail closed"]
  L -->|"yes"| M{"Write and JWT aal = aal2?"}
  M -->|"write without aal2"| X4["403 mfa_aal2_required"]
  M -->|"ok"| V["validate_draft again on the server"]
  V --> T["admin_transition_story with expected_updated_at"]
```

- Request bodies over 256 KiB are refused.
- `admin_transition_story` locks per edition date, refuses a seventh clear story (`EDITION_CAP_REACHED`), reserves up to two supportive-care slots, and rejects stale `expected_updated_at` values.

## Content security policy

| Routes | Key directives |
| --- | --- |
| `/`, `/privacy`, `/editorial-standards` | `default-src 'none'; script-src 'none'; form-action 'none'; frame-ancestors 'none'` |
| `/admin`, `/admin/*` | `script-src 'self'; connect-src 'self' <exact Supabase origin>`, `noindex`, `no-store`, `Referrer-Policy: no-referrer` |

The workbench script builds its DOM with `createElement` and `textContent` and has no `innerHTML`. The deploy fails if the `/admin/` `connect-src` still contains the `*.supabase.co` wildcard.

## Secrets

The service-role key exists only as a GitHub Actions secret for the pipeline and as a Cloudflare Worker runtime secret. It never appears in the iOS project, the Release iOS workflow, or the Deploy Cloudflare workflow. The anon key and URL are public by design and protected by RLS.
