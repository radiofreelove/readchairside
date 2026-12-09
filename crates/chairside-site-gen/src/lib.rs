#![forbid(unsafe_code)]

//! Static zero-JS public site (`/`, `/privacy`, `/editorial-standards`) and `/admin/` workbench bundler.

pub mod templates;
pub mod verify;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use chairside_types::PaletteTokens;
use sha2::{Digest, Sha256};
use url::Url;

pub use templates::{
    AdminPageParams, PublicAssetUrls, PublicRoute, render_admin_page,
    render_editorial_standards_page, render_home_page, render_privacy_page,
};
pub use verify::{
    VerificationReport, VerifyOptions, verify_dist_site, verify_dist_site_with_options,
};

/// Canonical public origin embedded in generated metadata.
pub const PUBLIC_ORIGIN: &str = chairside_types::CANONICAL_PUBLIC_ORIGIN;

/// Canonical editorial contact email embedded in public pages.
pub const EDITORIAL_EMAIL: &str = chairside_types::CANONICAL_EDITORIAL_EMAIL;

/// Canonical zero-JS public routes served under `script-src 'none'`.
pub const PUBLIC_ZERO_JS_ROUTES: [&str; 3] = ["/", "/privacy", "/editorial-standards"];

/// Default output bundle directory for Cloudflare Workers Static Assets.
pub const DEFAULT_DIST_DIR: &str = "dist_site";

/// Default same-origin Cloudflare Worker endpoint for `/admin/` editorial story operations.
pub const DEFAULT_ADMIN_API_URL: &str = "/api/admin/stories";

/// Structured error returned by `chairside-site-gen` build and verification pipelines.
#[derive(Debug)]
pub enum SiteGenError {
    /// Filesystem read/write failure with path context.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// Invalid CLI flag or runtime configuration value.
    InvalidConfig(String),
    /// Missing or invalid source asset in the workspace.
    InvalidAsset(String),
    /// One or more generated `dist_site/` hygiene assertions failed.
    VerificationFailed(Vec<String>),
}

impl fmt::Display for SiteGenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(f, "I/O error at {}: {source}", path.display())
            }
            Self::InvalidConfig(msg) => write!(f, "invalid site configuration: {msg}"),
            Self::InvalidAsset(msg) => write!(f, "invalid source asset: {msg}"),
            Self::VerificationFailed(violations) => {
                writeln!(
                    f,
                    "dist_site verification failed with {} violation(s):",
                    violations.len()
                )?;
                for (idx, item) in violations.iter().enumerate() {
                    writeln!(f, "  {}. {item}", idx + 1)?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for SiteGenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::InvalidConfig(_) | Self::InvalidAsset(_) | Self::VerificationFailed(_) => None,
        }
    }
}

/// Public runtime configuration written into external `/admin/config.js` (never inline `<script>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRuntimeConfig {
    pub supabase_url: String,
    pub supabase_anon_key: String,
    pub admin_api_url: String,
}

impl Default for AdminRuntimeConfig {
    fn default() -> Self {
        Self {
            supabase_url: String::new(),
            supabase_anon_key: String::new(),
            admin_api_url: String::from(DEFAULT_ADMIN_API_URL),
        }
    }
}

impl AdminRuntimeConfig {
    /// Loads optional public `/admin/` runtime configuration from `SUPABASE_URL`,
    /// `SUPABASE_ANON_KEY`, and `ADMIN_API_URL` environment variables.
    #[must_use]
    pub fn from_env() -> Self {
        let supabase_url = std::env::var("SUPABASE_URL").unwrap_or_default();
        let supabase_anon_key = std::env::var("SUPABASE_ANON_KEY").unwrap_or_default();
        let admin_api_url = std::env::var("ADMIN_API_URL")
            .ok()
            .filter(|val| !val.trim().is_empty())
            .unwrap_or_else(|| String::from(DEFAULT_ADMIN_API_URL));
        Self {
            supabase_url,
            supabase_anon_key,
            admin_api_url,
        }
    }

