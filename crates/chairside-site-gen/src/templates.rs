//! Compile-time HTML-escaped `maud` templates for Chairside's zero-JavaScript public routes
//! (`/`, `/privacy`, `/editorial-standards`) and the `/admin/` Clinical Review Workbench shell.
//!
//! The `/` showcase mirrors the native SwiftUI app (`ios/ChairsideApp/Views/`) with real copy from
//! `chairside-core` and a real story from `assets/fixtures/sample_edition.json`. Every interactive
//! element on public routes is plain HTML (`<details>`, radio inputs, and checkboxes) styled with
//! CSS `:has(...)` selectors, so the pages stay valid under `script-src 'none'`.

use chairside_types::{
    CANONICAL_EDITORIAL_EMAIL, CANONICAL_IOS_BUNDLE_ID, CANONICAL_PUBLIC_ORIGIN, PaletteTokens,
};
use maud::{DOCTYPE, Markup, html};

/// Public open-source repository linked from the public site footer and verification strip.
pub const PUBLIC_SOURCE_REPOSITORY_URL: &str = "https://github.com/radiofreelove/readchairside";

/// Verbatim Medical Disclaimer shown on every public route.
pub const MEDICAL_DISCLAIMER_TEXT: &str = "Chairside is not a medical device and does not diagnose, treat, cure, or prevent any medical condition. Chairside shares plain-language summaries of published cancer research for informational reading only. Always discuss treatments, clinical trials, and side effects with your oncologist or care team before making any care decisions.";

// Masthead and end-of-edition copy, kept identical to `chairside-core` (`feed_engine.rs`).
const APP_QUIET_COMPANY_LINE: &str = "Curated for quiet company in the chair";
const APP_HEADER_DISCLAIMER_LINE: &str =
    "Curated oncology research summaries \u{00B7} Educational only, not medical advice";
const APP_CAUGHT_UP_MESSAGE: &str = "You're all caught up for today. Rest easy.";
const APP_END_OF_FEED_DISCLAIMER: &str = "For informational reading only, not medical advice. Always discuss treatment options with your oncologist or care team.";
const APP_VISIT_PREP_INTRO: &str = "Saved summaries and your private questions stay locally on this device so you can review or print them before an appointment.";

// Sample story: the supportive-care entry in `assets/fixtures/sample_edition.json`.
const SAMPLE_BADGE: &str = "Phase III Trial \u{00B7} Supportive Care";
const SAMPLE_HEADLINE: &str =
    "Low-dose 5 mg olanzapine reduced delayed nausea after cisplatin chemotherapy";
const SAMPLE_WHY_IT_MATTERS: &str = "In a randomized Phase III trial of 710 enrolled patients, adding a low 5 mg evening dose of olanzapine to standard three-drug anti-nausea medicine prevented vomiting and reduced the need for extra nausea medicine during days 2 through 5 after cisplatin chemotherapy. Delayed-phase antiemetic complete response was 79% compared with 66% with placebo.";
const SAMPLE_SOURCE_LINE: &str = "Source: The Lancet Oncology (PubMed) \u{00B7} Dec 11, 2019";
const SAMPLE_PRIMARY_SOURCE_URL: &str = "https://pubmed.ncbi.nlm.nih.gov/31838011/";
const SAMPLE_PRIMARY_SOURCE_LABEL: &str = "Read the study record summary";
const SAMPLE_QUESTION: &str =
    "Does this apply to my cancer type and stage? Is a related clinical trial open at our center?";

/// Plain-English glossary terms `chairside-core` matches for the sample story, in app order.
const SAMPLE_GLOSSARY: [(&str, &str); 8] = [
    (
        "Antiemetic",
        "A medication given before, during, or after cancer treatment to prevent or relieve nausea and vomiting. Modern antiemetic schedules combine medicines targeting different nausea pathways over several days.",
    ),
    (
        "Complete response (CR)",
        "The disappearance of all detectable signs of cancer or symptoms being measured by the study after treatment. In supportive-care nausea trials, complete response means no vomiting and no need for extra rescue anti-nausea medication.",
    ),
    (
        "Grade 3-4 adverse event",
        "Side effects rated on a standard 1-to-5 severity scale where Grade 3 means severe or medically significant and Grade 4 means potentially life-threatening or disabling. Tracking these events helps patients and clinicians weigh benefits against serious treatment risks.",
    ),
    (
        "Randomized controlled trial (RCT)",
        "A study where participants are assigned by chance, like flipping a coin, to receive either the tested treatment or a comparison standard treatment or placebo. Random assignment helps ensure the two groups start out balanced so differences reflect the treatment itself.",
    ),
    (
        "Phase III trial",
        "A large clinical study that compares a new treatment or combination directly against the current standard treatment across hundreds or thousands of patients. Phase III results typically provide the main evidence regulators review for full drug approval.",
    ),
    (
        "Placebo",
        "An inactive pill or infusion made to look identical to the study drug so comparison groups can be evaluated fairly. In cancer trials, placebos are typically added alongside standard care rather than leaving patients untreated.",
    ),
    (
        "Double-blind",
        "A study design in which neither the patients nor the doctors evaluating them know who is receiving the active medicine versus a comparison placebo. This keeps expectations from unintentionally influencing how side effects or scan results are reported.",
    ),
    (
        "P-value",
        "A measure of how likely the observed difference between study groups would occur by chance alone if the treatment actually had no effect. Researchers commonly consider a p-value below 0.05 to be statistically significant, though it does not by itself show how large the benefit is.",
    ),
];

/// Luminous warm-ivory gallery canvas of the daylight-first public website (`site/styles.css`).
const SITE_DAYLIGHT_CANVAS_HEX: &str = "#FAF7F2";

/// Number of glossary terms the app shows before its "Show all N terms" control.
const GLOSSARY_DEFAULT_VISIBLE: usize = 4;

/// Plain-text export produced by `format_visit_prep_export` for the sample saved story.
const SAMPLE_VISIT_EXPORT: &str = "Chairside - Clinic Visit Prep
Private appointment notes (saved locally on device)

----------------------------------------
1. Low-dose 5 mg olanzapine reduced delayed nausea after cisplatin chemotherapy
Phase III Trial \u{00B7} Supportive Care | Source: The Lancet Oncology (PubMed) (Dec 11, 2019)
Question for my oncologist: Does this apply to my cancer type and stage? Is a related clinical trial open at our center?
Takeaway & numbers: In a randomized Phase III trial of 710 enrolled patients, adding a low 5 mg evening dose of olanzapine to standard three-drug anti-nausea medicine prevented vomiting and reduced the need for extra nausea medicine during days 2 through 5 after cisplatin chemotherapy. Delayed-phase antiemetic complete response was 79% compared with 66% with placebo.
Study context and limits: Phase III double-blind J-FORCE trial across 26 hospitals in Japan; 710 patients with solid tumors (excluding blood cancers) scheduled for first-time cisplatin (>=50 mg/m2) were enrolled, and 705 were included in the efficacy analysis (280/354 [79%] vs 231/351 [66%]; p < 0.0001). Results apply to cisplatin-based solid-tumor chemotherapy, and gains may differ with less emetogenic regimens.
Primary source: https://pubmed.ncbi.nlm.nih.gov/31838011/

----------------------------------------
Chairside is not a medical device and does not diagnose, treat, cure, or prevent any medical condition.
Chairside shares plain-language summaries of published cancer research for informational reading only. Always discuss treatments, clinical trials, and side effects with your oncologist or care team before making any care decisions.";

/// Public zero-JavaScript navigation route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicRoute {
    Overview,
    EditorialStandards,
    Privacy,
}

impl PublicRoute {
    /// Root-relative clean URL path for this route.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Overview => "/",
            Self::EditorialStandards => "/editorial-standards",
            Self::Privacy => "/privacy",
        }
    }

    /// Full canonical `https://readchairside.com` URL for `<link rel="canonical">`.
    #[must_use]
    pub fn canonical_url(self) -> String {
        format!("{CANONICAL_PUBLIC_ORIGIN}{}", self.path())
    }
}

/// Content-hashed asset URLs injected into zero-JavaScript public HTML pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicAssetUrls {
    pub favicon_href: String,
    pub apple_touch_icon_href: String,
    pub brand_icon_src: String,
    pub stylesheet_href: String,
}

/// Runtime metadata and content-hashed asset URLs injected into `/admin/index.html`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminPageParams {
    pub csp_content: String,
    pub supabase_url: String,
    pub supabase_anon_key: String,
    pub admin_api_url: String,
    pub favicon_href: String,
    pub stylesheet_href: String,
    pub config_script_src: String,
    pub app_script_src: String,
}

fn medical_disclaimer_callout(heading_id: &str) -> Markup {
    html! {
        aside class="callout" aria-labelledby=(heading_id) {
            p class="callout-label" id=(heading_id) { "Medical Disclaimer" }
            p { (MEDICAL_DISCLAIMER_TEXT) }
        }
    }
}

fn nav_link(target: PublicRoute, active: PublicRoute, label: &str) -> Markup {
    html! {
        li {
            @if target == active {
                a href=(target.path()) aria-current="page" { (label) }
            } @else {
                a href=(target.path()) { (label) }
            }
        }
    }
}

