# Privacy Policy

**Effective Date:** December 11, 2026  
**Application:** PoE Wealth ([github.com/dwea0935/PoE-Wealth](https://github.com/dwea0935/PoE-Wealth))  
**Website:** [poewealth.cc/privacy](https://poewealth.cc/privacy)  
**Maintainer:** Dwea (`dwea0935`) · [dwea@poewealth.cc](mailto:dwea@poewealth.cc)

## Summary

PoE Wealth is a free, open-source, local-first desktop application. It collects **zero telemetry, analytics, crash reports, or usage tracking**, and never transmits your Path of Exile credentials, account name, stash items, or screenshots to any developer-owned or third-party relay server. `poewealth.cc` operates only a read-only public economy price cache (per `poe.ninja`'s API caching guidelines) and public release metadata endpoint.

## 1. Data Stored Locally on Your Device

All application state and cached economy data remain strictly on your local computer inside your user profile directory:

- **Linux:** `$XDG_CONFIG_HOME/poe-wealth/` (defaults to `~/.config/poe-wealth/`)
- **Windows:** `%APPDATA%\poe-wealth\`

Files stored in this directory:

- **`poe-wealth.db` & `poe-wealth-{7d,30d,180d}.db`**: Local SQLite 3 database and companion age-tiered compressed snapshot archives storing your synced PoE 1 stash snapshots, PoE 2 virtual tabs and snapshots, item valuations, equipped character gear/gem price estimates and upgrade history, economy deltas, goals, and cached market prices.
- **`config.json` & `config.ini`**: Selected league, character, tracked stash tabs, user preferences, tab order, and window geometry.
- **`session.key`**: Your Path of Exile 1 session token (`POESESSID`), isolated from `config.json`, written atomically via an owner-only (`0600`) temporary file on Linux and inside your private Windows user profile directory on Windows. It is never written to logs and is only sent over HTTPS to official `www.pathofexile.com` endpoints.
- **`screenshot-consent.json`**: Local opt-in consent record created only when you explicitly type the required agreement phrase to unlock the PoE 2 Offline Stash Scanner (and, if separately enabled, records `screenCaptureAllowed` for the optional interactive **Capture Area** region selector). Screenshots you pick, paste, drag, or capture are processed strictly in local memory and are never uploaded or transmitted anywhere.
- **`icons/`**: Locally cached item, currency, and UI icon assets to minimize repeat downloads.

### Ephemeral Sign-In Window

When you use **Sign in with Path of Exile**, PoE Wealth opens an isolated, ephemeral sign-in window (`WebView2` on Windows; on Linux, dynamically loading an installed `WebKitGTK 6.0`, `5.0`, `4.1`, or `4.0` runtime via `dlopen`, or falling back to an isolated Chromium/Brave/Chrome/Edge/Flatpak `--app` window with a temporary user-data directory deleted immediately on exit) pointing directly to `https://www.pathofexile.com/login`. PoE Wealth never reads, stores, or transmits your password or third-party login credentials (such as Steam or Epic Games); it only captures the resulting `POESESSID` cookie required to query your own stash and characters from Grinding Gear Games.

## 2. Outbound Network Requests

PoE Wealth connects only to the following public or official services when you sign in, sync your stash or character, run gear/gem price estimates, refresh market prices, or view item tooltips:

- **Grinding Gear Games** (`https://www.pathofexile.com`, `https://pathofexile.com`, `https://api.pathofexile.com`): Official Path of Exile 1 login, league list, character list, equipped gear/gems/passive jewels, your own stash tabs, and public Trade API price checks (`/api/trade/*` and `/api/trade2/*`). Your `POESESSID` cookie is sent **exclusively** to `pathofexile.com` endpoints, and PoE Wealth respects `X-Rate-Limit-*` response headers. See [Grinding Gear Games Terms of Use & Privacy Policy](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy).
- **PoE Wealth Economy Cache** (`https://poewealth.cc/api/economy/*`): Read-only, unauthenticated public Path of Exile 1 & 2 league catalogs and pre-cached economy price bundles aggregated from `poe.ninja` and `poe2scout` (following `poe.ninja`'s third-party backend caching guidelines) with conditional `ETag` requests. Zero credentials, account names, stash contents, or screenshots are ever sent.
- **poe.ninja** (`https://poe.ninja`): Public, unauthenticated Path of Exile 1 & 2 historical item price lookups and automatic fallback pricing (for example, Private Leagues not in the shared economy cache). No account credentials, account names, or character names are sent. See [poe.ninja Privacy Policy](https://poe.ninja/privacy).
- **poe2scout** (`https://poe2scout.com`): Public, unauthenticated Path of Exile 2 unique item price history and automatic fallback pricing. No account credentials, account names, or character names are sent.
- **PoEDB & PoE2DB** (`https://poedb.tw`, `https://poe2db.tw`, `https://cdn.poedb.tw`): Public, unauthenticated Path of Exile 1 & 2 item tooltip details and stash-tab UI icons. See [PoEDB Privacy Policy](https://poedb.tw/us/privacy).
- **Path of Exile CDN & Community Wiki** (`https://web.poecdn.com`, `https://www.poewiki.net`): Public, unauthenticated HD item icons and Divination Card artwork/frames, cached locally after download.
- **Optional Release Update Checks** (`https://poewealth.cc/api/latest.json`, `https://api.github.com`, `https://github.com`): Triggered strictly when you click **Check for Updates** or explicitly opt in to **Auto-check** on startup (disabled by default). Requests fetch only public release metadata and checksums with zero credentials or account data. On Windows, updates open in your browser or run via `winget` (never downloaded in-process); on Linux, optional atomic updates verify both archive and extracted binary SHA-256 checksums over HTTPS.

External documentation or repository links (such as GitHub, Credits links, or this Privacy Policy) open in your default web browser only when you explicitly click them.

## 3. No Telemetry, Ads, or Third-Party Sharing

- No analytics SDKs, telemetry pings, advertising frameworks, or automatic crash uploaders exist anywhere in the codebase.
- No account data, stash contents, screenshots, or session tokens are ever transmitted to the developer or any third-party relay server.
- Because the entire application is open source under the MIT License, every network request and file operation can be audited directly in [`crates/`](crates/) and [`src/`](src/).

## 4. Deleting Your Data

You have complete control over your local data at all times:

- **In-App Reset:** Click **Disconnect Account** in PoE 1 **Settings** (with confirmation) to immediately delete `session.key`, wipe and vacuum all tables in `poe-wealth.db`, remove companion compressed archive databases (`poe-wealth-7d.db`, `poe-wealth-30d.db`, `poe-wealth-180d.db`) and local history files, and reset configuration back to defaults. Click **Revoke & Delete Consent** in PoE 2 **Settings** at any time to delete `screenshot-consent.json` and disable offline screenshot scanning.
- **Full Manual Removal:** Delete the local data directory (`~/.config/poe-wealth/` on Linux or `%APPDATA%\poe-wealth\` on Windows) to remove all stored data, cached icons, and settings.

## 5. Changes, Related Policies & Contact

Updates to this Privacy Policy are published in this file ([`PRIVACY.md`](PRIVACY.md)), on the official website at [poewealth.cc/privacy](https://poewealth.cc/privacy), and inside the in-app **Privacy Policy** viewer. See also the **Code Signing Policy** ([`CODE_SIGNING.md`](CODE_SIGNING.md) · [poewealth.cc/code-signing](https://poewealth.cc/code-signing)). Questions or privacy/security concerns can be sent to [dwea@poewealth.cc](mailto:dwea@poewealth.cc) or submitted via [GitHub Issues](https://github.com/dwea0935/PoE-Wealth/issues) or [GitHub Security Advisories](https://github.com/dwea0935/PoE-Wealth/security).
