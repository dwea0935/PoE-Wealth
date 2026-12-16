//! Canonical application identity, version metadata, HTTP User-Agents,
//! CLI banner formatting, and embedded Linux ELF binary header note
//! (Windows embeds a full Win32 PE VERSIONINFO + icon + manifest via `build.rs`).

pub const APP_NAME: &str = "PoE Wealth";
pub const APP_BIN_NAME: &str = "poe-wealth";
pub const APP_ID: &str = "local.poe.wealth";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_DEVELOPER: &str = "Dwea";
pub const APP_CREDIT: &str = "Developed by Dwea";
pub const APP_LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const APP_DESCRIPTION: &str = env!("CARGO_PKG_DESCRIPTION");
pub const APP_REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");
pub const APP_PRIVACY_URL: &str = "https://github.com/dwea0935/PoE-Wealth/blob/main/PRIVACY.md";
pub const APP_CODE_SIGNING_URL: &str =
    "https://github.com/dwea0935/PoE-Wealth/blob/main/CODE_SIGNING.md";
pub const PRIVACY_EFFECTIVE_DATE: &str = "2026-12-11";

/// Build-time git and target metadata injected solely by the thin root binary crate (`poe-wealth`)
/// so git commits never invalidate compilation of workspace library crates.
#[derive(Debug, Clone, Copy)]
pub struct BuildMeta {
    pub git_sha: &'static str,
    pub target: &'static str,
    pub build_date: &'static str,
}

impl Default for BuildMeta {
    fn default() -> Self {
        Self {
            git_sha: "dev",
            target: std::env::consts::OS,
            build_date: "unknown",
        }
    }
}

pub struct ChangelogEntry {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    /// Practical summary of what changed, what was fixed, and new features.
    pub changes: &'static [&'static str],
    /// Under-the-hood architecture, trade-offs, and implementation notes for the release.
    pub technical_review: &'static [&'static str],
}