/// Small stroke icon used by the preview thumb bar (decorative; labels carry the meaning).
fn thumb_icon(kind: &str) -> Markup {
    let path = match kind {
        "filter" => "M4 7h16M7 12h10M10 17h4",
        "comfort" => "M4 18 9 6l5 12M5.8 14h6.4M15 18l3-7 3 7M15.9 16h4.2",
        "visit" => "M9 4h6v3H9zM7 5.5H5.5v15h13v-15H17M8.5 11h7M8.5 14.5h7M8.5 18h4",
        "about" => "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v6M12 7.5v.5",
        _ => "M12 4v15M6 13l6 6 6-6",
    };
    html! {
        svg class="thumb-icon" viewBox="0 0 24 24" width="20" height="20" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" {
            path d=(path) {}
        }
    }
}

fn render_public_shell(
    route: PublicRoute,
    title: &str,
    description: &str,
    assets: &PublicAssetUrls,
    main_content: Markup,
) -> String {
    // The public site is daylight-first: browsers paint ivory chrome by default, and the app's
    // Warm Dark canvas tints the chrome only where the OS asks for a dark scheme.
    let warm_dark_hex = PaletteTokens::WARM_DARK.canvas.to_hex();
    let canonical = route.canonical_url();
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body_class = match route {
        PublicRoute::Overview => "page page-home",
        PublicRoute::EditorialStandards | PublicRoute::Privacy => "page page-document",
    };

    let doc = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover";
                meta name="color-scheme" content="light";
                meta name="theme-color" content=(SITE_DAYLIGHT_CANVAS_HEX);
                meta name="theme-color" media="(prefers-color-scheme: dark)" content=(warm_dark_hex);
                meta name="description" content=(description);
                meta property="og:type" content="website";
                meta property="og:site_name" content="Chairside";
                meta property="og:title" content=(title);
                meta property="og:description" content=(description);
                meta property="og:url" content=(canonical);
                title { (title) }
                link rel="canonical" href=(canonical);
                link rel="icon" type="image/png" href=(assets.favicon_href);
                link rel="apple-touch-icon" href=(assets.apple_touch_icon_href);
                link rel="stylesheet" href=(assets.stylesheet_href);
            }
            body class=(body_class) {
                div class="site-shell" {
                    a href="#main-content" class="skip-link visually-hidden" { "Skip to main content" }

                    header class="site-header" {
                        div class="wrap header-inner" {
                            a class="brand-row" href="/" {
                                img src=(assets.brand_icon_src) alt="" width="48" height="48" class="brand-mark";
                                span class="brand-text" {
                                    span class="brand-title" { "Chairside" }
                                    span class="brand-tagline" { "Calm, vetted clinical reading for infusion days" }
                                }
                            }

                            nav class="primary-nav" aria-label="Primary" {
                                ul {
                                    (nav_link(PublicRoute::Overview, route, "Overview"))
                                    (nav_link(PublicRoute::EditorialStandards, route, "Editorial Standards"))
                                    (nav_link(PublicRoute::Privacy, route, "Privacy Policy"))
                                }
                            }
                        }
                    }

                    main {
                        @if route == PublicRoute::Overview {
                            (main_content)
                        } @else {
                            div class="wrap doc-wrap" { (main_content) }
                        }
                    }

                    footer class="site-footer" {
                        div class="wrap" {
                            div class="footer-grid" {
                                div class="footer-about" {
                                    p class="footer-brand" { "Chairside" }
                                    p {
                                        "An independent, public-interest reading companion for people in cancer treatment and the people who sit beside them. Native for iPhone and iPad."
                                    }
                                    p {
                                        "Editorial desk: "
                                        a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                                    }
                                }
                                nav class="footer-nav" aria-label="Footer" {
                                    ul class="footer-links" {
                                        li { a href="/" { "Overview" } }
                                        li { a href="/editorial-standards" { "Editorial Standards" } }
                                        li { a href="/privacy" { "Privacy Policy" } }
                                        li { a href=(PUBLIC_SOURCE_REPOSITORY_URL) { "Source code on GitHub" } }
                                    }
                                }
                            }
                            p class="footer-fine" {
                                "Not medical advice. Chairside summarizes published research for informational reading only. Canonical site: "
                                a href=(CANONICAL_PUBLIC_ORIGIN) { "readchairside.com" }
                            }
                        }
                    }
                }
            }
        }
    };

    let mut rendered = doc.into_string();
    rendered.push('\n');
    rendered
}

/// One labelled radio pill for the zero-JS preview controls.
fn preview_radio(group: &str, value: &str, label: &str, checked: bool) -> Markup {
    let id = format!("{group}-{value}");
    html! {
        label class="pill-option" for=(id) {
            @if checked {
                input type="radio" name=(group) id=(id) value=(value) checked;
            } @else {
                input type="radio" name=(group) id=(id) value=(value);
            }
            span { (label) }
        }
    }
}

/// Local-only toggle pill used in the device preview (checkbox styled as a 52pt app pill).
fn preview_toggle_pill(kind: &str, off_label: &str, on_label: &str) -> Markup {
    html! {
        label class={ "app-pill app-pill-" (kind) } {
            input type="checkbox" class="app-toggle";
            span class="app-pill-off" { (off_label) }
            span class="app-pill-on" { (on_label) }
        }
    }
}

fn glossary_entries(entries: &[(&str, &str)]) -> Markup {
    html! {
        dl class="app-glossary-list" {
            @for (term, definition) in entries {
                div class="app-glossary-item" {
                    dt { (term) }
                    dd { (definition) }
                }
            }
        }
    }
}

/// Pure HTML/CSS iPhone preview of the native SwiftUI reading screen.
fn device_preview() -> Markup {
    let (visible_terms, overflow_terms) = SAMPLE_GLOSSARY.split_at(GLOSSARY_DEFAULT_VISIBLE);
    let total_terms = SAMPLE_GLOSSARY.len();
    html! {
        figure class="device" aria-labelledby="device-caption" {
            div class="device-frame" {
                div class="device-screen app-screen" {
                    div class="app-status" aria-hidden="true" {
                        span class="app-status-time" { "9:41" }
                        span class="device-island" {}
                        span class="app-status-icons" {
                            span class="app-signal" {}
                            span class="app-battery" {}
                        }
                    }
                    div class="app-scroll" role="region" aria-label="Chairside app preview, scrollable" tabindex="0" {
                        div class="app-masthead" {
                            p class="app-title" { "Chairside" }
                            p class="app-presence" {
                                span class="app-presence-dot" aria-hidden="true" {}
                                (APP_QUIET_COMPANY_LINE)
                            }
                            p class="app-header-disclaimer" { (APP_HEADER_DISCLAIMER_LINE) }
                        }
                        p class="app-freshness" { "Edition: Dec 6, 2026 \u{00B7} Updated 2h ago" }

                        article class="app-card" aria-label="Sample story card" {
                            p class="app-badges" {
                                span class="app-badge" { (SAMPLE_BADGE) }
                                span class="app-count" { "1 of 6" }
                            }
                            p class="app-headline" { (SAMPLE_HEADLINE) }
                            p class="app-takeaway" { (SAMPLE_WHY_IT_MATTERS) }
                            p class="app-source" { (SAMPLE_SOURCE_LINE) }

                            details class="app-notes" {
                                summary class="app-notes-toggle" {
                                    span class="app-notes-open" { "Study notes" }
                                    span class="app-notes-close" { "Close" }
                                    span class="app-chevron" aria-hidden="true" {}
                                }
                                div class="app-layer-two" {
                                    p class="app-body" {
                                        "In nausea prevention studies, "
                                        span class="app-term" { "complete response" }
                                        " means no vomiting and no need for rescue anti-nausea medication, not tumor shrinkage. Nausea often peaks 24 to 120 hours after cisplatin treatment, when patients are back at home; the J-FORCE trial tested 5 mg of olanzapine on days 1 to 4 (half the older 10 mg dose) alongside aprepitant, palonosetron, and dexamethasone to limit daytime drowsiness. One patient each in the olanzapine group experienced treatment-related "
                                        span class="app-term" { "grade 3" }
                                        " sleepiness or constipation, so evening dosing and reviewing other sedating medicines with a care team remain important."
                                    }
                                    p class="app-body app-context" {
                                        "Study context and limits: "
                                        span class="app-term" { "Phase III" }
                                        " "
                                        span class="app-term" { "double-blind" }
                                        " J-FORCE trial across 26 hospitals in Japan; 710 patients with solid tumors (excluding blood cancers) scheduled for first-time cisplatin (>=50 mg/m2) were enrolled, and 705 were included in the efficacy analysis (280/354 [79%] vs 231/351 [66%]; p < 0.0001). Results apply to cisplatin-based solid-tumor chemotherapy, and gains may differ with less emetogenic regimens."
                                    }
                                    div class="app-glossary" {
                                        p class="app-glossary-title" {
                                            "Plain-English terms in this study (" (total_terms) ")"
                                        }
                                        (glossary_entries(visible_terms))
                                        details class="app-glossary-more" {
                                            summary { "Show all " (total_terms) " terms" }
                                            (glossary_entries(overflow_terms))
                                        }
                                    }
                                    a class="app-source-pill" href=(SAMPLE_PRIMARY_SOURCE_URL) {
                                        (SAMPLE_PRIMARY_SOURCE_LABEL)
                                    }
                                }
                            }

                            div class="app-actions" {
                                (preview_toggle_pill("nod", "Leave a quiet nod", "Noted quietly"))
                                (preview_toggle_pill("save", "Save for my oncologist", "Saved for my oncologist"))
                                (preview_toggle_pill("listen", "Listen", "Stop listening"))
                            }
                        }
                    }
                    div class="app-thumbbar" aria-label="Bottom thumb bar" role="group" {
                        span class="thumb-item" { (thumb_icon("filter")) span { "Filter" } }
                        span class="thumb-item" { (thumb_icon("comfort")) span { "Comfort" } }
                        span class="thumb-item" { (thumb_icon("visit")) span { "Visit prep" } }
                        span class="thumb-item thumb-muted" { (thumb_icon("about")) span { "About" } }
                        span class="thumb-item" { (thumb_icon("next")) span { "Next card" } }
                    }
                }
            }
            figcaption id="device-caption" class="device-caption" {
                "A working preview of the reading screen, built from a real story in the app's sample edition. Open "
                strong { "Study notes" }
                ", leave a quiet nod, or save the story. Nothing on this page runs JavaScript."
            }
        }
    }
}

