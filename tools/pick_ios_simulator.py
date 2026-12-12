#!/usr/bin/env python3
"""Prints the UDID of the most compact available iPhone simulator on the newest iOS runtime.

Reads `xcrun simctl list -j devices available` from stdin. Preference order favours the smallest
supported screens (Chairside's 320x568 overflow budget cannot be simulated on iOS 17+, so the
4.7-inch iPhone SE is the closest compact target), then falls back to any iPhone.
"""

from __future__ import annotations

import json
import re
import sys

PREFERRED = (
    "iPhone SE (3rd generation)",
    "iPhone SE (2nd generation)",
    "iPhone 16e",
    "iPhone 17e",
    "iPhone 13 mini",
    "iPhone 12 mini",
)


def runtime_version(identifier: str) -> tuple[int, ...]:
    match = re.search(r"iOS-(\d+(?:-\d+)*)$", identifier)
    if not match:
        return ()
    return tuple(int(part) for part in match.group(1).split("-"))


def main() -> int:
    payload = json.load(sys.stdin)
    candidates: list[tuple[tuple[int, ...], str, str]] = []
    for runtime, devices in payload.get("devices", {}).items():
        version = runtime_version(runtime)
        if not version or version < (17,):
            continue
        for device in devices:
            if device.get("isAvailable", True) and device.get("name", "").startswith("iPhone"):
                candidates.append((version, device["name"], device["udid"]))
    if not candidates:
        print("ERROR: no available iPhone simulator on iOS 17+", file=sys.stderr)
        return 1

    newest = max(version for version, _, _ in candidates)
    on_newest = [c for c in candidates if c[0] == newest]
    for name in PREFERRED:
        for _, device_name, udid in on_newest:
            if device_name == name:
                print(f"{udid} {'.'.join(map(str, newest))} {device_name}")
                return 0
    _, device_name, udid = sorted(on_newest, key=lambda c: c[1])[0]
    print(f"{udid} {'.'.join(map(str, newest))} {device_name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
