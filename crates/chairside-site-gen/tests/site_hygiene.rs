#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chairside_site_gen::{
    AdminRuntimeConfig, SiteBuildOptions, SiteGenError, build_site, detect_repo_root,
    verify_dist_site,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDistDir {
    path: PathBuf,
}

impl TempDistDir {
    fn new(label: &str) -> Result<Self, SiteGenError> {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("chairside-site-gen-{label}-{pid}-{id}"));
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|source| SiteGenError::Io {
                path: path.clone(),
                source,
            })?;
        }
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDistDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn deterministic_site_build_passes_full_hygiene_verification() -> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;
    let out_a = TempDistDir::new("det-a")?;
    let out_b = TempDistDir::new("det-b")?;

    let report_a = build_site(&SiteBuildOptions {
        repo_root: repo_root.clone(),
        out_dir: out_a.path().to_path_buf(),
        admin_config: AdminRuntimeConfig::default(),
    })?;
    let report_b = build_site(&SiteBuildOptions {
        repo_root,
        out_dir: out_b.path().to_path_buf(),
        admin_config: AdminRuntimeConfig::default(),
    })?;

    assert_eq!(
        report_a.asset_hashes, report_b.asset_hashes,
        "two builds from identical inputs must emit byte-identical SHA-256 asset manifests"
    );
    assert_eq!(
        report_a.styles_fingerprint_path,
        report_b.styles_fingerprint_path
    );

    let verified = verify_dist_site(out_a.path())?;
    assert!(verified.checked_html_files >= 6);
    assert!(verified.checked_css_files >= 3);
    assert!(verified.verified_asset_references >= 20);

    // Spot-check admin audited invariants in generated dist_site/admin/app.js.
    let admin_js = fs::read_to_string(out_a.path().join("admin/app.js")).map_err(|source| {
        SiteGenError::Io {
            path: out_a.path().join("admin/app.js"),
            source,
        }
    })?;
    for required_token in [
        "/api/admin/stories",
        "/auth/v1/otp",
        "/auth/v1/verify",
        "/auth/v1/factors",
        "sessionStorage",
        "requeue_vet_failed",
        "code_scores",
        "model_self_scores",
        "[Deterministic audit:",
        "raw_source_published_at",
        "fetchOptions.redirect = \"manual\"",
        "res.type === \"opaqueredirect\"",
        "Your Cloudflare Access session expired. Reload /admin/ to sign in again.",
    ] {
        assert!(
            admin_js.contains(required_token),
            "generated admin/app.js is missing audited clinical/auth token '{required_token}'"
        );
    }

    Ok(())
}

#[test]
fn configured_supabase_origin_locks_connect_src_and_external_config_js() -> Result<(), SiteGenError>
{
    let repo_root = detect_repo_root()?;
    let out = TempDistDir::new("configured-origin")?;

    build_site(&SiteBuildOptions {
        repo_root,
        out_dir: out.path().to_path_buf(),
        admin_config: AdminRuntimeConfig {
            supabase_url: String::from("https://chairsideprod.supabase.co/"),
            supabase_anon_key: String::from("sb_publishable_test_key"),
            admin_api_url: String::from("/api/admin/stories"),
        },
    })?;

    verify_dist_site(out.path())?;

    let headers =
        fs::read_to_string(out.path().join("_headers")).map_err(|source| SiteGenError::Io {
            path: out.path().join("_headers"),
            source,
        })?;
    assert!(headers.contains("connect-src 'self' https://chairsideprod.supabase.co;"));
    assert!(!headers.contains("https://*.supabase.co"));

    let config_js = fs::read_to_string(out.path().join("admin/config.js")).map_err(|source| {
        SiteGenError::Io {
            path: out.path().join("admin/config.js"),
            source,
        }
    })?;
    assert!(config_js.contains("supabaseUrl: \"https://chairsideprod.supabase.co\""));
    assert!(config_js.contains("supabaseAnonKey: \"sb_publishable_test_key\""));
    assert!(config_js.contains("adminApiUrl: \"/api/admin/stories\""));

    Ok(())
}

