# PoE Wealth

**Version 1.3.0 — Developed by Dwea — Contact: [dwea@poewealth.cc](mailto:dwea@poewealth.cc)**  
**Website:** [poewealth.cc](https://poewealth.cc) · [Path of Exile 2](https://poewealth.cc/poe2) · [Changelog](https://poewealth.cc/changelog) · [Privacy Policy](https://poewealth.cc/privacy) · [Code Signing](https://poewealth.cc/code-signing)

Standalone native Rust (`eframe`/`egui`) net-worth, stash valuation, economy snapshot, and goal tracker for **Path of Exile 1 & 2** on **Linux (Wayland/X11)** and **Windows (x86_64)**.

*(Self-developed independent app. This product isn't affiliated with or endorsed by Grinding Gear Games in any way.)*

*(Self-developed independent app. This product isn't affiliated with or endorsed by Grinding Gear Games in any way.)*

![PoE Wealth Overview](assets/screenshots/overview.jpg)

| PoE 1: Goal Tracking & Price History | PoE 2: Goal Tracking & Price History |
| :---: | :---: |
| ![PoE 1 Goals](assets/screenshots/goals.jpg) | ![PoE 2 Goals](assets/screenshots/poe2-goals.jpg) |
| **PoE 1: Stash Valuation** | **PoE 2: Virtual Stash & Offline Scanner** |
| ![PoE 1 Stash](assets/screenshots/stash.jpg) | ![PoE 2 Stash](assets/screenshots/poe2-stash.jpg) |
| **PoE 1: Character Gear & Gem Estimates** | **PoE 2: Net-Worth Overview (Divine & Exalted)** |
| ![Character Gear Estimates](assets/screenshots/character-gear.jpg) | ![PoE 2 Overview](assets/screenshots/poe2-overview.jpg) |
| **PoE 1: Economy Snapshots** | **PoE 2: Manual Snapshots & Item Flow** |
| ![PoE 1 Snapshots](assets/screenshots/snapshots.jpg) | ![PoE 2 Snapshots](assets/screenshots/poe2-snapshots.jpg) |
| **PoE 1: Settings** | **PoE 2: Settings & Local Consent** |
| ![PoE 1 Settings](assets/screenshots/settings.jpg) | ![PoE 2 Settings](assets/screenshots/poe2-settings.jpg) |

## Features
- **Path of Exile 1 & 2 in One Binary:** Switch instantly between PoE 1 (obsidian-gold) and PoE 2 (obsidian-ember) from the top-right toggle with separate leagues, goals, currency pairs, snapshots, and themes. PoE 2 works out of the box with zero account login.
- **Goals & Farming ETA (PoE 1 & PoE 2):** Track target uniques and currency goals with live `poe.ninja` / `poe2scout` price history curves, `poedb.tw` / `poe2db.tw` item tooltips, PoE 2 4-slot Mageblood Trade 2 affix pricing, desktop arrival alerts, and farming ETA.
- **Net Worth & Build Value Overview:** Track liquid stash wealth in Divine/Chaos (PoE 1) or Divine/Exalted (PoE 2) alongside a separate PoE 1 `BUILD PRICE APPROX` (-15% to 0% conservative resale range), intuitive left-to-right currency rates, crisp HD CDN icons, net worth history, and category breakdown.
- **PoE 1 Stash Sync & PoE 2 Offline Stash Scanner:** PoE 1 syncs stash tabs directly via GGG APIs with quality-aware Skill Gems, Viscera implicits, endgame maps, 7-day trends, and hold-to-inspect Divination Card tooltips. Because GGG does not yet expose a PoE 2 Stash API, PoE 2 lets you create manual virtual tabs and opt in locally (`screenshot-consent.json`) to scan full-screen or cutout stash screenshots completely offline with visual verification and alignment quality checks.
- **Character Equipment, Gear & Gem Estimates (PoE 1):** Inspect equipped gear, flasks, passive jewels, Heist Trinkets, 3rd Rings, and socketed Skill Gems with authentic PoE sockets and tooltips; run roll-matched GGG Trade API & `poe.ninja` price checks (`Gear` and Active/Support `Gems` sub-tabs) with persistent SQLite checkbox memory and upgrade cost history.
- **Economy Snapshots (`Item Flow`, `Price Changes` & `Gear Upgrades`):** Separates physical drops/trades from market price shifts, commits queued PoE 1 gear/gem upgrades, and tracks manual PoE 2 virtual-stash snapshots with Divine/hr history.
- **Single Self-Contained Native Binary:** Zero Electron, zero helper executables, and bundled SQLite 3 (WAL) on both platforms: `poe-wealth.exe` on Windows (DirectX 12 / Vulkan / WARP, static CRT, embedded WebView2) and a `libc`-only `poe-wealth` ELF on Linux (native Wayland/X11, runtime `dlopen` discovery across `WebKitGTK 6.0`/`5.0`/`4.1`/`4.0` with automatic isolated browser fallback).

## Download
Download the latest `v1.3.0` build for **Windows** or **Linux** from **[poewealth.cc](https://poewealth.cc)** or [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases/latest), extract, and run. Every release includes `SHA256SUMS.txt` and `release-manifest.json` for both archives and extracted binaries (`poe-wealth.exe` and `poe-wealth`).

*(Self-developed independent app. This product isn't affiliated with or endorsed by Grinding Gear Games in any way.)*

*(Self-developed independent app. This product isn't affiliated with or endorsed by Grinding Gear Games in any way.)*

<!-- VIRUSTOTAL_START -->
### Integrity & VirusTotal (`v1.2.16`)
CI build [`523da89`](https://github.com/dwea0935/PoE-Wealth/actions/runs/48091499915) (`SHA256SUMS.txt` on [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases/tag/v1.2.16)):
- **Windows (`poe-wealth.exe`):** `d75c1c352734f2c26962b28f3731c6df9073add2e8451b2896214d5383449e11` ([VirusTotal Lookup](https://www.virustotal.com/gui/file/d75c1c352734f2c26962b28f3731c6df9073add2e8451b2896214d5383449e11))
- **Linux (`poe-wealth`):** `88a38eb28079df26247f46cba2076cd6d7959a9580e1b4305aa9d23977e56085` ([VirusTotal Lookup](https://www.virustotal.com/gui/file/88a38eb28079df26247f46cba2076cd6d7959a9580e1b4305aa9d23977e56085))
- **Prior `v1.2.3` Baseline (0 detections):** [Windows `poe-wealth.exe` (0/68)](https://www.virustotal.com/gui/file/6258e59af36610eec200572014639bf7d6903c97cf4ad948e1c9cba9dcc95ac3) · [Linux `poe-wealth` (0/58)](https://www.virustotal.com/gui/file/a736279b68ef0ae36008f5b8684632fc070e9f37c14efda3cfd6c906db11a0bb)
<!-- VIRUSTOTAL_END -->

<details>
<summary><strong>Build from Source &amp; Optional Linux Desktop Install</strong></summary>

### Linux
```bash
cargo build --release
./target/release/poe-wealth
```

### Windows (MSVC or Cross-Compile from Linux)
```powershell
# Native Windows (MSVC — recommended, matches CI release build)
cargo build --release --target x86_64-pc-windows-msvc
```
```bash
# Cross-compile from Linux (MinGW-w64)
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

### Optional Desktop Entry Install (Linux / GNOME Wayland)
```bash
install -Dm755 target/release/poe-wealth ~/.local/bin/poe-wealth
install -Dm644 assets/local.poe.wealth.svg ~/.local/share/icons/hicolor/scalable/apps/local.poe.wealth.svg
install -Dm644 assets/local.poe.wealth.desktop ~/.local/share/applications/local.poe.wealth.desktop
```

</details>

### Uninstall
PoE Wealth is a standalone portable binary and modifies no Windows registry keys or system services:
- **In-App Data Wipe:** Click **Disconnect Account** in the **Settings** tab to wipe `session.key`, local SQLite tables, and settings.
- **Windows:** Delete the extracted `poe-wealth-windows-x86_64` folder (containing `poe-wealth.exe`) and optionally remove `%APPDATA%\poe-wealth\`.
- **Linux:** Delete the extracted binary (or, if installed via the desktop entry above, run `rm -f ~/.local/bin/poe-wealth ~/.local/share/icons/hicolor/scalable/apps/local.poe.wealth.svg ~/.local/share/applications/local.poe.wealth.desktop`) and optionally remove `~/.config/poe-wealth/`.

## Data Sources & Credits
- **[Path of Exile](https://www.pathofexile.com)** (Grinding Gear Games): official account stash/character APIs, Trade APIs, HD item icons, and Divination Card artwork (`web.poecdn.com`).
- **[poe.ninja](https://poe.ninja)** ([rasmuskl](https://github.com/rasmuskl) / Rasmus Kromann-Larsen): live Path of Exile 1 & 2 league economy pricing, currency rates, and historical price data.
- **[poe2scout](https://poe2scout.com)**: Path of Exile 2 league discovery, live item pricing, and historical price graphs.
- **[PoEDB](https://poedb.tw) & [PoE2DB](https://poe2db.tw)** (`chuanhsing`): Path of Exile 1 & 2 item tooltip data and stash-tab UI icons (`cdn.poedb.tw`).
- **[Awakened PoE Trade](https://github.com/SnosMe/awakened-poe-trade)** ([SnosMe](https://github.com/SnosMe) / Alexander Drozdov · [Download](https://snosme.github.io/awakened-poe-trade/download)): MIT-licensed price-checking filter rules, unique `fixedStats`/variant definitions, pseudo-stat aggregations, Q20 weapon/armour math, and anointment oil mappings (`Copyright (c) 2020 Alexander Drozdov`).
- **[Fontin](https://www.exljbris.com/fontin.html)** (Jos Buivenga / exljbris Font Foundry): free typeface used for Path of Exile-style headers and tooltips.

> PoE Wealth does not aim to replace any of the credited tools above. I have great respect for the original developers and the effort they have put into building and maintaining their applications into what they are today. Where PoE Wealth borrows from their work, the goal is simply to be inspired by and apply proven solutions already shared openly under public licenses.

*PoE Wealth is a free, open-source, non-commercial community tool and is not affiliated with or endorsed by Grinding Gear Games, poe.ninja, poe2scout, PoEDB, PoE2DB, or Awakened PoE Trade; all game assets, trademarks, and API data remain the property of their respective owners and are used fairly with local caching and rate-limit compliance.*

## Privacy & Code Signing Policy
- **Privacy Policy** ([`PRIVACY.md`](PRIVACY.md) · [poewealth.cc/privacy](https://poewealth.cc/privacy)): This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Zero telemetry or analytics; all data and credentials remain local on your device.
- **Code Signing Policy** ([`CODE_SIGNING.md`](CODE_SIGNING.md) · [poewealth.cc/code-signing](https://poewealth.cc/code-signing)): Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org) (onboarding prepared for Windows releases).

## License
MIT License — Copyright (c) 2026 Dwea (dwea0935).