/// Duotone thumb-reach diagram: the bottom thumb bar sits inside a one-handed reach arc.
fn diagram_thumb_reach() -> Markup {
    html! {
        svg class="dg dg-thumb" viewBox="0 0 300 260" width="300" height="260" aria-hidden="true" focusable="false" {
            rect x="62" y="12" width="150" height="238" rx="26" fill="#FDFBF7" stroke="#1F4E37" stroke-width="3" {}
            rect x="116" y="23" width="42" height="11" rx="5.5" fill="#1F4E37" {}
            rect x="80" y="54" width="62" height="8" rx="4" fill="#1F4E37" {}
            rect x="80" y="70" width="96" height="5" rx="2.5" fill="#1F4E37" fill-opacity="0.35" {}
            rect x="78" y="90" width="118" height="92" rx="12" fill="#E6F0EA" stroke="#1F4E37" stroke-opacity="0.35" stroke-width="1.5" {}
            rect x="92" y="104" width="84" height="6" rx="3" fill="#1F4E37" fill-opacity="0.6" {}
            rect x="92" y="118" width="90" height="5" rx="2.5" fill="#1F4E37" fill-opacity="0.3" {}
            rect x="92" y="130" width="74" height="5" rx="2.5" fill="#1F4E37" fill-opacity="0.3" {}
            rect x="92" y="152" width="42" height="16" rx="8" fill="#1F4E37" fill-opacity="0.25" {}
            rect x="140" y="152" width="42" height="16" rx="8" fill="#1F4E37" fill-opacity="0.25" {}
            path d="M63.5 198 H210.5 V224 a24.5 24.5 0 0 1 -24.5 24.5 H88 a24.5 24.5 0 0 1 -24.5 -24.5 Z" fill="#CFE3D6" {}
            line x1="63.5" y1="198" x2="210.5" y2="198" stroke="#1F4E37" stroke-opacity="0.5" stroke-width="1.5" {}
            @for cx in ["86", "110", "134", "158"] {
                circle cx=(cx) cy="218" r="6.5" fill="#1F4E37" {}
            }
            circle cx="186" cy="218" r="11" fill="#C45D38" {}
            path d="M274 250 L104 250 A170 170 0 0 1 274 80 Z" fill="#1F4E37" fill-opacity="0.08" {}
            path d="M104 250 A170 170 0 0 1 274 80" fill="none" stroke="#1F4E37" stroke-width="2.5" stroke-dasharray="6 7" stroke-linecap="round" {}
            path d="M274 250 L196 224" stroke="#C45D38" stroke-width="2.5" stroke-dasharray="2 5" stroke-linecap="round" {}
            circle cx="274" cy="250" r="8" fill="#C45D38" {}
            circle cx="274" cy="250" r="15" fill="none" stroke="#C45D38" stroke-opacity="0.45" stroke-width="2.5" {}
        }
    }
}

/// Duotone proportion diagram: the control-free top quarter above the reading area.
fn diagram_quiet_zone() -> Markup {
    html! {
        svg class="dg dg-quiet" viewBox="0 0 280 224" width="280" height="224" aria-hidden="true" focusable="false" {
            defs {
                pattern id="dg-quiet-hatch" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)" {
                    line x1="0" y1="0" x2="0" y2="8" stroke="#C45D38" stroke-opacity="0.35" stroke-width="3" {}
                }
            }
            rect x="70" y="12" width="112" height="200" rx="20" fill="#FDFBF7" stroke="#A8482A" stroke-width="2.5" {}
            path d="M71.25 62 V32 a18.75 18.75 0 0 1 18.75 -18.75 H162 a18.75 18.75 0 0 1 18.75 18.75 V62 Z" fill="url(#dg-quiet-hatch)" {}
            rect x="110" y="21" width="32" height="9" rx="4.5" fill="#A8482A" {}
            rect x="84" y="38" width="44" height="7" rx="3.5" fill="#A8482A" {}
            circle cx="88" cy="53" r="3.5" fill="#A8482A" {}
            rect x="96" y="51" width="58" height="4" rx="2" fill="#A8482A" fill-opacity="0.55" {}
            line x1="62" y1="62" x2="190" y2="62" stroke="#A8482A" stroke-width="2" stroke-dasharray="4 4" {}
            rect x="82" y="74" width="88" height="80" rx="10" fill="#F8EAE2" stroke="#A8482A" stroke-opacity="0.35" stroke-width="1.5" {}
            rect x="92" y="86" width="62" height="5" rx="2.5" fill="#1A211C" fill-opacity="0.55" {}
            rect x="92" y="98" width="68" height="4" rx="2" fill="#1A211C" fill-opacity="0.25" {}
            rect x="92" y="108" width="60" height="4" rx="2" fill="#1A211C" fill-opacity="0.25" {}
            rect x="92" y="118" width="64" height="4" rx="2" fill="#1A211C" fill-opacity="0.25" {}
            rect x="92" y="136" width="40" height="10" rx="5" fill="#A8482A" fill-opacity="0.3" {}
            path d="M71.25 172 H180.75 V192 a18.75 18.75 0 0 1 -18.75 18.75 H90 a18.75 18.75 0 0 1 -18.75 -18.75 Z" fill="#F1D9CC" {}
            @for cx in ["88", "105", "122", "139", "158"] {
                circle cx=(cx) cy="188" r="5" fill="#A8482A" {}
            }
            path d="M196 14 H204 V61 H196" fill="none" stroke="#A8482A" stroke-width="2" stroke-linejoin="round" {}
            path d="M196 66 H204 V210 H196" fill="none" stroke="#1A211C" stroke-opacity="0.4" stroke-width="2" stroke-linejoin="round" {}
            text class="dg-num" x="214" y="44" fill="#A8482A" font-size="20" { "25%" }
            text class="dg-num" x="214" y="144" fill="#4A4F4A" font-size="20" { "75%" }
        }
    }
}

/// Duotone waveform diagram: calm on-device read-aloud at a 0.46 speech rate.
fn diagram_waveform() -> Markup {
    const BAR_HEIGHTS: [u8; 22] = [
        8, 14, 22, 30, 38, 34, 26, 20, 28, 40, 50, 44, 32, 24, 18, 26, 34, 28, 20, 14, 10, 6,
    ];
    html! {
        svg class="dg dg-wave" viewBox="0 0 280 150" width="280" height="150" aria-hidden="true" focusable="false" {
            line x1="12" y1="64" x2="268" y2="64" stroke="#6E3E53" stroke-opacity="0.25" stroke-width="1.5" {}
            @for (index, height) in BAR_HEIGHTS.iter().enumerate() {
                @let x = 14 + index * 12;
                @let y = 64 - usize::from(*height) / 2;
                @if index < 11 {
                    rect x=(x) y=(y) width="6" height=(height) rx="3" fill="#6E3E53" {}
                } @else {
                    rect x=(x) y=(y) width="6" height=(height) rx="3" fill="#6E3E53" fill-opacity="0.3" {}
                }
            }
            line x1="146" y1="26" x2="146" y2="102" stroke="#C45D38" stroke-width="2" stroke-linecap="round" {}
            circle cx="146" cy="26" r="4" fill="#C45D38" {}
            line x1="16" y1="130" x2="264" y2="130" stroke="#6E3E53" stroke-opacity="0.25" stroke-width="4" stroke-linecap="round" {}
            line x1="16" y1="130" x2="130" y2="130" stroke="#6E3E53" stroke-width="4" stroke-linecap="round" {}
            line x1="140" y1="123" x2="140" y2="137" stroke="#6E3E53" stroke-opacity="0.5" stroke-width="2" {}
            circle cx="130" cy="130" r="7.5" fill="#FDFBF7" stroke="#6E3E53" stroke-width="2.5" {}
            text class="dg-mono" x="122" y="117" fill="#6E3E53" font-size="12" text-anchor="end" { "0.46" }
            text class="dg-mono" x="146" y="117" fill="#4A4F4A" font-size="12" { "0.5 default" }
        }
    }
}