pub const CHANGELOG: &[ChangelogEntry] = &[
    ChangelogEntry {
        version: "1.3.11",
        date: "2026-12-16",
        title: "Wayland Capture Foreground Fix, Visual Augment Sub-Tab Detection & Essence 2D Alignment",
        changes: &[
            "Fixed PoE Wealth staying hidden in the background after Capture Area on GNOME and other Wayland desktops: instead of minimizing (which xdg-shell forbids apps from undoing), PoE Wealth now renders a 100% transparent click-through surface during the portal capture and snaps straight back opaque on top of Path of Exile 2 as soon as capture finishes or cancels.",
            "Fixed Kalguuran Runes being misfiled under Ancient Augments: Ancient Rune of *, Warding Rune of *, Rune of *, and Masterwork Rune now classify under Kalguuran Runes, while Ancient Augments covers Gaze, Thesis, Emergent, Carved, and Raven-Touched Shard items, with an automatic SQLite migration moving any previously misfiled Kalguuran Runes cleanly.",
            "Added direct visual detection of the active orange highlight on the 5 Augment sub-tab buttons so scanning Runes, Kalguuran Runes, Soul Cores, Idols, or Ancient Augments automatically routes to the right sub-tab and template bank regardless of which sub-tab is currently open in PoE Wealth.",
            "Upgraded PoE 2 Essence and fixed-grid alignment to full 2D horizontal + vertical scaling so full-frame STASH + sidebar Essence captures align cleanly across all 82 slots (fixing misreads like Essence of the Abyss 24 -> 4 and Perfect Essence of Abrasion 313 -> 3), and pruned disconnected bottom-corner rune glow specks on high-res Fontin digits.",
        ],
        technical_review: &[
            "Wayland transparent capture hiding: Enabled an alpha-capable EGL config on Wayland in main.rs, kept wl_surface opaque during normal operation via ViewportCommand::Transparent(false), and toggled transparent clear_color([0,0,0,0]) + MousePassthrough(true) with an RAII Drop guard in poe2_ui.rs so Wayland window stacking order stays intact across portal capture.",
            "Visual Augment sub-tab solver & SQLite v2 -> v3 self-heal: Added detect_augment_active_sub_tab in slots.rs scanning the 5 canonical sub-tab button centers before template bank loading, corrected infer_poe2_augment_sub_tab in storage.rs, and added a v3 schema upgrade in poe-storage re-filing misclassified Kalguuran Runes.",
            "2D fixed-grid scale refinement & crystal/speck OCR guards: Extended FixedGridAlignment / align_fixed_slot_grid to independent (scale_x, scale_y) over 0.935..=1.024 with +-2px bottom-border search, added 8-connected bottom-corner speck pruning in match_fontin_glyph_crop, widened first-core-clamped vertical search, and added neutral-white crystal piercing rejection in ocr.rs.",
        ],
    },
    ChangelogEntry {
        version: "1.3.10",
        date: "2026-12-15",
        title: "PoE 2 Abyss Tab Scanner, Augment 5-Sub-Tab Support, Displaced Rune Fix & Capture Restore",
        changes: &[
            "Added full 21-slot PoE 2 Abyss stash tab support (Kulemak's Invitation, 12 Abyss bones, and 8 Abyssal Omens) in both Abyss and Auto detection modes, along with a dedicated Abyss category filter and multi-peak outer border detection for near-square STASH + tab-list sidebar captures.",
            "Renamed Socketables to Augment with 5 independent sub-tabs (Runes, Kalguuran Runes, Soul Cores, Idols, Ancient Augments) so scanning one sub-tab updates only that page instead of wiping the other pages, plus automatic SQLite migration and an Update / merge toggle in the scan review modal.",
            "Fixed scanning of displaced PoE 2 1.0 Augment slots rendered below the bottom stash frame (such as Greater Vision Rune next to the UPGRADE button) while ignoring the UPGRADE button itself.",
            "Hardened Fontin stack-count OCR against short-before-tall digit pairs (such as 26 on Exalted Orb), bright glowing blue rune rings (10, 11, 1, 2), and compact displaced slots.",
            "Improved Capture Area window restoration so PoE Wealth reliably unminimizes and raises back above the game on Windows and Linux X11, and dispatches Wayland xdg_activation_v1 attention/raise requests on Wayland desktops.",
        ],
        technical_review: &[
            "21-slot Abyss layout & multi-peak sidebar border solver: Added POE2_ABYSS_DEDICATED_SLOTS and align_poe2_abyss_grid in slots.rs, unstackable badge-less Kulemak's Invitation occupancy checks in mod.rs, and 8-peak right-border evaluation with 12x12/24x24 uniform-grid bypass in detect_poe2_stash_crop_rect.",
            "Augment 5-sub-tab schema & footer rune detection: Migrated SQLite poe2_virtual_tabs/items (v1 -> v2) with per-sub_tab storage and review-time merge toggle; extended crop_poe2_stash_canvas_owned by 14% on Augment tabs with a secondary compact footer scan and interior navy trimming in detect_specialty_navy_slots.",
            "OCR chroma/band hardening & foreground restore: Tightened white Fontin chroma ramps (core <= 30), added 3-row connected downward extension and 8-connected column run splitting in ocr.rs, added synchronous Win32 foreground-lock restoration before overlay teardown in platform_io.rs, and added async minimize settle + AlwaysOnTop pulse / Wayland RequestUserAttention(Critical) in poe2_ui.rs.",
        ],
    },
    ChangelogEntry {
        version: "1.3.9",
        date: "2026-12-13",
        title: "PoE 2 Tab-Strip Screenshot Cropping, High-Res Fontin OCR & Forgemark/Fragment Scanner Fixes",
        changes: &[
            "Fixed PoE 2 Currency and specialty stash captures that include the top tab header strip (Currency | Fragments | Maps | Augment) so they automatically crop to the exact inner stash frame instead of triggering a layout mismatch warning.",
            "Enabled horizontal scale alignment on PoE 2 Currency tab scans so right-edge slots (Artificer's Orb, Arcanist's Etcher, Gemcutter's Prism, Scroll of Wisdom) align cleanly across both outer-frame and tight inner cutouts.",
            "Hardened high-resolution Fontin stack-count OCR (1440p/4K and large snips): prevents bright orb highlights on Divine Orb, Exalted Orb, Armourer's Scrap, and Artificer's Orb from pulling the digit band downward, scales ascender/short-digit baseline tolerance for pairs like 80, and fixes clipped-crossbar 4 detection (4, 34).",
            "Expanded icon warmup for PoE 2 Currency and Essence tabs (260 -> 720) so all 1.0 Forgemarks (including Crimson Leather, Crimson Iron, Vermilion Gold, Crimson Copper, Crimson Silver, and Scarlet Hide) match accurately in generic bottom slots instead of missing or matching pricier Forgemarks.",
            "Updated PoE 2 Normal 12x12 and Quad 24x24 dump-tab scanning to recognize all unstackable 1.0 pinnacle and endgame Fragments (Head of the King, Origin Core/Cradle/Spark, The Triskelion Reforged, Shattered Triskelion, Fates, and Crisis Fragments) while preserving stack-count OCR on Splinters and Call of the Shadows.",
        ],
        technical_review: &[
            "Outer-frame tab-strip cropping & scale_x refinement: Narrowed the tight-cutout skip band in detect_poe2_stash_crop_rect (slots.rs) from 0.93..=1.07 to 0.975..=1.06 with top+bottom outer border ranking, and enabled search_scale_x on align_poe2_currency_grid.",
            "Core-weighted OCR band lock & glyph isolation: Weighted vertical band selection in read_slot_stack_count_ex (ocr.rs) toward crisp white Fontin core strokes clamped by first_core_y, scaled glyph_aligns_with_ref tolerance with exp_h, added guarded disconnected-speck trimming and dx = -1 support for digit 4, and extended highlight-bridged first-digit splitting to w_run >= 6.",
            "Wildcard-slot warmup & 1.0 Fragment classification: Raised warm_poe2_icons_for_tab_kind max_jobs from 260 to 720 for Currency and Essence tabs, and generalized is_unstackable_tradeable_item (templates.rs) to all Fragment items excluding Splinters and Call of the Shadows.",
        ],
    },
    ChangelogEntry {
        version: "1.3.8",
        date: "2026-12-12",
        title: "PoE 2 1.0 Day-1 Pricing Hardening (Exalted Primary & Overflow Guards)",
        changes: &[
            "Added full support for Exalted-denominated and Chaos-denominated poe.ninja/poe2 economy payloads on Day-1 challenge leagues so direct fallback pricing converts accurately to Divine and Exalted Orbs right from launch hour and transitions cleanly when leagues mature to Divine primary.",
            "Filtered out Day-1 poe2scout sentinel overflow prices (9.22e18 / i64::MAX placeholders emitted on newly discovered items) across both PoE 2 live valuation and goal price history charts so sparse launch listings never distort goal targets or sparklines.",
            "Pairs with the live Conquerors of Wraeclast economy cache improvements already deployed on poewealth.cc (Day-1 poe2scout fallback coverage and automatic 1.0 unique catalog backfill).",
        ],
        technical_review: &[
            "Dynamic poe.ninja/poe2 core.primary conversion: Replaced hardcoded Divine-primary assumptions in parse_poe2_ninja_exchange_category (poe2_pricing.rs) with explicit core.primary (divine, exalted, chaos) resolution using core.rates to compute exact divine_exalted, divine_chaos, and per-item exalted/divine unit prices with full unit test coverage.",
            "Day-1 price sentinel rejection: Added MAX_SANE_POE2_EXALTED_PRICE (1e9) and MAX_SANE_POE2_DIVINE_PRICE (1e7) upper-bound guards in poe2_pricing.rs and goals/poe2_goals.rs so i64::MAX, NaN, and infinite values from sparse poe2scout listings are dropped before entering valuation tables or 90-day goal history curves.",
        ],
    },
    ChangelogEntry {
        version: "1.3.7",
        date: "2026-12-11",
        title: "Path of Exile 2 1.0 Launch Fixes (Conquerors of Wraeclast)",
        changes: &[
            "Prepared Path of Exile 2 economy and goal tracking for the 1.0 Conquerors of Wraeclast launch: newly launched challenge leagues are now strictly isolated from retired poe2scout leagues so Day-1 goals never display stale prices from previous leagues.",
            "Automatically refreshes previously cached PoE 2 unique item tooltips from poe2db.tw so all 70+ reworked 1.0 uniques display their updated modifiers instead of pre-1.0 stats.",
            "Added full category, pricing, and offline screenshot scanner support for new 1.0 Forgemarks (18 items including Crimson/Sanguine/Sovereign ores, hides, Bloodvials, and Bloodstones), Vaal currencies, and Cryptic Keys.",
            "Shortened the local PoE 2 static icon catalog refresh window from 24 hours to 6 hours (with 0-byte ETag revalidation) so new 1.0 CDN icons and launch-day additions arrive promptly.",
        ],
        technical_review: &[
            "Strict challenge-league isolation: Tightened select_poe2scout_unique_league in both poe2_pricing.rs and the poewealth.cc backend collector so named challenge leagues require an exact match on api.poe2scout.com while permanent leagues (Standard/Hardcore) retain their active-league fallback, paired with GGG Trade 2 /api/trade2/data/items unique backfill on the cache server.",
            "1.0 tooltip cache invalidation: Bumped GOAL_TOOLTIP_REV from 3 to 4 in poe-core so existing SQLite-persisted PoE 2 unique goals automatically re-hydrate fresh 1.0.0 poe2db.tw modifiers without wiping user goal targets or history.",
            "Forgemarks & 1.0 scanner coverage: Added Forgemarks and Vaal to POE2_NINJA_EXCHANGE_CATEGORIES, map_trade2_static_group_category, canonical_item_class, and poe2_screenshot STACKABLE_ECONOMY_CATEGORIES + infer_static_item_category, plus Cryptic Key to is_unstackable_tradeable_item.",
        ],
    },
    ChangelogEntry {
        version: "1.3.6",
        date: "2026-12-11",
        title: "Shared Economy Cache Pipeline, Brotli + ETag Revalidation & Baseline Version Policy",
        changes: &[
            "Moved scheduled Path of Exile 1 and 2 economy polling off individual desktop clients onto a read-only pre-compressed cache at poewealth.cc/api/economy/v1 (backed by Cloudflare edge caching), reducing per-user market traffic from ~324 direct upstream calls/hr down to 1 single Brotli bundle every 15 minutes (often 0-byte 304 Not Modified). Upgrading from v1.3.5 or earlier is strongly recommended.",
            "Added active-game-only startup and background price refreshes: PoE Wealth now refreshes only whichever game (PoE 1 or PoE 2) is currently open and lazy-loads the other game on switch, with default refresh cadence tuned to 15 minutes, per-session startup jitter, and a 45-second manual refresh cooldown.",
            "Split PoE 2 Trade static icon metadata into a 24-hour local disk cache instead of re-downloading it on every refresh, and collapsed PoE 1 Unique roll range lookups from 5 upstream calls down to 1 cached request per 24 hours.",
            "Added X-PoEWealth-Version client headers, HTTP 426 Upgrade Required handling, and server-advertised min_supported_version gating (baseline v1.3.6) so obsolete future builds pause background polling cleanly instead of falling back to direct poe.ninja requests.",
            "Updated HTTP User-Agent strings with project contact info per poe.ninja guidelines and updated the Privacy Policy to document the read-only public economy cache (zero account credentials, stash contents, or screenshots ever touch poewealth.cc).",
        ],
        technical_review: &[
            "Three-layer read-only cache pipeline: poewealth.cc polls poe.ninja, poe.ninja/poe2, poe2scout, and GGG public league/static catalogs via a single background Tokio worker using conditional If-None-Match ETags, pre-compresses both Brotli and Gzip blobs once into RAM, and serves zero-copy Bytes behind Cloudflare Smart Tiered Caching (with automatic direct upstream fallback for Private Leagues or origin outages).",
            "Zero-byte ETag revalidation & Brotli transport: Enabled reqwest brotli decoding, persisted per-league ETags alongside local disk price tables and poe2_static_cache.json, and added If-None-Match caching to poewealth.cc/api/latest.json update checks.",
            "Forward-compatible baseline version gate: Embedded min_supported_version inside cached /api/economy/v1/leagues and /api/latest.json responses (avoiding CDN cache fragmentation) paired with X-PoEWealth-Version request headers for optional Cloudflare WAF 426 enforcement, ensuring gated builds never fall back to direct upstream polling.",
        ],
    },
    ChangelogEntry {
        version: "1.3.5",
        date: "2026-12-11",
        title: "PoE 2 Regular Dump-Tab Scanning, 82-Slot Essence Grid, K-Suffix OCR & Auto Layout Detection",
        changes: &[
            "Added full PoE 2 Normal (12x12) and Quad (24x24) dump-tab screenshot scanning: detects stacked runes, catalysts, soul cores, omens, Abyss bones, splinters, and unstackable keys/fragments inside unsorted regular stash tabs while cleanly skipping gear, Waystones, Inscribed Ultimatums, and skill gems.",
            "Added a dedicated 82-slot + 4-generic-slot PoE 2 Essence stash layout aligner covering all standard tiers plus Corrupted Essences (Hysteria, Horror, Delirium, Insanity, Abyss, and Breach).",
            "Upgraded Auto tab detection to identify Currency, Essence, Normal 12x12, and specialty layouts structurally from the screenshot itself, and guarded square cutouts so tight stash crops are never sub-cropped on internal grid lines.",
            "Added abbreviated K-suffix stack-count OCR (for example 49.5K -> 49,500) alongside stricter glyph baseline/height filtering to eliminate phantom trailing digits and distinguish Normal, II (Greater), and III (Perfect) currency tiers outside the Currency tab.",
            "Hardened Currency and Essence slot occupancy checks against mouse-hover item tooltips so empty slots covered by an inspect tooltip no longer trigger false detections.",
        ],
        technical_review: &[
            "Unified fixed & uniform grid aligners: Extracted FixedGridAlignment / align_fixed_slot_grid (with scale_x refinement) to power both the 51-slot Currency and 86-slot Essence layouts, and added UniformGridAlignment using 35th-percentile row/column luminance profiles to sub-pixel snap Normal 12x12 and Quad 24x24 grids.",
            "Abbreviated Fontin OCR & tier disambiguation: Added a calibrated FONTIN_8X12_K template, baseline decimal-dot detection, cap-height/baseline alignment guards (exp_h = 0.205 * sh, max_yy = 0.14 * sh), and bottom-right Roman numeral badge detection (II / III) for tiered currency orbs.",
            "Mixed dump-tab candidate filtering: Added STACKABLE_ECONOMY_CATEGORIES and is_unstackable_tradeable_item with bumped icon warmup (720 entries) so regular 12x12/24x24 scans match tradeable stackables (conf >= 0.68) and single-stack keys/fragments (conf >= 0.85, qty = 1) while ignoring non-stackable equipment and level-ambiguous items.",
        ],
    },
    ChangelogEntry {
        version: "1.3.4",
        date: "2026-12-10",
        title: "Ukrainian & Russian Localization, Native Win32 Multi-Monitor Capture & Auto-Update Alerts",
        changes: &[
            "Added full English, Ukrainian, and Russian localization selectable live in Settings with native Cyrillic serif font fallback, localized top-right status messages, and authentic English Path of Exile item categories and Corrupted states preserved.",
            "Rewrote Windows PoE 2 Capture Area as a pure native Rust Win32 GDI per-monitor overlay: fixes multi-monitor clipping and mixed-DPI scaling so all screens dim simultaneously, eliminates mouse-drag lag with pre-darkened DIBSections and dirty-rect blitting, and removes PowerShell/inline C# startup latency and AV triggers.",
            "Fixed PoE 2 Virtual Tabs rail overlap in Ukrainian and Russian by moving All and + New onto a dedicated action row below the header, and renamed the PoE 1 Stash clear button cleanly in Russian and Ukrainian.",
            "Added automatic periodic background update checks (on startup, immediately when enabling Auto-check, and every 30 minutes) that display clickable update-available and ready-to-restart alerts directly in the top-right status bar.",
            "Improved Goal ETA clarity by separating zero-gain trailing hours from insufficient snapshots and localizing ETA time units and basis explanations.",
        ],
        technical_review: &[
            "Native Win32 multi-monitor capture: Replaced the System-DPI-clamped PowerShell WinForms script with thread-scoped SetThreadDpiAwarenessContext(PER_MONITOR_AWARE_V2), EnumDisplayMonitors, per-monitor WS_POPUP | WS_EX_TOPMOST overlays, pre-darkened top-down BGRA DIBSections, double-buffered dirty-union WM_PAINT, and RAII GDI/HWND cleanup.",
            "Live status-bar localization & auto-update polling: Added a zero-allocation runtime banner translator in poe-core::i18n so language switches update active banners immediately, paired with a 30-minute TrackerRuntime auto-update scheduler and clickable top-right status notification.",
            "Typed Goal ETA basis: Extended GoalEtaEstimate with EtaBasis (Affordable, SessionRate, SnapshotRate, NoRecentGain, NeedSnapshots) so flat trailing hours render distinct localized feedback instead of a misleading pending-snapshot prompt.",
        ],
    },
    ChangelogEntry {
        version: "1.3.2",
        date: "2026-12-10",
        title: "AV-Safe In-App Updates, Linux Atomic Self-Update & PoE 2 Capture Area",
        changes: &[
            "Added opt-in in-app release update checking via poewealth.cc/api/latest.json (with GitHub Releases fallback): click Check for Updates in Settings or enable Auto-check on startup (off by default) to see release notes, SHA-256 checksums, and a header update pill whenever a newer version ships.",
            "Added one-click Linux atomic self-updates (HTTPS download, double SHA-256 verification of both archive and extracted ELF binary, chmod 0755, atomic rename, and Restart Now) alongside an AV-safe Windows update modal featuring WinGet (winget upgrade Dwea.PoEWealth), browser download, Open App Folder, and Close App.",
            "Added an optional opt-in Capture Area button in the PoE 2 Offline Stash Scanner: after granting a separate screen-capture permission (revocable anytime in PoE 2 Settings), PoE Wealth minimizes out of the way, lets you drag a region over your stash, saves the PNG to your local Screenshots folder, and parses it offline.",
            "Updated the Release Verification & Code Signing policy and docs to reflect unsigned SHA-256 verified GitHub Actions builds and added ready-to-submit WinGet packaging manifests (Dwea.PoEWealth).",
        ],
        technical_review: &[
            "AV-safe platform-split updater: Compiled Linux self-update and archive extraction paths strictly under #[cfg(target_os = \"linux\")] so the Windows portable binary contains zero in-process executable downloading or self-overwrite heuristics, while Linux performs bounded pure-Rust POSIX USTAR .tar.gz extraction and verifies both archive and extracted ELF SHA-256 checksums before atomic rename.",
            "Zero-dependency screen-region capture: Implemented Capture Area on Linux via runtime dlopen(\"libdbus-1.so.3\") calling org.freedesktop.portal.Screenshot (preserving the pure libc-only ELF with CLI fallbacks) and on Windows via a PerMonitorV2 DPI-aware PowerShell WinForms region overlay.",
            "WinGet packaging generator: Added scripts/generate_winget_manifests.py to emit schema-1.6.0 portable-zip manifests (Dwea.PoEWealth) directly from GitHub Release checksums.",
        ],
    },
    ChangelogEntry {
        version: "1.3.0",
        date: "2026-12-10",
        title: "Path of Exile 2 Support, Local Offline Stash Scanner & Crisp HD Icons",
        changes: &[
            "Added full Path of Exile 2 support inside the same binary via a top-right PoE 1 / PoE 2 switcher with an obsidian-ember theme and zero account login required.",
            "Added live PoE 2 economy pricing and league discovery powered by poe.ninja/poe2, poe2scout, and PoE2DB across Challenge, Standard, Hardcore, SSF, and Private Leagues.",
            "Added PoE 2 Goal Tracking with league-accurate price history curves, PoE2DB tooltips, desktop arrival alerts, and a 4-slot variable-affix Trade 2 price selector for PoE 2 Mageblood.",
            "Added an experimental 100% local opt-in PoE 2 Offline Stash Scanner (gated by explicit consent saved in screenshot-consent.json): create virtual tabs, paste (Ctrl+V), drag and drop, or pick full-screen or cutout screenshots, verify detected items with bounding boxes, and catch misaligned or wrong-tab imports automatically.",
            "Added manual PoE 2 SQLite snapshots with Item Flow breakdown and Divine/hr tracking across virtual tabs, plus one-click All virtual tab selection and unified toolbar alignment.",
            "Upgraded item and currency icon rendering across both games with native HD CDN icons and Lanczos3 linear-light downsampling for in-game crispness, and flipped currency rate pairs to intuitive left-to-right direction (Chaos -> Divine, Divine -> Mirror, Divine -> Hinekora's Lock).",
            "Modularized the application into a 5-crate Rust workspace with deduplicated UI/backend pipelines, fixed card-fill and tabular column alignment, and faster incremental builds.",
        ],
        technical_review: &[
            "Workspace modularization & deduplication: Split the monolith into poe-core, poe-storage, poe-backend, poe-ui, and a thin root poe-wealth binary while unifying KPI cards, sub-tabs, toolbar_row alignment, and shared SQLite/tracker helpers.",
            "Offline PoE 2 screenshot vision pipeline: Implemented full-screen, stash-frame, and tight cutout auto-cropping, 2D integral-image deep-navy slot detection, sub-pixel 51-slot Currency grid alignment with structural contrast + icon correlation quality gates, SoA opponent-color/Sobel template matching, and Fontin stack-count OCR strictly offline.",
            "Linear-light HD icon pipeline: Derived native HD GGG CDN icon URLs and downsampled through sRGB-to-linear Lanczos3 mip levels with an LRU GPU texture cache so small currency icons and inventory art stay sharp without resampling blur.",
            "Build-configurable PoE 2 API visibility: Added Cargo feature flags (poe2-account-auth, poe2-character-tab, poe2-header-sync, poe2-full-api, disabled by default) so PoE 2 account/character API surfaces stay cleanly hidden until GGG opens public PoE 2 OAuth/Stash APIs.",
        ],
    },
    ChangelogEntry {
        version: "1.2.16",
        date: "2026-12-08",
        title: "Instant Card-Bounded FX Popup & Gear Upgrades Build Header",
        changes: &[
            "Replaced the expanding FX hover button with a static indicator pill aligned to the exact height and corner radius of the Delete button.",
            "Made the Currency Shift scorecard appear immediately on hover, right-aligned cleanly inside the card border with comma-grouped Chaos values and aligned delta columns.",
            "Removed the clipped Build summary suffix from the Economy Diff Breakdown header line and moved the full character name, league, and Gear/Gems totals into a dedicated bar inside the Gear Upgrades sub-tab.",
        ],
        technical_review: &[
            "Static FX indicator & instant bounded popup: Replaced egui::Button with a zero-expansion hover-only pill sized directly from Delete's painted height and rendered the Currency Shift scorecard in an immediate Order::Tooltip Area clamped strictly within the enclosing card inner rect.",
            "Gear Upgrades build context strip: Stripped build_meta from the Economy Diff Breakdown summary line to eliminate ellipsis truncation on long character names, and added a full-width character, league, and Build/Gear/Gems header strip inside SnapshotDiffTab::GearUpgrades.",
        ],
    },
    ChangelogEntry {
        version: "1.2.15",
        date: "2026-12-08",
        title: "Icon-Driven FX Buying-Power Popup & Per-Character Snapshot Builds",
        changes: &[
            "Moved the Exchange-Rate Watchdog out of a permanent banner above Price Changes into a compact FX hover popup featuring Chaos Orb and Divine Orb icons, three aligned before-and-after rows, and a short two-line summary.",
            "Tracked which character belongs to each snapshot's build value so switching to a lower-budget character no longer reports a false build loss on your next snapshot (and automatically repaired past cross-character snapshot deltas).",
            "Cleaned up punctuation across status notices, tooltips, and release notes for faster scanning.",
        ],
        technical_review: &[
            "Icon-driven FX hover card: Replaced the inline Watchdog block in Economy Diff Breakdown with hoverable FX badges on divergent snapshot rows, the breakdown header, and the Overview Last Snapshot card, rendering Divine rate, Chaos total, and Divine buying-power rows with cached GGG currency icons.",
            "Per-character snapshot build ledger: Added build_character on economy_snapshots, linked build_delta_chaos strictly against the most recent snapshot taken on the same character, and added a startup migration that infers legacy snapshot characters from character_gear_events and per-character build totals.",
        ],
    },
    ChangelogEntry {
        version: "1.2.14",
        date: "2026-12-08",
        title: "Local Exchange-Rate & Purchasing-Power Watchdog",
        changes: &[
            "Added a built-in Exchange-Rate Watchdog that detects and explains when a swing in the Chaos-to-Divine exchange rate causes your Chaos delta to show a positive gain even though your total Divine net worth dropped (or vice versa).",
            "Surfaced the Watchdog breakdown on Snapshots and on the Overview Last Snapshot card, calculated locally from your snapshot history with zero external API calls.",
        ],
        technical_review: &[
            "Exact currency-decomposition identity: Decomposed each snapshot transition (C0, D0) -> (C1, D1) into its Chaos-denominated delta at the current rate ((C1 - C0) / D1) plus exchange-rate dilution on held Chaos stacks (C0 * (1/D1 - 1/D0) = real_div_delta - nominal_div_delta) in O(1) arithmetic.",
            "Retroactive inline surfacing: Evaluated divergence across consecutive EconomySnapshot headers without schema changes so historical and newly recorded snapshots display FX badges, Overview Last Snapshot notes, and full arithmetic breakdowns automatically.",
        ],
    },
    ChangelogEntry {
        version: "1.2.13",
        date: "2026-12-08",
        title: "Clickable Overview Snapshot Dots, Faded Italic Search Hints & Unified Spike Gate",
        changes: &[
            "Clicking directly on any snapshot dot on the Overview Net Worth History graph now jumps straight to the Snapshots tab, scrolls that snapshot into view, highlights it, and opens the breakdown tab showing what changed.",
            "Restyled placeholder text across the Goals search box, Stash filter box, and Settings/Character inputs in a soft translucent italic font that smoothly fades away when you click into the field to type.",
            "Unified Essence, Blight Oil, and currency Divination Card price spikes into the interactive spike confirmation check-gate so speculative market jumps always show their confirmation prompt and appear under Snapshots -> Price Changes -> Filtered Spikes while staying completely excluded from Net Worth and Divine/hr unless confirmed.",
        ],
        technical_review: &[
            "2D snapshot-dot hit-testing & virtualized jump: Added strict 8 px Euclidean dot hit-testing on render_net_worth_chart (ignoring clicks along empty curve segments), programmatic virtualized row offset targeting on Snapshots ScrollArea::show_rows, proactive archive prefetching, and a 1.5 s arrival highlight ring.",
            "Custom translucent italic input hints: Registered system TrueType Italic fonts (Noto Sans Italic / Liberation Sans Italic / Segoe UI Italic with embedded Fontin Italic fallback) and painted placeholders directly inside TextEdit bounds at ~42% opacity, bypassing egui's global override_text_color and animating opacity to zero over 130 ms on focus.",
            "Unified spike quarantine & filtered badge: Connected deterministic vendor/card ceiling detections (>= 1 Divine stack excess) into sync_price_spike_guards_for_stash and surfaced filtered spike counts directly on the Snapshots -> Price Changes (M · N filtered) sub-tab pill.",
        ],
    },
    ChangelogEntry {
        version: "1.2.12",
        date: "2026-12-08",
        title: "Filtered Price Spikes Log & Instant Per-Character Equipment Cache",
        changes: &[
            "Added a Market Shifts / Filtered Spikes toggle and notice banner inside Snapshots -> Price Changes so whenever PoE Wealth blocks, caps, or scrubs a speculative API price spike, you can see the raw API price that was spotted, the safe price applied, and how much fake bloat was kept out of your snapshot.",
            "Saved each character's full equipped Inventory paper-doll, socketed skill gems, and Trade estimates locally per character, so switching characters from the top-left picker or restarting the app restores their gear and pricing immediately without waiting on another GGG API call.",
        ],
        technical_review: &[
            "Per-snapshot spike audit log: Added snapshot_filtered_spikes in SQLite and vendor_clamps tracking on PriceTable (cache schema v4) to record deterministic 3:1 vendor caps, Divination Card turn-in caps, quarantined or excluded spike guards, and historical spike reverts (>= 1 Divine avoided) alongside each snapshot without altering snapshot delta accounting.",
            "Price Changes sub-filter & notice strip: Extended Snapshots -> Price Changes with Market Shifts (M) and Filtered Spikes (N) scope pills plus a single-line notice banner summarizing spotted raw API prices and total avoided inflation.",
            "Per-character SQLite equipment snapshot cache: Persisted CharacterGearSnapshot JSON in character_equipment_cache keyed by (league, character_name) and hydrated both the equipped paper-doll and saved character_gear_items Trade/paid overrides synchronously on startup and character switches with zero GGG network requests.",
        ],
    },
    ChangelogEntry {
        version: "1.2.11",
        date: "2026-12-08",
        title: "Divination Card Turn-In Ceilings & Historical Price Spike Repair",
        changes: &[
            "Added automatic turn-in value caps for currency-reward Divination Cards (such as Lucky Connections, which turns 7 cards into 20 Orbs of Fusing) so wash-traded listings on the Currency Exchange can never value a cheap card at 100 Divines.",
            "Added automatic startup repair for saved snapshots and baselines that were bloated by impossible Essence, Blight Oil, or currency Divination Card price spikes before the spike filter existed.",
            "Added a Revert Spike action on Snapshots -> Price Changes rows so you can strip any bogus market spike out of your saved snapshot history, Net Worth graph, and rolling baseline in one click.",
        ],
        technical_review: &[
            "Divination Card turn-in ceilings: Parsed GGG's single-reward <currencyitem>{K× Currency} tag and Stack Size: cur/N denominator on Divination Cards to compute intrinsic per-card turn-in value ((K × currency_chaos) / N), clamping upstream prices that exceed 3× intrinsic value (+15c floor) while leaving random, corrupted, and gear-reward cards untouched.",
            "Telescoping historical excursion scrubber: Walks forward from a spiked snapshot across hot and compressed archive tiers, subtracting active per-snapshot valuation excess, removing intermediate Divine-peg drift rows, reconciling unwind snapshots and open rolling baselines atomically, and relinking delta_chaos across the timeline.",
            "Manual Revert Spike control: Added an inline Revert Spike trigger on multi-Divine Price Changes rows that runs the same atomic excursion scrubber and locks the item's live spike guard to rejected.",
        ],
    },
    ChangelogEntry {
        version: "1.2.10",
        date: "2026-12-08",
        title: "Overview Chart Shading, Currency Rate Icons & Character Layout Margin",
        changes: &[
            "Replaced the uneven shaded fill under the Net Worth History and Goal charts with a clean, uniform integral fill so steep slopes and closely spaced snapshots no longer cast diagonal bright and dark bands across the graph.",
            "Restored larger, balanced currency icons inside the Overview Currency Rates card so conversion pairs stay crisp and readable across both normal and maximized window sizes.",
            "Fixed the right outer margin on the Character tab where the Inventory panel sat only 1-2 pixels from the window border instead of matching the left, top, and bottom spacing.",
        ],
        technical_review: &[
            "Uniform integral area mesh: Previously, each chart trapezoid assigned full top opacity to both curve endpoints regardless of their Y height and split quads along a single diagonal, producing Gouraud triangle creases and sharp brightness walls at steep jumps. Replaced with a shared-vertex monotonic triangle strip painted at uniform opacity and bounded by a subtle baseline stroke.",
            "Currency Rates slot breakpoints: Lowered the multi-pair icon breakpoint in the Overview Currency Rates KPI card and matched base and quote icon dimensions so normal ~1024-1115 px windows no longer drop down to the compact 14-15 px fallback tier.",
            "Character tab outer margin budget: Accounted for the 1 px card border strokes on both Character panels and constrained the left estimates ScrollArea within inner_w so its non-floating scrollbar gutter no longer pushes the right Inventory card 18 px into the outer window margin.",
        ],
    },
    ChangelogEntry {
        version: "1.2.9",
        date: "2026-12-08",
        title: "Release Notes Overhaul & Technical Review Tab",
        changes: &[
            "Rewrote every release entry from 1.0.0 onward to focus directly on what was broken, why it happened, and what changed in the tracker instead of raw database or code terms.",
            "Added a Technical Review tab alongside the main Changelog (both inside the app and on poewealth.cc/changelog) covering how each update works under the hood.",
        ],
        technical_review: &[
            "Split release metadata into two views: a concise summary of practical changes and an under-the-hood breakdown of the design decisions and trade-offs behind each patch.",
            "Extended the release manifest generator and poewealth.cc backend so both views stay synchronized from a single source of truth on every tagged build.",
        ],
    },
    ChangelogEntry {
        version: "1.2.8",
        date: "2026-12-08",
        title: "Stopping Fake Market Spikes From Wrecking Your Net Worth",
        changes: &[
            "We noticed market manipulation and single-item RMT trades on the Currency Exchange could cause poe.ninja to report absurd prices (like a single low-tier Wailing Essence jumping to 370+ Divines) and suddenly blow up your Net Worth graph.",
            "Low-tier Essences and Blight Oils are now automatically capped using Path of Exile's 3-to-1 vendor upgrade rule, so a cheap crafting tier can never be valued higher than the tier three of them combine into.",
            "For every other item in your stash, sudden multi-Divine price jumps are held back before they can touch your Net Worth, Divine/hr farming rate, or saved Snapshots. An inline banner on Overview and Snapshots (plus a badge in Stash) shows the item's 7-day trading graph so you can confirm whether a price jump is real or dismiss it.",
        ],
        technical_review: &[
            "Why the spike happened: poe.ninja's Currency Exchange feed picks whichever currency pair had the highest chaos-equivalent volume in the recent window. When an illiquid item had zero normal Chaos trades and someone moved 373 Divines across a single trade on the Divine pair, poe.ninja published 373 Divines as the market price.",
            "3-to-1 vendor ceiling: Standard Essences (7 tiers) and Blight Oils (13 tiers, excluding Reflective and Tainted) follow a fixed 3:1 upgrade ladder. Walking each ladder from top to bottom caps any lower tier that exceeds 3× a higher tier back down to 1/3 of that higher tier's price, while ignoring sparse 1-day spikes at the top tier so they cannot inflate the ceiling below them.",
            "Quarantine check-gate: A local SQLite guard table tracks each item variant's last sane unit price and your confirm/reject decision. Any held stack jumping by at least 2 Divines (with either an 8× jump over its local historic price or 2 or fewer active trade days out of 7 once a league is at least 4 days old) stays anchored to its historic price across live valuation and snapshot diffing until you confirm it against the 7-day trade plot.",
        ],
    },
    ChangelogEntry {
        version: "1.2.7",
        date: "2026-12-07",
        title: "Keeping Years of Snapshot History Without Slowing Down",
        changes: &[
            "Previously, older snapshots had their detailed item breakdowns trimmed after a week to keep the main database small. PoE Wealth now keeps every historical snapshot and per-item breakdown permanently without deleting old history.",
            "Snapshots older than 7 days, 30 days, and 6 months are automatically moved into separate compressed archive files in the background so your daily database stays fast and lightweight.",
            "Reworked the Snapshots timeline so scrolling back through thousands of older snapshots stays smooth, even if you drag the scrollbar straight to the bottom, while older item details load quietly in the background once you stop scrolling.",
        ],
        technical_review: &[
            "4-tier SQLite archives: Snapshots under 7 days remain uncompressed in poe-wealth.db for instant access. Older snapshot breakdowns move into companion SQLite files (7-30 days at DEFLATE level 3, 30-180 days at level 6, and 180+ days at level 9) using a compact binary layout that deduplicates repeated item names, categories, and GGG CDN icon URL prefixes. Companion archive files are only created on disk once snapshots reach those ages.",
            "Virtualized scrolling & settle gate: Startup loads lightweight ~120-byte snapshot headers while the list renders only the ~18 rows currently visible in the viewport. Active scrollbar dragging suppresses all background archive reads until scrolling settles for 120 ms, and a sequence counter drops stale intermediate requests.",
            "Bounded memory: Decompressed historical breakdowns are held in a 32-snapshot LRU cache, keeping decompressed archive memory under 1 MB even across multi-year histories.",
        ],
    },
    ChangelogEntry {
        version: "1.2.6",
        date: "2026-12-07",
        title: "Snapshots Toolbar Polish & Fullscreen Character Scaling",
        changes: &[
            "Unified the Compact DB, Reset Session, and Take Snapshot buttons on the Snapshots tab so they share the exact same size, gold styling, and alignment, and added a live database size readout right next to Compact DB.",
            "Fixed the large empty gap below the Character tab cards when maximizing the window on 1080p, 1440p, 4K, and ultrawide monitors. Both the Gear/Gem Estimates panel and the Inventory paper-doll now scale cleanly to fill the screen.",
            "Fixed a browser caching hiccup on poewealth.cc where returning visitors could briefly see the previous version number right after a new release went live.",
        ],
        technical_review: &[
            "Exact button geometry: Standard immediate-mode buttons inside mixed right-to-left layouts can drift vertically by 1-2 px due to internal font padding. Painting all three action buttons through shared fixed-size 112×24 allocations locks their vertical centers to the pixel.",
            "Proportional paper-doll scaling: Derived the Character tab's equipment grid and jewel row scale from both available column width and viewport height so fullscreen windows expand cleanly without distorting authentic Path of Exile slot proportions.",
            "Zero-stale release metadata: Switched poewealth.cc's HTML and JSON release endpoints to strict no-store cache headers paired with server-embedded release bootstrap data and automatic tab-focus revalidation.",
        ],
    },
    ChangelogEntry {
        version: "1.2.5",
        date: "2026-12-06",
        title: "Accurate Hourly Divine/hr Rate & Upgrade Crash Fix",
        changes: &[
            "Fixed Divine/hr showing wild numbers like +20 div/hr right after taking a quick 3-minute snapshot. Farming speed is now measured across your last 60 minutes of real item drops and trades, and ignores market price swings on items already sitting in your stash.",
            "Updated Goal farming time estimates to use the same 1-hour farming rate so short snapshot gaps no longer make chase upgrades look artificially close.",
            "Fixed a startup database error that could happen when upgrading directly from version 1.2.3 or earlier, and made sure switching leagues in Settings cleanly resets your active session baseline.",
        ],
        technical_review: &[
            "Rolling 60-minute farming window: Extrapolating a 3-minute snapshot delta by 20× turns one lucky map drop into a misleading hourly rate. Farming speed now sums physical Item Flow across a trailing 60-minute window with a 1-hour minimum denominator while excluding passive market repricing deltas.",
            "SQLite migration ordering: Older pre-1.2.4 databases lacked the queued column on character upgrade events, and creating its index before running the column migration caused startup to fail. Schema migrations now add missing columns strictly before building dependent indexes.",
            "Automated release provenance: GitHub Actions now generates SHA-256 manifests, supports automated VirusTotal v3 binary submission, and updates README checksums on every tagged build.",
        ],
    },
    ChangelogEntry {
        version: "1.2.4",
        date: "2026-12-06",
        title: "Linux Launch Fix, Fairer Rate Limits & Better Gem/Unique Pricing",
        changes: &[
            "Fixed a bug on Linux where the app could open and immediately close on distros with newer or mismatched WebKitGTK packages. Linux stays a single standalone file and now works automatically across distros.",
            "Fixed Path of Exile API rate-limit timers sometimes waiting longer than necessary or colliding when syncing your Character and Stash back-to-back.",
            "Fixed several tricky item valuations: Vaal Transfigured gems no longer get priced as cheap 1-chaos base Vaal gems, 1-passive Voices are no longer confused with multi-passive rolls, and Forbidden Flame/Flesh notables match reliably in your stash.",
            "Cut startup loading time and background idle CPU usage down to near zero so PoE Wealth stays completely quiet while you play.",
        ],
        technical_review: &[
            "Runtime WebKitGTK discovery on Linux: Linux distributions ship mutually incompatible WebKitGTK ABI versions (GTK4's 6.0 vs. GTK3's 4.1 and 4.0). Linking against one at compile time breaks startup on distros without that exact library, so PoE Wealth now compiles as a pure libc-only ELF binary and dynamically loads whichever WebKitGTK generation is installed at sign-in time (falling back to an isolated temporary browser window if none is present).",
            "GGG rate-limit buckets: Grinding Gear Games enforces separate sliding 5-minute and 30-minute quotas across Stash and Character endpoints. Giving each endpoint its own rate limiter and respecting the full server window duration prevents early retry probes from extending cooldown penalties.",
            "Batched startup & variant baselines: Consolidated startup snapshot reads from thousands of per-snapshot queries down to 3 batched SQLite queries, switched idle rendering purely to event-driven repaints (0% idle CPU/GPU), and keyed snapshot baselines by item variant attributes so distinct gem qualities and unique rolls never merge.",
        ],
    },
    ChangelogEntry {
        version: "1.2.3",
        date: "2026-12-06",
        title: "Equipped Skill Gem Pricing & Build Upgrade History",
        changes: &[
            "Added a Gems sub-tab on the Character screen that prices all of your equipped Active and Support gems (including Transfigured, Vaal, Awakened, and 21/20 corrupted gems), sorted from most expensive to cheapest.",
            "Syncing your character now notices whenever you equip or upgrade a piece of gear or gem and records that upgrade into your next economy snapshot under Snapshots -> Gear Upgrades.",
            "Updated the approximate build value on Overview to include both your equipped gear and your socketed gems, while keeping your build value separate from your liquid Stash Net Worth and Divine/hr.",
        ],
        technical_review: &[
            "Trade gem discriminators: Path of Exile's Trade API identifies Transfigured and Vaal Transfigured gems through specific skill discriminators rather than plain base names. Matching against the official Trade item catalog ensures gems like Vaal Penance Brand of Dissipation query the exact transfigured variant.",
            "Snapshot-queued upgrade ledger: Character syncs run independently of full Stash snapshots, so detected gear and gem changes are recorded locally as queued events and atomically attached to the next manual or scheduled economy snapshot.",
            "Attributed open-source modifier rules adapted under the MIT License from Alexander Drozdov's (SnosMe) Awakened PoE Trade.",
        ],
    },
    ChangelogEntry {
        version: "1.2.2",
        date: "2026-12-06",
        title: "Roll-Aware Gear Price Checks, Trinket & 3rd Ring Slots",
        changes: &[
            "Added expandable Trade price-checking on the Character tab using proven modifier rules adapted from Awakened PoE Trade, supporting Timeless Jewel seeds, Watcher's Eye auras, weapon DPS, armour defences, oil anointments, cluster jewels, and high-roll uniques.",
            "Added the Heist Thieves' Trinket slot next to your flasks and the third ring slot when your character uses The Unseen Hand.",
            "Saved your checked gear prices across restarts, added an optional prompt to record what you actually paid for an upgrade, and showed an approximate build value right on Overview.",
        ],
        technical_review: &[
            "Roll-aware Trade queries: Combined local unique roll-bound tables with Awakened PoE Trade's curated modifier rules to pre-select meaningful affixes, compute quality-normalized weapon DPS and armour defences, and snap perfect rolls to exact floors instead of underpricing top-rolled items.",
            "Outlier-resistant pricing & quota pacing: Trade listings are evaluated using a price-fixer-resistant median across initial listings while pacing search and fetch calls against GGG's Trade API rate-limit headers.",
        ],
    },
    ChangelogEntry {
        version: "1.2.1",
        date: "2026-12-06",
        title: "More Authentic In-Game Item Tooltips & Socketed Gem Bonuses",
        changes: &[
            "Polished item hover tooltips across Character, Stash, and Goals so item requirements, quality-boosted defences, and elemental damage rolls use the same dividers and colours you see inside Path of Exile.",
            "Hovering a socketed gem on your character now shows the real effective Level and Quality it gets from linked Empower/Enhance supports, +level gear mods, passive masteries, and matching socket colours.",
            "Fixed Vaal Transfigured gem headers and Twice Corrupted labels in tooltips.",
        ],
        technical_review: &[
            "GGG property colour codes: Preserved Path of Exile's per-value colour indices from the item API payload so augmented blue stats and fire/cold/lightning/chaos damage ranges render natively instead of flattening to plain text.",
            "Effective socketed gem solver: Evaluated socket link groups alongside local host-item modifiers, global +gem-level equipment affixes, passive jewels, and PoE 3.29 matching-socket quality bonuses to display live effective gem stats.",
        ],
    },
    ChangelogEntry {
        version: "1.2.0",
        date: "2026-12-06",
        title: "Character Equipment Viewer & Cleaner Top Bar",
        changes: &[
            "Added the Character tab with an in-game style inventory layout showing your equipped gear, weapon swap sets, flasks, passive tree jewels, socket colours, links, and socketed gems.",
            "Added readable in-game style hover tooltips for every equipped item, jewel, flask, and socketed gem without covering the top navigation bar.",
            "Cleaned up the top bar so switching leagues or characters, syncing your character or stash, and watching sync progress all sit neatly in one place.",
        ],
        technical_review: &[
            "Equipment & socket rendering: Mapped GGG character equipment coordinates, weapon-swap slots, and passive tree jewel sockets onto a proportional canvas backed by locally disk-cached socket, gem, and link sprites.",
            "PoE markup parser: Added a parser for GGG's bracketed hyperlink and keyword notation so Cluster Jewel notables, granted skills, and keystones render cleanly inside tooltips.",
        ],
    },
    ChangelogEntry {
        version: "1.1.6",
        date: "2026-12-06",
        title: "Cleaner Window Layout, No Extra Scrollbars & Privacy Docs",
        changes: &[
            "Adjusted default and minimum window sizes and fixed card heights on Overview so tables fit cleanly without spawning awkward double scrollbars or jerking when switching tabs.",
            "Added an in-app Privacy Policy & Code Signing viewer in Settings so you can see every file PoE Wealth stores locally and every public API it talks to.",
            "Smoothed out popup scrollbars so they stay out of the way until you actually scroll.",
        ],
        technical_review: &[
            "Height-invariant tab transitions: Kept top and bottom panel margins summing to a constant pixel height during tab-switch animations so viewport height never shrinks mid-transition or flashes temporary scrollbars.",
            "Published repository PRIVACY.md and CODE_SIGNING.md documentation detailing local file paths, owner-only session permissions, and reproducible CI build provenance.",
        ],
    },
    ChangelogEntry {
        version: "1.1.0",
        date: "2026-12-06",
        title: "All Leagues Supported (SSF, HC, Ruthless & Private) + Guided Setup",
        changes: &[
            "Added full support for Hardcore, SSF, Ruthless, Standard, and Private Leagues, automatically matching SSF/Ruthless characters to trade-league reference prices and supporting Private League economies.",
            "Added a guided first-time setup flow that walks you from signing in, to picking which stash tabs you want to track (without wasting API quota on empty tabs), to taking your first snapshot.",
            "Added a Disconnect Account button in Settings to wipe your local session and reset local data whenever you want, along with Credits and Changelog views.",
        ],
        technical_review: &[
            "League economy resolution: Cross-referenced GGG's active character leagues against poe.ninja's active and historical economy catalogs so non-trade variants (SSF and Ruthless) map cleanly to their parent trade economy while Private Leagues probe dedicated poe.ninja data first with automatic parent-league fallback.",
            "Quota-safe onboarding: Stash discovery fetches tab metadata in a single API call with all tabs initially unchecked, preventing accidental multi-tab sync bursts before the user chooses which tabs hold tradeable wealth.",
        ],
    },
    ChangelogEntry {
        version: "1.0.0",
        date: "2026-12-06",
        title: "Initial Release for Linux & Windows",
        changes: &[
            "Launched PoE Wealth as a fast, lightweight desktop tracker for Windows and Linux, built to check your liquid Stash value without browser bloat or third-party accounts.",
            "Included the Net-Worth Overview dashboard, category breakdown, customizable currency exchange rates, and Stash tab valuation with 7-day price trends and hold-to-inspect item tooltips (including Divination Card art).",
            "Included local Economy Snapshots that separate real drops and trades (Item Flow) from market price drift (Price Changes), plus chase-item Goal tracking with desktop notifications.",
        ],
        technical_review: &[
            "Native cross-platform stack: Built in Rust with immediate-mode GPU rendering (DirectX 12 / Vulkan / Wayland / X11), bundled SQLite 3 in WAL mode for crash-safe local storage, and isolated ephemeral WebView sign-in so account tokens never leave your machine except over HTTPS to pathofexile.com.",
            "Item Flow vs. Price Changes separation: Maintained a local per-item baseline across snapshots so physical stack quantity changes (drops, crafts, and trades) are separated mathematically from passive poe.ninja market repricings on held items.",
        ],
    },
];