    /// Validates and normalizes all runtime configuration fields.
    ///
    /// # Errors
    ///
    /// Returns [`SiteGenError::InvalidConfig`] if `supabase_url` is not a valid `https://` URL,
    /// `supabase_anon_key` contains control characters, or `admin_api_url` is neither a safe
    /// same-origin path (`/api/...`) nor a valid `https://` (or explicit `http://localhost` /
    /// `http://127.0.0.1` local test) endpoint.
    pub fn validated(&self) -> Result<Self, SiteGenError> {
        let trimmed_supabase = self.supabase_url.trim().trim_end_matches('/');
        let normalized_supabase = if trimmed_supabase.is_empty() {
            String::new()
        } else {
            let parsed = Url::parse(trimmed_supabase).map_err(|err| {
                SiteGenError::InvalidConfig(format!("invalid SUPABASE_URL: {err}"))
            })?;
            if parsed.scheme() != "https" || parsed.host_str().is_none() {
                return Err(SiteGenError::InvalidConfig(String::from(
                    "SUPABASE_URL must use https:// with a valid hostname",
                )));
            }
            if !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err(SiteGenError::InvalidConfig(String::from(
                    "SUPABASE_URL must not contain credentials, query parameters, or fragments",
                )));
            }
            trimmed_supabase.to_owned()
        };

        let trimmed_key = self.supabase_anon_key.trim();
        if trimmed_key.chars().any(char::is_control) {
            return Err(SiteGenError::InvalidConfig(String::from(
                "SUPABASE_ANON_KEY must not contain control characters",
            )));
        }

        let raw_admin = self.admin_api_url.trim();
        let normalized_admin = if raw_admin.is_empty() {
            String::from(DEFAULT_ADMIN_API_URL)
        } else if raw_admin.starts_with('/') && !raw_admin.starts_with("//") {
            if raw_admin
                .chars()
                .any(|c| c.is_control() || c.is_whitespace())
            {
                return Err(SiteGenError::InvalidConfig(String::from(
                    "ADMIN_API_URL relative path must not contain whitespace or control characters",
                )));
            }
            let stripped = raw_admin.trim_end_matches('/');
            if stripped.is_empty() {
                String::from("/")
            } else {
                stripped.to_owned()
            }
        } else {
            let parsed = Url::parse(raw_admin).map_err(|err| {
                SiteGenError::InvalidConfig(format!("invalid ADMIN_API_URL: {err}"))
            })?;
            let is_https = parsed.scheme() == "https" && parsed.host_str().is_some();
            let is_local_override = parsed.scheme() == "http"
                && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"));
            if !is_https && !is_local_override {
                return Err(SiteGenError::InvalidConfig(String::from(
                    "ADMIN_API_URL must be a same-origin '/...' path, an https:// URL, or http://localhost for local testing",
                )));
            }
            if !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err(SiteGenError::InvalidConfig(String::from(
                    "ADMIN_API_URL must not contain credentials, query parameters, or fragments",
                )));
            }
            raw_admin.trim_end_matches('/').to_owned()
        };

        Ok(Self {
            supabase_url: normalized_supabase,
            supabase_anon_key: trimmed_key.to_owned(),
            admin_api_url: normalized_admin,
        })
    }

    /// Returns `true` when `admin_api_url` uses an explicit `http://localhost` or
    /// `http://127.0.0.1` local test override.
    #[must_use]
    pub fn uses_local_http_override(&self) -> bool {
        Url::parse(&self.admin_api_url).is_ok_and(|u| {
            u.scheme() == "http" && matches!(u.host_str(), Some("localhost" | "127.0.0.1"))
        })
    }

    /// Computes the exact CSP `connect-src` directive for `/admin` and `/admin/*`.
    ///
    /// Uses `connect-src 'self' https://*.supabase.co` when `supabase_url` is unset, or locks
    /// to the exact configured `SUPABASE_URL` origin when provided.
    ///
    /// # Errors
    ///
    /// Returns [`SiteGenError::InvalidConfig`] if URL parsing fails.
    pub fn connect_src_directive(&self) -> Result<String, SiteGenError> {
        let valid = self.validated()?;
        let mut sources = vec![String::from("'self'")];

        if valid.supabase_url.is_empty() {
            sources.push(String::from("https://*.supabase.co"));
        } else {
            let parsed = Url::parse(&valid.supabase_url).map_err(|err| {
                SiteGenError::InvalidConfig(format!("invalid SUPABASE_URL: {err}"))
            })?;
            let origin = format_origin(&parsed)?;
            if !sources.contains(&origin) {
                sources.push(origin);
            }
        }

        if !valid.admin_api_url.starts_with('/') {
            let parsed = Url::parse(&valid.admin_api_url).map_err(|err| {
                SiteGenError::InvalidConfig(format!("invalid ADMIN_API_URL: {err}"))
            })?;
            let origin = format_origin(&parsed)?;
            if !sources.contains(&origin) {
                sources.push(origin);
            }
        }

        Ok(format!("connect-src {}", sources.join(" ")))
    }

    /// Serializes `/admin/config.js` as a strict external JavaScript file with JSON-escaped literals.
    ///
    /// # Errors
    ///
    /// Returns [`SiteGenError::InvalidConfig`] if validation or JSON escaping fails.
    pub fn render_external_config_js(&self) -> Result<String, SiteGenError> {
        let valid = self.validated()?;
        let supabase_url_json = safe_js_string_literal(&valid.supabase_url)?;
        let anon_key_json = safe_js_string_literal(&valid.supabase_anon_key)?;
        let admin_api_json = safe_js_string_literal(&valid.admin_api_url)?;

        Ok(format!(
            "\"use strict\";\n\n// Generated by chairside-site-gen. External script only (script-src 'self').\nwindow.__CHAIRSIDE_ADMIN_CONFIG__ = Object.freeze({{\n  supabaseUrl: {supabase_url_json},\n  supabaseAnonKey: {anon_key_json},\n  adminApiUrl: {admin_api_json}\n}});\n"
        ))
    }
}

