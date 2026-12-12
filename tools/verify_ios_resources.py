#!/usr/bin/env python3
"""Linux-side static checks for the native SwiftUI iOS app resources (runs in rust-verify CI).

Checks that need no Mac:
  * PrivacyInfo.xcprivacy keeps the Apple "Data Not Collected" declaration (AGENTS.md 2.4).
  * Info.plist keeps the discreet "Chairside" label, build-time Supabase keys, bundled fonts,
    and contains no literal Supabase URL, JWT, or service-role key.
  * The app icon set is byte-identical to assets/icons and every PNG is opaque RGB (AGENTS.md 4.5).
  * project.yml keeps the bundle ID, deployment target, and Release exclusion of sample_edition.json.
"""

from __future__ import annotations

import filecmp
import json
import pathlib
import plistlib
import re
import struct
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
APP = REPO / "ios" / "ChairsideApp"
FAILURES: list[str] = []

MEDICAL_WORDS = ("cancer", "oncology", "oncologist", "tumor", "tumour", "chemo", "clinic")


def fail(message: str) -> None:
    FAILURES.append(message)


def check_privacy_manifest() -> None:
    manifest = plistlib.loads((APP / "PrivacyInfo.xcprivacy").read_bytes())
    if manifest.get("NSPrivacyTracking") is not False:
        fail("PrivacyInfo: NSPrivacyTracking must be false")
    if manifest.get("NSPrivacyTrackingDomains") != []:
        fail("PrivacyInfo: NSPrivacyTrackingDomains must be empty")
    if manifest.get("NSPrivacyCollectedDataTypes") != []:
        fail("PrivacyInfo: NSPrivacyCollectedDataTypes must be empty")
    accessed = manifest.get("NSPrivacyAccessedAPITypes")
    expected = [
        {
            "NSPrivacyAccessedAPIType": "NSPrivacyAccessedAPICategoryUserDefaults",
            "NSPrivacyAccessedAPITypeReasons": ["CA92.1"],
        }
    ]
    if accessed != expected:
        fail(f"PrivacyInfo: accessed API types must be exactly UserDefaults CA92.1, got {accessed!r}")


def check_info_plist() -> None:
    raw = (APP / "Info.plist").read_bytes()
    info = plistlib.loads(raw)
    for key in ("CFBundleDisplayName", "CFBundleName"):
        if info.get(key) != "Chairside":
            fail(f"Info.plist: {key} must be the discreet label 'Chairside'")
    label = str(info.get("CFBundleDisplayName", "")).lower()
    if any(word in label for word in MEDICAL_WORDS):
        fail("Info.plist: home-screen label must contain no medical words")
    if info.get("ChairsideSupabaseURL") != "$(CHAIRSIDE_SUPABASE_URL)":
        fail("Info.plist: ChairsideSupabaseURL must come from the CHAIRSIDE_SUPABASE_URL build setting")
    if info.get("ChairsideSupabaseAnonKey") != "$(CHAIRSIDE_SUPABASE_ANON_KEY)":
        fail("Info.plist: ChairsideSupabaseAnonKey must come from the CHAIRSIDE_SUPABASE_ANON_KEY build setting")
    fonts = info.get("UIAppFonts")
    if fonts != ["SourceSerif4.ttf", "AtkinsonHyperlegibleNext.ttf", "AtkinsonHyperlegibleMono.ttf"]:
        fail(f"Info.plist: UIAppFonts must list the three bundled fonts, got {fonts!r}")
    if info.get("UILaunchScreen", {}).get("UIColorName") != "LaunchBackground":
        fail("Info.plist: UILaunchScreen must use the LaunchBackground (#1A1715) color")
    if info.get("ITSAppUsesNonExemptEncryption") is not False:
        fail("Info.plist: ITSAppUsesNonExemptEncryption must be false")

    launch = json.loads(
        (APP / "Resources" / "Assets.xcassets" / "LaunchBackground.colorset" / "Contents.json").read_text()
    )
    components = launch["colors"][0]["color"]["components"]
    rgb = tuple(int(str(components[c]), 16) if str(components[c]).startswith("0x") else round(float(components[c]) * 255)
                for c in ("red", "green", "blue"))
    if rgb != (0x1A, 0x17, 0x15):
        fail(f"LaunchBackground must be #1A1715, got {rgb!r}")


def check_no_secrets() -> None:
    jwt = re.compile(rb"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.")
    supabase_host = re.compile(rb"https://[a-z0-9]{20}\.supabase\.co")
    for path in list((REPO / "ios").rglob("*")):
        if not path.is_file() or "Packages" in path.parts or path.suffix in {".png", ".ttf"}:
            continue
        data = path.read_bytes()
        if jwt.search(data):
            fail(f"{path.relative_to(REPO)}: contains what looks like a JWT; never commit Supabase keys")
        if supabase_host.search(data):
            fail(f"{path.relative_to(REPO)}: contains a literal Supabase project URL")


def png_color_type(path: pathlib.Path) -> tuple[int, bool]:
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path} is not a PNG")
    color_type = data[25]
    has_trns = False
    offset = 8
    while offset < len(data):
        (length,) = struct.unpack(">I", data[offset : offset + 4])
        chunk = data[offset + 4 : offset + 8]
        if chunk == b"tRNS":
            has_trns = True
        offset += 12 + length
    return color_type, has_trns


def check_icons() -> None:
    source = REPO / "assets" / "icons" / "AppIcon.appiconset"
    target = APP / "Resources" / "Assets.xcassets" / "AppIcon.appiconset"
    comparison = filecmp.dircmp(source, target)
    if comparison.left_only or comparison.right_only or comparison.diff_files:
        fail(
            "AppIcon.appiconset differs from assets/icons: "
            f"only_in_assets={comparison.left_only} only_in_ios={comparison.right_only} diff={comparison.diff_files}"
        )
    for png in sorted(target.glob("*.png")):
        color_type, has_trns = png_color_type(png)
        if color_type != 2 or has_trns:
            fail(f"{png.name}: must be opaque RGB (color_type 2, no tRNS), got color_type={color_type} tRNS={has_trns}")


def check_project_yml() -> None:
    text = (REPO / "ios" / "project.yml").read_text()
    for needle in (
        "PRODUCT_BUNDLE_IDENTIFIER: com.readchairside.app\n",
        'iOS: "17.0"',
        'TARGETED_DEVICE_FAMILY: "1,2"',
        "EXCLUDED_SOURCE_FILE_NAMES: sample_edition.json",
        'SWIFT_VERSION: "6.0"',
        "SWIFT_STRICT_CONCURRENCY: complete",
    ):
        if needle not in text:
            fail(f"project.yml: missing {needle.strip()!r}")
    if list((REPO / "ios").glob("*.xcodeproj")):
        tracked = (REPO / ".gitignore").read_text()
        if "ios/*.xcodeproj" not in tracked:
            fail("Generated .xcodeproj must stay git-ignored")


def main() -> int:
    check_privacy_manifest()
    check_info_plist()
    check_no_secrets()
    check_icons()
    check_project_yml()
    if FAILURES:
        for message in FAILURES:
            print(f"ERROR: {message}", file=sys.stderr)
        return 1
    print("iOS resource checks passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