#[test]
fn verify_rejects_public_scripts_inline_events_styles_and_pure_white() -> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;

    // 1. <script> on public HTML route.
    {
        let out = TempDistDir::new("mut-public-script")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let index_path = out.path().join("index.html");
        let orig = fs::read_to_string(&index_path).map_err(|source| SiteGenError::Io {
            path: index_path.clone(),
            source,
        })?;
        fs::write(
            &index_path,
            orig.replace("</body>", "<script src=\"/app.js\"></script></body>"),
        )
        .map_err(|source| SiteGenError::Io {
            path: index_path,
            source,
        })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 2. Inline onclick= attribute on public HTML route.
    {
        let out = TempDistDir::new("mut-onclick")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("index.html");
        let orig = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        fs::write(&path, orig.replace("<main>", "<main onclick=\"void(0)\">"))
            .map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 3. Inline style= attribute on public HTML route.
    {
        let out = TempDistDir::new("mut-inline-style")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("index.html");
        let orig = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        fs::write(
            &path,
            orig.replace("<main>", "<main style=\"color:#EDE6DC\">"),
        )
        .map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 4. Forbidden #fff / #ffffff literal in stylesheet.
    {
        let out = TempDistDir::new("mut-white-hex")?;
        build_site(&SiteBuildOptions {
            repo_root,
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("styles.css");
        let mut css = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        css.push_str("\n.glare { background: #ffffff; }\n");
        fs::write(&path, css).map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    Ok(())
}

#[test]
fn verify_rejects_admin_inline_script_inline_style_inner_html_legacy_domains_and_broken_assets()
-> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;

    // 1. Inline <script>...</script> body in /admin/index.html.
    {
        let out = TempDistDir::new("mut-admin-inline-script")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("admin/index.html");
        let orig = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        fs::write(
            &path,
            orig.replace("</body>", "<script>window.__X=1;</script></body>"),
        )
        .map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 2. Inline <style> in /admin/index.html.
    {
        let out = TempDistDir::new("mut-admin-inline-style")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("admin/index.html");
        let orig = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        fs::write(
            &path,
            orig.replace("</head>", "<style>body{margin:0}</style></head>"),
        )
        .map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 3. innerHTML sink in /admin/app.js.
    {
        let out = TempDistDir::new("mut-admin-innerhtml")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("admin/app.js");
        let mut js = fs::read_to_string(&path).map_err(|source| SiteGenError::Io {
            path: path.clone(),
            source,
        })?;
        js.push_str("\nfunction unsafeRender(el, s) { el.innerHTML = s; }\n");
        fs::write(&path, js).map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 4. Stale preview / legacy domain leaks (.pages.dev, legacy .ai, and bare .app).
    for leaked_url in [
        "https://readchairside.pages.dev",
        concat!("https://chairside", ".ai"),
        concat!("https://chairside", ".app"),
    ] {
        let out = TempDistDir::new("mut-legacy-domain")?;
        build_site(&SiteBuildOptions {
            repo_root: repo_root.clone(),
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let path = out.path().join("robots.txt");
        fs::write(
            &path,
            format!("User-agent: *\nDisallow: /admin/\n# {leaked_url}\n"),
        )
        .map_err(|source| SiteGenError::Io { path, source })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    // 5. Missing local font asset referenced in CSS.
    {
        let out = TempDistDir::new("mut-missing-font")?;
        build_site(&SiteBuildOptions {
            repo_root,
            out_dir: out.path().to_path_buf(),
            admin_config: AdminRuntimeConfig::default(),
        })?;
        let font_path = out.path().join("fonts/SourceSerif4.ttf");
        fs::remove_file(&font_path).map_err(|source| SiteGenError::Io {
            path: font_path,
            source,
        })?;
        assert!(verify_dist_site(out.path()).is_err());
    }

    Ok(())
}

#[test]
fn wrangler_jsonc_declares_workers_static_assets_contract() -> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;
    let wrangler_path = repo_root.join("wrangler.jsonc");
    let raw = fs::read_to_string(&wrangler_path).map_err(|source| SiteGenError::Io {
        path: wrangler_path,
        source,
    })?;

    // Strip single-line `//` JSONC comments outside strings before parsing JSON.
    let json_only: String = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");

    let parsed: serde_json::Value = serde_json::from_str(&json_only)
        .map_err(|err| SiteGenError::InvalidConfig(format!("invalid wrangler.jsonc: {err}")))?;

    assert_eq!(
        parsed.get("name").and_then(serde_json::Value::as_str),
        Some("readchairside")
    );
    assert_eq!(
        parsed.get("main").and_then(serde_json::Value::as_str),
        Some("build/worker/shim.mjs")
    );
    assert_eq!(
        parsed
            .get("compatibility_date")
            .and_then(serde_json::Value::as_str),
        Some("2026-12-01")
    );
    let build_cmd = parsed
        .pointer("/build/command")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    assert!(
        build_cmd.contains("chairside-site-gen") && build_cmd.contains("worker-build --release"),
        "wrangler.jsonc build.command must build dist_site and worker-build --release: {build_cmd}"
    );
    assert_eq!(
        parsed
            .pointer("/assets/directory")
            .and_then(serde_json::Value::as_str),
        Some("./dist_site")
    );
    assert_eq!(
        parsed.pointer("/assets/run_worker_first"),
        Some(&serde_json::json!(["/api/admin/*"]))
    );
    assert_eq!(
        parsed
            .pointer("/observability/enabled")
            .and_then(serde_json::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        parsed
            .pointer("/observability/traces/enabled")
            .and_then(serde_json::Value::as_bool),
        Some(true)
    );

    Ok(())
}

#[test]
fn committed_site_headers_reference_matches_generated_headers() -> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;
    let out = TempDistDir::new("headers-parity")?;
    let report = build_site(&SiteBuildOptions {
        repo_root: repo_root.clone(),
        out_dir: out.path().to_path_buf(),
        admin_config: AdminRuntimeConfig::default(),
    })?;

    let read = |path: PathBuf| -> Result<String, SiteGenError> {
        fs::read_to_string(&path).map_err(|source| SiteGenError::Io { path, source })
    };
    let generated = read(out.path().join("_headers"))?;
    let committed = read(repo_root.join("site/_headers"))?;

    // The only generated block absent from the committed reference copy is the
    // content-fingerprinted stylesheet cache rule, whose path changes with every CSS edit.
    let fingerprint_block = format!(
        "{}\n  Cache-Control: public, max-age=31536000, immutable\n\n",
        report.styles_fingerprint_path
    );
    assert!(generated.contains(&fingerprint_block));
    assert_eq!(
        generated.replacen(&fingerprint_block, "", 1).trim_end(),
        committed.trim_end(),
        "site/_headers must stay byte-identical to the generated dist_site/_headers (minus the stylesheet fingerprint block)"
    );
    Ok(())
}

#[test]
fn templates_are_the_sole_public_html_source_and_home_preview_is_zero_js()
-> Result<(), SiteGenError> {
    let repo_root = detect_repo_root()?;
    for stale in ["index.html", "privacy.html", "editorial-standards.html"] {
        assert!(
            !repo_root.join("site").join(stale).exists(),
            "site/{stale} must not exist: crates/chairside-site-gen/src/templates.rs renders every public page"
        );
    }

    let out = TempDistDir::new("home-preview")?;
    build_site(&SiteBuildOptions {
        repo_root,
        out_dir: out.path().to_path_buf(),
        admin_config: AdminRuntimeConfig::default(),
    })?;
    let path = out.path().join("index.html");
    let home = fs::read_to_string(&path).map_err(|source| SiteGenError::Io { path, source })?;
    for required in [
        "<meta name=\"color-scheme\" content=\"light\">",
        "<meta name=\"theme-color\" media=\"(prefers-color-scheme: dark)\" content=\"#1A1715\">",
        "class=\"stage-mat\"",
        "name=\"preview-palette\"",
        "name=\"preview-scale\"",
        "name=\"preview-hand\"",
        "<details class=\"app-notes\">",
        "Leave a quiet nod",
        "Save for my oncologist",
        "Curated for quiet company in the chair",
        "You're all caught up for today. Rest easy.",
        "https://github.com/radiofreelove/readchairside",
        "/editorial-standards",
        "/privacy",
    ] {
        assert!(
            home.contains(required) || home.contains(&required.replace('\'', "&#39;")),
            "home page is missing '{required}'"
        );
    }
    Ok(())
}
