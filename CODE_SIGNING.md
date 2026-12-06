# Code Signing Policy

## Attribution & Status

- **Code Signing Provider:** Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org) (for official Windows releases).
- **Publisher Name:** Because open-source certificates are issued to the SignPath Foundation, Windows SmartScreen and file properties will display **SignPath Foundation** as the signer, attesting that the executable was compiled directly from this public repository.
- **Current Status:** Policy published for SignPath Foundation open-source code signing onboarding. Automated Authenticode signing will activate on official Windows release builds once onboarding is approved and enabled in [`.github/workflows/build.yml`](.github/workflows/build.yml).

## Signing Scope

### Signed Artifacts (when active)
- Official Windows release executables (`poe-wealth.exe`) packaged in `poe-wealth-windows-x86_64.zip` and published on [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases).

### Not Signed
- Local developer builds or manually uploaded files.
- Pull request builds, feature branch builds, or unversioned artifacts.
- Third-party binaries or Linux release binaries (`poe-wealth` on Linux is verified via `SHA256SUMS.txt`).

## Source & Build Provenance

- **Official Repository:** https://github.com/dwea0935/PoE-Wealth (MIT License).
- **Official Website:** https://poewealth.cc ([poewealth.cc/code-signing](https://poewealth.cc/code-signing)).
- **Automated Public CI:** Release binaries are compiled exclusively on GitHub-hosted runners (`windows-latest` / `ubuntu-latest`) via [`.github/workflows/build.yml`](.github/workflows/build.yml).
- **Versioned Tags:** Official releases correspond strictly to versioned Git tags (`vMAJOR.MINOR.PATCH`).
- **Key Security:** Private signing keys are generated and stored exclusively inside SignPath's Hardware Security Module (HSM) and are never exported to developer machines, repositories, or CI logs.

## Team Roles & Responsibilities

PoE Wealth is maintained by its sole author:

- **Committer, Reviewer, and Approver:** Dwea ([`dwea0935`](https://github.com/dwea0935) · [dwea@poewealth.cc](mailto:dwea@poewealth.cc))

Operational safeguards:
- Multi-Factor Authentication (MFA) is required on both GitHub and SignPath accounts.
- Any external pull requests are manually audited before merging, with specific review of `Cargo.toml`, `Cargo.lock`, `build.rs`, and `.github/workflows/`.
- Release signing requests are manually approved only after verifying the tagged commit and CI build provenance.

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. PoE Wealth collects **zero telemetry or analytics**, runs **no developer backend server**, and stores all user data strictly locally. See the complete **Privacy Policy** (including third-party API privacy policies) in [`PRIVACY.md`](PRIVACY.md) or at [poewealth.cc/privacy](https://poewealth.cc/privacy).

## Integrity Verification & Incident Response

- **Checksum & Provenance Verification:** Every GitHub Release includes `SHA256SUMS.txt` and `release-manifest.json` containing SHA-256 hashes, CI workflow provenance, and VirusTotal report links for both the release archives and the extracted binaries (`poe-wealth.exe` and `poe-wealth`).
- **Reporting Security Issues:** If you believe a release binary does not match the public source code or has been compromised, please contact [dwea@poewealth.cc](mailto:dwea@poewealth.cc), report it via [GitHub Security Advisories](https://github.com/dwea0935/PoE-Wealth/security), and/or contact SignPath Support at [support@signpath.io](mailto:support@signpath.io).
- **Response Procedure:** Upon any suspected compromise of build credentials or signing pipelines, SignPath API tokens will be revoked immediately, automated signing will be disabled, affected releases will be flagged or withdrawn, and a public security advisory will be published.
