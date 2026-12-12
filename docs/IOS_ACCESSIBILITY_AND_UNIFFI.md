# iOS accessibility and UniFFI

Chairside is read by people sitting in infusion chairs: often one-handed, often with an IV line in the other arm, sometimes with chemotherapy-related neuropathy, fatigue, or blurred vision, and often in a bright clinic or a dim room at night. This guide explains how the native SwiftUI app and the Rust core are built for that setting, and how CI proves it without a local Mac.

Related guides: [Architecture](ARCHITECTURE.md), [Privacy and security](PRIVACY_AND_SECURITY.md), [Operations and workflows](OPERATIONS_AND_WORKFLOWS.md).

## Contents

- [App structure](#app-structure)
- [The synchronous UniFFI bridge](#the-synchronous-uniffi-bridge)
- [Building and linking the Rust core](#building-and-linking-the-rust-core)
- [Local state and upgrade migration](#local-state-and-upgrade-migration)
- [Typography](#typography)
- [Warm palettes and contrast](#warm-palettes-and-contrast)
- [Infusion-chair ergonomics](#infusion-chair-ergonomics)
- [VoiceOver and assistive features](#voiceover-and-assistive-features)
- [Offline behavior and saved stories](#offline-behavior-and-saved-stories)
- [Verification in CI](#verification-in-ci)
- [Website showcase versus in-app palettes](#website-showcase-versus-in-app-palettes)

## App structure

The Xcode project is generated from [`ios/project.yml`](../ios/project.yml) by XcodeGen and is never committed.

| Setting | Value |
| --- | --- |
| Bundle identifier | `com.readchairside.app` |
| Home-screen name | `Chairside` (no medical or oncology words) |
| Deployment target | iOS and iPadOS 17.0 (`TARGETED_DEVICE_FAMILY = "1,2"`) |
| Swift | `SWIFT_VERSION = 6.0`, `SWIFT_STRICT_CONCURRENCY = complete` |
| Rust core | Local Swift package [`ChairsideCoreKit`](../ios/Packages/ChairsideCoreKit) wrapping `ChairsideCore.xcframework` |

Source layout under [`ios/ChairsideApp`](../ios/ChairsideApp):

| Folder | Contents |
| --- | --- |
| `App/` | `ChairsideApp.swift` entry point, `AppConfiguration.swift` (Release fail-fast and DEBUG launch switches) |
| `Core/` | `EditionClient` (single fetch), `EditionCacheStore` (v2 cache file), `LocalStatePersistence` (`UserDefaults`), `ReaderStore` (state), `SpeechService` |
| `Design/` | `Theme.swift`: palettes from Rust, bundled fonts, comfort scaling, button styles |
| `Views/` | `FeedScreen`, `QuietPresenceHeader`, `StoryCardView`, `ActionPills`, `BottomThumbBar`, `GlossaryViews`, `ClinicVisitPrepView`, `InlineClinicQuestionEditor`, `FeedStatusViews`, `SettingsSheets` |
| `Resources/` | Asset catalog with opaque RGB app icons; `project.yml` adds the fonts and `OFL.txt` directly from `../assets/fonts/` |

## The synchronous UniFFI bridge

`chairside-core` exports 52 functions and 24 records and enums through UniFFI 0.33 (`uniffi::setup_scaffolding!()` with `#[uniffi::export]` and `#[derive(uniffi::Record)]`, `uniffi::Enum`, `uniffi::Error`). The module breakdown:

| Module | Exports | Responsibilities |
| --- | --- | --- |
| [`feed_engine.rs`](../crates/chairside-core/src/feed_engine.rs) | 20 | Feed request spec, PostgREST and cache JSON parsing, session batching, saved-story reconciliation, reader copy, speech script, mailto builder, external URL allowlist |
| [`persistence.rs`](../crates/chairside-core/src/persistence.rs) | 13 | `UserDefaults` key spec, encode and decode of every `v1` blob, legacy migration, `hydrate_local_reader_state` |
| [`design_tokens.rs`](../crates/chairside-core/src/design_tokens.rs) | 10 | Palettes, layout tokens, text scaling, WCAG luminance and contrast, warmth ceiling |
| [`visit_prep.rs`](../crates/chairside-core/src/visit_prep.rs) | 5 | 280-grapheme clinic question clamp, starter questions, visit prep export text |
| [`glossary.rs`](../crates/chairside-core/src/glossary.rs) | 4 | Offline clinical glossary (30 terms) and span annotation |

### Why synchronous and immutable

Every export is a plain function over values: no `async fn`, no callback interfaces, no `uniffi::Object` handles, and no shared mutable state. UniFFI renders records and enums as Swift structs and enums, which are `Sendable` when their fields are. That gives three properties under Swift 6 strict concurrency:

1. Rust results can be passed freely between the main actor and background tasks with no `@unchecked Sendable` escape hatches.
2. There is no Rust async runtime inside the app, and no question of which thread a Rust future resumes on.
3. The Rust side cannot perform I/O. Swift owns the one network request (`URLSession`), the `UserDefaults` reads and writes, and the cache file; Rust only computes.

CI enforces this on every push: the Linux job builds the bindings with `./tools/build_ios_xcframework.sh --bindings-only`, requires `extension CompanionPalette: Sendable {}` in the generated `ChairsideCore.swift`, and fails if `uniffiRustCallAsync` appears ([`ci.yml`](../.github/workflows/ci.yml)). [`uniffi_swift_bindings_test.rs`](../crates/chairside-core/tests/uniffi_swift_bindings_test.rs) runs the same generation from `cargo test` and asserts the `ChairsideCoreFFI` module map and header plus `Sendable` conformances for `CompanionPalette`, `ReaderStory`, `FeedSessionView`, `GlossaryTextSpan`, and `SavedStoryEntry`.

The `uniffi-bindgen` binary is built from the workspace itself ([`src/bin/uniffi-bindgen.rs`](../crates/chairside-core/src/bin/uniffi-bindgen.rs)), so binding generation always uses the exact `uniffi` version in `Cargo.lock`.

### No clock, filesystem, or network in Rust

The crate source has no `std::time`, `std::fs`, `std::net`, or async code. [`utc_date.rs`](../crates/chairside-core/src/utc_date.rs) parses ISO-8601 timestamps with pure arithmetic, and time-dependent functions take `now` as a string argument from Swift. See [Privacy and security](PRIVACY_AND_SECURITY.md#no-clock-or-filesystem-calls-in-the-rust-core) for why this matters to the privacy manifest.

## Building and linking the Rust core

[`tools/build_ios_xcframework.sh`](../tools/build_ios_xcframework.sh) builds `libchairside_core.a` in release mode for `aarch64-apple-ios` and `aarch64-apple-ios-sim`, generates Swift bindings with the workspace `uniffi-bindgen`, and assembles `ChairsideCore.xcframework` inside `ios/Packages/ChairsideCoreKit`. On Linux, `--bindings-only` builds the host static library and the bindings for inspection.

The test bundle loads into the app process (`TEST_HOST` plus `BUNDLE_LOADER`). If the static library were linked into both, every `uniffi_chairside_core_*` symbol would exist twice at runtime. The `ios-verify` job checks for this after the tests run:

1. It fails if the build or test log contains `is implemented in both` or `duplicate symbol`.
2. It runs `nm -gU` on every built executable and dylib, keeps those that export `_uniffi_chairside_core_` symbols, and collects their Mach-O UUIDs with `xcrun dwarfdump --uuid`.
3. It fails if more than one distinct image defines the symbols, and warns if none does.

## Local state and upgrade migration

### Frame-1 hydration

`ReaderStore.init` in [`ReaderStore.swift`](../ios/ChairsideApp/Core/ReaderStore.swift) calls `LocalStatePersistence.hydrateAndMigrate()` synchronously before the first frame renders. The palette, text scale, thumb side, topic filter, nods, saved stories, and visit note are in memory when the first view is built, so there is no flash of the default theme and no layout jump when preferences load.

### Lossless migration from the Flutter app

The Flutter app stored state through `shared_preferences`, which on iOS writes to `NSUserDefaults` with a `flutter.` prefix. [`LocalStatePersistence.swift`](../ios/ChairsideApp/Core/LocalStatePersistence.swift) reads the canonical key first and falls back to the legacy key:

| Canonical key | Legacy key | Accepted formats |
| --- | --- | --- |
| `chairside_comfort_preferences_v1` | `flutter.chairside_comfort_preferences_v1` | JSON `{paperMode, textScale, thumbAlignment, cancerTag}` or legacy pipe-delimited string; `GI` maps to `Colorectal & GI`, `Blood` to `Blood & Marrow` |
| `chairside_nodded_ids_v1` | `flutter.chairside_nodded_ids_v1` | `shared_preferences` string list (`NSArray`) or JSON string array |
| `chairside_saved_ids_v1` | `flutter.chairside_saved_ids_v1` | same as above |
| `chairside_saved_snapshots_v1` | `flutter.chairside_saved_snapshots_v1` | JSON object keyed by story ID |
| `chairside_visit_note_v1` | `flutter.chairside_visit_note_v1` | plain string |

When any legacy key exists, the merged state is written back under the canonical keys and only then are the legacy keys removed, so an item the reader removed is never brought back by a later fallback read. The legacy `chairside_cached_edition_v1` blob is purged from `UserDefaults`; the offline edition now lives in `chairside_cached_edition_v2.json` in the Caches directory, written through a temporary file and replace, with `isExcludedFromBackup = true` ([`EditionCacheStore.swift`](../ios/ChairsideApp/Core/EditionCacheStore.swift)).

[`ReaderPersistenceTests.swift`](../ios/ChairsideAppTests/ReaderPersistenceTests.swift) writes Flutter-format blobs into a fresh `UserDefaults` suite and asserts no data loss, canonical key migration, legacy pipe decoding, the 280-grapheme clamp, and the v2 cache file's backup exclusion.

## Typography

Three variable fonts ship in the app bundle and are registered through `UIAppFonts` in [`Info.plist`](../ios/ChairsideApp/Info.plist). Nothing is fetched at runtime.

| Family | File | Use |
| --- | --- | --- |
| Source Serif 4 | `assets/fonts/SourceSerif4.ttf` | Headlines and masthead |
| Atkinson Hyperlegible Next | `assets/fonts/AtkinsonHyperlegibleNext.ttf` | Body prose and UI labels |
| Atkinson Hyperlegible Mono | `assets/fonts/AtkinsonHyperlegibleMono.ttf` | Dates, evidence badges, metrics |

All three are licensed under the SIL Open Font License 1.1 ([`OFL.txt`](../assets/fonts/OFL.txt)).

[`Theme.swift`](../ios/ChairsideApp/Design/Theme.swift) loads each face by its default-instance PostScript name and sets the weight through the CoreText `wght` variation axis (`kCTFontVariationAttribute`, tag `0x77676874`), so weights do not depend on how CoreText names the instances. If a face fails to load, the matching system design is used.

Sizing composes two inputs:

1. System Dynamic Type, measured with `UIFontMetrics(forTextStyle:)` against the 17 pt body baseline (AX5 is roughly 3.1x).
2. The in-app comfort multiplier, one of `ALLOWED_TEXT_SCALES = [1.0, 1.2, 1.4]`.

`clamp_effective_text_scale` and `scale_font_size_pt` in Rust clamp the product to `[MIN_EFFECTIVE_TEXT_SCALE, MAX_EFFECTIVE_TEXT_SCALE] = [0.85, 3.1]`.

## Warm palettes and contrast

The four palettes are defined once in [`chairside-types/src/design.rs`](../crates/chairside-types/src/design.rs) and passed to Swift as `CompanionPalette` records. `resolve_companion_palette(paper_mode, high_contrast)` picks one. Each palette has 10 tokens.

| Token | Warm Dark | Warm Paper | Warm Dark HC | Warm Paper HC |
| --- | --- | --- | --- | --- |
| canvas | `#1A1715` | `#EFE8DC` | `#1A1715` | `#EFE8DC` |
| card | `#24201D` | `#F8F3EB` | `#24201D` | `#F8F3EB` |
| well | `#2E2925` | `#E6DEC9` | `#2E2925` | `#E6DEC9` |
| border | `#3A332E` | `#D5CBB8` | `#7D7369` | `#82776B` |
| controlBorder | `#857B71` | `#786E62` | `#A69C91` | `#595046` |
| primaryText | `#EDE6DC` | `#231F1C` | `#F7F2EA` | `#171412` |
| secondaryText | `#B8AFA3` | `#574E46` | `#D4CBC0` | `#403932` |
| sage | `#8FB996` | `#2D5A3C` | `#A6D4AD` | `#1C472A` |
| amber | `#DFA86A` | `#8A4F17` | `#F0BD7E` | `#66370A` |
| presence | `#A3BFA8` | `#3E6B4E` | `#B5D4BA` | `#244C32` |

Warm Dark is the default.

### Contrast math

`wcag_relative_luminance` linearizes each sRGB channel (`c / 12.92` when `c <= 0.03928`, otherwise `((c + 0.055) / 1.055)^2.4`) and returns `0.2126 R + 0.7152 G + 0.0722 B`. `wcag_contrast_ratio` returns `(L_light + 0.05) / (L_dark + 0.05)`. The computed ratios for the locked floors:

| Palette | primaryText on canvas / card / well (floor 7.0) | secondaryText on canvas (floor 6.5) | controlBorder on canvas / card / well (floor 3.0) |
| --- | --- | --- | --- |
| Warm Dark | 14.40 / 13.05 / 11.61 | 8.24 | 4.31 / 3.90 / 3.47 |
| Warm Paper | 13.43 / 14.80 / 12.19 | 6.68 | 4.10 / 4.52 / 3.72 |
| Warm Dark HC | 16.01 / 14.50 / 12.91 | 11.13 | 6.61 / 5.99 / 5.33 |
| Warm Paper HC | 15.06 / 16.60 / 13.67 | 9.33 | 6.48 / 7.15 / 5.88 |

The control border floor is WCAG 2.2 SC 1.4.11 (Non-text Contrast). The tightest margins are Warm Paper secondary text on canvas (6.68) and Warm Dark control borders on the well surface (3.47); any palette edit should be checked against those first.

### No pure white, no hospital blue

- `RgbColor::is_pure_white` rejects `#FFFFFF`; no palette uses it.
- `satisfies_warmth_invariant` (exported as `color_satisfies_warmth_ceiling`) requires every token to satisfy `b <= max(r, g) + 0.08` on normalized channels (`WARM_BLUE_CEILING_DELTA = 0.08`). Blue can never dominate red or green by more than 8 percent of full scale, which keeps clinical blue-white tones out of the app.

All of these properties are asserted in Rust tests in [`core_domain_tests.rs`](../crates/chairside-core/tests/core_domain_tests.rs) and the `chairside-types` unit tests.

## Infusion-chair ergonomics

Layout constants are exported in `DesignLayoutTokens` so Swift and Rust tests share them.

| Constant | Value | Purpose |
| --- | --- | --- |
| `HEADER_SAFE_TOP_FRACTION` | 0.25 | Top quarter of the screen holds no controls |
| `MIN_PILL_HEIGHT_PT` / `MIN_PILL_WIDTH_PT` | 52 / 56 | Quiet Nod, Save for my oncologist, Listen, and sheet links |
| `MIN_BOTTOM_THUMB_HEIGHT_PT` | 56 | Every bottom thumb bar target is at least 56 x 56 pt |
| `BOTTOM_THUMB_BAR_HEIGHT_PT` | 72 | Resting thumb bar height in portrait |
| `EXTRA_BOTTOM_SAFE_BUFFER_PT` | 8 | Clearance above the Home Indicator |
| `VERTICAL_PILL_STACK_SCALE_THRESHOLD` | 1.5 | Above 1.5x, pill rows stack vertically |
| `THUMB_BAR_WRAP_SCALE_THRESHOLD` | 1.35 | At 1.35x and above, the thumb bar wraps |
| `MAX_FEED_CONTENT_WIDTH_PT` | 680 | Readable measure on iPad |
| `FOCUS_RING_WIDTH_PT` | 2.5 | Amber focus ring for keyboard and Switch Control |

- **`QuietPresenceHeader`** ([source](../ios/ChairsideApp/Views/QuietPresenceHeader.swift)) shows the wordmark, the line "Curated for quiet company in the chair", and a short educational disclaimer. It reserves the top 25 percent of the viewport and contains no interactive controls, because that zone is the hardest to reach one-handed.
- **Action pills** ([`ActionPills.swift`](../ios/ChairsideApp/Views/ActionPills.swift)) use `ViewThatFits` to switch from a horizontal row to a vertical stack when the effective scale exceeds 1.5x or the width is too narrow, so labels never truncate.
- **`BottomThumbBar`** ([source](../ios/ChairsideApp/Views/BottomThumbBar.swift)) holds the filter, comfort, and visit-prep controls at the bottom edge. Left-hand mode mirrors the order. At large text sizes it wraps into a two-column `LazyVGrid`, and the bar supports the Large Content Viewer (`accessibilityShowsLargeContentViewer`), so a long press shows an enlarged label when the bar itself cannot grow.
- **Finite session.** `filter_feed_session` returns at most `SESSION_CAP = 6` stories and the feed ends on an end card: "You're all caught up for today. Rest easy." There is no infinite scroll.

## VoiceOver and assistive features

- **Semantics.** Headers carry `.isHeader`; Quiet Nod, Save, and Listen expose `.isSelected` when active; card actions stay as separate elements so VoiceOver users can reach each one.
- **Offline glossary in the Links rotor.** [`GlossaryViews.swift`](../ios/ChairsideApp/Views/GlossaryViews.swift) underlines every clinical term found by `annotate_clinical_terms` and renders it as a real link with the `chairside-glossary://` scheme. VoiceOver lists the terms in the Links rotor, and activating one opens a native definition sheet from the embedded 30-term glossary ([`clinical_terms.json`](../assets/clinical/clinical_terms.json)). No lookup leaves the device.
- **Listen.** [`SpeechService.swift`](../ios/ChairsideApp/Core/SpeechService.swift) reads the story script from `build_story_speech_script` with `AVSpeechSynthesizer` at a calm rate of `0.46`, using an `AVAudioSession` in `.playback` mode `.spokenAudio` with `.duckOthers`, so music lowers rather than stops. A second tap, a card change, or backgrounding stops speech.
- **Clinic questions.** Each saved story can carry one question, clamped by `clamp_clinic_question` to `MAX_CLINIC_QUESTION_GRAPHEMES = 280` grapheme clusters (using `unicode-segmentation`, so emoji and combining marks count as one character each).
- **Reduce Motion.** Feed and button animations are set to `nil` when `accessibilityReduceMotion` is on.

## Offline behavior and saved stories

- A successful fetch overwrites the v2 cache only when `should_overwrite_edition_cache` allows it.
- With no network, the app shows the cached edition with the banner "Offline - showing your last saved edition" and a Retry button. A cache older than 7 days (`STALE_CACHE_THRESHOLD_SECONDS`) shows a stale notice.
- `reconcile_saved_stories(live_stories, live_network_fetch_succeeded, ...)` marks a saved story inactive only after a successful live fetch no longer contains it. The saved snapshot and the reader's question are kept, and the card shows: "Verify status with your care team: this summary is no longer active in the live Chairside feed". When the app is offline, saved stories are never marked inactive, so a lost connection cannot look like a retraction.

## Verification in CI

The `ios-verify` job in [`ci.yml`](../.github/workflows/ci.yml) runs on a `macos-15` GitHub-hosted runner with the newest stable Xcode:

1. Builds `ChairsideCore.xcframework` and the Swift bindings.
2. Generates `Chairside.xcodeproj` with XcodeGen.
3. Boots the most compact iPhone simulator available, chosen by [`pick_ios_simulator.py`](../tools/pick_ios_simulator.py) (iPhone SE 3rd generation first, then other compact models).
4. Runs 13 XCTest and 3 XCUITest cases. [`AccessibilityReflowUITests.swift`](../ios/ChairsideAppUITests/AccessibilityReflowUITests.swift) launches with AX5 Dynamic Type (`UICTContentSizeCategoryAccessibilityXXXL`) plus the 1.4x comfort scale, the 3.1x effective cap, and checks that cards, pills, the thumb bar, and visit prep remain reachable; that a saved story and a clamped 280-grapheme question persist across relaunch; and that action and thumb-bar accessibility labels are distinct.
5. Verifies single-image linkage of the Rust core.
6. Builds an unsigned Release app and checks the bundle: no `sample_edition.json`, fonts, `OFL.txt`, `PrivacyInfo.xcprivacy`, `Assets.car`, bundle ID `com.readchairside.app`, display name `Chairside`, minimum OS 17.0, iPad device family, `NSPrivacyTracking = false`, and no DEBUG launch switch strings in the binary.

The 320 x 568 pt layout budget is a design target. iOS 17 and later simulators no longer offer a 4-inch device, so CI tests on the most compact device the runner provides (a 4.7-inch iPhone SE when available). The Rust layout constants and the `ViewThatFits` and wrap thresholds are what keep the 320 pt width safe.

The Linux job runs [`verify_ios_resources.py`](../tools/verify_ios_resources.py) on every push: privacy manifest values, Info.plist keys, opaque RGB app icons (PNG `color_type = 2`, no `tRNS` chunk), the project spec, and the secret scan.

## Website showcase versus in-app palettes

`readchairside.com` is a marketing and transparency site, not the reader. Its stylesheet ([`site/styles.css`](../site/styles.css)) uses a separate daylight botanical-editorial palette built on a `#FAF7F2` canvas with pine, terracotta, and fig accents, and documents its own contrast ratios inline (for example ink `#1A211C` at 15.4:1 on the canvas). That palette is intentionally different: the site is read on a desk or phone in daylight, while the app's four warm palettes are tuned for long reading in a clinic chair. The app palettes are never loaded by the site, and the site palette never appears in the app.
