# PoE Wealth

Standalone native Rust (`eframe`/`egui`) net-worth & per-run profit tracker for Path of Exile on Linux Wayland.

## Design Goals
- **Zero GGG rate-limit issues:** Dynamically parses `X-Rate-Limit-Account`, `X-Rate-Limit-Account-State`, and `Retry-After` headers on every response, preserving a conservative safety buffer so concurrent trading never triggers HTTP 429s.
- **1-call per-run profit tracking:** Watches Path of Exile's `Client.txt` via `inotify` (distinguishing Azurite Mine Encampment from actual Delve combat depths) and diffs your backpack (`get-items`) on zone entry and return to Hideout/Camp.
- **Zero game-time overhead:** Repaints on demand only (`0%` CPU / GPU when idle on a second monitor).
- **In-app Path of Exile sign-in:** Launches an isolated ephemeral GTK4 + WebKitGTK login window (`--login-window`) supporting Steam, Epic, and email/2FA login, automatically capturing `POESESSID` (`0600` local file) and auto-filling your `AccountName#discriminator` without DevTools.
- **Local-only SQLite persistence:** Stores synced stash items, backpack items, tab metadata, characters, net-worth snapshots, and per-run profit ledgers in `~/.config/poe-wealth/poe-wealth.db` (SQLite 3, WAL mode), disk-cached PoE item/currency icons in `~/.config/poe-wealth/icons/`, window geometry in `~/.config/poe-wealth/config.ini`, and `POESESSID` isolated in `~/.config/poe-wealth/session.key` (`0600` permissions).

## Build & Run
```bash
cargo build --release
./target/release/poe-wealth
```
