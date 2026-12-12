//! Deterministic compile-time and generated-bundle hygiene verification (`--verify`) for `dist_site/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use chairside_types::{CANONICAL_EDITORIAL_EMAIL, CANONICAL_PUBLIC_ORIGIN};
use regex::Regex;

use crate::{SiteGenError, sha256_hex};

/// Options controlling generated `dist_site/` verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VerifyOptions {
    /// Set `true` only when an explicit `http://localhost` or `http://127.0.0.1`
    /// `ADMIN_API_URL` override was requested for local testing.
    pub allow_local_admin_override: bool,
}

/// Summary of verified files, routes, and local asset references in `dist_site/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport {
    pub checked_files: usize,
    pub checked_html_files: usize,
    pub checked_css_files: usize,
    pub verified_asset_references: usize,
}

const REQUIRED_DIST_FILES: &[&str] = &[
    "index.html",
    "privacy.html",
    "privacy/index.html",
    "editorial-standards.html",
    "editorial-standards/index.html",
    "styles.css",
    "_headers",
    "_redirects",
    "robots.txt",
    "favicon.png",
    "icons/Icon-192.png",
    "icons/Icon-512.png",
    "icons/Icon-maskable-192.png",
    "icons/Icon-maskable-512.png",
    "fonts/SourceSerif4.ttf",
    "fonts/AtkinsonHyperlegibleNext.ttf",
    "fonts/AtkinsonHyperlegibleMono.ttf",
    "fonts/OFL.txt",
    "admin/index.html",
    "admin/styles.css",
    "admin/config.js",
    "admin/app.js",
];

const PUBLIC_HTML_FILES: &[&str] = &[
    "index.html",
    "privacy.html",
    "privacy/index.html",
    "editorial-standards.html",
    "editorial-standards/index.html",
];

struct CompiledChecks {
    script_open: Regex,
    script_element: Regex,
    script_src_attr: Regex,
    style_open: Regex,
    inline_event_attr: Regex,
    inline_style_attr: Regex,
    pure_white_hex: Regex,
    html_tag_with_ref: Regex,
    attr_pair: Regex,
    css_url: Regex,
    legacy_chairside_ai: Regex,
    legacy_chairside_app: Regex,
    stale_preview_domain: Regex,
    localhost_leak: Regex,
    forbidden_dom_sink: Regex,
}

