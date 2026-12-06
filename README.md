# PoE Wealth

**Version 1.0.0 — Developed by Dwea**

Standalone native Rust (`eframe`/`egui`) net-worth, stash valuation, economy snapshot, and goal tracker for Path of Exile on Linux Wayland.

## Features
- **GGG Rate-Limit Safe:** Dynamically parses `X-Rate-Limit-Account`, `X-Rate-Limit-Account-State`, and `Retry-After` headers on every response with a conservative safety buffer so trading never triggers HTTP 429s.
- **Full-Economy Snapshots (`Item Flow` & `Price Changes`):** Tracks physical stack gains/spends separately from held-item market price shifts on `poe.ninja`, with SQLite persistence and rolling baseline deduplication.
- **Accurate Stash Valuation & In-Game Tooltips:** Supports quality-aware Skill Gems, Viscera implicit modifiers, endgame maps, and authentic in-game Divination Card tooltips with official frames and artwork, while skipping noise items (Portal Scrolls, Scrolls of Wisdom, Scroll Fragments).
- **Goals & Farming ETA:** Track any league item with live `poe.ninja` price history, `poedb.tw` item details, desktop arrival alerts, and snapshot-locked Divine/hr ETA.
- **Native Frameless Wayland UI:** Custom window chrome, drag-and-drop reorderable tabs with persisted layout, smooth overscroll physics, and on-demand rendering (`0%` idle CPU/GPU overhead).
- **In-App Path of Exile Sign-In:** Launches an isolated ephemeral GTK4 + WebKitGTK login window (`--login-window`) supporting Steam, Epic, and email/2FA login, storing `POESESSID` isolated in `~/.config/poe-wealth/session.key` (`0600`).

## Build, Install & CLI
```bash
cargo build --release
./target/release/poe-wealth --version
./target/release/poe-wealth --help
./target/release/poe-wealth
```

### Optional Desktop Entry Install (Linux / GNOME Wayland)
```bash
install -Dm755 target/release/poe-wealth ~/.local/bin/poe-wealth
install -Dm644 assets/local.poe.wealth.svg ~/.local/share/icons/hicolor/scalable/apps/local.poe.wealth.svg
install -Dm644 assets/local.poe.wealth.desktop ~/.local/share/applications/local.poe.wealth.desktop
```

## License
MIT License — Copyright (c) 2026 Dwea (dwea0935).