/// Typographic scale diagram: 1.0x comfort text growing to the 3.1x accessibility ceiling.
fn diagram_type_scale() -> Markup {
    html! {
        svg class="dg dg-scale" viewBox="0 0 420 150" width="420" height="150" aria-hidden="true" focusable="false" {
            line x1="8" y1="112" x2="412" y2="112" stroke="#1A211C" stroke-opacity="0.2" stroke-width="1.5" {}
            rect x="282" y="116" width="96" height="5" rx="2.5" fill="#D48B32" {}
            text class="dg-serif" x="14" y="112" fill="#1F4E37" fill-opacity="0.55" font-size="24" { "Aa" }
            text class="dg-serif" x="70" y="112" fill="#1F4E37" fill-opacity="0.7" font-size="34" { "Aa" }
            text class="dg-serif" x="148" y="112" fill="#1F4E37" fill-opacity="0.85" font-size="53" { "Aa" }
            text class="dg-serif" x="276" y="112" fill="#1F4E37" font-size="74" { "Aa" }
            text class="dg-mono" x="16" y="140" fill="#4A4F4A" font-size="12" { "1.0x" }
            text class="dg-mono" x="74" y="140" fill="#4A4F4A" font-size="12" { "1.4x" }
            text class="dg-mono" x="154" y="140" fill="#4A4F4A" font-size="12" { "2.2x" }
            text class="dg-mono" x="284" y="140" fill="#1F4E37" font-size="12" { "3.1x, nothing clipped" }
            path d="M30 30 C 120 6, 220 6, 318 28" fill="none" stroke="#D48B32" stroke-width="2" stroke-dasharray="4 5" stroke-linecap="round" {}
            path d="M310 20 L320 29 L307 33" fill="none" stroke="#D48B32" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" {}
        }
    }
}

/// Renders `/` (`dist_site/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_home_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        section class="band band-hero showcase" aria-labelledby="main-content" {
            div class="wrap hero" {
                div class="hero-copy" {
                    p class="kicker" { "Chairside for iPhone and iPad" }
                    h1 id="main-content" tabindex="-1" {
                        "Quiet, verified reading for the "
                        em { "infusion chair" }
                    }
                    p class="hero-pitch" {
                        "A calm, finite daily edition of verified cancer and supportive-care research, built for infusion days."
                    }
                    p class="hero-sub" {
                        "Each edition holds at most six plain-English stories. Every one is checked by code against its primary source and signed off by a human editor, and then the edition simply ends. No account, no tracking, nothing to keep up with."
                    }
                    ul class="hero-badges" aria-label="Platform and availability" {
                        li { "Native SwiftUI app" }
                        li { "iPhone & iPad" }
                        li { "Requires iOS 17 or later" }
                        li { "Free, no account" }
                    }
                    div class="hero-links" {
                        a href="#verification-heading" class="btn-link btn-primary" { "How stories are verified" }
                        a href="/privacy" class="btn-link" { "Privacy Policy" }
                    }
                }

                div class="hero-stage" {
                    div class="stage-layout" {
                        div class="preview-panel" {
                            p class="preview-panel-title" id="preview-controls-title" { "Try the comfort settings" }
                            div class="preview-groups" role="group" aria-labelledby="preview-controls-title" {
                                fieldset class="preview-group" {
                                    legend { "Palette" }
                                    div class="pill-row" {
                                        (preview_radio("preview-palette", "warm-dark", "Warm Dark", true))
                                        (preview_radio("preview-palette", "warm-paper", "Warm Paper", false))
                                        (preview_radio("preview-palette", "dark-contrast", "Dark High Contrast", false))
                                        (preview_radio("preview-palette", "paper-contrast", "Paper High Contrast", false))
                                    }
                                }
                                fieldset class="preview-group" {
                                    legend { "Comfort text" }
                                    div class="pill-row" {
                                        (preview_radio("preview-scale", "1-0", "1.0x", true))
                                        (preview_radio("preview-scale", "1-2", "1.2x", false))
                                        (preview_radio("preview-scale", "1-4", "1.4x", false))
                                    }
                                }
                                fieldset class="preview-group" {
                                    legend { "Thumb bar" }
                                    div class="pill-row" {
                                        (preview_radio("preview-hand", "right", "Right hand", true))
                                        (preview_radio("preview-hand", "left", "Left hand", false))
                                    }
                                }
                            }
                        }
                        div class="stage-mat" {
                            (device_preview())
                        }
                    }
                }
            }
        }

        section class="band band-trust" aria-label="Chairside at a glance" {
            div class="wrap" {
                ul class="trust-strip" {
                    li class="trust-pine" {
                        span class="trust-figure" { "6" }
                        span class="trust-label" { "stories at most per edition, then a resting card" }
                    }
                    li class="trust-terracotta" {
                        span class="trust-figure" { "0" }
                        span class="trust-label" { "accounts, trackers, ads, or analytics" }
                    }
                    li class="trust-fig" {
                        span class="trust-figure" { "100%" }
                        span class="trust-label" { "of stories pass deterministic code checks and human sign-off" }
                    }
                    li class="trust-marigold" {
                        span class="trust-figure" { "Free" }
                        span class="trust-label" { "independent, public-interest project" }
                    }
                }
            }
        }

        section class="band band-ergonomics" aria-labelledby="ergonomics-heading" {
            div class="wrap" {
                div class="section-head" {
                    p class="kicker" { "Infusion-chair ergonomics" }
                    h2 id="ergonomics-heading" { "Built for one free hand and a tired afternoon" }
                    p class="section-lead" {
                        "An IV line, a warm blanket, a phone held in whichever hand is free. Chairside keeps every control within easy thumb reach and lets the text grow as large as you need without anything getting cut off."
                    }
                }

                ul class="bento" {
                    li class="bento-card bento-thumb" {
                        div class="bento-art" { (diagram_thumb_reach()) }
                        div class="bento-copy" {
                            span class="bento-figure" { "56pt" }
                            h3 { "One-handed thumb bar" }
                            p { "Filter, Comfort, Visit prep, About, and Next card sit in a bottom bar with targets of at least 56 points. Switch to left-hand mode and the order mirrors, so Next card stays under your thumb." }
                        }
                    }
                    li class="bento-card bento-quiet" {
                        div class="bento-art" { (diagram_quiet_zone()) }
                        div class="bento-copy" {
                            span class="bento-figure" { "25%" }
                            h3 { "A control-free quiet zone" }
                            p { "The top quarter of the screen holds only the masthead and a soft presence dot. Nothing tappable lives where a thumb cannot comfortably reach." }
                        }
                    }
                    li class="bento-card bento-listen" {
                        div class="bento-art" { (diagram_waveform()) }
                        div class="bento-copy" {
                            span class="bento-figure" { "0.46" }
                            h3 { "Calm read-aloud, on device" }
                            p { "Listen reads a story with the iPhone's built-in voice at a 0.46 speech rate, a little slower than the iOS default of 0.5. It ducks other audio, stops cleanly on a second tap, and never sends text to a speech service." }
                        }
                    }
                    li class="bento-card bento-scale" {
                        div class="bento-art" { (diagram_type_scale()) }
                        div class="bento-copy" {
                            span class="bento-figure" { "3.1x" }
                            h3 { "Large text that never clips" }
                            p { "The largest accessibility text size combined with 1.4x comfort scaling reaches about 3.1 times normal. Cards, pills, and the thumb bar reflow down to a 320 by 568 point screen with nothing truncated. Action pills stay at least 52 points tall." }
                        }
                    }
                }
            }
        }

        section class="band band-finite" aria-labelledby="finite-heading" {
            div class="wrap finite-layout" {
                div class="section-head" {
                    p class="kicker" { "Finite by design" }
                    h2 id="finite-heading" { "An edition that ends, on purpose" }
                    p class="section-lead" {
                        "There is no infinite scroll and no streak to protect. Each reading session holds at most six stories, with up to two places reserved for supportive-care research about living better during treatment. Then the edition closes with a resting card."
                    }
                }
                div class="edition" {
                    ol class="edition-track" aria-label="One edition, six places at most" {
                        @for place in ["1", "2", "3", "4"] {
                            li class="edition-slot" {
                                span class="slot-number" { (place) }
                                span class="slot-label" { "Research story" }
                            }
                        }
                        @for place in ["5", "6"] {
                            li class="edition-slot edition-slot-care" {
                                span class="slot-number" { (place) }
                                span class="slot-label" { "Reserved for supportive care" }
                            }
                        }
                    }
                    div class="end-card" {
                        span class="end-card-mark" aria-hidden="true" {}
                        p class="end-card-heading" { (APP_CAUGHT_UP_MESSAGE) }
                        p class="end-card-note" { (APP_END_OF_FEED_DISCLAIMER) }
                    }
                }
            }
        }

        section class="band band-visit" aria-labelledby="visit-heading" {
            div class="wrap visit-layout" {
                div class="section-head" {
                    p class="kicker" { "Clinic Visit Prep" }
                    h2 id="visit-heading" { "Bring your questions, not your phone's history" }
                    p class="section-lead" {
                        "Tap Save for my oncologist on any story. Chairside keeps an offline snapshot, lets you write a private question of up to 280 characters, and builds a plain-text list you can print or share with your care team when you choose."
                    }
                    ul class="check-list" {
                        li { "Saved stories, snapshots, and questions live only on your device." }
                        li { "If a saved study is later retracted or withdrawn, its card shows a clear note to talk it over with your care team." }
                        li { "Sharing happens only through the iOS share sheet, only when you tap it." }
                    }
                }

                div class="visit-preview" {
                    div class="slip" aria-label="Clinic Visit Prep preview" role="group" {
                        span class="slip-ribbon" aria-hidden="true" {}
                        div class="slip-header" {
                            p class="slip-title" { "Clinic Visit Prep" }
                            span class="slip-done" aria-hidden="true" { "Done" }
                        }
                        p class="slip-intro" { (APP_VISIT_PREP_INTRO) }
                        div class="slip-entry" {
                            p class="slip-badge" { (SAMPLE_BADGE) }
                            p class="slip-headline" { (SAMPLE_HEADLINE) }
                            p class="slip-source" { (SAMPLE_SOURCE_LINE) }
                        }
                        figure class="slip-question" {
                            figcaption class="question-label" { "Question for my oncologist" }
                            blockquote class="question-text" {
                                p { (SAMPLE_QUESTION) }
                            }
                            p class="question-meta" {
                                span { "Stays privately on this device" }
                                span class="question-count" { "92/280" }
                            }
                        }
                        p class="slip-share" { "Share / Print visit list" }
                    }
                    details class="export-preview" {
                        summary { "See the plain-text visit list" }
                        pre tabindex="0" aria-label="Plain-text visit list preview" { (SAMPLE_VISIT_EXPORT) }
                    }
                }
            }
        }

        section class="band band-forest" aria-labelledby="verification-heading" {
            div class="wrap" {
                div class="section-head" {
                    p class="kicker" { "Verification and privacy" }
                    h2 id="verification-heading" { "From public record to your chair, in four checked steps" }
                    p class="section-lead" {
                        "Every story travels the same audited path. The app on your device only ever reads the finished, public edition."
                    }
                }

                ol class="pipeline" {
                    li class="pipeline-step" {
                        span class="step-number" aria-hidden="true" { "01" }
                        h3 { "26 public sources" }
                        p { "FDA and openFDA, PubMed and Europe PMC, ClinicalTrials.gov, EMA, UK MHRA, Health Canada, NCI, ESMO, and MASCC. Animal-only studies, press wires, and paywall teasers are filtered out first." }
                    }
                    li class="pipeline-step" {
                        span class="step-number" aria-hidden="true" { "02" }
                        h3 { "Deterministic Rust checks" }
                        p { "Code grounds every number, hazard ratio, and survival claim in the source text, keeps progression and survival results apart, checks retractions and trial status, and rejects hype words." }
                    }
                    li class="pipeline-step" {
                        span class="step-number" aria-hidden="true" { "03" }
                        h3 { "Human editor sign-off" }
                        p { "An allowlisted editor signed in with a second-factor authenticator code reviews the primary source and approves each story. Nothing publishes automatically." }
                    }
                    li class="pipeline-step" {
                        span class="step-number" aria-hidden="true" { "04" }
                        h3 { "One quiet request" }
                        p { "Your app fetches the edition with a single unparameterized request that is identical for every reader. Filters, saves, nods, and notes stay on the device." }
                    }
                }

                div class="privacy-band" {
                    div class="privacy-label" {
                        p class="privacy-label-kicker" { "Built for Apple's App Privacy label" }
                        p class="privacy-label-title" { "Data Not Collected" }
                        p class="privacy-label-detail" { "No tracking. No accounts. No analytics, ad, or crash SDKs." }
                    }
                    div class="privacy-request" {
                        p class="privacy-request-label" { "The only request the app makes for stories" }
                        code class="request-line" { "GET /rest/v1/published_stories?order=edition_date.desc,published_at.desc&limit=360" }
                        p class="privacy-request-note" { "No cancer type, saved story, search, or device identifier is ever attached." }
                    }
                }

                div class="link-row" {
                    a href="/editorial-standards" class="btn-link btn-primary" { "Read the Editorial Standards" }
                    a href="/privacy" class="btn-link" { "Read the Privacy Policy" }
                    a href=(PUBLIC_SOURCE_REPOSITORY_URL) class="btn-link" { "Inspect the open-source code" }
                }
            }
        }

        section class="band band-support" aria-labelledby="contact-heading" {
            div class="wrap support-layout" {
                div class="contact-band" {
                    p class="kicker" { "Reader support" }
                    h2 id="contact-heading" { "Editorial support and corrections" }
                    p {
                        "For reader support, accessibility feedback, source questions, or correction requests, write to the editorial desk at "
                        a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                        ". Please leave out any personal health information."
                    }
                }
                (medical_disclaimer_callout("medical-disclaimer-heading"))
            }
        }
    };

    render_public_shell(
        PublicRoute::Overview,
        "Chairside for iPhone and iPad | Calm clinical reading for infusion days",
        "Chairside is a calm, finite daily edition of verified cancer and supportive-care research for iPhone and iPad, built for infusion days. No accounts, no tracking, human-reviewed.",
        assets,
        body,
    )
}

