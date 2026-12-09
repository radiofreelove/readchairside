#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let _ = (
        chairside_site_gen::PUBLIC_ZERO_JS_ROUTES,
        chairside_site_gen::DEFAULT_DIST_DIR,
    );
    ExitCode::SUCCESS
}