fn format_origin(url: &Url) -> Result<String, SiteGenError> {
    let host = url.host_str().ok_or_else(|| {
        SiteGenError::InvalidConfig(String::from("URL is missing a valid hostname"))
    })?;
    if let Some(port) = url.port() {
        Ok(format!("{}://{host}:{port}", url.scheme()))
    } else {
        Ok(format!("{}://{host}", url.scheme()))
    }
}

fn safe_js_string_literal(value: &str) -> Result<String, SiteGenError> {
    let encoded = serde_json::to_string(value).map_err(|err| {
        SiteGenError::InvalidConfig(format!("failed to encode JS string literal: {err}"))
    })?;
    Ok(encoded.replace('<', "\\u003c").replace('>', "\\u003e"))
}

/// Complete configuration for building `dist_site/` from the repository sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteBuildOptions {
    pub repo_root: PathBuf,
    pub out_dir: PathBuf,
    pub admin_config: AdminRuntimeConfig,
}

/// Deterministic manifest produced by [`build_site`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildReport {
    pub out_dir: PathBuf,
    pub styles_fingerprint_path: String,
    pub asset_hashes: BTreeMap<String, String>,
}

/// Computes the lowercase 64-character hexadecimal SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn short_hash(full_hex: &str) -> &str {
    full_hex.get(..12).unwrap_or(full_hex)
}