impl CompiledChecks {
    fn new() -> Result<Self, SiteGenError> {
        let compile = |pattern: &str| -> Result<Regex, SiteGenError> {
            Regex::new(pattern).map_err(|err| {
                SiteGenError::InvalidConfig(format!("failed to compile verifier regex: {err}"))
            })
        };

        Ok(Self {
            script_open: compile(r"(?i)<\s*script\b")?,
            script_element: compile(r"(?is)<\s*script\b([^>]*)>(.*?)<\s*/\s*script\s*>")?,
            script_src_attr: compile(r#"(?i)(?:^|\s)src\s*=\s*(?:"([^"]*)"|'([^']*)')"#)?,
            style_open: compile(r"(?i)<\s*style\b")?,
            inline_event_attr: compile(r"(?i)<[a-z][a-z0-9-]*\b[^>]*?\s+on[a-z0-9_-]+\s*=")?,
            inline_style_attr: compile(r"(?i)<[a-z][a-z0-9-]*\b[^>]*?\s+style\s*=")?,
            pure_white_hex: compile(r"(?i)#fff(?:fff)?\b")?,
            html_tag_with_ref: compile(r"(?is)<([a-z][a-z0-9-]*)\b([^>]*)>")?,
            attr_pair: compile(r#"([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#)?,
            css_url: compile(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s'"]+))\s*\)"#)?,
            legacy_chairside_ai: compile(r"(?i)\bchairside\.ai\b")?,
            legacy_chairside_app: compile(r"(?i)(?:^|[^.\w])chairside\.app\b")?,
            stale_preview_domain: compile(
                r"(?i)\b(?:pages\.dev|workers\.dev|netlify\.app|vercel\.app|herokuapp\.com)\b",
            )?,
            localhost_leak: compile(r"(?i)\b(?:localhost|127\.0\.0\.1)\b")?,
            forbidden_dom_sink: compile(
                r"(?i)\b(?:innerHTML|outerHTML|insertAdjacentHTML|setHTMLUnsafe)\b|\bdocument\.write\s*\(",
            )?,
        })
    }
}

/// Verifies every security, privacy, palette, domain, CSP, and asset-existence invariant
/// across a generated `dist_site/` directory using default production rules.
///
/// # Errors
///
/// Returns [`SiteGenError::VerificationFailed`] collecting all detected violations when any
/// hygiene check fails, or [`SiteGenError::Io`] on unexpected filesystem errors.
pub fn verify_dist_site(dist_dir: &Path) -> Result<VerificationReport, SiteGenError> {
    verify_dist_site_with_options(dist_dir, VerifyOptions::default())
}

/// Verifies a generated `dist_site/` directory with explicit [`VerifyOptions`].
///
/// # Errors
///
/// Returns [`SiteGenError::VerificationFailed`] collecting all detected violations when any
/// hygiene check fails.
pub fn verify_dist_site_with_options(
    dist_dir: &Path,
    options: VerifyOptions,
) -> Result<VerificationReport, SiteGenError> {
    let checks = CompiledChecks::new()?;
    let mut violations = Vec::new();

    if !dist_dir.is_dir() {
        return Err(SiteGenError::VerificationFailed(vec![format!(
            "output directory does not exist: {}",
            dist_dir.display()
        )]));
    }

    // 1. Required non-empty files check.
    for rel in REQUIRED_DIST_FILES {
        let full = dist_dir.join(rel);
        match fs::metadata(&full) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => {}
            Ok(meta) if meta.is_file() => {
                violations.push(format!("required output file is empty: {rel}"));
            }
            _ => {
                violations.push(format!("missing required output file: {rel}"));
            }
        }
    }

    // Collect all files deterministically.
    let mut all_files = Vec::new();
    collect_files_recursive(dist_dir, dist_dir, &mut all_files)?;
    all_files.sort();

    // Precompute SHA-256 digests of every file in dist_site for ?v=<hex> verification.
    let mut file_hashes = BTreeMap::new();
    for rel in &all_files {
        let bytes = fs::read(dist_dir.join(rel)).map_err(|source| SiteGenError::Io {
            path: dist_dir.join(rel),
            source,
        })?;
        file_hashes.insert(rel.clone(), sha256_hex(&bytes));
    }

    // 2. Clean-URL parity checks for /privacy and /editorial-standards.
    verify_identical_pair(
        dist_dir,
        "privacy.html",
        "privacy/index.html",
        &mut violations,
    );
    verify_identical_pair(
        dist_dir,
        "editorial-standards.html",
        "editorial-standards/index.html",
        &mut violations,
    );

    // 3. Public HTML zero-JS, zero-inline-attr, zero-pure-white, and canonical checks.
    for rel in PUBLIC_HTML_FILES {
        let path = dist_dir.join(rel);
        let Ok(html) = fs::read_to_string(&path) else {
            continue;
        };
        if checks.script_open.is_match(&html) {
            violations.push(format!(
                "public HTML route {rel} must contain zero <script tags"
            ));
        }
        if checks.style_open.is_match(&html) {
            violations.push(format!(
                "public HTML route {rel} must contain zero inline <style tags"
            ));
        }
        if checks.inline_event_attr.is_match(&html) {
            violations.push(format!(
                "public HTML route {rel} must contain zero inline on*= event attributes"
            ));
        }
        if checks.inline_style_attr.is_match(&html) {
            violations.push(format!(
                "public HTML route {rel} must contain zero inline style= attributes"
            ));
        }
        if checks.pure_white_hex.is_match(&html) {
            violations.push(format!(
                "public HTML route {rel} contains forbidden #fff/#ffffff hex literal"
            ));
        }
        if !html.contains(CANONICAL_PUBLIC_ORIGIN) {
            violations.push(format!(
                "public HTML route {rel} is missing canonical origin {CANONICAL_PUBLIC_ORIGIN}"
            ));
        }
        if !html.contains(CANONICAL_EDITORIAL_EMAIL) {
            violations.push(format!(
                "public HTML route {rel} is missing editorial contact {CANONICAL_EDITORIAL_EMAIL}"
            ));
        }
        if !html.to_ascii_lowercase().contains("#1a1715") {
            violations.push(format!(
                "public HTML route {rel} is missing Warm Dark #1A1715 theme-color token"
            ));
        }
    }

    // 4. /admin/index.html, /admin/config.js, and /admin/app.js security checks.
    let admin_html_path = dist_dir.join("admin/index.html");
    if let Ok(admin_html) = fs::read_to_string(&admin_html_path) {
        if checks.style_open.is_match(&admin_html) {
            violations.push(String::from(
                "admin/index.html must contain zero inline <style> tags",
            ));
        }
        if checks.inline_event_attr.is_match(&admin_html) {
            violations.push(String::from(
                "admin/index.html must contain zero inline on*= event attributes",
            ));
        }
        if checks.inline_style_attr.is_match(&admin_html) {
            violations.push(String::from(
                "admin/index.html must contain zero inline style= attributes",
            ));
        }
        if checks.pure_white_hex.is_match(&admin_html) {
            violations.push(String::from(
                "admin/index.html contains forbidden #fff/#ffffff hex literal",
            ));
        }

        let open_count = checks.script_open.find_iter(&admin_html).count();
        let mut closed_external_count = 0usize;
        let mut saw_config_js = false;
        let mut saw_app_js = false;

        for caps in checks.script_element.captures_iter(&admin_html) {
            let attrs = caps.get(1).map_or("", |m| m.as_str());
            let body = caps.get(2).map_or("", |m| m.as_str());
            if !body.trim().is_empty() {
                violations.push(String::from(
                    "admin/index.html contains an inline <script>...</script> body",
                ));
            }
            if let Some(src_caps) = checks.script_src_attr.captures(attrs) {
                let src = src_caps
                    .get(1)
                    .or_else(|| src_caps.get(2))
                    .map_or("", |m| m.as_str())
                    .trim();
                if src.is_empty() {
                    violations.push(String::from(
                        "admin/index.html contains a <script> tag with empty src attribute",
                    ));
                } else {
                    closed_external_count += 1;
                    let clean_src = strip_query_and_fragment(src).0;
                    if clean_src == "/admin/config.js" {
                        saw_config_js = true;
                    } else if clean_src == "/admin/app.js" {
                        saw_app_js = true;
                    }
                }
            } else {
                violations.push(String::from(
                    "admin/index.html contains a <script> tag without an external src attribute",
                ));
            }
        }

        if open_count != closed_external_count {
            violations.push(format!(
                "admin/index.html <script> tag mismatch: {open_count} opening tag(s) vs {closed_external_count} valid external <script src=...></script> tag(s)"
            ));
        }
        if !saw_config_js {
            violations.push(String::from(
                "admin/index.html must load external /admin/config.js",
            ));
        }
        if !saw_app_js {
            violations.push(String::from(
                "admin/index.html must load external /admin/app.js",
            ));
        }
    }

    for js_rel in ["admin/config.js", "admin/app.js"] {
        let js_path = dist_dir.join(js_rel);
        if let Ok(js) = fs::read_to_string(&js_path) {
            if checks.forbidden_dom_sink.is_match(&js) {
                violations.push(format!(
                    "{js_rel} contains forbidden HTML DOM sink usage (innerHTML/outerHTML/insertAdjacentHTML/setHTMLUnsafe/document.write)"
                ));
            }
            if checks.pure_white_hex.is_match(&js) {
                violations.push(format!(
                    "{js_rel} contains forbidden #fff/#ffffff hex literal"
                ));
            }
            if !js.contains("/api/admin/stories") && js_rel == "admin/app.js" {
                violations.push(String::from(
                    "admin/app.js must default editorial story requests to same-origin /api/admin/stories",
                ));
            }
            if js_rel == "admin/app.js"
                && (!js.contains("fetchOptions.redirect = \"manual\"")
                    || !js.contains("\"opaqueredirect\""))
            {
                violations.push(String::from(
                    "admin/app.js must stop same-origin /api/admin/* fetches at Cloudflare Access login redirects (redirect: \"manual\" + opaqueredirect check)",
                ));
            }
        }
    }

    // 5. robots.txt & _headers security policy verification.
    if let Ok(robots) = fs::read_to_string(dist_dir.join("robots.txt"))
        && !robots.contains("Disallow: /admin/")
    {
        violations.push(String::from("robots.txt must contain 'Disallow: /admin/'"));
    }

    if let Ok(headers_text) = fs::read_to_string(dist_dir.join("_headers")) {
        verify_headers_file(
            &headers_text,
            options.allow_local_admin_override,
            &mut violations,
        );
    }

    // 6. Sweep every HTML, CSS, JS, and text file for domain hygiene, palette tokens, and local asset existence.
    let mut checked_html_files = 0usize;
    let mut checked_css_files = 0usize;
    let mut verified_asset_references = 0usize;
    let mut saw_canonical_origin = false;
    let mut saw_editorial_email = false;

    for rel in &all_files {
        let full_path = dist_dir.join(rel);
        let ext = Path::new(rel)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let is_text = matches!(ext, "html" | "css" | "js" | "txt" | "json")
            || rel == "_headers"
            || rel == "_redirects";

        if !is_text {
            continue;
        }

        let content = fs::read_to_string(&full_path).map_err(|source| SiteGenError::Io {
            path: full_path.clone(),
            source,
        })?;

        if content.contains(CANONICAL_PUBLIC_ORIGIN) {
            saw_canonical_origin = true;
        }
        if content.contains(CANONICAL_EDITORIAL_EMAIL) {
            saw_editorial_email = true;
        }

        if checks.legacy_chairside_ai.is_match(&content) {
            violations.push(format!(
                "{rel} contains superseded legacy .ai domain variant"
            ));
        }
        if checks.legacy_chairside_app.is_match(&content) {
            violations.push(format!(
                "{rel} contains superseded bare .app domain variant (only com.readchairside.app is permitted)"
            ));
        }
        if checks.stale_preview_domain.is_match(&content) {
            violations.push(format!(
                "{rel} leaks a stale preview domain (pages.dev / workers.dev / netlify.app / vercel.app)"
            ));
        }
        // admin/app.js validates local dev overrides ("localhost" / "127.0.0.1") in safeAdminApiUrl,
        // so check localhost leaks on HTML, CSS, _headers, _redirects, robots.txt, and default config.js.
        if rel != "admin/app.js"
            && !options.allow_local_admin_override
            && checks.localhost_leak.is_match(&content)
        {
            violations.push(format!(
                "{rel} leaks a localhost or 127.0.0.1 address in production bundle"
            ));
        }

        if ext == "html" {
            checked_html_files += 1;
            verified_asset_references += verify_html_references(
                dist_dir,
                rel,
                &content,
                &checks,
                &file_hashes,
                &mut violations,
            );
        } else if ext == "css" {
            checked_css_files += 1;
            if checks.pure_white_hex.is_match(&content) {
                violations.push(format!("{rel} contains forbidden #fff/#ffffff hex literal"));
            }
            if rel == "styles.css" {
                let lower = content.to_ascii_lowercase();
                if !lower.contains("#1a1715") || !lower.contains("#efe8dc") {
                    violations.push(String::from(
                        "styles.css must preserve Warm Dark (#1A1715) and Warm Paper (#EFE8DC) canvas tokens",
                    ));
                }
                for family in [
                    "Source Serif 4",
                    "Atkinson Hyperlegible Next",
                    "Atkinson Hyperlegible Mono",
                ] {
                    if !content.contains(family) {
                        violations.push(format!(
                            "styles.css is missing offline @font-face family '{family}'"
                        ));
                    }
                }
            }
            verified_asset_references += verify_css_references(
                dist_dir,
                rel,
                &content,
                &checks,
                &file_hashes,
                &mut violations,
            );
        }
    }

    if !saw_canonical_origin {
        violations.push(format!(
            "dist_site contains zero occurrences of canonical origin {CANONICAL_PUBLIC_ORIGIN}"
        ));
    }
    if !saw_editorial_email {
        violations.push(format!(
            "dist_site contains zero occurrences of canonical contact {CANONICAL_EDITORIAL_EMAIL}"
        ));
    }

    if !violations.is_empty() {
        return Err(SiteGenError::VerificationFailed(violations));
    }

    Ok(VerificationReport {
        checked_files: all_files.len(),
        checked_html_files,
        checked_css_files,
        verified_asset_references,
    })
}

fn collect_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<String>,
) -> Result<(), SiteGenError> {
    let entries = fs::read_dir(current).map_err(|source| SiteGenError::Io {
        path: current.to_path_buf(),
        source,
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|source| SiteGenError::Io {
            path: current.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            collect_files_recursive(root, &path, out)?;
        } else if file_type.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(normalize_rel_slashes(rel));
        }
    }
    Ok(())
}

fn normalize_rel_slashes(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        if let Component::Normal(os) = comp {
            parts.push(os.to_string_lossy().into_owned());
        }
    }
    parts.join("/")
}

