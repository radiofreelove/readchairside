#!/usr/bin/env python3
"""Snapshot and clean up temporary App Store Connect development certificates (release-ios.yml).

Automatic cloud signing (`xcodebuild -allowProvisioningUpdates -authenticationKey...`) on an
ephemeral GitHub macOS runner makes Xcode create a fresh development signing certificate for
the archive step, because the runner's keychain is empty on every run. Left alone, those
certificates pile up until Apple's per-team development-certificate limit blocks releases.

    snapshot --out FILE
        Records the IDs of every development certificate that exists BEFORE the archive.
        Doubles as an early check that the App Store Connect API key works.

    cleanup --before FILE [--keychain PATH ...]
        Revokes ONLY development certificates that (1) did not exist in the snapshot and
        (2) whose DER bytes (SHA-1) are present in this runner's keychains, i.e. the
        temporary certificate this run created. Pre-existing certificates, certificates
        created elsewhere during the run, and every distribution certificate are never touched.

Authentication: an ES256 JWT minted from the `.p8` key with the system `openssl` binary
(Python's standard library has no ECDSA), using APP_STORE_CONNECT_KEY_ID,
APP_STORE_CONNECT_ISSUER_ID and APP_STORE_CONNECT_KEY_FILE from the environment.

Standard library only; run with `python3 -I`.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

API_BASE = "https://api.appstoreconnect.apple.com"
# `IOS_DEVELOPMENT` is the legacy iOS-only type; `DEVELOPMENT` is the unified "Apple Development"
# type that current Xcode releases create. Both are development-only; distribution types are
# never listed, so they can never be selected for deletion.
DEVELOPMENT_CERTIFICATE_TYPES = ("IOS_DEVELOPMENT", "DEVELOPMENT")
JWT_AUDIENCE = "appstoreconnect-v1"
JWT_LIFETIME_SECONDS = 600  # Apple caps App Store Connect API tokens at 20 minutes.
REQUEST_TIMEOUT_SECONDS = 30
MAX_ATTEMPTS = 4


class AscError(RuntimeError):
    """App Store Connect API or local signing failure."""


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode("ascii")


def _read_der_length(der: bytes, idx: int) -> tuple[int, int]:
    first = der[idx]
    idx += 1
    if first < 0x80:
        return first, idx
    count = first & 0x7F
    if count == 0 or count > 2:
        raise AscError("unsupported DER length encoding in ECDSA signature")
    length = int.from_bytes(der[idx : idx + count], "big")
    return length, idx + count


def ecdsa_der_to_raw(der: bytes, size: int = 32) -> bytes:
    """Converts an ASN.1 DER `SEQUENCE { INTEGER r, INTEGER s }` into JOSE `r || s`."""
    try:
        if der[0] != 0x30:
            raise AscError("ECDSA signature is not a DER SEQUENCE")
        seq_len, idx = _read_der_length(der, 1)
        if idx + seq_len != len(der):
            raise AscError("ECDSA signature has trailing or missing bytes")
        parts = []
        for _ in range(2):
            if der[idx] != 0x02:
                raise AscError("ECDSA signature component is not a DER INTEGER")
            int_len, idx = _read_der_length(der, idx + 1)
            value = der[idx : idx + int_len]
            idx += int_len
            value = value.lstrip(b"\x00")
            if len(value) > size:
                raise AscError("ECDSA signature component is too large for P-256")
            parts.append(value.rjust(size, b"\x00"))
        if idx != len(der):
            raise AscError("ECDSA signature has trailing bytes")
    except IndexError as exc:
        raise AscError("truncated ECDSA signature") from exc
    return parts[0] + parts[1]


def mint_jwt(key_file: str, key_id: str, issuer_id: str, now: int | None = None) -> str:
    issued_at = int(time.time()) if now is None else now
    header = {"alg": "ES256", "kid": key_id, "typ": "JWT"}
    payload = {
        "iss": issuer_id,
        "iat": issued_at,
        "exp": issued_at + JWT_LIFETIME_SECONDS,
        "aud": JWT_AUDIENCE,
    }
    signing_input = (
        b64url(json.dumps(header, separators=(",", ":")).encode("utf-8"))
        + "."
        + b64url(json.dumps(payload, separators=(",", ":")).encode("utf-8"))
    )
    proc = subprocess.run(
        ["openssl", "dgst", "-sha256", "-sign", key_file],
        input=signing_input.encode("ascii"),
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0 or not proc.stdout:
        detail = proc.stderr.decode("utf-8", "replace").strip()
        raise AscError(f"openssl could not sign the App Store Connect JWT: {detail}")
    return signing_input + "." + b64url(ecdsa_der_to_raw(proc.stdout))


class AscClient:
    def __init__(self, key_file: str, key_id: str, issuer_id: str) -> None:
        self._key_file = key_file
        self._key_id = key_id
        self._issuer_id = issuer_id
        self._token = ""
        self._token_minted_at = 0.0

    def _bearer(self) -> str:
        if not self._token or time.time() - self._token_minted_at > JWT_LIFETIME_SECONDS - 120:
            self._token = mint_jwt(self._key_file, self._key_id, self._issuer_id)
            self._token_minted_at = time.time()
        return self._token

    def request(self, method: str, url: str) -> tuple[int, bytes]:
        if not url.startswith(API_BASE + "/"):
            raise AscError(f"refusing to send App Store Connect credentials to {url}")
        last_error = ""
        for attempt in range(1, MAX_ATTEMPTS + 1):
            req = urllib.request.Request(url, method=method)
            req.add_header("Authorization", f"Bearer {self._bearer()}")
            req.add_header("Accept", "application/json")
            try:
                with urllib.request.urlopen(req, timeout=REQUEST_TIMEOUT_SECONDS) as res:
                    return res.status, res.read()
            except urllib.error.HTTPError as exc:
                body = exc.read()
                if exc.code == 429 or exc.code >= 500:
                    last_error = f"HTTP {exc.code}"
                else:
                    return exc.code, body
            except (urllib.error.URLError, TimeoutError, OSError) as exc:
                last_error = str(exc)
            if attempt < MAX_ATTEMPTS:
                time.sleep(2**attempt)
        raise AscError(f"{method} {url} failed after {MAX_ATTEMPTS} attempts: {last_error}")


def list_development_certificates(client: AscClient) -> list[dict[str, str]]:
    query = urllib.parse.urlencode(
        {"filter[certificateType]": ",".join(DEVELOPMENT_CERTIFICATE_TYPES), "limit": "200"}
    )
    url: str | None = f"{API_BASE}/v1/certificates?{query}"
    certificates: list[dict[str, str]] = []
    pages = 0
    while url:
        pages += 1
        if pages > 50:
            raise AscError("certificate listing did not terminate after 50 pages")
        status, body = client.request("GET", url)
        if status != 200:
            raise AscError(
                f"GET /v1/certificates returned HTTP {status}: "
                f"{body[:300].decode('utf-8', 'replace')}"
            )
        doc = json.loads(body)
        for item in doc.get("data", []):
            attrs = item.get("attributes") or {}
            cert_type = str(attrs.get("certificateType") or "")
            if cert_type not in DEVELOPMENT_CERTIFICATE_TYPES:
                continue
            content = attrs.get("certificateContent") or ""
            sha1 = ""
            if content:
                sha1 = hashlib.sha1(base64.b64decode(content)).hexdigest().upper()  # noqa: S324
            certificates.append(
                {
                    "id": str(item.get("id") or ""),
                    "type": cert_type,
                    "name": str(attrs.get("displayName") or attrs.get("name") or ""),
                    "sha1": sha1,
                }
            )
        url = (doc.get("links") or {}).get("next")
    return [c for c in certificates if c["id"]]


def keychain_certificate_sha1s(keychains: list[str]) -> set[str]:
    cmd = ["security", "find-certificate", "-a", "-Z", *keychains]
    proc = subprocess.run(cmd, capture_output=True, check=False)
    text = proc.stdout.decode("utf-8", "replace")
    return {m.upper() for m in re.findall(r"SHA-1 hash:\s*([0-9A-Fa-f]{40})", text)}


def select_temporary_certificates(
    before_ids: set[str], after: list[dict[str, str]], runner_sha1s: set[str]
) -> tuple[list[dict[str, str]], list[dict[str, str]]]:
    """Returns (to_delete, new_but_kept). Only new development certs held by this runner go."""
    to_delete: list[dict[str, str]] = []
    kept: list[dict[str, str]] = []
    for cert in after:
        if cert["id"] in before_ids:
            continue
        if cert["type"] not in DEVELOPMENT_CERTIFICATE_TYPES:
            continue
        if cert["sha1"] and cert["sha1"] in runner_sha1s:
            to_delete.append(cert)
        else:
            kept.append(cert)
    return to_delete, kept


def client_from_env() -> AscClient:
    missing = [
        name
        for name in ("APP_STORE_CONNECT_KEY_ID", "APP_STORE_CONNECT_ISSUER_ID", "APP_STORE_CONNECT_KEY_FILE")
        if not os.environ.get(name, "").strip()
    ]
    if missing:
        raise AscError(f"missing environment variables: {', '.join(missing)}")
    key_file = os.environ["APP_STORE_CONNECT_KEY_FILE"].strip()
    if not os.path.isfile(key_file):
        raise AscError("APP_STORE_CONNECT_KEY_FILE does not point at a file")
    return AscClient(
        key_file,
        os.environ["APP_STORE_CONNECT_KEY_ID"].strip(),
        os.environ["APP_STORE_CONNECT_ISSUER_ID"].strip(),
    )


def count_enabled_ios_devices(client: AscClient) -> int | None:
    """Read-only preflight: automatic archive signing needs a development provisioning profile,
    which Apple generally will not issue to a team with zero registered devices."""
    query = urllib.parse.urlencode(
        {"filter[platform]": "IOS", "filter[status]": "ENABLED", "limit": "1"}
    )
    status, body = client.request("GET", f"{API_BASE}/v1/devices?{query}")
    if status != 200:
        return None
    doc = json.loads(body)
    total = (doc.get("meta") or {}).get("paging", {}).get("total")
    return int(total) if isinstance(total, int) else len(doc.get("data", []))


def cmd_snapshot(args: argparse.Namespace) -> int:
    client = client_from_env()
    certs = list_development_certificates(client)
    ids = sorted(c["id"] for c in certs)
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump({"ids": ids}, fh)
    print(f"Recorded {len(ids)} pre-existing development certificate(s).")
    devices = count_enabled_ios_devices(client)
    if devices == 0:
        print(
            "::warning::No enabled iOS devices are registered for this team. If the archive step "
            "fails with 'Your team has no devices', register one iPhone or iPad UDID under "
            "Certificates, Identifiers & Profiles > Devices and re-run."
        )
    elif devices is None:
        print("Could not read the registered device count (non-fatal).")
    return 0


def cmd_cleanup(args: argparse.Namespace) -> int:
    if not os.path.isfile(args.before):
        print("No pre-run certificate snapshot; nothing is revoked.")
        return 0
    with open(args.before, encoding="utf-8") as fh:
        before_ids = set(json.load(fh).get("ids", []))
    client = client_from_env()
    after = list_development_certificates(client)
    runner_sha1s = keychain_certificate_sha1s(args.keychain or [])
    to_delete, kept = select_temporary_certificates(before_ids, after, runner_sha1s)
    for cert in kept:
        print(
            f"::warning::Leaving new development certificate {cert['id']} ({cert['name']}): "
            "it is not in this runner's keychain, so it was not created by this run."
        )
    failures = 0
    for cert in to_delete:
        status, body = client.request("DELETE", f"{API_BASE}/v1/certificates/{cert['id']}")
        if status in (200, 204, 404):
            print(f"Revoked temporary runner development certificate {cert['id']} ({cert['name']}).")
        else:
            failures += 1
            print(
                f"::error::Could not revoke temporary development certificate {cert['id']}: "
                f"HTTP {status} {body[:200].decode('utf-8', 'replace')}"
            )
    if not to_delete:
        print("No temporary runner development certificate to revoke.")
    return 1 if failures else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    sub = parser.add_subparsers(dest="command", required=True)
    snap = sub.add_parser("snapshot")
    snap.add_argument("--out", required=True)
    snap.set_defaults(func=cmd_snapshot)
    clean = sub.add_parser("cleanup")
    clean.add_argument("--before", required=True)
    clean.add_argument("--keychain", action="append")
    clean.set_defaults(func=cmd_cleanup)
    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except AscError as exc:
        print(f"::error::{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
