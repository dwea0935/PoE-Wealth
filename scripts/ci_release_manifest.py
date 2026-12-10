#!/usr/bin/env python3
"""
Automated CI release manifest, SHA256SUMS.txt, VirusTotal v3 submission/polling,
GitHub Release notes, and README.md updater for PoE Wealth.

Uses only the Python 3 standard library (zero external dependencies).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import tarfile
import time
import urllib.error
import urllib.request
import uuid
import zipfile
from pathlib import Path
from typing import Any

VT_API_BASE = "https://www.virustotal.com/api/v3"
VT_DIRECT_LIMIT_BYTES = 32 * 1024 * 1024
V123_WIN_VT = "https://www.virustotal.com/gui/file/6258e59af36610eec200572014639bf7d6903c97cf4ad948e1c9cba9dcc95ac3"
V123_LIN_VT = "https://www.virustotal.com/gui/file/a736279b68ef0ae36008f5b8684632fc070e9f37c14efda3cfd6c906db11a0bb"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1024 * 1024):
            h.update(chunk)
    return h.hexdigest()


def _extract_rust_str_list(raw_block: str) -> list[str]:
    out: list[str] = []
    for item in re.finditer(r'"((?:\\.|[^"\\])*)"', raw_block):
        unescaped = (
            item.group(1)
            .replace('\\"', '"')
            .replace("\\\\", "\\")
            .replace("\\n", " ")
            .strip()
        )
        if unescaped:
            out.append(unescaped)
    return out


def parse_changelog_from_app_info(app_info_path: Path, version: str) -> tuple[str, list[str], list[str]]:
    """Extracts `(title, highlights, technical_review)` for `version` directly from `crates/poe-core/src/app_info.rs`."""
    if not app_info_path.is_file():
        return ("", [], [])
    src = app_info_path.read_text(encoding="utf-8")
    pattern = re.compile(
        r'ChangelogEntry\s*\{\s*'
        r'version:\s*"' + re.escape(version) + r'"\s*,\s*'
        r'date:\s*"[^"]*"\s*,\s*'
        r'title:\s*"((?:\\.|[^"\\])*)"\s*,\s*'
        r'changes:\s*&\[(.*?)\]\s*,\s*'
        r'(?:technical_review:\s*&\[(.*?)\]\s*,?\s*)?'
        r'\}',
        re.DOTALL,
    )
    m = pattern.search(src)
    if not m:
        return ("", [], [])
    raw_title, raw_changes, raw_tech = m.group(1), m.group(2), m.group(3) or ""
    title = raw_title.replace('\\"', '"').replace("\\\\", "\\").strip()
    highlights = _extract_rust_str_list(raw_changes)
    technical_review = _extract_rust_str_list(raw_tech)
    return (title, highlights, technical_review)


def vt_request_json(
    url: str,
    api_key: str,
    method: str = "GET",
    body: bytes | None = None,
    content_type: str | None = None,
) -> dict[str, Any]:
    headers = {
        "x-apikey": api_key,
        "Accept": "application/json",
        "User-Agent": "PoE-Wealth-CI/1.0 (+https://poewealth.cc)",
    }
    if content_type:
        headers["Content-Type"] = content_type

    for attempt in range(4):
        req = urllib.request.Request(url, data=body, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=120) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            if e.code == 429 and attempt < 3:
                print(f"[VT] HTTP 429 rate-limit encountered; sleeping 35s (attempt {attempt + 1}/4)...", flush=True)
                time.sleep(35)
                continue
            raise
    raise RuntimeError(f"Exhausted retries requesting {url}")


def build_multipart_file_body(filename: str, file_bytes: bytes) -> tuple[bytes, str]:
    boundary = f"----PoEWealthVTBoundary{uuid.uuid4().hex}"
    parts = [
        f"--{boundary}\r\n".encode("utf-8"),
        f'Content-Disposition: form-data; name="file"; filename="{filename}"\r\n'.encode("utf-8"),
        b"Content-Type: application/octet-stream\r\n\r\n",
        file_bytes,
        f"\r\n--{boundary}--\r\n".encode("utf-8"),
    ]
    return b"".join(parts), f"multipart/form-data; boundary={boundary}"


def extract_vt_counts(stats: dict[str, Any]) -> tuple[int, int] | None:
    malicious = int(stats.get("malicious", 0)) + int(stats.get("suspicious", 0))
    harmless = int(stats.get("harmless", 0))
    undetected = int(stats.get("undetected", 0))
    total = malicious + harmless + undetected
    if total <= 0:
        return None
    return (malicious, total)


def scan_binary_on_virustotal(filename: str, file_bytes: bytes, sha256: str, api_key: str) -> tuple[int, int] | None:
    """Uploads `file_bytes` to VirusTotal v3 (or reuses an existing completed scan) and polls to completion."""
    try:
        existing = vt_request_json(f"{VT_API_BASE}/files/{sha256}", api_key)
        stats = existing.get("data", {}).get("attributes", {}).get("last_analysis_stats", {})
        counts = extract_vt_counts(stats)
        if counts and counts[1] >= 40:
            print(f"[VT] Reused completed report for {filename}: {counts[0]}/{counts[1]}", flush=True)
            return counts
    except urllib.error.HTTPError as e:
        if e.code != 404:
            print(f"[VT] Lookup notice for {filename}: HTTP {e.code}", flush=True)
    except Exception as exc:
        print(f"[VT] Lookup warning for {filename}: {exc}", flush=True)

    try:
        upload_url = f"{VT_API_BASE}/files"
        if len(file_bytes) >= VT_DIRECT_LIMIT_BYTES:
            time.sleep(16)
            url_resp = vt_request_json(f"{VT_API_BASE}/files/upload_url", api_key)
            upload_url = url_resp["data"]

        time.sleep(16)
        body, content_type = build_multipart_file_body(filename, file_bytes)
        print(f"[VT] Uploading {filename} ({len(file_bytes)} bytes, sha256={sha256[:12]}...)...", flush=True)
        up_resp = vt_request_json(upload_url, api_key, method="POST", body=body, content_type=content_type)
        analysis_id = up_resp["data"]["id"]

        for poll_idx in range(1, 25):
            time.sleep(20)
            an_resp = vt_request_json(f"{VT_API_BASE}/analyses/{analysis_id}", api_key)
            attrs = an_resp.get("data", {}).get("attributes", {})
            status = attrs.get("status", "")
            stats = attrs.get("stats", {})
            counts = extract_vt_counts(stats)
            print(f"[VT] Poll {poll_idx}/24 for {filename}: status={status} counts={counts}", flush=True)
            if status == "completed" and counts:
                return counts

        # Final fallback check on file object
        time.sleep(16)
        final_obj = vt_request_json(f"{VT_API_BASE}/files/{sha256}", api_key)
        stats = final_obj.get("data", {}).get("attributes", {}).get("last_analysis_stats", {})
        return extract_vt_counts(stats)
    except Exception as exc:
        print(f"::warning::VirusTotal scan for {filename} did not complete in CI window: {exc}", flush=True)
        return None


def render_release_notes(manifest: dict[str, Any]) -> str:
    tag = manifest["tag"]
    repo = manifest["repo"]
    win = manifest["windows"]
    lin = manifest["linux"]
    title = manifest.get("title") or ""
    highlights: list[str] = manifest.get("highlights") or []
    technical_review: list[str] = manifest.get("technical_review") or []

    heading = f"## PoE Wealth {tag} — {title}" if title else f"## PoE Wealth {tag}"
    lines: list[str] = [
        heading,
        "",
        "Standalone native Path of Exile 1 & 2 net-worth, stash valuation, economy snapshot, and goal tracker for **Windows (x86_64)** and **Linux (x86_64 Wayland/X11)**.",
        "",
    ]

    if highlights:
        lines.append("### Highlights")
        for h in highlights:
            lines.append(f"- {h}")
        lines.append("")

    if technical_review:
        lines.append("### Technical Review")
        for tr in technical_review:
            lines.append(f"- {tr}")
        lines.append("")

    lines.extend(
        [
            "### Downloads",
            "- **Windows:** `poe-wealth-windows-x86_64.zip` — extract and run `poe-wealth.exe` (single executable: DirectX 12 / Vulkan / WARP, static CRT, embedded WebView2, bundled SQLite, zero extra DLLs required)",
            "- **Linux:** `poe-wealth-linux-x86_64.tar.gz` — extract and run `./poe-wealth` (single self-contained `libc`-only ELF binary with bundled SQLite, runtime multi-WebKitGTK `6.0`/`5.0`/`4.1`/`4.0` sign-in discovery + automatic browser fallback, and optional `.desktop` / `.svg` icon)",
            "",
            "### SHA-256 Checksums",
            "```text",
            f"{win['archive_sha256']}  {win['archive']}",
            f"{lin['archive_sha256']}  {lin['archive']}",
            f"{win['binary_sha256']}  {win['binary']}",
            f"{lin['binary_sha256']}  {lin['binary']}",
            "```",
            "",
            "### VirusTotal & Build Provenance",
        ]
    )

    win_det = win.get("vt_detections")
    lin_det = lin.get("vt_detections")
    lines.append(f"- **CI Build Provenance:** [`{manifest['short_sha']}`]({manifest['ci_run_url']})")
    if win_det:
        lines.append(f"- **Windows (`poe-wealth.exe` — {win_det}):** [VirusTotal Report]({win['vt_url']})")
    else:
        lines.append(f"- **Windows (`poe-wealth.exe`):** [VirusTotal SHA-256 Lookup]({win['vt_url']})")
    if lin_det:
        lines.append(f"- **Linux (`poe-wealth` — {lin_det}):** [VirusTotal Report]({lin['vt_url']})")
    else:
        lines.append(f"- **Linux (`poe-wealth`):** [VirusTotal SHA-256 Lookup]({lin['vt_url']})")

    lines.extend(
        [
            "",
            "### Code Signing Policy & Privacy",
            f"- [Binary Verification & Code Signing Policy](https://poewealth.cc/code-signing) ([CODE_SIGNING.md](https://github.com/{repo}/blob/main/CODE_SIGNING.md)): official releases are currently unsigned open-source binaries compiled publicly on GitHub Actions with `SHA256SUMS.txt` and VirusTotal verification.",
            f"- [Privacy Policy](https://poewealth.cc/privacy) ([PRIVACY.md](https://github.com/{repo}/blob/main/PRIVACY.md)) — Zero telemetry; local-only SQLite storage.",
            "",
        ]
    )
    return "\n".join(lines)


def render_readme_vt_block(manifest: dict[str, Any]) -> str:
    tag = manifest["tag"]
    repo = manifest["repo"]
    short_sha = manifest["short_sha"]
    ci_url = manifest["ci_run_url"]
    win = manifest["windows"]
    lin = manifest["linux"]
    win_det = win.get("vt_detections")
    lin_det = lin.get("vt_detections")
    release_url = f"https://github.com/{repo}/releases/tag/{tag}"

    both_zero = (
        win.get("vt_malicious") == 0
        and lin.get("vt_malicious") == 0
        and win_det is not None
        and lin_det is not None
    )

    if both_zero:
        return "\n".join(
            [
                "<!-- VIRUSTOTAL_START -->",
                f"### VirusTotal (`{tag}`)",
                f"CI build [`{short_sha}`]({ci_url}) — **0 detections** (`SHA256SUMS.txt` on [GitHub Releases]({release_url})):",
                f"- **Windows (`poe-wealth.exe` — {win_det}):** `{win['binary_sha256']}` ([VirusTotal Report]({win['vt_url']}))",
                f"- **Linux (`poe-wealth` — {lin_det}):** `{lin['binary_sha256']}` ([VirusTotal Report]({lin['vt_url']}))",
                "<!-- VIRUSTOTAL_END -->",
            ]
        )

    win_lbl = f"Windows (`poe-wealth.exe` — {win_det})" if win_det else "Windows (`poe-wealth.exe`)"
    lin_lbl = f"Linux (`poe-wealth` — {lin_det})" if lin_det else "Linux (`poe-wealth`)"
    block = [
        "<!-- VIRUSTOTAL_START -->",
        f"### Integrity & VirusTotal (`{tag}`)",
        f"CI build [`{short_sha}`]({ci_url}) (`SHA256SUMS.txt` on [GitHub Releases]({release_url})):",
        f"- **{win_lbl}:** `{win['binary_sha256']}` ([VirusTotal Lookup]({win['vt_url']}))",
        f"- **{lin_lbl}:** `{lin['binary_sha256']}` ([VirusTotal Lookup]({lin['vt_url']}))",
        f"- **Prior `v1.2.3` Baseline (0 detections):** [Windows `poe-wealth.exe` (0/68)]({V123_WIN_VT}) · [Linux `poe-wealth` (0/58)]({V123_LIN_VT})",
        "<!-- VIRUSTOTAL_END -->",
    ]
    return "\n".join(block)


def update_readme_file(readme_path: Path, manifest: dict[str, Any]) -> bool:
    orig = readme_path.read_text(encoding="utf-8")
    updated = orig
    version = manifest["version"]
    tag = manifest["tag"]

    updated = re.sub(
        r"\*\*Version\s+[0-9]+\.[0-9]+\.[0-9]+(\s+—\s+Developed by Dwea)",
        f"**Version {version}\\1",
        updated,
        count=1,
    )
    updated = re.sub(
        r"Download the latest `v[0-9]+\.[0-9]+\.[0-9]+` build",
        f"Download the latest `{tag}` build",
        updated,
        count=1,
    )

    vt_block = render_readme_vt_block(manifest)
    if "<!-- VIRUSTOTAL_START -->" in updated and "<!-- VIRUSTOTAL_END -->" in updated:
        updated = re.sub(
            r"<!-- VIRUSTOTAL_START -->.*?<!-- VIRUSTOTAL_END -->",
            vt_block,
            updated,
            count=1,
            flags=re.DOTALL,
        )
    else:
        updated = re.sub(
            r"### (?:Integrity & )?VirusTotal \(`v[^`]+`\).*?(?=\n<details>)",
            vt_block + "\n",
            updated,
            count=1,
            flags=re.DOTALL,
        )

    if updated != orig:
        readme_path.write_text(updated, encoding="utf-8")
        return True
    return False


def extract_windows_exe(zip_path: Path) -> bytes:
    with zipfile.ZipFile(zip_path, "r") as zf:
        for member in zf.namelist():
            if member.endswith("poe-wealth.exe"):
                return zf.read(member)
    raise RuntimeError(f"poe-wealth.exe not found inside {zip_path}")


def extract_linux_elf(tgz_path: Path) -> bytes:
    with tarfile.open(tgz_path, "r:gz") as tf:
        for member in tf.getmembers():
            if member.isfile() and (member.name == "poe-wealth" or member.name.endswith("/poe-wealth")):
                f = tf.extractfile(member)
                if f is not None:
                    return f.read()
    raise RuntimeError(f"poe-wealth ELF binary not found inside {tgz_path}")


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate PoE Wealth release manifest, VT report, and README sync")
    parser.add_argument("--update-readme-from-manifest", type=Path, help="Only update README.md from an existing release-manifest.json")
    parser.add_argument("--readme", type=Path, default=Path("README.md"))
    parser.add_argument("--tag", type=str)
    parser.add_argument("--repo", type=str, default="dwea0935/PoE-Wealth")
    parser.add_argument("--commit", type=str)
    parser.add_argument("--run-id", type=str)
    parser.add_argument("--assets-dir", type=Path, default=Path("release-assets"))
    parser.add_argument("--app-info", type=Path, default=Path("crates/poe-core/src/app_info.rs"))
    parser.add_argument("--notes-out", type=Path, default=Path("release-notes.md"))
    parser.add_argument("--scan-virustotal", action="store_true")
    args = parser.parse_args()

    if args.update_readme_from_manifest:
        manifest = json.loads(args.update_readme_from_manifest.read_text(encoding="utf-8"))
        changed = update_readme_file(args.readme, manifest)
        print(f"README updated={changed} from {args.update_readme_from_manifest}")
        return 0

    if not args.tag or not args.commit or not args.run_id:
        parser.error("--tag, --commit, and --run-id are required when generating a release manifest")

    tag = args.tag
    version = tag.lstrip("v")
    short_sha = args.commit[:7]
    ci_run_url = f"https://github.com/{args.repo}/actions/runs/{args.run_id}"

    win_zip = args.assets_dir / "poe-wealth-windows-x86_64.zip"
    lin_tgz = args.assets_dir / "poe-wealth-linux-x86_64.tar.gz"
    win_exe_bytes = extract_windows_exe(win_zip)
    lin_elf_bytes = extract_linux_elf(lin_tgz)

    win_zip_sha = sha256_file(win_zip)
    lin_tgz_sha = sha256_file(lin_tgz)
    win_bin_sha = sha256_bytes(win_exe_bytes)
    lin_bin_sha = sha256_bytes(lin_elf_bytes)

    sums_path = args.assets_dir / "SHA256SUMS.txt"
    sums_path.write_text(
        f"{win_zip_sha}  poe-wealth-windows-x86_64.zip\n"
        f"{lin_tgz_sha}  poe-wealth-linux-x86_64.tar.gz\n"
        f"{win_bin_sha}  poe-wealth.exe\n"
        f"{lin_bin_sha}  poe-wealth\n",
        encoding="utf-8",
    )

    title, highlights, technical_review = parse_changelog_from_app_info(args.app_info, version)

    win_counts: tuple[int, int] | None = None
    lin_counts: tuple[int, int] | None = None
    vt_api_key = os.environ.get("VT_API_KEY", "").strip()
    if args.scan_virustotal:
        if vt_api_key:
            win_counts = scan_binary_on_virustotal("poe-wealth.exe", win_exe_bytes, win_bin_sha, vt_api_key)
            lin_counts = scan_binary_on_virustotal("poe-wealth", lin_elf_bytes, lin_bin_sha, vt_api_key)
        else:
            print("[VT] VT_API_KEY secret not set; publishing deterministic SHA-256 VirusTotal lookup URLs.", flush=True)

    manifest: dict[str, Any] = {
        "version": version,
        "tag": tag,
        "repo": args.repo,
        "title": title,
        "commit_sha": args.commit,
        "short_sha": short_sha,
        "ci_run_id": args.run_id,
        "ci_run_url": ci_run_url,
        "highlights": highlights,
        "technical_review": technical_review,
        "windows": {
            "archive": "poe-wealth-windows-x86_64.zip",
            "archive_size": win_zip.stat().st_size,
            "archive_sha256": win_zip_sha,
            "binary": "poe-wealth.exe",
            "binary_sha256": win_bin_sha,
            "vt_url": f"https://www.virustotal.com/gui/file/{win_bin_sha}",
            "vt_malicious": win_counts[0] if win_counts else None,
            "vt_total": win_counts[1] if win_counts else None,
            "vt_detections": f"{win_counts[0]}/{win_counts[1]}" if win_counts else None,
        },
        "linux": {
            "archive": "poe-wealth-linux-x86_64.tar.gz",
            "archive_size": lin_tgz.stat().st_size,
            "archive_sha256": lin_tgz_sha,
            "binary": "poe-wealth",
            "binary_sha256": lin_bin_sha,
            "vt_url": f"https://www.virustotal.com/gui/file/{lin_bin_sha}",
            "vt_malicious": lin_counts[0] if lin_counts else None,
            "vt_total": lin_counts[1] if lin_counts else None,
            "vt_detections": f"{lin_counts[0]}/{lin_counts[1]}" if lin_counts else None,
        },
    }

    manifest_path = args.assets_dir / "release-manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    args.notes_out.write_text(render_release_notes(manifest), encoding="utf-8")
    print(f"Wrote {sums_path}, {manifest_path}, and {args.notes_out}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
