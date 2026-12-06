# PoE Wealth

**Version 1.2.0 — Developed by Dwea**  
**Website:** [poewealth.cc](https://poewealth.cc) · [Changelog](https://poewealth.cc/changelog) · [Privacy Policy](https://poewealth.cc/privacy) · [Code Signing](https://poewealth.cc/code-signing)

Standalone native Rust (`eframe`/`egui`) net-worth, stash valuation, economy snapshot, and goal tracker for Path of Exile on **Linux (Wayland/X11)** and **Windows (x86_64)**.

![PoE Wealth Overview](assets/screenshots/overview.jpg)

| Stash Valuation | Goal Tracking & Price History |
| :---: | :---: |
| ![Stash](assets/screenshots/stash.jpg) | ![Goals](assets/screenshots/goals.jpg) |
| **Economy Snapshots (`Item Flow` & `Price Changes`)** | **Settings** |
| ![Snapshots](assets/screenshots/snapshots.jpg) | ![Settings](assets/screenshots/settings.jpg) |

## Features
- **Net Worth & Asset Allocation:** Track total wealth in Divine/Chaos across selected stash tabs with live currency rates, net worth history, and category breakdown.
- **Stash Valuation & In-Game Tooltips:** Supports quality-aware Skill Gems, Viscera implicit modifiers, endgame maps, 7-day price trends, and hold-to-inspect in-game tooltips (including Divination Cards).
- **Economy Snapshots (`Item Flow` & `Price Changes`):** Separates physical gains/spends from market price shifts on `poe.ninja`, with automatic snapshots and Divine/hr tracking.
- **Goals & Farming ETA:** Track target items with live `poe.ninja` price history, `poedb.tw` details, desktop arrival alerts, and farming ETA.

## Download
Download the latest build for **Windows** or **Linux** from **[poewealth.cc](https://poewealth.cc)** or [GitHub Releases](https://github.com/dwea0935/PoE-Wealth/releases/latest), extract, and run.

### VirusTotal (`v1.1.0`)
CI build [`5f92acd`](https://github.com/dwea0935/PoE-Wealth/actions/runs/47620439094) — **0 detections**:
- **Windows (`poe-wealth.exe`):** [VirusTotal Report](https://www.virustotal.com/gui/file/0131358470fb25780e30be8bb26aa05a744d50c4e660538f9b2a4a586a7be9ca)
- **Linux (`poe-wealth`):** [VirusTotal Report](https://www.virustotal.com/gui/file/78342f327ce178daa05b21c56845b679a3ca87e703615f911983a3233ff800c3)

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

## Data Sources & Credits
- **[Path of Exile](https://www.pathofexile.com)** (Grinding Gear Games) — official account stash/character APIs, item icons, and Divination Card artwork (`web.poecdn.com`).
- **[poe.ninja](https://poe.ninja)** ([rasmuskl](https://github.com/rasmuskl) / Rasmus Kromann-Larsen) — live league economy pricing, currency rates, and historical price data.
- **[PoEDB](https://poedb.tw)** (`chuanhsing`) — item tooltip data and stash-tab UI icons (`cdn.poedb.tw`).
- **[Fontin](https://www.exljbris.com/fontin.html)** (Jos Buivenga / exljbris Font Foundry) — free typeface used for Path of Exile-style headers and tooltips.

*PoE Wealth is a free, open-source, non-commercial community tool and is not affiliated with or endorsed by Grinding Gear Games, poe.ninja, or PoEDB; all game assets, trademarks, and API data remain the property of their respective owners and are used fairly with local caching and rate-limit compliance.*

## Privacy & Code Signing
- **Privacy Policy** ([`PRIVACY.md`](PRIVACY.md) · [poewealth.cc/privacy](https://poewealth.cc/privacy)): PoE Wealth collects zero telemetry or analytics, runs no developer backend, and keeps all data and credentials strictly local on your device.
- **Code Signing Policy** ([`CODE_SIGNING.md`](CODE_SIGNING.md) · [poewealth.cc/code-signing](https://poewealth.cc/code-signing)): Free Windows code signing policy prepared for [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

## License
MIT License — Copyright (c) 2026 Dwea (dwea0935).