fn verify_identical_pair(dist_dir: &Path, a: &str, b: &str, violations: &mut Vec<String>) {
    if let (Ok(bytes_a), Ok(bytes_b)) = (fs::read(dist_dir.join(a)), fs::read(dist_dir.join(b)))
        && bytes_a != bytes_b
    {
        violations.push(format!(
            "clean-URL route mismatch: {a} and {b} do not have identical bytes"
        ));
    }
}

fn strip_query_and_fragment(raw: &str) -> (&str, Option<&str>) {
    let without_frag = raw.split('#').next().unwrap_or(raw);
    if let Some((path, query)) = without_frag.split_once('?') {
        (path, Some(query))
    } else {
        (without_frag, None)
    }
}

fn extract_version_hash(query: Option<&str>) -> Option<&str> {
    let q = query?;
    for pair in q.split('&') {
        if let Some(val) = pair.strip_prefix("v=") {
            return Some(val);
        }
    }
    None
}

fn resolve_local_dist_path(base_rel_file: &str, target_path: &str) -> Option<String> {
    let base_dir = Path::new(base_rel_file)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let joined: PathBuf = if let Some(stripped) = target_path.strip_prefix('/') {
        PathBuf::from(stripped)
    } else {
        base_dir.join(target_path)
    };

    let mut stack: Vec<String> = Vec::new();
    for comp in joined.components() {
        match comp {
            Component::Normal(part) => stack.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                stack.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(stack.join("/"))
}

fn verify_asset_exists_and_matches_hash(
    dist_dir: &Path,
    source_rel: &str,
    raw_ref: &str,
    resolved_rel: &str,
    query: Option<&str>,
    file_hashes: &BTreeMap<String, String>,
    violations: &mut Vec<String>,
) -> bool {
    if resolved_rel.is_empty() {
        violations.push(format!(
            "{source_rel} references empty asset path '{raw_ref}'"
        ));
        return false;
    }
    let full = dist_dir.join(resolved_rel);
    match fs::metadata(&full) {
        Ok(meta) if meta.is_file() && meta.len() > 0 => {
            if let Some(v_hash) = extract_version_hash(query) {
                let is_hex = v_hash.len() >= 8
                    && v_hash
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
                if !is_hex {
                    violations.push(format!(
                        "{source_rel} asset '{raw_ref}' has invalid ?v= digest '{v_hash}'"
                    ));
                    return false;
                }
                if let Some(actual) = file_hashes.get(resolved_rel)
                    && !actual.starts_with(v_hash)
                {
                    violations.push(format!(
                        "{source_rel} asset '{raw_ref}' digest '{v_hash}' does not match on-disk SHA-256 '{actual}'"
                    ));
                    return false;
                }
            }
            true
        }
        Ok(meta) if meta.is_file() => {
            violations.push(format!(
                "{source_rel} references empty file '{resolved_rel}' via '{raw_ref}'"
            ));
            false
        }
        _ => {
            violations.push(format!(
                "{source_rel} references missing local asset '{resolved_rel}' via '{raw_ref}'"
            ));
            false
        }
    }
}

fn verify_html_references(
    dist_dir: &Path,
    html_rel: &str,
    content: &str,
    checks: &CompiledChecks,
    file_hashes: &BTreeMap<String, String>,
    violations: &mut Vec<String>,
) -> usize {
    let mut verified_count = 0usize;

    for tag_caps in checks.html_tag_with_ref.captures_iter(content) {
        let tag_name = tag_caps
            .get(1)
            .map_or("", |m| m.as_str())
            .to_ascii_lowercase();
        let attrs_raw = tag_caps.get(2).map_or("", |m| m.as_str());

        let mut attrs = BTreeMap::new();
        for attr_caps in checks.attr_pair.captures_iter(attrs_raw) {
            let key = attr_caps
                .get(1)
                .map_or("", |m| m.as_str())
                .to_ascii_lowercase();
            let val = attr_caps
                .get(2)
                .or_else(|| attr_caps.get(3))
                .map_or("", |m| m.as_str());
            attrs.insert(key, val.to_owned());
        }

        for attr_name in ["href", "src"] {
            let Some(raw_val) = attrs.get(attr_name) else {
                continue;
            };
            let trimmed = raw_val.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("javascript:")
                || lower.starts_with("data:")
                || lower.starts_with("http://")
                || trimmed.starts_with("//")
            {
                violations.push(format!(
                    "{html_rel} contains unsafe or non-HTTPS URL '{trimmed}' on <{tag_name} {attr_name}=...>"
                ));
                continue;
            }
            if lower.starts_with("mailto:") || lower.starts_with("https://") {
                continue;
            }

            let (path_part, query_part) = strip_query_and_fragment(trimmed);
            let Some(resolved_rel) = resolve_local_dist_path(html_rel, path_part) else {
                violations.push(format!(
                    "{html_rel} contains escaping local path '{trimmed}'"
                ));
                continue;
            };

            let is_route_anchor = tag_name == "a"
                || (tag_name == "link"
                    && attrs
                        .get("rel")
                        .is_some_and(|r| r.eq_ignore_ascii_case("canonical")));

            if is_route_anchor {
                let candidates = if resolved_rel.is_empty() {
                    vec![String::from("index.html")]
                } else {
                    vec![
                        resolved_rel.clone(),
                        format!("{resolved_rel}.html"),
                        format!("{resolved_rel}/index.html"),
                    ]
                };
                let exists = candidates.iter().any(|cand| {
                    fs::metadata(dist_dir.join(cand)).is_ok_and(|m| m.is_file() && m.len() > 0)
                });
                if exists {
                    verified_count += 1;
                } else {
                    violations.push(format!(
                        "{html_rel} navigation link '{trimmed}' does not match any generated HTML route in dist_site"
                    ));
                }
            } else if verify_asset_exists_and_matches_hash(
                dist_dir,
                html_rel,
                trimmed,
                &resolved_rel,
                query_part,
                file_hashes,
                violations,
            ) {
                verified_count += 1;
            }
        }
    }

    verified_count
}

fn verify_css_references(
    dist_dir: &Path,
    css_rel: &str,
    content: &str,
    checks: &CompiledChecks,
    file_hashes: &BTreeMap<String, String>,
    violations: &mut Vec<String>,
) -> usize {
    let mut verified_count = 0usize;

    for caps in checks.css_url.captures_iter(content) {
        let raw_url = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map_or("", |m| m.as_str())
            .trim();
        if raw_url.is_empty() || raw_url.starts_with('#') {
            continue;
        }
        let lower = raw_url.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("data:")
            || lower.starts_with("javascript:")
            || raw_url.starts_with("//")
        {
            violations.push(format!(
                "{css_rel} contains forbidden external or inline CSS url('{raw_url}') (offline bundled assets required)"
            ));
            continue;
        }

        let (path_part, query_part) = strip_query_and_fragment(raw_url);
        let Some(resolved_rel) = resolve_local_dist_path(css_rel, path_part) else {
            violations.push(format!("{css_rel} contains escaping CSS url('{raw_url}')"));
            continue;
        };

        if verify_asset_exists_and_matches_hash(
            dist_dir,
            css_rel,
            raw_url,
            &resolved_rel,
            query_part,
            file_hashes,
            violations,
        ) {
            verified_count += 1;
        }
    }

    verified_count
}

#[derive(Debug, Default)]
struct HeaderBlockOps {
    ops: Vec<HeaderOp>,
}

#[derive(Debug)]
enum HeaderOp {
    Set(String, String),
    Detach(String),
}

fn parse_headers_blocks(headers_text: &str) -> Vec<(String, HeaderBlockOps)> {
    let mut blocks: Vec<(String, HeaderBlockOps)> = Vec::new();
    for raw_line in headers_text.lines() {
        let trimmed_end = raw_line.trim_end();
        let trimmed = trimmed_end.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let is_indented = raw_line.starts_with(' ') || raw_line.starts_with('\t');
        if !is_indented {
            blocks.push((trimmed.to_owned(), HeaderBlockOps::default()));
        } else if let Some((_, current)) = blocks.last_mut() {
            if let Some(detached) = trimmed.strip_prefix('!') {
                current
                    .ops
                    .push(HeaderOp::Detach(detached.trim().to_ascii_lowercase()));
            } else if let Some((name, val)) = trimmed.split_once(':') {
                current.ops.push(HeaderOp::Set(
                    name.trim().to_ascii_lowercase(),
                    val.trim().to_owned(),
                ));
            }
        }
    }
    blocks
}

fn pattern_matches_path(pattern: &str, path: &str) -> bool {
    if pattern == path || pattern == "/*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return path.starts_with(prefix);
    }
    false
}

fn effective_headers_for_path(
    blocks: &[(String, HeaderBlockOps)],
    path: &str,
) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (pattern, block) in blocks {
        if !pattern_matches_path(pattern, path) {
            continue;
        }
        for op in &block.ops {
            match op {
                HeaderOp::Detach(name) => {
                    map.remove(name);
                }
                HeaderOp::Set(name, val) => {
                    map.entry(name.clone()).or_default().push(val.clone());
                }
            }
        }
    }
    map
}

