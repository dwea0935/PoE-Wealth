# PoE Wealth Architecture

PoE Wealth is a local-first desktop wealth tracker for Path of Exile 1 and Path of Exile 2 built as a 5-crate acyclic Cargo workspace in Rust.

## 1. Workspace Dependency Graph

All workspace crates form a strict DAG with zero circular dependencies:

```text
poe-core  (pure domain models, config, league helpers, metadata)
   ^
   |
poe-storage  (SQLite WealthDb, schema.sql, repositories, 4-tier archive)
   ^
   |
poe-backend  (GGG/poe.ninja/poedb APIs, rate limiter, pricing, vision, TrackerRuntime)
   ^
   |
poe-ui  (eframe/egui views, ui_kit virtual table, HD icon cache, tooltips, charts)
   ^
   |
poe-wealth  (thin root binary, build.rs, .note.poe-wealth ELF metadata, platform launch)
```

Decoupling `poe-core`, `poe-storage`, and `poe-backend` from `eframe`/`egui` keeps incremental rebuilds fast: UI edits recompile only `poe-ui` and the 249-line root binary without touching SQLite, reqwest, vision, or pricing crates.

## 2. Crate & Module Map

### `crates/poe-core`
Zero-UI, zero-HTTP, zero-SQLite domain foundation:
- `app_info.rs`: Application identity, version metadata, changelog entries, privacy policy, and SignPath code-signing notices.
- `config.rs`: Local config persistence (`config.json`), window geometry (`window.ini`), OS data directory resolution, `GameMode`, `CurrencyRatePair`, PoE 1 and PoE 2 `Client.txt` auto-detection, and offline screenshot consent artifact handling.
- `models/`: Shared structs partitioned by concern (`auth.rs`, `goal.rs`, `poe_item.rs`, `snapshot.rs`, `storage.rs`).
- `icon_keys.rs`, `item_helpers.rs`, `league.rs`: Pure formatting, key normalization, and league classification helpers.

### `crates/poe-storage`
Local SQLite persistence (`rusqlite` with bundled SQLite):
- `schema.sql`: Single declarative DDL source embedded at compile time.
- `db/mod.rs`: `WealthDb` connection setup, WAL mode, schema migrations, and database statistics (`DbStats`).
- `db/archive.rs`: 4-tier snapshot compression and archival (`<7d` hot, `7d..30d`, `30d..180d`, `180d+` lossless archives) using compact binary encoding (`BinWriter` / `BinCursor`) and SQLite `VACUUM`.
- `db/stash_repo.rs`: Stash tab cache and priced stash item rows.
- `db/snapshot_repo.rs`: Net worth history, economy snapshots, and snapshot diff queries.
- `db/spike_repo.rs`: Suspicious price-spike audit rows and quarantine/revert state.
- `db/goal_repo.rs`: Tracked goals and cached historical price series.
- `db/character_repo.rs`: Character gear snapshots, trade price estimates, user item option preferences, and queued gear upgrade events.
- `db/poe2_repo.rs`: PoE 2 virtual stash tabs, screenshot-imported items, snapshots, and goals.