pub struct CreditEntry {
    pub project: &'static str,
    pub author: &'static str,
    pub url: &'static str,
    pub role: &'static str,
}

pub const CREDITS: &[CreditEntry] = &[
    CreditEntry {
        project: "Path of Exile",
        author: "Grinding Gear Games",
        url: "https://www.pathofexile.com",
        role: "Official Path of Exile account stash & character APIs, Trade APIs, item icons, and Divination Card artwork (web.poecdn.com).",
    },
    CreditEntry {
        project: "poe.ninja",
        author: "Rasmus Kromann-Larsen (rasmuskl)",
        url: "https://poe.ninja",
        role: "Live Path of Exile 1 & 2 league economy pricing, currency exchange rates, and historical price graphs.",
    },
    CreditEntry {
        project: "poe2scout",
        author: "poe2scout contributors",
        url: "https://poe2scout.com",
        role: "Path of Exile 2 league discovery, live item valuations, and historical price curves.",
    },
    CreditEntry {
        project: "PoEDB & PoE2DB",
        author: "chuanhsing",
        url: "https://poedb.tw",
        role: "Path of Exile 1 & 2 item tooltip metadata and stash-tab UI icons (poedb.tw, poe2db.tw, cdn.poedb.tw).",
    },
    CreditEntry {
        project: "Awakened PoE Trade",
        author: "Alexander Drozdov (SnosMe)",
        url: "https://github.com/SnosMe/awakened-poe-trade",
        role: "MIT-licensed price-checking filter rules, unique fixedStats & variant definitions, pseudo-stat aggregations, Q20 equipment math, and oil anointment mappings (snosme.github.io/awakened-poe-trade/download).",
    },
    CreditEntry {
        project: "Fontin Typeface",
        author: "Jos Buivenga (exljbris Font Foundry)",
        url: "https://www.exljbris.com/fontin.html",
        role: "Free-to-use serif typeface used for Path of Exile-style headers and tooltips.",
    },
];