fn verify_headers_file(
    headers_text: &str,
    allow_local_admin_override: bool,
    violations: &mut Vec<String>,
) {
    let blocks = parse_headers_blocks(headers_text);
    let declared_patterns: BTreeSet<&str> = blocks.iter().map(|(p, _)| p.as_str()).collect();

    for required_pattern in [
        "/*",
        "/",
        "/privacy",
        "/editorial-standards",
        "/admin",
        "/admin/*",
    ] {
        if !declared_patterns.contains(required_pattern) {
            violations.push(format!(
                "_headers is missing required route block '{required_pattern}'"
            ));
        }
    }

    for public_route in [
        "/",
        "/index.html",
        "/privacy",
        "/privacy/",
        "/privacy/index.html",
        "/privacy.html",
        "/editorial-standards",
        "/editorial-standards/",
        "/editorial-standards/index.html",
        "/editorial-standards.html",
    ] {
        let effective = effective_headers_for_path(&blocks, public_route);
        let csp = effective
            .get("content-security-policy")
            .map(|vals| vals.join("; "))
            .unwrap_or_default();
        if !csp.contains("default-src 'none'") || !csp.contains("script-src 'none'") {
            violations.push(format!(
                "_headers must enforce default-src 'none' and script-src 'none' on public route '{public_route}'"
            ));
        }
    }

    for admin_route in ["/admin", "/admin/index.html", "/admin/app.js"] {
        let effective = effective_headers_for_path(&blocks, admin_route);
        let csp = effective
            .get("content-security-policy")
            .map(|vals| vals.join("; "))
            .unwrap_or_default();

        for directive in [
            "default-src 'none'",
            "script-src 'self'",
            "style-src 'self'",
            "font-src 'self'",
            "frame-ancestors 'none'",
            "object-src 'none'",
        ] {
            if !csp.contains(directive) {
                violations.push(format!(
                    "_headers CSP on '{admin_route}' is missing '{directive}'"
                ));
            }
        }

        let has_valid_connect_src = csp.split(';').map(str::trim).any(|dir| {
            dir.starts_with("connect-src 'self' ")
                && (dir.contains("https://")
                    || (allow_local_admin_override && dir.contains("http://")))
        });
        if !has_valid_connect_src {
            violations.push(format!(
                "_headers CSP on '{admin_route}' must set connect-src 'self' with an HTTPS Supabase origin"
            ));
        }

        let xfo = effective
            .get("x-frame-options")
            .map(|v| v.join(", "))
            .unwrap_or_default();
        if xfo != "DENY" {
            violations.push(format!(
                "_headers on '{admin_route}' must resolve X-Frame-Options to single 'DENY' (got '{xfo}')"
            ));
        }

        let xcto = effective
            .get("x-content-type-options")
            .map(|v| v.join(", "))
            .unwrap_or_default();
        if xcto != "nosniff" {
            violations.push(format!(
                "_headers on '{admin_route}' must resolve X-Content-Type-Options to single 'nosniff' (got '{xcto}')"
            ));
        }

        let referrer = effective
            .get("referrer-policy")
            .map(|v| v.join(", "))
            .unwrap_or_default();
        if referrer != "no-referrer" {
            violations.push(format!(
                "_headers on '{admin_route}' must resolve Referrer-Policy to 'no-referrer' (got '{referrer}')"
            ));
        }

        let cache = effective
            .get("cache-control")
            .map(|v| v.join(", "))
            .unwrap_or_default();
        if !cache.contains("no-store") {
            violations.push(format!(
                "_headers on '{admin_route}' must enforce Cache-Control: no-store (got '{cache}')"
            ));
        }
    }
}