### `crates/poe-backend`
Networking, pricing engines, vision scanner, and async command coordinator:
- `http_util.rs`, `json_ext.rs`, `leagues.rs`, `notifications.rs`: Shared HTTP helpers, `AsyncDiskCache<T>`, `JsonObjExt` extraction helpers, unified PoE 1/2 league predicates, and desktop alert dispatch.
- `rate_limit.rs`: Dynamic parser and token bucket enforcing GGG `X-Rate-Limit-*-State` headers with immediate cancellation support.
- `poe_api.rs` & `poe2_api.rs`: Path of Exile 1 and 2 stash, character, league, and tooltip parsers.
- `oauth.rs`: Isolated GGG OAuth 2.1 PKCE implementation (SHA-256, loopback callback server, token storage).
- `login_window/{mod.rs, linux_webview.rs}`: Ephemeral web login capture (runtime `dlopen` WebKitGTK on Linux, WebView2/CDP on Windows) with host-boundary checks.
- `client_log.rs`: Streaming UTF-8-safe watcher for `Client.txt` zone transitions (maps, hideouts, Delve camp vs mine).
- `pricing.rs` & `poe2_pricing.rs`: `poe.ninja` and `poe2scout` price tables, currency conversion rates, gem/map/divination card valuation rules, and PoE 2 league fallback mapping.
- `trade_pricing/`: Modular trade estimator split into `models.rs`, `stats_index.rs`, `unique_rules.rs`, `mod_builder.rs`, `character_estimator.rs`, `client.rs`, and `tests.rs`.
- `goals/`: Goal search, valuation, and tooltip detail fetchers split into `poedb.rs` (shared PoE 1/2 poedb/poe2db parser), `poe1_goals.rs`, `poe2_goals.rs` (including PoE 2 Mageblood affix codec and Trade 2 pricing), and `tests.rs`.
- `viscera.rs`: League mechanic viscera slot parsing, clipboard/pobb.in import, and catalog search.
- `poe2_screenshot/`: Offline PoE 2 stash screenshot vision pipeline split into `mod.rs` (3 input modes: full-screen/ultrawide viewport crop, stash-window cutout with header/sidebar, and tight inner-grid currency cutout), `slots.rs` (`IntegralImage<T>` and slot occupancy scoring), `templates.rs` (multi-scale template and Sobel gradient matching against PoE 2 CDN icons), `ocr.rs` (stack quantity digit recognition), and `platform_io.rs` (clipboard image read and native file picker).
- `tracker/`: Async coordinator split into `state.rs` (`TrackerState`), `commands.rs` (`TrackerCommand`, `TrackerHandle`), `valuation.rs`, `mod.rs` (`TrackerRuntime` event loop), and 6 domain services (`auth_service.rs`, `pricing_service.rs`, `stash_service.rs`, `character_service.rs`, `goals_service.rs`, `poe2_service.rs`), plus `test_fixtures.rs` and `tests.rs`.

### `crates/poe-ui`
Desktop UI built on `eframe`/`egui` with custom obsidian-gold (PoE 1) and obsidian-ember (PoE 2) themes:
- `icons.rs`: Async disk-backed texture cache with Lanczos3 linear-light mip generation, native HD URL derivation, and procedural GGG rarity headers/separators.
- `ui_kit/table.rs`: Zero-dependency virtualized table (`VirtualTable`, `ColWidth`, `TableRowUi`) built directly on `egui::ScrollArea::show_rows`, replacing `egui_extras::TableBuilder` while preserving zebra striping and rigid overscroll translation.
- `ui/mod.rs`: `PoeWealthApp` state shell, `eframe::App` frame loop, and tab dispatch.
- `ui/theme.rs`: Color palette, bundled Fontin typefaces, and `ModeTheme` (`poe1()`, `poe2()`, `for_mode()`).
- `ui/scroll.rs`: `ScrollFeel` rubber-band physics, `PanelDissolve` tab transitions, and rigid shape-range translation.
- `ui/widgets.rs`: Reusable cards, search input with inline Backspace/Clear actions, folder-tab caps, shelf lip animation, and `subtab_button`.
- `ui/charts.rs`: Shared `render_time_series_chart` engine (Net Worth history and Goal price history), uniform integral area fill, Catmull-Rom sparklines, and spike verification graphs.
- `ui/kpi.rs`: `render_kpi_grid_4`, Net Worth + Build Approx card, shared Last Snapshot card, Active Goal card, adaptive paired font sizing, and FX Watchdog breakdown popup.
- `ui/tooltip.rs`: Shared `render_item_tooltip_plate_shared`, `paint_poe_tooltip_header`, `paint_poe_tooltip_sep`, Divination Card full-art tooltip, Stash hover tooltip, and Goal tooltip plate.
- `ui/chrome.rs`: Custom frameless window titlebar, drag/resize handles, game-mode switcher, character picker popup, and unified `ModalShell` (Changelog, Credits, Privacy/Code Signing).
- `ui/overview.rs`, `ui/stash.rs`, `ui/snapshots.rs`, `ui/goals.rs`, `ui/settings.rs`, `ui/character_ui.rs`, `ui/poe2_ui.rs`: Domain views for all 6 tabs across PoE 1 and PoE 2, plus 43 headless `egui` layout/interaction tests (`ui/tests.rs`, `character_ui::tests`, `poe2_ui::tests`).