/// Resolves the `readchairside` repository root from the current directory or `CARGO_MANIFEST_DIR`.
///
/// # Errors
///
/// Returns [`SiteGenError::InvalidConfig`] if required workspace directories cannot be found.
pub fn detect_repo_root() -> Result<PathBuf, SiteGenError> {
    if let Ok(cwd) = std::env::current_dir()
        && is_valid_repo_root(&cwd)
    {
        return Ok(cwd);
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(workspace_root) = manifest_dir.parent().and_then(Path::parent)
        && is_valid_repo_root(workspace_root)
    {
        return Ok(workspace_root.to_path_buf());
    }

    Err(SiteGenError::InvalidConfig(String::from(
        "could not locate readchairside workspace root containing site/, admin/, and assets/fonts/",
    )))
}

fn is_valid_repo_root(candidate: &Path) -> bool {
    candidate.join("site").is_dir()
        && candidate.join("admin").is_dir()
        && candidate.join("assets/fonts").is_dir()
}

/// Builds the complete `dist_site/` static bundle for `readchairside.com` and `/admin/`.
///
/// # Errors
///
/// Returns [`SiteGenError`] if any input asset is missing, configuration is invalid, or an
/// output file cannot be written.
pub fn build_site(options: &SiteBuildOptions) -> Result<BuildReport, SiteGenError> {
    if !is_valid_repo_root(&options.repo_root) {
        return Err(SiteGenError::InvalidConfig(format!(
            "repository root {} is missing site/, admin/, or assets/fonts/",
            options.repo_root.display()
        )));
    }

    // Uphold locked Warm Dark (#1A1715) and Warm Paper (#EFE8DC) palette invariants at build time.
    debug_assert_eq!(PaletteTokens::WARM_DARK.canvas.to_hex(), "#1A1715");
    debug_assert_eq!(PaletteTokens::WARM_PAPER.canvas.to_hex(), "#EFE8DC");

    let admin_config = options.admin_config.validated()?;
    let connect_src = admin_config.connect_src_directive()?;

    validate_cleanable_out_dir(&options.out_dir, &options.repo_root)?;
    if options.out_dir.exists() {
        fs::remove_dir_all(&options.out_dir).map_err(|source| SiteGenError::Io {
            path: options.out_dir.clone(),
            source,
        })?;
    }

    for subdir in [
        "",
        "icons",
        "fonts",
        "privacy",
        "editorial-standards",
        "admin",
    ] {
        let dir = if subdir.is_empty() {
            options.out_dir.clone()
        } else {
            options.out_dir.join(subdir)
        };
        fs::create_dir_all(&dir).map_err(|source| SiteGenError::Io { path: dir, source })?;
    }

    let mut asset_hashes = BTreeMap::new();

    // 1. Copy bundled offline variable fonts + SIL OFL license from assets/fonts/.
    let font_files = [
        "SourceSerif4.ttf",
        "AtkinsonHyperlegibleNext.ttf",
        "AtkinsonHyperlegibleMono.ttf",
        "OFL.txt",
    ];
    let mut font_short_hashes: BTreeMap<&str, String> = BTreeMap::new();
    for font_name in font_files {
        let src = options.repo_root.join("assets/fonts").join(font_name);
        let rel_out = format!("fonts/{font_name}");
        let digest = copy_file_with_hash(&src, &options.out_dir, &rel_out, &mut asset_hashes)?;
        if font_name.ends_with(".ttf") {
            font_short_hashes.insert(font_name, short_hash(&digest).to_owned());
        }
    }

    // 2. Copy brand icons and favicon.
    let favicon_digest = copy_file_with_hash(
        &options.repo_root.join("site/favicon.png"),
        &options.out_dir,
        "favicon.png",
        &mut asset_hashes,
    )?;
    let favicon_rev = short_hash(&favicon_digest).to_owned();

    let mut icon_192_rev = String::new();
    for icon_name in [
        "Icon-192.png",
        "Icon-512.png",
        "Icon-maskable-192.png",
        "Icon-maskable-512.png",
    ] {
        let src = options.repo_root.join("site/icons").join(icon_name);
        let rel_out = format!("icons/{icon_name}");
        let digest = copy_file_with_hash(&src, &options.out_dir, &rel_out, &mut asset_hashes)?;
        if icon_name == "Icon-192.png" {
            icon_192_rev = short_hash(&digest).to_owned();
        }
    }

    // 3. Transform and emit public styles.css + content-fingerprinted styles.<hash12>.css.
    let raw_public_css = read_non_empty_utf8(&options.repo_root.join("site/styles.css"))?;
    let transformed_public_css = rewrite_css_font_urls(&raw_public_css, &font_short_hashes);
    let public_css_digest = write_bytes_with_hash(
        &options.out_dir,
        "styles.css",
        transformed_public_css.as_bytes(),
        &mut asset_hashes,
    )?;
    let public_css_rev = short_hash(&public_css_digest);
    let styles_fingerprint_rel = format!("styles.{public_css_rev}.css");
    let styles_fingerprint_path = format!("/{styles_fingerprint_rel}");
    write_bytes_with_hash(
        &options.out_dir,
        &styles_fingerprint_rel,
        transformed_public_css.as_bytes(),
        &mut asset_hashes,
    )?;

    // 4. Render zero-JavaScript public HTML pages via compile-time escaped `maud` templates.
    let public_assets = PublicAssetUrls {
        favicon_href: format!("/favicon.png?v={favicon_rev}"),
        apple_touch_icon_href: format!("/icons/Icon-192.png?v={icon_192_rev}"),
        brand_icon_src: format!("/icons/Icon-192.png?v={icon_192_rev}"),
        stylesheet_href: styles_fingerprint_path.clone(),
    };

    let home_html = render_home_page(&public_assets);
    write_bytes_with_hash(
        &options.out_dir,
        "index.html",
        home_html.as_bytes(),
        &mut asset_hashes,
    )?;

    let privacy_html = render_privacy_page(&public_assets);
    write_bytes_with_hash(
        &options.out_dir,
        "privacy.html",
        privacy_html.as_bytes(),
        &mut asset_hashes,
    )?;
    write_bytes_with_hash(
        &options.out_dir,
        "privacy/index.html",
        privacy_html.as_bytes(),
        &mut asset_hashes,
    )?;

    let standards_html = render_editorial_standards_page(&public_assets);
    write_bytes_with_hash(
        &options.out_dir,
        "editorial-standards.html",
        standards_html.as_bytes(),
        &mut asset_hashes,
    )?;
    write_bytes_with_hash(
        &options.out_dir,
        "editorial-standards/index.html",
        standards_html.as_bytes(),
        &mut asset_hashes,
    )?;

    // 5. Transform and emit /admin/ assets (styles.css, external config.js, app.js, index.html).
    let raw_admin_css = read_non_empty_utf8(&options.repo_root.join("admin/styles.css"))?;
    let transformed_admin_css = rewrite_css_font_urls(&raw_admin_css, &font_short_hashes);
    let admin_css_digest = write_bytes_with_hash(
        &options.out_dir,
        "admin/styles.css",
        transformed_admin_css.as_bytes(),
        &mut asset_hashes,
    )?;
    let admin_css_rev = short_hash(&admin_css_digest);

    let config_js = admin_config.render_external_config_js()?;
    let config_js_digest = write_bytes_with_hash(
        &options.out_dir,
        "admin/config.js",
        config_js.as_bytes(),
        &mut asset_hashes,
    )?;
    let config_js_rev = short_hash(&config_js_digest);

    let admin_app_digest = copy_file_with_hash(
        &options.repo_root.join("admin/app.js"),
        &options.out_dir,
        "admin/app.js",
        &mut asset_hashes,
    )?;
    let admin_app_rev = short_hash(&admin_app_digest);

    let admin_meta_csp = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; {connect_src}; base-uri 'none'; form-action 'self'; object-src 'none';"
    );
    let admin_html = render_admin_page(&AdminPageParams {
        csp_content: admin_meta_csp,
        supabase_url: admin_config.supabase_url.clone(),
        supabase_anon_key: admin_config.supabase_anon_key.clone(),
        admin_api_url: admin_config.admin_api_url.clone(),
        favicon_href: format!("/favicon.png?v={favicon_rev}"),
        stylesheet_href: format!("/admin/styles.css?v={admin_css_rev}"),
        config_script_src: format!("/admin/config.js?v={config_js_rev}"),
        app_script_src: format!("/admin/app.js?v={admin_app_rev}"),
    });
    write_bytes_with_hash(
        &options.out_dir,
        "admin/index.html",
        admin_html.as_bytes(),
        &mut asset_hashes,
    )?;

    // 6. Emit Cloudflare Workers Static Assets _headers, _redirects, and robots.txt.
    let headers_content = render_headers_file(&connect_src, &styles_fingerprint_path);
    write_bytes_with_hash(
        &options.out_dir,
        "_headers",
        headers_content.as_bytes(),
        &mut asset_hashes,
    )?;

    copy_file_with_hash(
        &options.repo_root.join("site/_redirects"),
        &options.out_dir,
        "_redirects",
        &mut asset_hashes,
    )?;
    copy_file_with_hash(
        &options.repo_root.join("site/robots.txt"),
        &options.out_dir,
        "robots.txt",
        &mut asset_hashes,
    )?;

    Ok(BuildReport {
        out_dir: options.out_dir.clone(),
        styles_fingerprint_path,
        asset_hashes,
    })
}

