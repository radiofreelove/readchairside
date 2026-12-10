#!/usr/bin/env bash
set -euo pipefail

# Deterministic Apple XCFramework + Swift 6 Package (`ChairsideCoreKit`) builder for `chairside-core`.
#
# Usage:
#   ./tools/build_ios_xcframework.sh
#   ./tools/build_ios_xcframework.sh --bindings-only [--out-dir <dir>]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

BINDINGS_ONLY=0
CUSTOM_OUT_DIR=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bindings-only)
      BINDINGS_ONLY=1
      shift
      ;;
    --out-dir)
      if [[ $# -lt 2 ]]; then
        echo "ERROR: --out-dir requires a directory path." >&2
        exit 1
      fi
      CUSTOM_OUT_DIR="$2"
      shift 2
      ;;
    *)
      echo "ERROR: Unknown argument: $1" >&2
      echo "Usage: $0 [--bindings-only] [--out-dir <dir>]" >&2
      exit 1
      ;;
  esac
done

write_swift_package_manifest() {
  local manifest_path="$1"
  mkdir -p "$(dirname "${manifest_path}")"
  cat > "${manifest_path}" <<'EOF'
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ChairsideCoreKit",
    platforms: [
        .iOS(.v17),
    ],
    products: [
        .library(
            name: "ChairsideCoreKit",
            targets: ["ChairsideCoreKit"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "ChairsideCoreFFI",
            path: "ChairsideCore.xcframework"
        ),
        .target(
            name: "ChairsideCoreKit",
            dependencies: ["ChairsideCoreFFI"],
            path: "Sources/ChairsideCoreKit",
            swiftSettings: [
                .swiftLanguageMode(.v6),
            ]
        ),
    ]
)
EOF
}

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/chairside-xcframework.XXXXXX")"
cleanup() {
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT

if [[ "${BINDINGS_ONLY}" -eq 1 ]]; then
  OUT_DIR="${CUSTOM_OUT_DIR:-${WORK_DIR}/bindings}"
  mkdir -p "${OUT_DIR}"

  cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" --locked -p chairside-core --lib
  HOST_LIB="${REPO_ROOT}/target/debug/libchairside_core.a"
  if [[ ! -s "${HOST_LIB}" ]]; then
    echo "ERROR: Expected host staticlib not found at ${HOST_LIB}" >&2
    exit 1
  fi

  cargo run --manifest-path "${REPO_ROOT}/Cargo.toml" --locked -p chairside-core --bin uniffi-bindgen -- \
    generate \
    --library "${HOST_LIB}" \
    --language swift \
    --out-dir "${OUT_DIR}" \
    --no-format

  test -s "${OUT_DIR}/ChairsideCore.swift"
  test -s "${OUT_DIR}/ChairsideCoreFFI.h"
  test -s "${OUT_DIR}/ChairsideCoreFFI.modulemap"

  mkdir -p "${OUT_DIR}/headers"
  cp "${OUT_DIR}/ChairsideCoreFFI.h" "${OUT_DIR}/headers/ChairsideCoreFFI.h"
  cp "${OUT_DIR}/ChairsideCoreFFI.modulemap" "${OUT_DIR}/headers/module.modulemap"
  test -s "${OUT_DIR}/headers/module.modulemap"

  echo "Verified UniFFI Swift bindings in ${OUT_DIR}:"
  echo "  - ${OUT_DIR}/ChairsideCore.swift"
  echo "  - ${OUT_DIR}/ChairsideCoreFFI.h"
  echo "  - ${OUT_DIR}/headers/module.modulemap"
  exit 0
fi

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "ERROR: Building ChairsideCore.xcframework requires macOS with Xcode command-line tools." >&2
  echo "       On Linux, run '$0 --bindings-only' to build libchairside_core.a and verify UniFFI Swift binding generation." >&2
  exit 1
fi

if ! command -v xcodebuild >/dev/null 2>&1; then
  echo "ERROR: xcodebuild is required on macOS to package ChairsideCore.xcframework." >&2
  exit 1
fi

export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"

INSTALLED_TARGETS=""
if command -v rustup >/dev/null 2>&1; then
  INSTALLED_TARGETS="$(rustup target list --installed)"
  for required_target in aarch64-apple-ios aarch64-apple-ios-sim; do
    if ! grep -qx "${required_target}" <<<"${INSTALLED_TARGETS}"; then
      echo "Installing missing Rust target ${required_target}..."
      rustup target add "${required_target}"
    fi
  done
  INSTALLED_TARGETS="$(rustup target list --installed)"
fi

echo "Building chairside-core release staticlib for aarch64-apple-ios..."
cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" --locked --release --target aarch64-apple-ios -p chairside-core --lib

echo "Building chairside-core release staticlib for aarch64-apple-ios-sim..."
cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" --locked --release --target aarch64-apple-ios-sim -p chairside-core --lib

DEVICE_LIB="${REPO_ROOT}/target/aarch64-apple-ios/release/libchairside_core.a"
ARM64_SIM_LIB="${REPO_ROOT}/target/aarch64-apple-ios-sim/release/libchairside_core.a"
test -s "${DEVICE_LIB}"
test -s "${ARM64_SIM_LIB}"

SIM_LIB="${ARM64_SIM_LIB}"
if [[ "${SKIP_X86_64_IOS_SIM:-0}" != "1" ]] && grep -qx "x86_64-apple-ios" <<<"${INSTALLED_TARGETS}"; then
  echo "Building chairside-core release staticlib for x86_64-apple-ios and creating universal simulator slice..."
  cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" --locked --release --target x86_64-apple-ios -p chairside-core --lib
  X86_64_SIM_LIB="${REPO_ROOT}/target/x86_64-apple-ios/release/libchairside_core.a"
  test -s "${X86_64_SIM_LIB}"
  mkdir -p "${WORK_DIR}/sim-universal"
  SIM_LIB="${WORK_DIR}/sim-universal/libchairside_core.a"
  lipo -create "${ARM64_SIM_LIB}" "${X86_64_SIM_LIB}" -output "${SIM_LIB}"
  test -s "${SIM_LIB}"
fi

BINDINGS_TMP_DIR="${WORK_DIR}/bindings"
HEADERS_TMP_DIR="${WORK_DIR}/headers"
mkdir -p "${BINDINGS_TMP_DIR}" "${HEADERS_TMP_DIR}"

echo "Generating Swift 6 UniFFI bindings..."
cargo run --manifest-path "${REPO_ROOT}/Cargo.toml" --locked -p chairside-core --bin uniffi-bindgen -- \
  generate \
  --library "${DEVICE_LIB}" \
  --language swift \
  --out-dir "${BINDINGS_TMP_DIR}" \
  --no-format

test -s "${BINDINGS_TMP_DIR}/ChairsideCore.swift"
test -s "${BINDINGS_TMP_DIR}/ChairsideCoreFFI.h"
test -s "${BINDINGS_TMP_DIR}/ChairsideCoreFFI.modulemap"

# Stage exclusively ChairsideCoreFFI.h and module.modulemap for -create-xcframework
# so Clang sees exactly one modulemap inside each XCFramework Headers directory.
cp "${BINDINGS_TMP_DIR}/ChairsideCoreFFI.h" "${HEADERS_TMP_DIR}/ChairsideCoreFFI.h"
cp "${BINDINGS_TMP_DIR}/ChairsideCoreFFI.modulemap" "${HEADERS_TMP_DIR}/module.modulemap"

PKG_DIR="${CUSTOM_OUT_DIR:-${REPO_ROOT}/ios/Packages/ChairsideCoreKit}"
XCFRAMEWORK_OUT="${PKG_DIR}/ChairsideCore.xcframework"
SWIFT_SOURCES_DIR="${PKG_DIR}/Sources/ChairsideCoreKit"

rm -rf "${XCFRAMEWORK_OUT}"
mkdir -p "${SWIFT_SOURCES_DIR}"

echo "Packaging ${XCFRAMEWORK_OUT}..."
xcodebuild -create-xcframework \
  -library "${DEVICE_LIB}" -headers "${HEADERS_TMP_DIR}" \
  -library "${SIM_LIB}" -headers "${HEADERS_TMP_DIR}" \
  -output "${XCFRAMEWORK_OUT}"

rm -f "${SWIFT_SOURCES_DIR}/chairside_core.swift"
cp "${BINDINGS_TMP_DIR}/ChairsideCore.swift" "${SWIFT_SOURCES_DIR}/ChairsideCore.swift"
write_swift_package_manifest "${PKG_DIR}/Package.swift"

test -d "${XCFRAMEWORK_OUT}"
test -s "${SWIFT_SOURCES_DIR}/ChairsideCore.swift"
test -s "${PKG_DIR}/Package.swift"

echo "ChairsideCoreKit ready:"
echo "  - ${XCFRAMEWORK_OUT}"
echo "  - ${SWIFT_SOURCES_DIR}/ChairsideCore.swift"
echo "  - ${PKG_DIR}/Package.swift"
