#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    let _ = (
        chairside_pipeline::PIPELINE_TARGETS,
        chairside_pipeline::FREE_TIER_MANUAL_DRAFT_REASON,
    );
    ExitCode::SUCCESS
}