pub const AUTHOR_ATTRIBUTION_NOTE: &str = "PoE Wealth does not aim to replace any of the credited tools above. I have great respect for the original developers and the effort they have put into building and maintaining their applications into what they are today. Where PoE Wealth borrows from their work, the goal is simply to be inspired by and apply proven solutions already shared openly under public licenses.";

pub const FAIR_USE_DISCLAIMER: &str = "PoE Wealth is a free, open-source, non-commercial community tool and is not affiliated with or endorsed by Grinding Gear Games, poe.ninja, poe2scout, PoEDB, PoE2DB, or Awakened PoE Trade. All game assets, icons, trademarks, and API data remain the property of their respective owners and are used fairly with local caching and rate-limit compliance; adapted Awakened PoE Trade filter logic is used under the MIT License (Copyright (c) 2020 Alexander Drozdov).";

pub struct PolicySection {
    pub heading: &'static str,
    pub bullets: &'static [&'static str],
}

pub const PRIVACY_POLICY_SUMMARY: &str = "PoE Wealth is a free, open-source, local-first desktop application. It collects zero telemetry, analytics, crash reports, or usage tracking, operates no developer-owned servers, and never shares your Path of Exile credentials or account data with any third party.";

pub const PRIVACY_POLICY_SECTIONS: &[PolicySection] = &[
    PolicySection {
        heading: "1. Local-Only Storage & Session Isolation",
        bullets: &[
            "All data stays on your device in ~/.config/poe-wealth/ (Linux) or %APPDATA%\\poe-wealth\\ (Windows): SQLite databases (poe-wealth*.db), settings (config.json / config.ini), icons (icons/), optional PoE 2 scanner opt-in (screenshot-consent.json), and your PoE 1 token (session.key).",
            "session.key is written atomically (0600 on Linux) and sent only over HTTPS to pathofexile.com. Screenshots picked, pasted, or captured via optional Capture Area in PoE 2 are processed locally in memory and never uploaded.",
            "Sign in with Path of Exile uses an isolated ephemeral WebView2 (Windows) or runtime WebKitGTK / temporary browser profile (Linux) straight to pathofexile.com/login. Passwords and Steam/Epic logins are never read or stored.",
        ],
    },
    PolicySection {
        heading: "2. Outbound Network Requests",
        bullets: &[
            "Grinding Gear Games (pathofexile.com, api.pathofexile.com): PoE 1 login, leagues, characters, stash tabs, and Trade API queries (/api/trade*, /api/trade2*) using POESESSID strictly for pathofexile.com while obeying X-Rate-Limit headers.",
            "PoE Wealth Economy Cache (poewealth.cc/api/economy/*): read-only, unauthenticated public economy price bundles cached from poe.ninja and poe2scout (per poe.ninja's API caching guidelines) using conditional ETag requests. Zero account names, credentials, stash contents, or screenshots are ever sent.",
            "poe.ninja & poe2scout (poe.ninja, poe2scout.com): public, unauthenticated PoE 1 & 2 item price history and automatic fallback pricing when a private league or cache bundle is unavailable. Zero credentials or account names are sent.",
            "PoEDB, PoE2DB, PoE CDN & Wiki (poedb.tw, poe2db.tw, cdn.poedb.tw, web.poecdn.com, poewiki.net): public item tooltips, stash icons, HD art, and Divination Card frames cached locally.",
            "Optional update checks (manual or opt-in) fetch public metadata from poewealth.cc/api/latest.json or github.com with zero credentials; external links open in your browser only when clicked.",
        ],
    },
    PolicySection {
        heading: "3. Zero Telemetry & Open-Source Auditability",
        bullets: &[
            "No analytics SDKs, telemetry pings, ads, or crash uploaders exist anywhere in PoE Wealth, and no stash contents, screenshots, or tokens ever reach the developer or any relay server.",
            "Published under the MIT License so every network request and file write can be audited directly in GitHub.",
        ],
    },
    PolicySection {
        heading: "4. Deleting Your Data",
        bullets: &[
            "Use Disconnect Account in PoE 1 Settings to wipe session.key, SQLite tables, and settings, or Revoke & Delete Consent in PoE 2 Settings to delete screenshot-consent.json.",
            "Or delete ~/.config/poe-wealth/ (Linux) / %APPDATA%\\poe-wealth\\ (Windows) at any time to remove all local data and cached icons.",
        ],
    },
];