/// Page heading block shared by the document routes.
fn document_hero(eyebrow: &str, title: &str, lead: Markup, meta: Option<Markup>) -> Markup {
    html! {
        header class="doc-hero" {
            p class="kicker" { (eyebrow) }
            h1 id="main-content" tabindex="-1" { (title) }
            @if let Some(meta) = meta {
                p class="meta-note" { (meta) }
            }
            p class="lead" { (lead) }
        }
    }
}

/// "On this page" navigation shared by the document routes.
fn document_toc(entries: &[(&str, &str)]) -> Markup {
    html! {
        nav class="doc-toc" aria-label="On this page" {
            p class="doc-toc-title" { "On this page" }
            ol {
                @for (anchor, label) in entries {
                    li { a href={ "#" (anchor) } { (label) } }
                }
            }
        }
    }
}

/// Renders `/privacy` (`dist_site/privacy.html` and `dist_site/privacy/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_privacy_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        (document_hero(
            "Privacy",
            "Privacy Policy",
            html! {
                "Chairside is built so people going through cancer treatment can read vetted clinical science privately without creating an account, sharing health diagnoses, or being tracked across apps and websites."
            },
            Some(html! {
                "Effective date: December 8, 2026 \u{00B7} Last updated: December 12, 2026 \u{00B7} Publisher & Data Controller: Chairside Editorial Desk (United States) \u{00B7} Contact: "
                a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
            }),
        ))

        ul class="summary-chips" aria-label="Privacy at a glance" {
            li { "No accounts" }
            li { "No tracking or analytics" }
            li { "Everything personal stays on your device" }
            li { "No reader data sent to AI" }
        }

        div class="doc-layout" {
            (document_toc(&[
                ("controller-no-collection", "Publisher and no data collected"),
                ("on-device-storage", "On-device storage"),
                ("ai-models", "No reader data to AI"),
                ("infrastructure-handling", "Infrastructure and /admin/"),
                ("rights-children-contact", "Your rights and contact"),
            ]))

            div class="doc-body" {
                section class="card doc-section" aria-labelledby="controller-no-collection" {
                    h2 id="controller-no-collection" {
                        span class="section-number" { "1" }
                        "Publisher, data controller, and no personal data collected"
                    }
                    p {
                        strong { "Publisher and Data Controller:" }
                        " Chairside Editorial Desk ("
                        a href=(CANONICAL_PUBLIC_ORIGIN) { (CANONICAL_PUBLIC_ORIGIN) }
                        "), an independent United States-based digital publication, is the publisher and data controller for the public website "
                        code { "readchairside.com" }
                        " and the Chairside app for iPhone and iPad ("
                        code { (CANONICAL_IOS_BUNDLE_ID) }
                        "). Reach us at "
                        a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                        "."
                    }
                    ul {
                        li {
                            strong { "No user accounts:" }
                            " Chairside does not require registration, names, email addresses, passwords, or phone numbers."
                        }
                        li {
                            strong { "No third-party analytics, ads, or crash trackers:" }
                            " Chairside includes zero advertising SDKs, zero cross-app tracking identifiers, zero behavioral analytics libraries, and zero telemetry beacons ("
                            code { "NSPrivacyTracking" }
                            " is set to "
                            code { "false" }
                            ")."
                        }
                        li {
                            strong { "No device fingerprinting:" }
                            " Chairside never reads your device advertising identifier (IDFA), precise location, contacts, or HealthKit records."
                        }
                    }
                }

                section class="card doc-section" aria-labelledby="on-device-storage" {
                    h2 id="on-device-storage" {
                        span class="section-number" { "2" }
                        "100% on-device storage, local Quiet Nod, and backup behavior"
                    }
                    p {
                        "Every personal preference and reading action in Chairside stays "
                        strong { "100% local on your device" }
                        " with zero telemetry, zero analytics, and zero RPC transmission to any server:"
                    }
                    ul class="key-list" {
                        li {
                            strong {
                                "Comfort preferences and diagnosis filter ("
                                code { "chairside_comfort_preferences_v1" }
                                "):"
                            }
                            " Your theme palette, text scale, left-handed thumb bar setting, and diagnosis filter selections are stored locally and applied strictly in memory on your device. Filter selections are never appended to network URLs or HTTP headers."
                        }
                        li {
                            strong {
                                "Local Quiet Nod ("
                                code { "chairside_nodded_ids_v1" }
                                "):"
                            }
                            " Tapping Quiet Nod saves a private local acknowledgment solely on your device. Quiet Nod never transmits a story ID, remote procedure call (RPC), device identifier, or network event to our servers."
                        }
                        li {
                            strong {
                                "Saved bookmarks ("
                                code { "chairside_saved_ids_v1" }
                                "):"
                            }
                            " Story IDs you mark with \"Save for my oncologist\" stay strictly on your device."
                        }
                        li {
                            strong {
                                "Saved story snapshots ("
                                code { "chairside_saved_snapshots_v1" }
                                "):"
                            }
                            " Offline snapshots of stories you save for clinic visit preparation stay strictly on your device."
                        }
                        li {
                            strong {
                                "Clinic visit notes ("
                                code { "chairside_visit_note_v1" }
                                "):"
                            }
                            " Any personal notes or questions you write for your oncologist stay strictly on your device."
                        }
                        li {
                            strong {
                                "Temporary offline edition cache ("
                                code { "chairside_cached_edition_v2.json" }
                                "):"
                            }
                            " When the app fetches the public edition, it writes a temporary local copy to the app cache/temporary directory so you can read offline without re-fetching (automatically clearing any legacy "
                            code { "chairside_cached_edition_v1" }
                            " entry)."
                        }
                    }
                    p {
                        "The five preference and reading-state keys above are stored in iOS "
                        code { "NSUserDefaults" }
                        " under Apple privacy reason "
                        code { "CA92.1" }
                        ", and "
                        code { "chairside_cached_edition_v2.json" }
                        " is stored in the app cache/temporary directory. None of these keys or cache files are ever transmitted off-device."
                    }
                    p {
                        strong { "Backup behavior on iPhone and iPad:" }
                        " The temporary offline edition cache file ("
                        code { "chairside_cached_edition_v2.json" }
                        ") resides in the app temporary/cache directory excluded from iCloud Backup, and Chairside never syncs local state to Chairside servers. Apple iOS may still include "
                        code { "NSUserDefaults" }
                        " app preferences in encrypted "
                        strong { "iCloud Device Backup" }
                        " if you have iCloud Backup enabled, and you can exclude Chairside at any time under "
                        strong { "iOS Settings > [Your Name] > iCloud > iCloud Backup" }
                        ". Deleting the app removes this local state from your device."
                    }
                }

                section class="card doc-section" aria-labelledby="ai-models" {
                    h2 id="ai-models" {
                        span class="section-number" { "3" }
                        "Zero user data shared with AI models"
                    }
                    p {
                        "Chairside runs automated language-model drafting offline on public-domain and open-access clinical sources on the editorial backend solely to prepare initial plain-English drafts before human science-editor review. Readers never interact with an AI chat model, and zero user, device, reading, filter, or note data is ever sent to any AI model or third-party API."
                    }
                }

                section class="card doc-section" aria-labelledby="infrastructure-handling" {
                    h2 id="infrastructure-handling" {
                        span class="section-number" { "4" }
                        "Infrastructure log processing and /admin/ editor authentication"
                    }
                    p {
                        strong { "Cloudflare and Supabase transient logs:" }
                        " The Chairside app issues a single unparameterized, unauthenticated read-only HTTPS "
                        code { "GET" }
                        " request to retrieve the same public edition for every reader, with zero cancer tags, user selections, or device identifiers attached. To deliver the public site and edition feed over HTTPS and defend against abuse, our infrastructure providers "
                        strong { "Cloudflare" }
                        " (CDN, DNS, TLS edge delivery, and Access) and "
                        strong { "Supabase" }
                        " (public read-only REST feed endpoint) transiently process standard network request metadata, including your transient IP address and standard HTTP request headers (TLS handshake metadata, timestamp, user-agent, and status code). Where EEA/UK data protection law applies, the lawful basis for this transient operational processing is our legitimate interest in network security, abuse prevention, and reliable content delivery ("
                        strong { "GDPR Art. 6(1)(f)" }
                        "). Infrastructure providers apply routine automated log rotation, and Chairside never uses transient network logs to profile readers, link devices, or reconstruct reading histories."
                    }
                    p {
                        strong {
                            "Editorial workbench authentication ("
                            code { "/admin/" }
                            "):"
                        }
                        " The "
                        code { "/admin/" }
                        " review workbench is restricted exclusively to authorized human editors authenticating via "
                        strong { "Cloudflare Access" }
                        " and "
                        strong { "Supabase Auth" }
                        " session cookies and tokens (allowlist and multi-factor authentication). This editor authentication applies solely to "
                        code { "/admin/" }
                        " and never affects app readers or public "
                        code { "readchairside.com" }
                        " pages ("
                        code { "/" }
                        ", "
                        code { "/privacy" }
                        ", "
                        code { "/editorial-standards" }
                        "), which execute zero JavaScript and set zero tracking or session cookies."
                    }
                    p {
                        strong { "External links:" }
                        " When you choose to open an external primary source link (such as FDA, PubMed, ClinicalTrials.gov, or a peer-reviewed journal), your device opens that external site in your system browser under that publisher's own privacy policy."
                    }
                }

                section class="card doc-section" aria-labelledby="rights-children-contact" {
                    h2 id="rights-children-contact" {
                        span class="section-number" { "5" }
                        "California privacy rights (CalOPPA, CCPA/CPRA), children's privacy, and contact"
                    }
                    p {
                        strong { "CalOPPA, CCPA, and CPRA disclosures:" }
                        " Chairside engages in "
                        strong { "zero sale" }
                        " of personal information and "
                        strong { "zero sharing" }
                        " of personal information for cross-context behavioral advertising, and performs zero targeted advertising or cross-site tracking (Do Not Track and Global Privacy Control signals require no altered behavior because no tracking occurs). Because Chairside stores no reader accounts, reading histories, or personal profiles on our servers, you control and delete all local app state directly on your device, and you may email us to request deletion of any editorial support correspondence."
                    }
                    p {
                        strong { "Children's age threshold:" }
                        " Chairside is intended for general audiences aged "
                        strong { "13 and older" }
                        " (and "
                        strong { "16 and older" }
                        " in the EEA) and does not knowingly collect personal data from children under 13 (or under 16 in the EEA)."
                    }
                    p class="note-amber" {
                        strong { "Important: do not send Personal Health Information (PHI)." }
                        " If you contact "
                        a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                        " for accessibility feedback, source questions, or correction requests, "
                        strong {
                            "never include personal health information, diagnoses, medical records, lab results, or treatment details"
                        }
                        " in your message. Chairside is not a healthcare provider or HIPAA-covered entity, and email is not a clinical channel."
                    }
                }

                (medical_disclaimer_callout("privacy-disclaimer"))
            }
        }
    };

    render_public_shell(
        PublicRoute::Privacy,
        "Privacy Policy | Chairside",
        "Chairside Privacy Policy: zero user accounts, 100% on-device local Quiet Nod and bookmarks, zero analytics or tracking SDKs, and no user data shared with AI models.",
        assets,
        body,
    )
}

