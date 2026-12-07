# Privacy Policy

**Effective Date:** December 6, 2026  
**Application:** PoE Wealth ([github.com/dwea0935/PoE-Wealth](https://github.com/dwea0935/PoE-Wealth))  
**Website:** [poewealth.cc/privacy](https://poewealth.cc/privacy)  
**Maintainer:** Dwea (`dwea0935`) · [dwea@poewealth.cc](mailto:dwea@poewealth.cc)

## Summary

PoE Wealth is a free, open-source, local-first desktop application. This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. It collects **zero telemetry, analytics, crash reports, or usage tracking**, operates **no developer-owned servers**, and never shares your Path of Exile credentials or account data with any third party.

## 1. Data Stored Locally on Your Device

All application state and cached economy data remain strictly on your local computer inside your user profile directory:

- **Linux:** `$XDG_CONFIG_HOME/poe-wealth/` (defaults to `~/.config/poe-wealth/`)
- **Windows:** `%APPDATA%\poe-wealth\`

Files stored in this directory:

- **`poe-wealth.db` & `poe-wealth-{7d,30d,180d}.db`** — Local SQLite 3 database and companion age-tiered compressed snapshot archives storing your synced stash snapshots, item valuations, equipped character gear/gem price estimates and upgrade history, economy deltas, goals, and cached market prices.
- **`config.json` & `config.ini`** — Selected league, character, tracked stash tabs, user preferences, tab order, and window geometry.
- **`session.key`** — Your Path of Exile session token (`POESESSID`), isolated from `config.json`, written atomically via an owner-only (`0600`) temporary file on Linux and inside your private Windows user profile directory on Windows. It is never written to logs and is only sent over HTTPS to official `www.pathofexile.com` endpoints.
- **`icons/`** — Locally cached item, currency, and UI icon assets to minimize repeat downloads.

### Ephemeral Sign-In Window

When you use **Sign in with Path of Exile**, PoE Wealth opens an isolated, ephemeral sign-in window (`WebView2` on Windows; on Linux, dynamically loading an installed `WebKitGTK 6.0`, `5.0`, `4.1`, or `4.0` runtime via `dlopen`, or falling back to an isolated Chromium/Brave/Chrome/Edge/Flatpak `--app` window with a temporary user-data directory deleted immediately on exit) pointing directly to `https://www.pathofexile.com/login`. PoE Wealth never reads, stores, or transmits your password or third-party login credentials (such as Steam or Epic Games); it only captures the resulting `POESESSID` cookie required to query your own stash and characters from Grinding Gear Games.

## 2. Outbound Network Requests

PoE Wealth connects only to the following public or official services when you sign in, sync your stash or character, run gear/gem price estimates, refresh market prices, or view item tooltips:

- **Grinding Gear Games** (`https://www.pathofexile.com`, `https://pathofexile.com`, `https://api.pathofexile.com`) — Official Path of Exile login, league list, character list, equipped gear/gems/passive jewels, your own stash tabs, and public Trade API price checks (`/api/trade/*`). Your `POESESSID` cookie is sent **exclusively** to `pathofexile.com` endpoints, and PoE Wealth respects `X-Rate-Limit-*` response headers. See [Grinding Gear Games Terms of Use & Privacy Policy](https://www.pathofexile.com/legal/terms-of-use-and-privacy-policy).
- **poe.ninja** (`https://poe.ninja`) — Public, unauthenticated league economy pricing, currency rates, and historical item prices. No account credentials, account names, or character names are sent. See [poe.ninja Privacy Policy](https://poe.ninja/privacy).
- **PoEDB** (`https://poedb.tw`, `https://cdn.poedb.tw`) — Public, unauthenticated item tooltip details and stash-tab UI icons. See [PoEDB Privacy Policy](https://poedb.tw/us/privacy).
- **Path of Exile CDN & Community Wiki** (`https://web.poecdn.com`, `https://www.poewiki.net`) — Public, unauthenticated item icons and Divination Card artwork/frames, cached locally after download.

External documentation or repository links (such as GitHub, Credits links, or this Privacy Policy) open in your default web browser only when you explicitly click them.

## 3. No Telemetry, Ads, or Third-Party Sharing

- No analytics SDKs, telemetry pings, advertising frameworks, or automatic crash uploaders exist anywhere in the codebase.
- No account data, stash contents, or session tokens are ever transmitted to the developer or any third-party relay server.
- Because the entire application is open source under the MIT License, every network request and file operation can be audited directly in [`src/`](src/).

## 4. Deleting Your Data

You have complete control over your local data at all times:

- **In-App Reset:** Click **Disconnect Account** in the **Settings** tab (with confirmation) to immediately delete `session.key`, wipe and vacuum all tables in `poe-wealth.db`, remove companion compressed archive databases (`poe-wealth-7d.db`, `poe-wealth-30d.db`, `poe-wealth-180d.db`) and local history files, and reset configuration back to defaults.
- **Full Manual Removal:** Delete the local data directory (`~/.config/poe-wealth/` on Linux or `%APPDATA%\poe-wealth\` on Windows) to remove all stored data, cached icons, and settings.

## 5. Changes, Related Policies & Contact

Updates to this Privacy Policy are published in this file ([`PRIVACY.md`](PRIVACY.md)), on the official website at [poewealth.cc/privacy](https://poewealth.cc/privacy), and inside the in-app **Privacy Policy** viewer. See also the **Code Signing Policy** ([`CODE_SIGNING.md`](CODE_SIGNING.md) · [poewealth.cc/code-signing](https://poewealth.cc/code-signing)). Questions or privacy/security concerns can be sent to [dwea@poewealth.cc](mailto:dwea@poewealth.cc) or submitted via [GitHub Issues](https://github.com/dwea0935/PoE-Wealth/issues) or [GitHub Security Advisories](https://github.com/dwea0935/PoE-Wealth/security).