fn validate_cleanable_out_dir(out_dir: &Path, repo_root: &Path) -> Result<(), SiteGenError> {
    if out_dir.as_os_str().is_empty() || out_dir.parent().is_none() {
        return Err(SiteGenError::InvalidConfig(String::from(
            "out_dir must not be empty or filesystem root",
        )));
    }
    if out_dir == repo_root {
        return Err(SiteGenError::InvalidConfig(String::from(
            "out_dir must not equal the repository root",
        )));
    }
    if let (Ok(canon_out), Ok(canon_repo)) = (out_dir.canonicalize(), repo_root.canonicalize())
        && canon_out == canon_repo
    {
        return Err(SiteGenError::InvalidConfig(String::from(
            "out_dir resolves to the repository root",
        )));
    }
    Ok(())
}

fn read_non_empty_utf8(path: &Path) -> Result<String, SiteGenError> {
    let text = fs::read_to_string(path).map_err(|source| SiteGenError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if text.trim().is_empty() {
        return Err(SiteGenError::InvalidAsset(format!(
            "source asset is empty: {}",
            path.display()
        )));
    }
    Ok(text)
}

fn copy_file_with_hash(
    src: &Path,
    out_dir: &Path,
    rel_out: &str,
    asset_hashes: &mut BTreeMap<String, String>,
) -> Result<String, SiteGenError> {
    let bytes = fs::read(src).map_err(|source| SiteGenError::Io {
        path: src.to_path_buf(),
        source,
    })?;
    if bytes.is_empty() {
        return Err(SiteGenError::InvalidAsset(format!(
            "source asset is empty: {}",
            src.display()
        )));
    }
    write_bytes_with_hash(out_dir, rel_out, &bytes, asset_hashes)
}

fn write_bytes_with_hash(
    out_dir: &Path,
    rel_out: &str,
    bytes: &[u8],
    asset_hashes: &mut BTreeMap<String, String>,
) -> Result<String, SiteGenError> {
    let dest = out_dir.join(rel_out);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|source| SiteGenError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(&dest, bytes).map_err(|source| SiteGenError::Io { path: dest, source })?;
    let digest = sha256_hex(bytes);
    asset_hashes.insert(rel_out.to_owned(), digest.clone());
    Ok(digest)
}

fn rewrite_css_font_urls(css: &str, font_short_hashes: &BTreeMap<&str, String>) -> String {
    let mut updated = css.to_owned();
    for (font_name, rev) in font_short_hashes {
        let needle = format!("/fonts/{font_name}");
        let replacement = format!("/fonts/{font_name}?v={rev}");
        updated = updated.replace(&needle, &replacement);
    }
    updated
}

fn render_headers_file(connect_src_directive: &str, styles_fingerprint_path: &str) -> String {
    const PUBLIC_CSP: &str = "default-src 'none'; script-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'; upgrade-insecure-requests";
    let admin_csp = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; {connect_src_directive}; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'; upgrade-insecure-requests"
    );

    let mut out = String::new();
    out.push_str(
        "/*\n  X-Content-Type-Options: nosniff\n  X-Frame-Options: DENY\n  Referrer-Policy: strict-origin-when-cross-origin\n  Permissions-Policy: camera=(), geolocation=(), microphone=()\n  Cross-Origin-Opener-Policy: same-origin\n  Cross-Origin-Resource-Policy: same-origin\n\n",
    );

    for public_route in [
        "/",
        "/index.html",
        "/privacy",
        "/privacy/",
        "/privacy/*",
        "/privacy.html",
        "/editorial-standards",
        "/editorial-standards/",
        "/editorial-standards/*",
        "/editorial-standards.html",
    ] {
        out.push_str(public_route);
        out.push_str("\n  Content-Security-Policy: ");
        out.push_str(PUBLIC_CSP);
        out.push_str("\n\n");
    }

    out.push_str(styles_fingerprint_path);
    out.push_str("\n  Cache-Control: public, max-age=31536000, immutable\n\n");

    out.push_str("/fonts/*\n  Cache-Control: public, max-age=31536000, immutable\n\n");

    for admin_route in ["/admin", "/admin/*"] {
        out.push_str(admin_route);
        out.push_str("\n  Content-Security-Policy: ");
        out.push_str(&admin_csp);
        out.push_str(
            "\n  ! X-Frame-Options\n  X-Frame-Options: DENY\n  ! X-Content-Type-Options\n  X-Content-Type-Options: nosniff\n  X-Robots-Tag: noindex, nofollow, noarchive\n  Cache-Control: no-store, max-age=0\n  ! Referrer-Policy\n  Referrer-Policy: no-referrer\n\n",
        );
    }

    if out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_routes_and_origin_match_spec() {
        assert_eq!(PUBLIC_ZERO_JS_ROUTES.len(), 3);
        assert_eq!(DEFAULT_DIST_DIR, "dist_site");
        assert_eq!(DEFAULT_ADMIN_API_URL, "/api/admin/stories");
        assert_eq!(PUBLIC_ORIGIN, "https://readchairside.com");
        assert_eq!(EDITORIAL_EMAIL, "editorial@readchairside.com");
    }

    #[test]
    fn admin_runtime_config_validates_urls_and_connect_src() -> Result<(), SiteGenError> {
        let default_cfg = AdminRuntimeConfig::default();
        assert_eq!(
            default_cfg.connect_src_directive()?,
            "connect-src 'self' https://*.supabase.co"
        );
        let js = default_cfg.render_external_config_js()?;
        assert!(js.contains("adminApiUrl: \"/api/admin/stories\""));
        assert!(!js.contains("<script"));

        let pinned_cfg = AdminRuntimeConfig {
            supabase_url: String::from("https://projectref.supabase.co/"),
            supabase_anon_key: String::from("sb_publishable_example"),
            admin_api_url: String::from("/api/admin/stories/"),
        };
        let valid = pinned_cfg.validated()?;
        assert_eq!(valid.supabase_url, "https://projectref.supabase.co");
        assert_eq!(valid.admin_api_url, "/api/admin/stories");
        assert_eq!(
            valid.connect_src_directive()?,
            "connect-src 'self' https://projectref.supabase.co"
        );

        let bad_http_supabase = AdminRuntimeConfig {
            supabase_url: String::from("http://insecure.supabase.co"),
            ..AdminRuntimeConfig::default()
        };
        assert!(bad_http_supabase.validated().is_err());

        let bad_protocol_relative = AdminRuntimeConfig {
            admin_api_url: String::from("//evil.example/api"),
            ..AdminRuntimeConfig::default()
        };
        assert!(bad_protocol_relative.validated().is_err());

        Ok(())
    }

    #[test]
    fn maud_escapes_html_special_characters_in_admin_meta_params() {
        let rendered = render_admin_page(&AdminPageParams {
            csp_content: String::from("default-src 'none'; script-src 'self';"),
            supabase_url: String::from("https://example.supabase.co"),
            supabase_anon_key: String::from("anon\"quote<script>"),
            admin_api_url: String::from("/api/admin/stories"),
            favicon_href: String::from("/favicon.png"),
            stylesheet_href: String::from("/admin/styles.css"),
            config_script_src: String::from("/admin/config.js"),
            app_script_src: String::from("/admin/app.js"),
        });
        assert!(!rendered.contains("<script>"));
        assert!(rendered.contains("anon&quot;quote&lt;script&gt;"));
    }
}