/// Renders `/editorial-standards` (`dist_site/editorial-standards.html` and
/// `dist_site/editorial-standards/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_editorial_standards_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        (document_hero(
            "Editorial standards",
            "Editorial & Clinical Verification Standards",
            html! {
                "Every story published in Chairside passes an auditable four-stage verification pipeline built to surface real, honestly bounded advances in human oncology and supportive care while filtering out hype, animal-only studies, and unverified claims."
            },
            None,
        ))

        ol class="pipeline pipeline-compact" aria-label="Verification stages" {
            li class="pipeline-step" {
                span class="step-number" aria-hidden="true" { "01" }
                h3 { "Tiered public sources" }
                p { "Regulators, peer-reviewed journals, trial registries, and oncology societies." }
            }
            li class="pipeline-step" {
                span class="step-number" aria-hidden="true" { "02" }
                h3 { "Hard exclusions" }
                p { "Animal-only, press-wire, paywall-teaser, and promotional items are removed." }
            }
            li class="pipeline-step" {
                span class="step-number" aria-hidden="true" { "03" }
                h3 { "Code checks and human sign-off" }
                p { "Deterministic numeric grounding, a rubric gate, and an editor's approval." }
            }
            li class="pipeline-step" {
                span class="step-number" aria-hidden="true" { "04" }
                h3 { "Ongoing monitoring" }
                p { "Retraction sweeps, source liveness checks, and dated corrections." }
            }
        }

        div class="doc-layout" {
            (document_toc(&[
                ("source-tiers", "Source registry"),
                ("hard-exclusions", "Pre-filters and exclusions"),
                ("drafting-signoff", "Drafting, verification, sign-off"),
                ("retractions-corrections", "Retractions and corrections"),
            ]))

            div class="doc-body" {
                section class="card doc-section" aria-labelledby="source-tiers" {
                    h2 id="source-tiers" {
                        span class="section-number" { "1" }
                        "Verified tiered public source registry"
                    }
                    p {
                        "Chairside is an independent editorial publication not affiliated with or endorsed by any government health agency (including FDA, NIH/NCI, EMA, MHRA, or Health Canada). Candidates enter our verification queue strictly through three defined public source tiers:"
                    }
                    ol class="tier-list" {
                        li {
                            strong { "Tier 1: Primary regulatory notices & official drug labels." }
                            " U.S. Food and Drug Administration (FDA) Press Releases and Oncology Approvals, FDA Biologics feeds, openFDA Drug Approvals API, and openFDA Drug Label enrichment."
                        }
                        li {
                            strong { "Tier 2: Peer-reviewed human clinical journals & trial registries." }
                            " PubMed E-utilities and Europe PMC REST APIs scoped to peer-reviewed clinical oncology and supportive-care journals (human Phase II/III trials, practice guidelines, and completed systematic reviews), completed Cochrane Oncology & Supportive Care systematic reviews (excluding uncompleted protocols), plus Crossref/Retraction Watch DOI integrity checks, Europe PMC PMID-to-NCT lookup, and ClinicalTrials.gov API v2 status and primary-outcome verification (quarantining "
                            code { "TERMINATED" }
                            " and "
                            code { "WITHDRAWN" }
                            " studies)."
                        }
                        li {
                            strong { "Tier 3: Oncology society discovery feeds." }
                            " National Cancer Institute (NCI) Cancer Currents & News Releases, European Society for Medical Oncology (ESMO) News, and Multinational Association of Supportive Care in Cancer (MASCC) updates. External society feeds act "
                            strong { "strictly as discovery signals" }
                            ": every item from a society feed must be grounded in its underlying primary peer-reviewed DOI/PMID or official regulatory approval notice before verification and publication."
                        }
                    }
                }

                section class="card doc-section" aria-labelledby="hard-exclusions" {
                    h2 id="hard-exclusions" {
                        span class="section-number" { "2" }
                        "Mandatory pre-filters and hard exclusions"
                    }
                    p {
                        "Items are automatically quarantined or rejected before reaching editorial review if they match any of these exclusions:"
                    }
                    ul class="exclusion-list" {
                        li {
                            "Animal-only (mouse, rat, xenograft) or in-vitro cell-line studies without human clinical patient markers."
                        }
                        li {
                            "Commercial press-release wires (such as PR Newswire, Business Wire, GlobeNewswire, or EurekAlert)."
                        }
                        li {
                            "Paywalled articles where only a promotional teaser is accessible or primary regulatory/trial endpoints cannot be verified."
                        }
                        li {
                            "Single-hospital promotional marketing or unverified alternative-medicine claims."
                        }
                        li {
                            "Risk-only or scare headlines with no constructive care or treatment relevance."
                        }
                    }
                }

                section class="card doc-section" aria-labelledby="drafting-signoff" {
                    h2 id="drafting-signoff" {
                        span class="section-number" { "3" }
                        "Automated first-pass drafting, numeric verification, and human sign-off"
                    }
                    ul {
                        li {
                            strong { "Public-source-only automated first-pass drafting:" }
                            " Automated first-pass drafting processes only public scientific metadata, open clinical-trial registries, and regulatory notices (never reader activity, preferences, or personal data), followed by deterministic numeric grounding validation and mandatory human editorial approval. Automated AI pre-drafting is restricted to public-domain regulatory and clinical records and open-access research, while closed-access journal citations are verified directly by a human editor without transmitting publisher prose to external model training."
                        }
                        li {
                            strong { "14-day post-decision purge of raw abstract text:" }
                            " Non-public-domain raw abstract text temporarily staged during drafting and human verification is purged automatically within 14 days after an editorial decision (approve, reject, or quarantine), leaving only Chairside's original plain-English summary, verification metadata, and factual primary-source citations ("
                            code { "primary_source_url" }
                            ", DOI, PMID, NCT ID)."
                        }
                        li {
                            strong { "Four-part code-enforced rubric gate:" }
                            " A structured Science Editor evaluation scores Evidence Stage, Human Relevance, Readability, and Constructive Hope (0 to 25 each). Candidates must pass code-enforced thresholds (composite score at least 76, Evidence Stage at least 15, Constructive Hope at least 18, and zero hard-fail flags)."
                        }
                        li {
                            strong { "Deterministic numeric & tone validation:" }
                            " Server-side code verifies every digit, percentage, hazard ratio complement, and sample size against the source text, mandates absolute metric pairing whenever relative risk reduction is cited, locks the primary source "
                            code { "https://" }
                            " URL verbatim to the ingested record, and rejects exaggeration, martial metaphors, or exclamation marks."
                        }
                        li {
                            strong { "Mandatory human editor approval:" }
                            " No automated output can publish directly. An allowlisted human editor inspects the primary source link, trial endpoint, sample size, limitations, and plain-English framing in The Editor workbench before approving any story into the live edition."
                        }
                    }
                    div class="gate-figures" aria-label="Rubric gate thresholds" role="group" {
                        p { span class="gate-value" { "76" } span class="gate-label" { "minimum composite score" } }
                        p { span class="gate-value" { "15" } span class="gate-label" { "minimum Evidence Stage" } }
                        p { span class="gate-value" { "18" } span class="gate-label" { "minimum Constructive Hope" } }
                        p { span class="gate-value" { "0" } span class="gate-label" { "hard-fail flags allowed" } }
                    }
                }

                section class="card doc-section" aria-labelledby="retractions-corrections" {
                    h2 id="retractions-corrections" {
                        span class="section-number" { "4" }
                        "Retraction monitoring and correction policy"
                    }
                    p {
                        "Published stories undergo recurring automated integrity sweeps against Crossref and Retraction Watch metadata (for DOIs) and HTTPS primary-source liveness probes. If a study is retracted, withdrawn, flagged with an expression of concern, or its source link goes dead, Chairside flags the story immediately out of active circulation."
                    }
                    p {
                        "When a human editor updates wording or trial context on a published story, Chairside records a transparent dated correction note visible directly inside the expanded reader card. To report an error or request a correction, email "
                        a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                        " (please do not include personal health information)."
                    }
                }

                (medical_disclaimer_callout("standards-disclaimer"))
            }
        }
    };

    render_public_shell(
        PublicRoute::EditorialStandards,
        "Editorial Standards | Chairside",
        "Chairside Editorial and Clinical Verification Standards: tiered public regulatory and peer-reviewed sources, public-metadata-only automated first-pass drafting, 14-day abstract purge, deterministic numeric verification, and mandatory human sign-off.",
        assets,
        body,
    )
}