pub const CODE_SIGNING_SUMMARY: &str = "Official PoE Wealth binaries (poe-wealth.exe and poe-wealth) are currently unsigned open-source releases. PoE Wealth is not enrolled in SignPath or any paid Authenticode certificate program; instead, every official release is compiled publicly on GitHub Actions and verified via SHA-256 checksums, release provenance, and VirusTotal reports.";

pub const CODE_SIGNING_SECTIONS: &[PolicySection] = &[
    PolicySection {
        heading: "1. Signing & Release Scope",
        bullets: &[
            "Official unsigned releases: versioned Windows (poe-wealth-windows-x86_64.zip) and Linux (poe-wealth-linux-x86_64.tar.gz) packages published on GitHub Releases.",
            "Because Windows binaries are unsigned, Windows SmartScreen may display an 'Unknown publisher' warning on first launch until downloads accumulate reputation or you install via WinGet. Always verify SHA-256 checksums before running.",
        ],
    },
    PolicySection {
        heading: "2. Source & Build Provenance",
        bullets: &[
            "Compiled exclusively from the official public MIT repository (github.com/dwea0935/PoE-Wealth) on GitHub-hosted runners via .github/workflows/build.yml.",
            "Every official release maps strictly to an immutable versioned Git tag (vMAJOR.MINOR.PATCH) with public CI build logs linked in release-manifest.json.",
            "Dependencies are locked via Cargo.lock and built with --locked so anyone can inspect or reproduce the exact binary from source.",
        ],
    },
    PolicySection {
        heading: "3. Maintainer Security Safeguards",
        bullets: &[
            "Sole author and maintainer: Dwea (dwea0935) maintains the repository with Multi-Factor Authentication (MFA) enforced on GitHub.",
            "External pull requests are manually audited before merge (including Cargo.toml, Cargo.lock, build.rs, and workflow files), and releases are published directly from tagged CI workflows rather than manual local uploads.",
        ],
    },
    PolicySection {
        heading: "4. Integrity Verification & Incident Response",
        bullets: &[
            "Every GitHub Release publishes SHA256SUMS.txt and release-manifest.json with SHA-256 hashes, CI run provenance, and VirusTotal report links for both release archives and extracted binaries so anyone can verify downloads.",
            "Suspected tampering or security issues can be reported via GitHub Security Advisories or dwea@poewealth.cc, triggering an immediate investigation and public advisory.",
        ],
    },
];

