#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use chairside_site_gen::{
    AdminRuntimeConfig, DEFAULT_DIST_DIR, SiteBuildOptions, SiteGenError, VerifyOptions,
    build_site, detect_repo_root, verify_dist_site_with_options,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct CliArgs {
    repo_root: Option<PathBuf>,
    out_dir: PathBuf,
    supabase_url_override: Option<String>,
    supabase_anon_key_override: Option<String>,
    admin_api_url_override: Option<String>,
    verify: bool,
    verify_only: bool,
    help: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            repo_root: None,
            out_dir: PathBuf::from(DEFAULT_DIST_DIR),
            supabase_url_override: None,
            supabase_anon_key_override: None,
            admin_api_url_override: None,
            verify: false,
            verify_only: false,
            help: false,
        }
    }
}

fn parse_args<I>(args: I) -> Result<CliArgs, SiteGenError>
where
    I: IntoIterator<Item = String>,
{
    let mut parsed = CliArgs::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                parsed.help = true;
            }
            "--verify" => {
                parsed.verify = true;
            }
            "--verify-only" => {
                parsed.verify = true;
                parsed.verify_only = true;
            }
            "--out-dir" => {
                let val = iter.next().ok_or_else(|| {
                    SiteGenError::InvalidConfig(String::from("--out-dir requires a directory path"))
                })?;
                parsed.out_dir = PathBuf::from(val);
            }
            "--repo-root" => {
                let val = iter.next().ok_or_else(|| {
                    SiteGenError::InvalidConfig(String::from(
                        "--repo-root requires a directory path",
                    ))
                })?;
                parsed.repo_root = Some(PathBuf::from(val));
            }
            "--supabase-url" => {
                let val = iter.next().ok_or_else(|| {
                    SiteGenError::InvalidConfig(String::from("--supabase-url requires a value"))
                })?;
                parsed.supabase_url_override = Some(val);
            }
            "--supabase-anon-key" => {
                let val = iter.next().ok_or_else(|| {
                    SiteGenError::InvalidConfig(String::from(
                        "--supabase-anon-key requires a value",
                    ))
                })?;
                parsed.supabase_anon_key_override = Some(val);
            }
            "--admin-api-url" => {
                let val = iter.next().ok_or_else(|| {
                    SiteGenError::InvalidConfig(String::from("--admin-api-url requires a value"))
                })?;
                parsed.admin_api_url_override = Some(val);
            }
            other => {
                if let Some(val) = other.strip_prefix("--out-dir=") {
                    parsed.out_dir = PathBuf::from(val);
                } else if let Some(val) = other.strip_prefix("--repo-root=") {
                    parsed.repo_root = Some(PathBuf::from(val));
                } else if let Some(val) = other.strip_prefix("--supabase-url=") {
                    parsed.supabase_url_override = Some(val.to_owned());
                } else if let Some(val) = other.strip_prefix("--supabase-anon-key=") {
                    parsed.supabase_anon_key_override = Some(val.to_owned());
                } else if let Some(val) = other.strip_prefix("--admin-api-url=") {
                    parsed.admin_api_url_override = Some(val.to_owned());
                } else {
                    return Err(SiteGenError::InvalidConfig(format!(
                        "unrecognized CLI flag: {other}"
                    )));
                }
            }
        }
    }

    Ok(parsed)
}

fn print_usage() {
    println!(
        "chairside-site-gen - static zero-JS public site and /admin/ bundler for readchairside.com\n\nUSAGE:\n  chairside-site-gen [--out-dir <DIR>] [--repo-root <DIR>] [--verify] [--verify-only]\n                     [--supabase-url <HTTPS_URL>] [--supabase-anon-key <KEY>] [--admin-api-url <PATH_OR_URL>]"
    );
}

fn run() -> Result<(), SiteGenError> {
    let cli = parse_args(std::env::args().skip(1))?;
    if cli.help {
        print_usage();
        return Ok(());
    }

    let mut admin_config = AdminRuntimeConfig::from_env();
    if let Some(url) = cli.supabase_url_override {
        admin_config.supabase_url = url;
    }
    if let Some(key) = cli.supabase_anon_key_override {
        admin_config.supabase_anon_key = key;
    }
    if let Some(api_url) = cli.admin_api_url_override {
        admin_config.admin_api_url = api_url;
    }
    let validated_admin = admin_config.validated()?;

    if !cli.verify_only {
        let repo_root = match cli.repo_root {
            Some(root) => root,
            None => detect_repo_root()?,
        };
        let build_report = build_site(&SiteBuildOptions {
            repo_root,
            out_dir: cli.out_dir.clone(),
            admin_config: validated_admin.clone(),
        })?;
        println!(
            "Built {} static files in {} (stylesheet: {})",
            build_report.asset_hashes.len(),
            build_report.out_dir.display(),
            build_report.styles_fingerprint_path
        );
    }

    if cli.verify {
        let report = verify_dist_site_with_options(
            &cli.out_dir,
            VerifyOptions {
                allow_local_admin_override: validated_admin.uses_local_http_override(),
            },
        )?;
        println!(
            "Verified {} files ({} HTML, {} CSS, {} local asset/route references) in {}",
            report.checked_files,
            report.checked_html_files,
            report.checked_css_files,
            report.verified_asset_references,
            cli.out_dir.display()
        );
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("ERROR: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parser_handles_out_dir_verify_and_overrides() -> Result<(), SiteGenError> {
        let args = parse_args(
            [
                "--out-dir",
                "dist_site",
                "--verify",
                "--supabase-url=https://abc.supabase.co",
                "--admin-api-url",
                "/api/admin/stories",
            ]
            .into_iter()
            .map(String::from),
        )?;
        assert_eq!(args.out_dir, PathBuf::from("dist_site"));
        assert!(args.verify);
        assert!(!args.verify_only);
        assert_eq!(
            args.supabase_url_override.as_deref(),
            Some("https://abc.supabase.co")
        );
        assert_eq!(
            args.admin_api_url_override.as_deref(),
            Some("/api/admin/stories")
        );

        assert!(parse_args([String::from("--unknown-flag")]).is_err());
        assert!(parse_args([String::from("--out-dir")]).is_err());
        Ok(())
    }
}
