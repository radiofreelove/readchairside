//! Compile-time HTML-escaped `maud` templates for Chairside's zero-JavaScript public routes
//! (`/`, `/privacy`, `/editorial-standards`) and the `/admin/` Clinical Review Workbench shell.

use chairside_types::{
    CANONICAL_EDITORIAL_EMAIL, CANONICAL_IOS_BUNDLE_ID, CANONICAL_PUBLIC_ORIGIN, PaletteTokens,
};
use maud::{DOCTYPE, Markup, html};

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
            p {
                "Chairside is not a medical device and does not diagnose, treat, cure, or prevent any medical condition. Chairside shares plain-language summaries of published cancer research for informational reading only. Always discuss treatments, clinical trials, and side effects with your oncologist or care team before making any care decisions."
            }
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

fn render_public_shell(
    route: PublicRoute,
    title: &str,
    description: &str,
    assets: &PublicAssetUrls,
    main_content: Markup,
    full_footer_tagline: bool,
) -> String {
    let theme_hex = PaletteTokens::WARM_DARK.canvas.to_hex();
    let canonical = route.canonical_url();
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");

    let doc = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0, viewport-fit=cover";
                meta name="color-scheme" content="dark light";
                meta name="theme-color" content=(theme_hex);
                meta name="description" content=(description);
                title { (title) }
                link rel="canonical" href=(canonical);
                link rel="icon" type="image/png" href=(assets.favicon_href);
                link rel="apple-touch-icon" href=(assets.apple_touch_icon_href);
                link rel="stylesheet" href=(assets.stylesheet_href);
            }
            body {
                div class="site-shell" {
                    a href="#main-content" class="skip-link visually-hidden" { "Skip to main content" }

                    header class="site-header" {
                        div class="brand-row" {
                            img src=(assets.brand_icon_src) alt="" width="48" height="48" class="brand-mark";
                            div {
                                p class="brand-title" { "Chairside" }
                                p class="brand-tagline" { "Calm, vetted clinical reading for infusion days" }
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

                    main {
                        (main_content)
                    }

                    footer class="site-footer" {
                        p {
                            @if full_footer_tagline {
                                "Chairside \u{00B7} Independent clinical reading companion \u{00B7} "
                            } @else {
                                "Chairside \u{00B7} "
                            }
                            a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                        }
                        ul class="footer-links" {
                            li { a href="/" { "Overview" } }
                            li { a href="/editorial-standards" { "Editorial Standards" } }
                            li { a href="/privacy" { "Privacy Policy" } }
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

/// Renders `/` (`dist_site/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_home_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        h1 id="main-content" tabindex="-1" {
            "Quiet, verified updates when you want steady company"
        }
        p class="lead" {
            "Chairside delivers a short, finite daily edition of verified human cancer treatment approvals, clinical trial results, and supportive-care research. Each edition stops cleanly after six stories so reading never turns into an endless scroll."
        }

        section class="card" aria-labelledby="designed-for-rest" {
            h2 id="designed-for-rest" { "Built for low energy and quiet focus" }
            ul {
                li {
                    strong { "Finite by design:" }
                    " At most six verified stories per edition, ending on a clear resting card."
                }
                li {
                    strong { "No accounts or tracking:" }
                    " Open the app and read immediately with zero registration, zero analytics, and zero ads."
                }
                li {
                    strong { "Discreet on your home screen:" }
                    " The app icon and warm dark paper palette avoid harsh white glare and clinical branding."
                }
                li {
                    strong { "Plain-English clarity:" }
                    " Every card leads with a short takeaway, followed by study limits, sample size, and a direct link to the primary source."
                }
            }
        }

        section class="card" aria-labelledby="how-verified" {
            h2 id="how-verified" { "How every story is verified" }
            p {
                "Every published item starts from official regulatory announcements, peer-reviewed human oncology and supportive-care journals, completed systematic reviews, or major oncology society releases. Automated checks verify numbers against the source text and exclude animal-only studies, press-release wires, and alternative-medicine claims before a human editor reviews and approves each story."
            }
            div class="link-row" {
                a href="/editorial-standards" class="btn-link" { "Read Editorial Standards" }
                a href="/privacy" class="btn-link" { "Read Privacy Policy" }
            }
        }

        (medical_disclaimer_callout("medical-disclaimer-heading"))

        section class="card" aria-labelledby="contact-heading" {
            h2 id="contact-heading" { "Editorial support and corrections" }
            p {
                "For reader support, accessibility feedback, source questions, or correction requests, write directly to our editorial desk at "
                a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
                "."
            }
        }
    };

    render_public_shell(
        PublicRoute::Overview,
        "Chairside | Calm clinical reading for infusion days",
        "Chairside is a calm, finite daily reader of vetted clinical oncology and supportive-care advances for people sitting in infusion chairs.",
        assets,
        body,
        true,
    )
}

/// Renders `/privacy` (`dist_site/privacy.html` and `dist_site/privacy/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_privacy_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        h1 id="main-content" tabindex="-1" { "Privacy Policy" }
        p class="meta-note" {
            "Effective date: December 8, 2026 \u{00B7} Publisher & Data Controller: Chairside Editorial Desk (United States) \u{00B7} Contact: "
            a href=(mailto) { (CANONICAL_EDITORIAL_EMAIL) }
        }
        p class="lead" {
            "Chairside is built so people going through cancer treatment can read vetted clinical science privately without creating an account, sharing health diagnoses, or being tracked across apps and websites."
        }

        section class="card" aria-labelledby="controller-no-collection" {
            h2 id="controller-no-collection" {
                "1. Publisher, data controller, and no personal data collected"
            }
            p {
                strong { "Publisher and Data Controller:" }
                " Chairside Editorial Desk ("
                a href=(CANONICAL_PUBLIC_ORIGIN) { (CANONICAL_PUBLIC_ORIGIN) }
                "), an independent United States-based digital publication, is the publisher and data controller for the public website "
                code { "readchairside.com" }
                " and the Chairside mobile application ("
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
                    " Chairside never reads your device advertising ID (IDFA/AAID), precise location, contacts, or HealthKit records."
                }
            }
        }

        section class="card" aria-labelledby="on-device-storage" {
            h2 id="on-device-storage" {
                "2. 100% on-device storage, local Quiet Nod, and platform backup behavior"
            }
            p {
                "Every personal preference and reading action in Chairside stays "
                strong { "100% local on your device" }
                " with zero telemetry, zero analytics, and zero RPC transmission to any server:"
            }
            ul {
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
                "The five preference and reading-state keys above are stored in platform local storage (iOS "
                code { "NSUserDefaults" }
                " under Apple privacy reason "
                code { "CA92.1" }
                ", and Android "
                code { "SharedPreferences" }
                "), and "
                code { "chairside_cached_edition_v2.json" }
                " is stored in the app cache/temporary directory. None of these keys or cache files are ever transmitted off-device."
            }
            p {
                strong { "Platform Backup Behavior (Android and iOS):" }
                " On Android, Chairside explicitly disables automatic cloud backup and device-to-device data extraction for all local preferences, files, and databases ("
                code { "android:allowBackup=\"false\"" }
                ", "
                code { "android:fullBackupContent=\"false\"" }
                ", and "
                code { "android:dataExtractionRules=\"@xml/data_extraction_rules\"" }
                " excluding "
                code { "sharedpref" }
                ", "
                code { "file" }
                ", and "
                code { "database" }
                ") so your topic filters, local Quiet Nods, bookmarks, snapshots, visit notes, and edition cache never leave your device. On iOS, the temporary offline edition cache file ("
                code { "chairside_cached_edition_v2.json" }
                ") resides in the app temporary/cache directory excluded from iCloud Backup, and Chairside never syncs local state to Chairside servers; Apple iOS may still include "
                code { "NSUserDefaults" }
                " app preferences in encrypted "
                strong { "iCloud Device Backup" }
                " if you have iCloud Backup enabled, and you can exclude Chairside at any time under "
                strong { "iOS Settings > [Your Name] > iCloud > iCloud Backup" }
                ". Deleting the app removes this local state from your device."
            }
        }

        section class="card" aria-labelledby="ai-models" {
            h2 id="ai-models" { "3. Zero user data shared with AI models" }
            p {
                "Chairside runs automated language-model drafting offline on public-domain and open-access clinical sources on the editorial backend solely to prepare initial plain-English drafts before human science-editor review. Readers never interact with an AI chat model, and zero user, device, reading, filter, or note data is ever sent to any AI model or third-party API."
            }
        }

        section class="card" aria-labelledby="infrastructure-handling" {
            h2 id="infrastructure-handling" {
                "4. Infrastructure log processing and /admin/ editor authentication"
            }
            p {
                strong { "Cloudflare and Supabase transient logs:" }
                " The Chairside mobile app issues a single unparameterized, unauthenticated read-only HTTPS "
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
                " and never affects mobile app readers or public "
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

        section class="card" aria-labelledby="rights-children-contact" {
            h2 id="rights-children-contact" {
                "5. California privacy rights (CalOPPA, CCPA/CPRA), children's privacy, and contact"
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
            p {
                strong { "Important \u{2014} Do not send Personal Health Information (PHI):" }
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
    };

    render_public_shell(
        PublicRoute::Privacy,
        "Privacy Policy | Chairside",
        "Chairside Privacy Policy: zero user accounts, 100% on-device local Quiet Nod and bookmarks, zero analytics or tracking SDKs, and no user data shared with AI models.",
        assets,
        body,
        false,
    )
}

/// Renders `/editorial-standards` (`dist_site/editorial-standards.html` and
/// `dist_site/editorial-standards/index.html`) as zero-JavaScript static HTML.
#[must_use]
pub fn render_editorial_standards_page(assets: &PublicAssetUrls) -> String {
    let mailto = format!("mailto:{CANONICAL_EDITORIAL_EMAIL}");
    let body = html! {
        h1 id="main-content" tabindex="-1" { "Editorial & Clinical Verification Standards" }
        p class="lead" {
            "Every story published in Chairside passes an auditable four-stage verification pipeline built to surface real, honestly bounded advances in human oncology and supportive care while filtering out hype, animal-only studies, and unverified claims."
        }

        section class="card" aria-labelledby="source-tiers" {
            h2 id="source-tiers" { "1. Verified tiered public source registry" }
            p {
                "Chairside is an independent editorial publication not affiliated with or endorsed by any government health agency (including FDA, NIH/NCI, EMA, MHRA, or Health Canada). Candidates enter our verification queue strictly through three defined public source tiers:"
            }
            ol {
                li {
                    strong { "Tier 1 \u{2014} Primary regulatory notices & official drug labels:" }
                    " U.S. Food and Drug Administration (FDA) Press Releases and Oncology Approvals, FDA Biologics feeds, openFDA Drug Approvals API, and openFDA Drug Label enrichment."
                }
                li {
                    strong { "Tier 2 \u{2014} Peer-reviewed human clinical journals & trial registries:" }
                    " PubMed E-utilities and Europe PMC REST APIs scoped to peer-reviewed clinical oncology and supportive-care journals (human Phase II/III trials, practice guidelines, and completed systematic reviews), completed Cochrane Oncology & Supportive Care systematic reviews (excluding uncompleted protocols), plus Crossref/Retraction Watch DOI integrity checks, Europe PMC PMID-to-NCT lookup, and ClinicalTrials.gov API v2 status and primary-outcome verification (quarantining "
                    code { "TERMINATED" }
                    " and "
                    code { "WITHDRAWN" }
                    " studies)."
                }
                li {
                    strong { "Tier 3 \u{2014} Oncology society discovery feeds:" }
                    " National Cancer Institute (NCI) Cancer Currents & News Releases, European Society for Medical Oncology (ESMO) News, and Multinational Association of Supportive Care in Cancer (MASCC) updates. External society feeds act "
                    strong { "strictly as discovery signals" }
                    ": every item from a society feed must be grounded in its underlying primary peer-reviewed DOI/PMID or official regulatory approval notice before verification and publication."
                }
            }
        }

        section class="card" aria-labelledby="hard-exclusions" {
            h2 id="hard-exclusions" { "2. Mandatory pre-filters and hard exclusions" }
            p {
                "Items are automatically quarantined or rejected before reaching editorial review if they match any of these exclusions:"
            }
            ul {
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

        section class="card" aria-labelledby="drafting-signoff" {
            h2 id="drafting-signoff" {
                "3. Automated first-pass drafting, numeric verification, and human sign-off"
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
        }

        section class="card" aria-labelledby="retractions-corrections" {
            h2 id="retractions-corrections" {
                "4. Retraction monitoring and correction policy"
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
    };

    render_public_shell(
        PublicRoute::EditorialStandards,
        "Editorial Standards | Chairside",
        "Chairside Editorial and Clinical Verification Standards: tiered public regulatory and peer-reviewed sources, public-metadata-only automated first-pass drafting, 14-day abstract purge, deterministic numeric verification, and mandatory human sign-off.",
        assets,
        body,
        false,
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