/// Standard HTTP User-Agent sent to poewealth.cc, poe.ninja, poe2scout, PoE CDN, and poedb.tw.
#[cfg(target_os = "windows")]
pub const USER_AGENT: &str = concat!(
    "PoE-Wealth/",
    env!("CARGO_PKG_VERSION"),
    " (+https://poewealth.cc; contact: dwea@poewealth.cc; Windows)"
);

#[cfg(not(target_os = "windows"))]
pub const USER_AGENT: &str = concat!(
    "PoE-Wealth/",
    env!("CARGO_PKG_VERSION"),
    " (+https://poewealth.cc; contact: dwea@poewealth.cc; Linux)"
);

/// GGG-compliant User-Agent header for Path of Exile stash & character endpoints.
pub const GGG_USER_AGENT: &str = concat!(
    "OAuth poe-wealth/",
    env!("CARGO_PKG_VERSION"),
    " (developed by Dwea)"
);

/// Returns the formatted `--version` output for CLI invocations.
pub fn format_version_banner(meta: BuildMeta) -> String {
    format!(
        "{APP_NAME} v{APP_VERSION} ({}, {})\n\
         Developed by {APP_DEVELOPER} | License: {APP_LICENSE} | App ID: {APP_ID}\n\
         Target: {}",
        meta.git_sha, meta.build_date, meta.target
    )
}

