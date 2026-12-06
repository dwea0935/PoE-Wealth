# PoE Wealth

**Version 1.0.0 — Developed by Dwea**

Standalone native Rust (`eframe`/`egui`) net-worth, stash valuation, economy snapshot, and goal tracker for Path of Exile on **Linux (Wayland/X11)** and **Windows (x86_64)**.

## Features
- **GGG Rate-Limit Safe:** Dynamically parses `X-Rate-Limit-Account`, `X-Rate-Limit-Account-State`, and `Retry-After` headers on every response with a conservative safety buffer so trading never triggers HTTP 429s.
- **Full-Economy Snapshots (`Item Flow` & `Price Changes`):** Tracks physical stack gains/spends separately from held-item market price shifts on `poe.ninja`, with SQLite persistence and rolling baseline deduplication.
- **Accurate Stash Valuation & In-Game Tooltips:** Supports quality-aware Skill Gems, Viscera implicit modifiers, endgame maps, and authentic in-game Divination Card tooltips with official frames and artwork, while skipping noise items (Portal Scrolls, Scrolls of Wisdom, Scroll Fragments).
- **Goals & Farming ETA:** Track any league item with live `poe.ninja` price history, `poedb.tw` item details, native desktop arrival alerts (D-Bus on Linux, Win32 `Shell_NotifyIconW` notifications on Windows), and snapshot-locked Divine/hr ETA.
- **Native Frameless UI:** Custom window chrome, drag-and-drop reorderable tabs with persisted layout, smooth overscroll physics, and on-demand rendering (`0%` idle CPU/GPU overhead).
- **In-App Path of Exile Sign-In:** Launches an isolated ephemeral login window (`--login-window`) — GTK4 + WebKitGTK on Linux, native embedded WebView2 (incognito mode) on Windows MSVC — supporting Steam, Epic, and email/2FA login and storing `POESESSID` locally.

## VirusTotal Verification (`v1.0.0` — CI Build `d0e41a3`)
Official release binaries are built reproducibly via [GitHub Actions](https://github.com/dwea0935/PoE-Wealth/actions/runs/47611822722) with static CRT linking and zero third-party runtime DLLs:

| Platform | Binary | SHA-256 | VirusTotal |
| :--- | :--- | :--- | :--- |
| **Windows x86_64** (MSVC + WebView2 + DX12/WARP) | `poe-wealth.exe` | `88ead86fb7a07f23af4614db53331777caad48860987ba33dde55a0a4b79ed01` | [0 detections — View Report](https://www.virustotal.com/gui/file/88ead86fb7a07f23af4614db53331777caad48860987ba33dde55a0a4b79ed01) |
| **Linux x86_64** (Wayland / X11) | `poe-wealth` | `228225dbb2160b8fd095f98f70eae5903c78d9548f3d705bbc35b9d2c33c7d96` | [0 detections — View Report](https://www.virustotal.com/gui/file/228225dbb2160b8fd095f98f70eae5903c78d9548f3d705bbc35b9d2c33c7d96) |

## Build, Install & CLI

### Linux
```bash
cargo build --release
./target/release/poe-wealth --version
./target/release/poe-wealth --help
./target/release/poe-wealth
```

### Windows (Native MSVC or Cross-Compile from Linux)
Produces a single standalone `poe-wealth.exe` (DirectX 12 / Vulkan / WARP renderer, static CRT, embedded WebView2 on MSVC, bundled SQLite, embedded multi-size icon, PE `VERSIONINFO`, Per-Monitor DPIv2 manifest, zero extra DLLs):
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

## License
MIT License — Copyright (c) 2026 Dwea (dwea0935).
