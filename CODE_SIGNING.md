# Code Signing & Binary Verification Policy

## Current Signing Status

- **Signing Status:** Official PoE Wealth binaries (`poe-wealth.exe` and `poe-wealth`) are **currently unsigned** open-source releases. PoE Wealth is not currently enrolled in SignPath or any paid Authenticode certificate program.
- **How Authenticity Is Verified Today:** Every official release is compiled publicly from this MIT-licensed repository on GitHub-hosted runners (`windows-latest` and `ubuntu-latest`) and ships with `SHA256SUMS.txt`, `release-manifest.json` (with exact CI run provenance links), and VirusTotal SHA-256 verification reports for both release archives and extracted binaries.
- **Windows SmartScreen Notice:** Because `poe-wealth.exe` is currently unsigned, Windows SmartScreen may show an "Unknown publisher" warning on newly released versions. You can verify the binary hash against `SHA256SUMS.txt`, inspect the public CI build run, or compile directly from source.

## Release Artifact Scope

### Official Verified Artifacts
- `poe-wealth-windows-x86_64.zip` (containing `poe-wealth.exe`) published on [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases).
- `poe-wealth-linux-x86_64.tar.gz` (containing `poe-wealth`) published on [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases).
- `SHA256SUMS.txt` and `release-manifest.json` generated inside the same CI workflow run.

### Unverified / Unofficial Builds
- Local developer builds or manually uploaded files outside tagged GitHub Releases.
- Pull request builds, feature branch builds, or third-party re-uploads.

## Source & Build Provenance

- **Official Repository:** https://github.com/dwea0935/PoE-Wealth (MIT License).
- **Official Website:** https://poewealth.cc ([poewealth.cc/code-signing](https://poewealth.cc/code-signing)).
- **Automated Public CI:** Release binaries are compiled exclusively on GitHub-hosted runners (`windows-latest` / `ubuntu-latest`) via [`.github/workflows/build.yml`](.github/workflows/build.yml).
- **Versioned Tags:** Official releases correspond strictly to immutable versioned Git tags (`vMAJOR.MINOR.PATCH`).

## Team Roles & Operational Safeguards

PoE Wealth is maintained by its sole author:

- **Maintainer & Release Approver:** Dwea ([`dwea0935`](https://github.com/dwea0935) · [dwea@poewealth.cc](mailto:dwea@poewealth.cc))

Operational safeguards:
- Multi-Factor Authentication (MFA) is enforced on the maintainer's GitHub account.
- Any external pull requests are manually audited before merging, with specific review of `Cargo.toml`, `Cargo.lock`, `build.rs`, and `.github/workflows/`.
- Linux ELF builds verify zero dynamic GTK, WebKitGTK, DBus, or SQLite dependencies, and Windows MSVC builds verify static CRT and embedded WebView2 linkage automatically in CI.

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. PoE Wealth collects **zero telemetry or analytics**, runs **no developer backend server**, and stores all user data strictly locally. See the complete **Privacy Policy** (including third-party API privacy policies) in [`PRIVACY.md`](PRIVACY.md) or at [poewealth.cc/privacy](https://poewealth.cc/privacy).

## Integrity Verification & Incident Response

- **Checksum & Provenance Verification:** Every GitHub Release includes `SHA256SUMS.txt` and `release-manifest.json` containing SHA-256 hashes, CI workflow provenance, and VirusTotal report links for both release archives and extracted binaries (`poe-wealth.exe` and `poe-wealth`).
- **Reporting Security Issues:** If you believe a release binary does not match the public source code or has been compromised, contact [dwea@poewealth.cc](mailto:dwea@poewealth.cc) or submit a report via [GitHub Security Advisories](https://github.com/dwea0935/PoE-Wealth/security).
- **Response Procedure:** Upon any suspected compromise of build credentials or release pipelines, credentials will be rotated immediately, affected releases will be flagged or withdrawn, and a public security advisory will be published.