### Root Binary (`src/main.rs` + `build.rs`)
Thin entry point (`~250` lines) handling CLI flags (`--version`), Linux WebKit login subprocess mode (`--login-helper`), `.note.poe-wealth` ELF build-metadata embedding (`build.rs`), window icon setup, and launching `eframe::run_native` with `poe_ui::PoeWealthApp`.

## 3. Runtime Data & Command Flow

```text
User Interaction (poe-ui: PoeWealthApp)
        |
        | TrackerHandle::send(TrackerCommand)  [unbounded tokio mpsc]
        v
Background Tokio Runtime (poe-backend: TrackerRuntime)
        |
        +--> auth_service / pricing_service / stash_service
        +--> character_service / goals_service / poe2_service
        |         |                       |
        |         v                       v
        |    GGG / poe.ninja /       SQLite WealthDb
        |    poedb HTTP (rate-       (poe-storage)
        |    limited)
        |
        | Mutates Arc<Mutex<TrackerState>> + invokes RepaintCallback
        v
Next UI Frame (PoeWealthApp::update locks state, clones/reads snapshot, renders egui)
```

The UI thread never blocks on network I/O or SQLite queries. `TrackerHandle` exposes atomic cancellation flags (`cancel_stash_sync`, `CancelEstimateCharacterUniques`, `CancelOAuthLogin`) so long-running rate-limited operations abort immediately on user action.

## 4. Storage, Spike Guard & Rate-Limit Invariants

1. **SQLite 4-tier lossless archive**: Snapshots newer than 7 days live in the hot SQLite database for instant diffing. Compaction promotes older snapshots (`>7d`, `>30d`, `>180d`) into compressed binary payloads in archive tiers without dropping item-level fidelity, and runs `VACUUM` to reclaim space.
2. **Price-spike watchdog & FX decomposition**: Before committing a stash snapshot, `valuation.rs` compares unit prices against rolling economy medians and divination turn-in ceilings. Outlier spikes are quarantined into `snapshot_filtered_spikes` for user review or one-click revert. The Exchange Rate Watchdog decomposes net worth delta into real item-flow gains vs Divine/Chaos purchasing-power shifts.
3. **GGG rate-limit safety**: Every authenticated GGG request acquires permits through `GggRateLimiter` keyed by endpoint rule (`account` / `ip` windows), tracking `X-Rate-Limit-*-State` headers and Retry-After penalties dynamically so background syncs never trigger account lockouts.
4. **PoE 2 offline screenshot consent**: Screenshot scanning stays disabled until the user types the explicit agreement line in the PoE 2 Stash tab, creating a local consent artifact next to `config.json`. Users can revoke and delete the consent artifact at any time in Settings. All three screenshot input modes (full-screen/ultrawide capture, stash-window cutout, and tight currency-grid cutout) run completely offline.

## 5. Single-Binary Build Invariants

- **Linux ELF**: The release binary dynamically links strictly against `libc.so.6`, `libm.so.6`, `libgcc_s.so.1`, and `ld-linux-x86-64.so.2`. OpenGL, Wayland, X11, and WebKitGTK (for the login helper subprocess) are resolved at runtime via `dlopen`. Build provenance is embedded in the `.note.poe-wealth` ELF note section via `build.rs`.
- **Windows PE**: Single standalone `.exe` with static CRT, native `ShellExecuteW` / `Shell_NotifyIconW`, `wgpu` DX12 rendering, bundled SQLite, and runtime WebView2/CDP login capture (zero external companion DLLs).
- **Build profiles**: `[profile.release]` uses `lto = "thin"`, `codegen-units = 4`, `opt-level = 3`, and `strip = true` for fast link times and compact binaries; `[profile.dev.package."*"]` compiles third-party dependencies at `opt-level = 2` so debug builds and vision/image tests run near native speed.
