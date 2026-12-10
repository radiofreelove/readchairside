//! Integration test verifying that the pinned `uniffi-bindgen` binary target generates
//! Swift 6 `Sendable`-clean `ChairsideCore.swift`, `ChairsideCoreFFI.h`, and
//! `ChairsideCoreFFI.modulemap` directly from `libchairside_core.a` on Linux and macOS CI.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn uniffi_bindgen_generates_swift6_sendable_bindings_from_staticlib() {
    let bindgen_bin = PathBuf::from(env!("CARGO_BIN_EXE_uniffi-bindgen"));
    let Some(target_profile_dir) = bindgen_bin.parent() else {
        panic!("CARGO_BIN_EXE_uniffi-bindgen must have a parent target directory");
    };

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let staticlib_path = target_profile_dir.join("libchairside_core.a");

    // On a clean `cargo test --workspace --locked` run, Cargo builds test rlibs before
    // top-level staticlibs; ensure `libchairside_core.a` is materialized in the active profile.
    if !staticlib_path.is_file() {
        let cargo_bin = std::env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));
        let mut cmd = Command::new(cargo_bin);
        cmd.current_dir(&manifest_dir)
            .arg("build")
            .arg("--locked")
            .arg("-p")
            .arg("chairside-core")
            .arg("--lib");
        if target_profile_dir
            .file_name()
            .is_some_and(|name| name == "release")
        {
            cmd.arg("--release");
        }
        let build_out = match cmd.output() {
            Ok(out) => out,
            Err(err) => panic!("Failed to invoke cargo build for chairside-core staticlib: {err}"),
        };
        if !build_out.status.success() {
            panic!(
                "cargo build -p chairside-core --lib failed:\n{}",
                String::from_utf8_lossy(&build_out.stderr)
            );
        }
    }

    assert!(
        staticlib_path.is_file(),
        "Expected compiled staticlib at {}",
        staticlib_path.display()
    );

    let out_dir = std::env::temp_dir().join(format!(
        "chairside_uniffi_swift_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&out_dir);
    if let Err(err) = fs::create_dir_all(&out_dir) {
        panic!("Failed to create temp out_dir {}: {err}", out_dir.display());
    }

    let output = match Command::new(&bindgen_bin)
        .current_dir(&manifest_dir)
        .arg("generate")
        .arg("--library")
        .arg(&staticlib_path)
        .arg("--language")
        .arg("swift")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--no-format")
        .output()
    {
        Ok(out) => out,
        Err(err) => {
            let _ = fs::remove_dir_all(&out_dir);
            panic!("Failed to spawn uniffi-bindgen: {err}");
        }
    };

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = fs::remove_dir_all(&out_dir);
        panic!(
            "uniffi-bindgen exited with {}:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}",
            output.status
        );
    }

    let swift_path = out_dir.join("ChairsideCore.swift");
    let header_path = out_dir.join("ChairsideCoreFFI.h");
    let modulemap_path = out_dir.join("ChairsideCoreFFI.modulemap");

    let swift_src = match fs::read_to_string(&swift_path) {
        Ok(s) => s,
        Err(err) => {
            let _ = fs::remove_dir_all(&out_dir);
            panic!("Missing generated ChairsideCore.swift: {err}");
        }
    };
    let header_src = match fs::read_to_string(&header_path) {
        Ok(s) => s,
        Err(err) => {
            let _ = fs::remove_dir_all(&out_dir);
            panic!("Missing generated ChairsideCoreFFI.h: {err}");
        }
    };
    let modulemap_src = match fs::read_to_string(&modulemap_path) {
        Ok(s) => s,
        Err(err) => {
            let _ = fs::remove_dir_all(&out_dir);
            panic!("Missing generated ChairsideCoreFFI.modulemap: {err}");
        }
    };

    let _ = fs::remove_dir_all(&out_dir);

    // Verify C FFI module import and header/modulemap wiring.
    assert!(swift_src.contains("import ChairsideCoreFFI"));
    assert!(header_src.contains("uniffi_chairside_core_fn_func_"));
    assert!(modulemap_src.contains("module ChairsideCoreFFI"));
    assert!(modulemap_src.contains("header \"ChairsideCoreFFI.h\""));

    // Verify Swift 6 strict concurrency `Sendable` conformances, immutable `public let` records,
    // and zero async FFI glue.
    assert!(swift_src.contains("extension CompanionPalette: Sendable {}"));
    assert!(swift_src.contains("extension ReaderStory: Sendable {}"));
    assert!(swift_src.contains("extension FeedSessionView: Sendable {}"));
    assert!(swift_src.contains("extension GlossaryTextSpan: Sendable {}"));
    assert!(swift_src.contains("extension SavedStoryEntry: Sendable {}"));
    assert!(swift_src.contains("public let canvas: SrgbColor"));
    assert!(!swift_src.contains("public var canvas: SrgbColor"));
    assert!(
        !swift_src.contains("uniffiRustCallAsync"),
        "ChairsideCore.swift must remain 100% synchronous with zero async FFI calls"
    );

    // Verify all 4 modules' primary public Swift functions are exported.
    for expected_fn in [
        "public func resolveCompanionPalette(",
        "public func wcagContrastRatio(",
        "public func parsePostgrestStoriesJson(",
        "public func parseEditionCacheJson(",
        "public func decodeComfortPreferences(",
        "public func filterFeedSession(",
        "public func reconcileSavedStories(",
        "public func annotateClinicalTerms(",
        "public func clampClinicQuestion(",
        "public func formatVisitPrepExport(",
    ] {
        assert!(
            swift_src.contains(expected_fn),
            "ChairsideCore.swift missing expected exported function: {expected_fn}"
        );
    }
}