/// Renders `/admin/index.html` with external `/admin/config.js` and `/admin/app.js` script tags
/// (zero inline `<script>` bodies, zero inline `<style>`, zero `on*=` attributes).
#[must_use]
pub fn render_admin_page(params: &AdminPageParams) -> String {
    let theme_hex = PaletteTokens::WARM_DARK.canvas.to_hex();
    let doc = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                meta http-equiv="Content-Security-Policy" content=(params.csp_content);
                meta name="referrer" content="no-referrer";
                meta name="chairside-supabase-url" content=(params.supabase_url);
                meta name="chairside-supabase-anon-key" content=(params.supabase_anon_key);
                meta name="chairside-admin-api-url" content=(params.admin_api_url);
                meta name="apple-mobile-web-app-capable" content="yes";
                meta name="apple-mobile-web-app-status-bar-style" content="black-translucent";
                meta name="apple-mobile-web-app-title" content="Chairside Editor";
                meta name="theme-color" content=(theme_hex);
                title { "The Editor \u{00B7} Chairside clinical review workbench" }
                link rel="icon" type="image/png" href=(params.favicon_href);
                link rel="stylesheet" href=(params.stylesheet_href);
            }
            body {
                header class="top" {
                    div class="top-row" {
                        div {
                            h1 class="wordmark" { "The Editor" }
                            p class="sub" {
                                "Chairside clinical review workbench. Verify endpoints, plain-English acronyms, and absolute metrics before publishing."
                            }
                        }
                        div class="session-controls" id="session-controls" hidden {
                            span class="session-email" id="session-email" {}
                            span class="aal-pill" id="session-aal-pill" hidden { "AAL2" }
                            button type="button" id="btn-signout" class="secondary-btn" { "Sign out" }
                        }
                    }

                    div class="demo-banner" id="demo-banner" role="status" hidden {
                        "DEMO MODE - NO CHANGES SAVED"
                    }

                    div class="status-strip" {
                        p class="mode" id="mode-line" { "Connecting to Chairside..." }
                        p class="quota" id="quota-line" hidden {}
                    }

                    nav class="tabs" id="workbench-tabs" role="tablist" aria-label="Editorial views" hidden {
                        button type="button" role="tab" id="tab-pending_review" data-tab="pending_review" aria-selected="true" class="tab is-active" { "Pending Review" }
                        button type="button" role="tab" id="tab-quarantined_auto" data-tab="quarantined_auto" aria-selected="false" class="tab" { "Quarantined (Auto)" }
                        button type="button" role="tab" id="tab-retraction_flagged" data-tab="retraction_flagged" aria-selected="false" class="tab" { "Retraction Flagged" }
                        button type="button" role="tab" id="tab-published" data-tab="published" aria-selected="false" class="tab" { "Published" }
                        button type="button" role="tab" id="tab-sources_health" data-tab="sources_health" aria-selected="false" class="tab" { "Sources Health" }
                    }
                }

                section class="auth-shell" id="auth-panel" aria-labelledby="auth-heading" hidden {
                    div class="auth-card" {
                        h2 id="auth-heading" { "Editor sign-in required" }
                        p class="auth-lead" {
                            "Sign in with an allowlisted Chairside editor account. Multi-factor TOTP (aal2) is enforced for editorial decisions."
                        }

                        form id="login-form" novalidate {
                            details class="config-drawer" id="supabase-config-drawer" {
                                summary { "Supabase project connection (HTTPS)" }
                                div class="field-group" {
                                    label for="supabase-url" { "Supabase URL" }
                                    input type="url" id="supabase-url" name="supabase_url" placeholder="https://your-project.supabase.co" autocomplete="url" autocorrect="off" autocapitalize="none" spellcheck="false" required;
                                }
                                div class="field-group" {
                                    label for="supabase-anon-key" { "Supabase anon key" }
                                    input type="text" id="supabase-anon-key" name="supabase_anon_key" placeholder="eyJ..." autocomplete="off" autocorrect="off" autocapitalize="none" spellcheck="false" required;
                                }
                                div class="field-group" {
                                    label for="admin-api-url" { "Admin API endpoint (same-origin default)" }
                                    input type="text" id="admin-api-url" name="admin_api_url" placeholder="/api/admin/stories" autocomplete="off" autocorrect="off" autocapitalize="none" spellcheck="false";
                                }
                            }

                            div class="field-group" {
                                label for="login-email" { "Editor email" }
                                input type="email" id="login-email" name="email" autocomplete="username" autocorrect="off" autocapitalize="none" spellcheck="false" enterkeyhint="next" required;
                            }

                            div class="field-group" {
                                label for="login-password" { "Password" }
                                div class="password-row" {
                                    input type="password" id="login-password" name="password" autocomplete="current-password" enterkeyhint="done";
                                    button type="button" id="toggle-password" class="secondary-btn" aria-pressed="false" aria-label="Show password" { "Show" }
                                }
                            }

                            div class="auth-actions" {
                                button type="submit" class="primary-btn" id="btn-password-signin" { "Sign in with password" }
                                button type="button" class="secondary-btn" id="btn-magic-link" { "Send email code / magic link" }
                            }
                        }

                        form id="email-otp-form" class="otp-box" novalidate {
                            h3 { "Email OTP code (Cloudflare Access safe)" }
                            p class="auth-lead" {
                                "Paste the 6-digit sign-in code from your Supabase email right here without relying on URL hash redirects."
                            }
                            div class="field-group" {
                                label for="email-otp-code" { "6-digit email sign-in code" }
                                input type="text" id="email-otp-code" name="email_otp_code" inputmode="numeric" autocomplete="one-time-code" pattern="\\d{6}" maxlength="6" placeholder="123456" enterkeyhint="done" required;
                            }
                            div class="auth-actions" {
                                button type="submit" class="secondary-btn" id="btn-verify-email-otp" { "Verify email code" }
                            }
                        }

                        form id="mfa-enroll-form" hidden novalidate {
                            h3 { "Set up two-factor authentication (TOTP)" }
                            p class="auth-lead" {
                                "Your editor account does not yet have a verified authenticator factor. Add this setup key to your authenticator app, then enter the 6-digit code."
                            }
                            div class="field-group" {
                                label for="mfa-enroll-secret" { "Authenticator manual setup key" }
                                div class="password-row" {
                                    input type="text" id="mfa-enroll-secret" name="mfa_enroll_secret" readonly spellcheck="false";
                                    button type="button" id="btn-copy-totp-secret" class="secondary-btn" { "Copy key" }
                                }
                            }
                            div class="field-group" {
                                label for="mfa-enroll-uri" { "Provisioning URI (otpauth)" }
                                div class="password-row" {
                                    input type="text" id="mfa-enroll-uri" name="mfa_enroll_uri" readonly spellcheck="false";
                                    button type="button" id="btn-copy-totp-uri" class="secondary-btn" { "Copy URI" }
                                }
                            }
                            div class="field-group" {
                                label for="mfa-enroll-code" { "6-digit authenticator code" }
                                input type="text" id="mfa-enroll-code" name="mfa_enroll_code" inputmode="numeric" autocomplete="one-time-code" pattern="\\d{6}" maxlength="6" enterkeyhint="done" required;
                            }
                            div class="auth-actions" {
                                button type="submit" class="primary-btn" id="btn-mfa-enroll-verify" { "Verify & enable TOTP" }
                                button type="button" id="btn-mfa-enroll-cancel" class="secondary-btn" { "Sign out" }
                            }
                        }

                        form id="mfa-form" hidden novalidate {
                            h3 { "Two-factor authentication (TOTP)" }
                            p class="auth-lead" {
                                "Enter the 6-digit verification code from your authenticator app to unlock editorial writes (aal2)."
                            }
                            div class="field-group" {
                                label for="mfa-code" { "6-digit authenticator code" }
                                input type="text" id="mfa-code" name="mfa_code" inputmode="numeric" autocomplete="one-time-code" pattern="\\d{6}" maxlength="6" enterkeyhint="done" required;
                            }
                            div class="auth-actions" {
                                button type="submit" class="primary-btn" id="btn-mfa-verify" { "Verify code" }
                                button type="button" id="btn-mfa-rechallenge" class="secondary-btn" { "New challenge" }
                                button type="button" id="btn-mfa-cancel" class="secondary-btn" { "Cancel" }
                            }
                        }

                        p class="auth-status" id="auth-status" role="status" aria-live="polite" {}
                    }
                }

                div class="workbench-notice" id="workbench-notice" role="status" aria-live="assertive" hidden {
                    span class="notice-text" id="workbench-notice-text" {}
                    button type="button" id="btn-dismiss-notice" class="notice-dismiss-btn" aria-label="Dismiss notification" { "Dismiss" }
                }

                div class="list-controls" id="list-controls" hidden {
                    div class="subfilter-wrap" id="published-subfilter-wrap" hidden {
                        label class="inline-label" for="archive-filter" { "Show status" }
                        select id="archive-filter" name="archive_filter" {
                            option value="published" { "Published (Live)" }
                            option value="archived" { "Archived" }
                            option value="rejected" { "Rejected (Human)" }
                        }
                    }
                    button type="button" id="btn-refresh" class="secondary-btn" { "Refresh" }
                    div class="pagination-controls" id="pagination-controls" {
                        button type="button" id="btn-prev-page" class="secondary-btn" { "Previous" }
                        span class="page-indicator" id="page-indicator" { "Page 1" }
                        button type="button" id="btn-next-page" class="secondary-btn" { "Next" }
                    }
                }

                div class="workbench-grid" id="workbench" hidden {
                    main class="queue-column" {
                        section id="queue" aria-label="Candidate stories" {}
                        section id="sources-health-section" aria-label="Sources health" hidden {}
                        p class="empty" id="empty" hidden { "Queue clear. Every story in this view has been reviewed." }
                    }

                    aside class="preview-column" id="preview-column" aria-label="Mobile reader preview" {
                        div class="preview-shell" {
                            div class="preview-header" {
                                span class="preview-kicker" { "Chairside Mobile Preview" }
                                div class="preview-toggle" role="group" aria-label="Preview layer" {
                                    button type="button" id="preview-layer1-btn" class="chip-btn is-active" aria-pressed="true" { "Layer 1" }
                                    button type="button" id="preview-layer2-btn" class="chip-btn" aria-pressed="false" { "Layer 2" }
                                }
                            }

                            div class="phone-frame" id="mobile-preview" {
                                p class="preview-placeholder" {
                                    "Select a story card to preview how it appears in the infusion-chair reader."
                                }
                            }
                        }
                    }
                }

                footer class="actions" id="action-bar" hidden {
                    div class="selected-banner" {
                        span class="selected-label" { "Active story:" }
                        span class="selected-title" id="selected-title" { "None selected" }
                    }
                    div class="action-buttons" id="actions-pending_review" {
                        button type="button" id="btn-save-draft" class="secondary-btn" { "Save Draft" }
                        button type="button" id="btn-reject" class="danger-btn" { "Reject" }
                        button type="button" id="btn-approve" class="primary" { "Approve" }
                    }
                    div class="action-buttons" id="actions-quarantined_auto" hidden {
                        button type="button" id="btn-rescue-quarantine" class="primary" { "Rescue to Review" }
                        button type="button" id="btn-reject-quarantine" class="danger-btn" { "Reject" }
                        button type="button" id="btn-dismiss-all-quarantine" class="danger-btn" { "Reject All Quarantined" }
                    }
                    div class="action-buttons" id="actions-retraction_flagged" hidden {
                        button type="button" id="btn-confirm-retraction" class="danger-btn" { "Confirm Retraction & Archive" }
                        button type="button" id="btn-clear-retraction" class="primary" { "Verified Clear (Restore)" }
                    }
                    div class="action-buttons" id="actions-published" hidden {
                        button type="button" id="btn-save-correction" class="primary" { "Save Edits & Correction" }
                        button type="button" id="btn-archive" class="danger-btn" { "Archive" }
                    }
                }

                dialog id="confirm-dialog" aria-labelledby="confirm-title" {
                    h2 id="confirm-title" class="dialog-title" { "Confirm editorial decision" }
                    p class="dialog-action-line" id="confirm-action-line" {}
                    div class="dialog-story-box" {
                        p class="dialog-story-meta" id="confirm-story-meta" {}
                        p class="dialog-story-headline" id="confirm-story-headline" {}
                    }
                    p class="dialog-warning" id="confirm-warning" hidden {}

                    div class="field-group" id="confirm-retraction-outcome-group" hidden {
                        label for="confirm-retraction-outcome" { "Retraction resolution" }
                        select id="confirm-retraction-outcome" name="retraction_outcome" {
                            option value="retracted" { "Retracted (journal notice or formal retraction)" }
                            option value="withdrawn" { "Withdrawn (accelerated approval / trial withdrawn)" }
                        }
                    }

                    div class="field-group" id="confirm-audit-note-group" hidden {
                        label for="confirm-audit-note" id="confirm-audit-note-label" { "Editorial audit note" }
                        textarea id="confirm-audit-note" name="audit_note" rows="3" placeholder="Document verification rationale, journal notice, or full-paper citation..." {}
                    }

                    p class="dialog-error" id="confirm-error" role="alert" hidden {}

                    form method="dialog" class="dialog-actions" {
                        button type="submit" value="cancel" id="confirm-cancel-btn" autofocus { "Cancel" }
                        button type="button" id="confirm-submit-btn" class="primary" { "Confirm" }
                    }
                }

                script src=(params.config_script_src) {}
                script src=(params.app_script_src) {}
            }
        }
    };

    let mut rendered = doc.into_string();
    rendered.push('\n');
    rendered
}
