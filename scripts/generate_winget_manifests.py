#!/usr/bin/env python3
"""Generate Microsoft WinGet 1.6.0 manifests for Dwea.PoEWealth.

Usage:
  python3 scripts/generate_winget_manifests.py \\
    --version 1.3.0 \\
    --sha256 1d7d8827772966b97025840108eac5de14a5aebb2af0d13b0f003f7227691210 \\
    --release-date 2026-12-10

  # Or derive version/sha256/date automatically from a CI release-manifest.json:
  python3 scripts/generate_winget_manifests.py --manifest release-manifest.json
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

PACKAGE_ID = "Dwea.PoEWealth"
REPO_URL = "https://github.com/dwea0935/PoE-Wealth"
SITE_URL = "https://poewealth.cc"
MANIFEST_VERSION = "1.6.0"


def validate_inputs(version: str, sha256: str, release_date: str) -> tuple[str, str, str]:
    ver = version.strip().lstrip("vV")
    if not re.fullmatch(r"\d+\.\d+\.\d+", ver):
        raise ValueError(f"Expected MAJOR.MINOR.PATCH version, got {version!r}")
    digest = sha256.strip().upper()
    if not re.fullmatch(r"[0-9A-F]{64}", digest):
        raise ValueError(f"Expected 64-character hex SHA-256, got {sha256!r}")
    date = release_date.strip()
    if date and not re.fullmatch(r"\d{4}-\d{2}-\d{2}", date):
        raise ValueError(f"Expected YYYY-MM-DD release date, got {release_date!r}")
    return ver, digest, date


def load_from_manifest(path: Path) -> tuple[str, str, str]:
    data = json.loads(path.read_text(encoding="utf-8"))
    version = str(data.get("version") or data.get("tag") or "").strip()
    windows = data.get("windows") or {}
    sha256 = str(windows.get("sha256") or "").strip()
    if not sha256:
        for entry in data.get("checksums") or []:
            if str(entry.get("file", "")).lower() == "poe-wealth-windows-x86_64.zip":
                sha256 = str(entry.get("sha256") or "").strip()
                break
    pub = str(data.get("published_at") or "").strip()
    release_date = pub[:10] if len(pub) >= 10 else ""
    return version, sha256, release_date


def render_manifests(version: str, sha256: str, release_date: str) -> dict[str, str]:
    tag = f"v{version}"
    zip_url = f"{REPO_URL}/releases/download/{tag}/poe-wealth-windows-x86_64.zip"
    release_url = f"{REPO_URL}/releases/tag/{tag}"

    version_yaml = (
        f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.{MANIFEST_VERSION}.schema.json\n"
        f"\n"
        f"PackageIdentifier: {PACKAGE_ID}\n"
        f"PackageVersion: {version}\n"
        f"DefaultLocale: en-US\n"
        f"ManifestType: version\n"
        f"ManifestVersion: {MANIFEST_VERSION}\n"
    )

    date_line = f"ReleaseDate: {release_date}\n" if release_date else ""
    installer_yaml = (
        f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.{MANIFEST_VERSION}.schema.json\n"
        f"\n"
        f"PackageIdentifier: {PACKAGE_ID}\n"
        f"PackageVersion: {version}\n"
        f"InstallerType: zip\n"
        f"NestedInstallerType: portable\n"
        f"NestedInstallerFiles:\n"
        f"- RelativeFilePath: poe-wealth.exe\n"
        f"  PortableCommandAlias: poe-wealth\n"
        f"{date_line}"
        f"Installers:\n"
        f"- Architecture: x64\n"
        f"  InstallerUrl: {zip_url}\n"
        f"  InstallerSha256: {sha256}\n"
        f"ManifestType: installer\n"
        f"ManifestVersion: {MANIFEST_VERSION}\n"
    )

    locale_yaml = (
        f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.{MANIFEST_VERSION}.schema.json\n"
        f"\n"
        f"PackageIdentifier: {PACKAGE_ID}\n"
        f"PackageVersion: {version}\n"
        f"PackageLocale: en-US\n"
        f"Publisher: Dwea\n"
        f"PublisherUrl: {SITE_URL}\n"
        f"PublisherSupportUrl: {REPO_URL}/issues\n"
        f"PrivacyUrl: {SITE_URL}/privacy\n"
        f"Author: Dwea\n"
        f"PackageName: PoE Wealth\n"
        f"PackageUrl: {SITE_URL}\n"
        f"License: MIT\n"
        f"LicenseUrl: {REPO_URL}/blob/main/LICENSE\n"
        f"ShortDescription: Native Rust net-worth, stash valuation, economy snapshot, and chase-item goal tracker for Path of Exile 1 & 2.\n"
        f"Description: |-\n"
        f"  PoE Wealth is a standalone, local-first desktop wealth and economy tracker for Path of Exile 1 and Path of Exile 2 built in Rust.\n"
        f"  Track stash valuation, Item Flow vs. Price Changes snapshots, character gear estimates, chase-item goals, and opt-in offline PoE 2 screenshot stash scanning with zero telemetry.\n"
        f"Moniker: poe-wealth\n"
        f"Tags:\n"
        f"- path-of-exile\n"
        f"- path-of-exile-2\n"
        f"- poe\n"
        f"- poe2\n"
        f"- economy\n"
        f"- tracker\n"
        f"- rust\n"
        f"ReleaseNotesUrl: {release_url}\n"
        f"ManifestType: defaultLocale\n"
        f"ManifestVersion: {MANIFEST_VERSION}\n"
    )

    return {
        f"{PACKAGE_ID}.yaml": version_yaml,
        f"{PACKAGE_ID}.installer.yaml": installer_yaml,
        f"{PACKAGE_ID}.locale.en-US.yaml": locale_yaml,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate WinGet 1.6.0 manifests for PoE Wealth.")
    parser.add_argument("--manifest", type=Path, help="Path to CI release-manifest.json")
    parser.add_argument("--version", default="", help="Release version (e.g. 1.3.0)")
    parser.add_argument("--sha256", default="", help="SHA-256 of poe-wealth-windows-x86_64.zip")
    parser.add_argument("--release-date", default="", help="Release date YYYY-MM-DD (optional)")
    parser.add_argument(
        "--out-root",
        type=Path,
        default=Path("packaging/winget/manifests"),
        help="Root directory matching microsoft/winget-pkgs/manifests",
    )
    args = parser.parse_args()

    version = args.version
    sha256 = args.sha256
    release_date = args.release_date

    if args.manifest is not None:
        m_ver, m_sha, m_date = load_from_manifest(args.manifest)
        version = version or m_ver
        sha256 = sha256 or m_sha
        release_date = release_date or m_date

    try:
        ver, digest, date = validate_inputs(version, sha256, release_date)
    except ValueError as err:
        print(f"error: {err}", file=sys.stderr)
        return 2

    target_dir = args.out_root / "d" / "Dwea" / "PoEWealth" / ver
    target_dir.mkdir(parents=True, exist_ok=True)
    for filename, content in render_manifests(ver, digest, date).items():
        out_path = target_dir / filename
        out_path.write_text(content, encoding="utf-8", newline="\n")
        print(f"wrote {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