/// Returns the formatted `--help` output for CLI invocations.
pub fn format_help_text() -> String {
    #[cfg(target_os = "windows")]
    let (helper_desc, data_dir) = (
        "Internal ephemeral WebView2 Path of Exile sign-in helper",
        "%APPDATA%\\poe-wealth\\",
    );
    #[cfg(not(target_os = "windows"))]
    let (helper_desc, data_dir) = (
        "Internal ephemeral WebKitGTK / browser Path of Exile sign-in helper",
        "~/.config/poe-wealth/",
    );

    format!(
        "{APP_NAME} v{APP_VERSION} ({APP_CREDIT})\n\
         {APP_DESCRIPTION}\n\n\
         USAGE:\n  \
         {APP_BIN_NAME} [OPTIONS]\n\n\
         OPTIONS:\n  \
         -h, --help           Print this help message and exit\n  \
         -V, --version        Print version, build metadata, and developer info\n      \
         --login-window   {helper_desc}\n\n\
         CONFIG & DATA:\n  \
         {data_dir}poe-wealth.db   SQLite 3 database (WAL mode)\n  \
         {data_dir}config.ini      Window geometry & tab order\n  \
         {data_dir}session.key     Isolated POESESSID token\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_metadata_and_elf_note_are_well_formed() {
        assert_eq!(APP_NAME, "PoE Wealth");
        assert_eq!(APP_DEVELOPER, "Dwea");
        assert_eq!(APP_ID, "local.poe.wealth");
        assert_eq!(APP_VERSION, "1.3.11");
        assert!(APP_REPO_URL.contains("PoE-Wealth"));
        assert!(APP_PRIVACY_URL.ends_with("/PRIVACY.md"));
        assert!(APP_CODE_SIGNING_URL.ends_with("/CODE_SIGNING.md"));
        assert!(!CHANGELOG.is_empty());
        assert_eq!(CHANGELOG[0].version, APP_VERSION);
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.10"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.9"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.8"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.7"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.6"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.5"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.4"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.2"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.3.0"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.16"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.15"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.14"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.13"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.12"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.11"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.10"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.9"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.8"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.7"));
        for entry in CHANGELOG {
            assert!(
                !entry.changes.is_empty() && !entry.technical_review.is_empty(),
                "Every changelog version ({}) must have both release notes and a technical review",
                entry.version
            );
        }
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.6"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.5"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.4"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.3"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.2"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.1"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.0"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.1.6"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.1.0"));
        assert!(CHANGELOG.iter().any(|c| c.version == "1.0.0"));
        assert!(CREDITS.len() >= 4);
        assert!(PRIVACY_POLICY_SECTIONS.len() >= 4);
        assert!(CODE_SIGNING_SECTIONS.len() >= 4);
        assert!(PRIVACY_POLICY_SECTIONS
            .iter()
            .flat_map(|s| s.bullets.iter())
            .any(|b| b.contains("Disconnect Account")));
        assert!(CODE_SIGNING_SECTIONS
            .iter()
            .flat_map(|s| s.bullets.iter())
            .any(|b| b.contains("SHA256SUMS.txt")));
        assert!(format_version_banner(BuildMeta::default()).contains("Developed by Dwea"));
        assert!(format_help_text().contains("--version"));
    }
}
