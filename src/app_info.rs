//! Canonical application identity, version metadata, HTTP User-Agents,
//! CLI banner formatting, and embedded Linux ELF binary header note
//! (Windows embeds a full Win32 PE VERSIONINFO + icon + manifest via `build.rs`).

pub const APP_NAME: &str = "PoE Wealth";
pub const APP_BIN_NAME: &str = env!("CARGO_PKG_NAME");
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
pub const PRIVACY_EFFECTIVE_DATE: &str = "2026-12-06";
pub const BUILD_GIT_SHA: &str = env!("POE_WEALTH_GIT_SHA");
pub const BUILD_TARGET: &str = env!("POE_WEALTH_TARGET");
pub const BUILD_DATE: &str = env!("POE_WEALTH_BUILD_DATE");

pub struct ChangelogEntry {
    pub version: &'static str,
    pub date: &'static str,
    pub title: &'static str,
    pub changes: &'static [&'static str],
}

pub const CHANGELOG: &[ChangelogEntry] = &[
    ChangelogEntry {
        version: "1.2.8",
        date: "2026-12-08",
        title: "Suspicious Price Spike Quarantine Gate, 7-Day Liquidity Verification Graph & 3:1 Vendor Ceilings",
        changes: &[
            "Added a persistent Suspicious Price Growth Quarantine Gate (price_spike_guards): sudden poe.ninja spikes (>= 2 Divines stack jump with >= 8x historic unit price or <= 2/7 active trade days in mature leagues) are held at their safe local historic baseline — protecting Total Net Worth, normalized 1-hour Divine/hr (including newly looted Item Flow), and SQLite Snapshots until explicitly confirmed.",
            "Added an inline 7-day verification check-gate strip on Overview and Snapshots (plotting all 7 day slots against the local historic floor, distinguishing untraded null wash-trade days from multi-day organic climbs, with one-click Confirm Organic and Keep Historic actions) plus interactive SPIKE ? / CLAMPED badges on Stash rows (zero new windows).",
            "Enforced deterministic Path of Exile 3:1 vendor-upgrade ceilings across the 7 standard Essence tiers (Whispering -> ... -> Deafening) and 13 Blight Oil tiers (Clear -> ... -> Golden), automatically clamping single-trade Faustus Currency Exchange wash-trades on illiquid low-tier Essences and Oils.",
        ],
    },
    ChangelogEntry {
        version: "1.2.7",
        date: "2026-12-07",
        title: "Lossless 4-Tier Compressed SQLite Snapshot Archives, Virtualized Scroll & Bounded LRU Cache",
        changes: &[
            "Replaced destructive historical snapshot pruning and downsampling with lossless 4-tier age-based SQLite storage: <7d hot uncompressed rows in poe-wealth.db, 7–30d warm archives in poe-wealth-7d.db (string-interned PWA1 binary frame + DEFLATE L3), 30–180d cold archives in poe-wealth-30d.db (DEFLATE L6), and 180d+ deep archives in poe-wealth-180d.db (DEFLATE L9), lazily creating archive files only once snapshots reach that age.",
            "Virtualized the Snapshots timeline via O(viewport) show_rows rendering and added a 120 ms viewport-settle prefetch gate with 6-row boundary lookahead and monotonic latest-wins decompression cancellation — eliminating scrollbar drag stalls across 3,000+ historical snapshots while proactively decompressing nearby 7-day+ snapshots in the background.",
            "Capped in-memory decompressed historical snapshot payloads via a 32-slot SnapshotArchiveLru cache (<1 MB RAM even across year-long 50,000-snapshot histories) while preserving instant Item Flow / Price Changes badge counts, Overview Last Snapshot stats, single-row archive deletion, multi-tier Compact DB VACUUM, and full companion archive cleanup on Disconnect Account.",
        ],
    },
    ChangelogEntry {
        version: "1.2.6",
        date: "2026-12-07",
        title: "Snapshots Action Bar Alignment, SQLite DB Size Readout & Fullscreen Character Scaling",
        changes: &[
            "Unified the Snapshots header action buttons (Compact DB, Reset Session, and Take Snapshot) with pixel-identical 112x24 dimensions, matching golden borders/text, identical 11.5pt semibold typography, and exact vertical Y alignment with zero layout drift.",
            "Added a live SQLite DB size readout (with hover snapshot & delta row breakdown) directly beside Compact DB in the Full-Economy Snapshots header card, matching Settings.",
            "Scaled the Character tab cleanly up to fullscreen resolutions (1080p, 1440p, 4K, and ultrawide): both GEAR/GEM ESTIMATES and INVENTORY cards now fill the full vertical workspace with zero bottom or top dead space, while the Path of Exile equipment paper-doll, socket/gem/link sprites, weapon-swap tabs, flasks, and passive jewels scale proportionally.",
        ],
    },
    ChangelogEntry {
        version: "1.2.5",
        date: "2026-12-06",
        title: "Normalized 1-Hour Divine/hr & Goal ETA, SQLite Schema Upgrade Fix, and Automated Release Provenance",
        changes: &[
            "Replaced per-snapshot Divine/hr speed extrapolation with a normalized trailing 60-minute Item Flow window ([last_snapshot - 60m, last_snapshot]) using a 1.0-hour minimum denominator and excluding held-item poe.ninja market repricings (price_deltas), eliminating short-interval spikes (such as +20 div/hr after 3 minutes) while sliding smoothly across multi-hour sessions.",
            "Aligned Goal Farming ETA calculations with the normalized 1-hour farming rate and added a normalized 60-minute SQLite snapshot fallback so short snapshot gaps never over-extrapolate ETA.",
            "Fixed SQLite schema upgrade ordering when opening pre-1.2.4 databases (character_gear_events.queued column migration now runs strictly before idx_char_gear_events_queued index creation) and re-anchored active session baselines cleanly when switching leagues in Settings.",
            "Added automated GitHub Actions release-manifest.json generation, VirusTotal v3 submission/polling support, README checksum/VirusTotal synchronization, and zero-touch poewealth.cc release provenance ingestion.",
        ],
    },
    ChangelogEntry {
        version: "1.2.4",
        date: "2026-12-06",
        title: "Single-Binary Runtime WebKitGTK Discovery, Rate-Limit & Valuation Fixes, and SQLite/UI Performance",
        changes: &[
            "Shipped Linux as a single self-contained libc-only ELF binary with bundled SQLite and zero companion helper binaries: --login-window dynamically probes WebKitGTK 6.0/5.0 (GTK4) and WebKit2GTK 4.1/4.0 (GTK3) via dlopen at runtime with automatic isolated Chromium/Brave/Chrome/Edge/Flatpak --app fallback, and Windows WebView2 deterministically releases temporary profile locks before cleanup.",
            "Hardened GGG Rate-Limit & API compliance: separated Stash and Character rate limiters, removed 60s probe ratcheting inside 300s/1800s server windows, raised Retry-After handling to 3600s, deduplicated Account/IP windows, added persistent HTTP connection pooling, and parallelized poe.ninja dense + currency syncs.",
            "Fixed Stash & Character valuation accuracy: canonical Vaal Transfigured gem naming (Vaal X (Transfigured Y)) with transfigured-only fallback, 1-passive Voices singular mod matching (grants nothing), Forbidden Flame/Flesh and multi-base Unique matching in Stash, 1/20c corrupted gem priority, sale_type: priced showcase filtering, mirror-shard trade conversion, and Ruthless Divine Orb floor.",
            "Optimized SQLite snapshot ledger & 240 Hz GUI responsiveness: explicit queued column on character_gear_events with retention bucket reassignment and consecutive delta relinking, 3-query batched snapshot loading (down from 2,001 queries) + PRAGMA mmap_size, O(N) incremental Stash sync updates, v2 variant-discriminated baselines, cancelled-sync & account_epoch guards, tab_id Stash focusing, UTF-8 char-boundary safety, IconCache retry backoff, cached Stash table filtering, and 0% idle/pacing CPU.",
        ],
    },
    ChangelogEntry {
        version: "1.2.3",
        date: "2026-12-06",
        title: "Equipped Gem Estimates, Queued Build Upgrade History & Awakened PoE Trade Attribution",
        changes: &[
            "Split Character valuation into Gear and Gems sub-tabs: Active Gems followed by Support Gems sorted most-expensive first, with Gem Level/Quality/Corrupted/Imbued filters, live GGG Trade discriminator support for Transfigured and Vaal Transfigured gems, and persistent SQLite cost tracking.",
            "Added queued build upgrade history (character_gear_events): Sync Char queues detected gear and gem upgrades into the next automatic or manual global snapshot with status indicators, surfaced under Snapshots -> Gear Upgrades (This Snapshot / All History).",
            "Expanded Overview BUILD PRICE APPROX to combine equipped Gear and Gems (-15% to 0% conservative resale range) while keeping build valuation strictly separate from liquid Stash Net Worth and div/hr.",
            "Added Awakened PoE Trade (MIT, Alexander Drozdov / SnosMe) credits and author attribution note in-app, on GitHub, and on poewealth.cc.",
        ],
    },
    ChangelogEntry {
        version: "1.2.2",
        date: "2026-12-06",
        title: "Heist Trinket & The Unseen Hand 3rd Ring Slots, Expandable Gear Estimates & Dynamic Wide Tooltips",
        changes: &[
            "Added Heist Thieves' Trinket slot beside the 5-Flask tray when equipped, and added the 3rd Ring slot (Ring3) mirrored opposite Amulet when The Unseen Hand is allocated.",
            "Added expandable Gear Estimates using Awakened PoE Trade's filter rules: 62 unique fixedStats definitions, exact Timeless seeds, Watcher's Eye aura selection, Q20 Weapon DPS & Armour defences, Pseudo-stats, Golden/Silver Oil anointments, Cluster ilvl brackets, Influences, MAX-roll exact floors, and persistent SQLite checkbox memory.",
            "Added persistent SQLite gear ID tracking (character_gear_items) saving manual/batch Trade checks across restarts, prompting purchase costs on new upgrades, and showing BUILD PRICE APPROX on Overview.",
            "Added live GGG Trade API throttle visibility in the top-right status bar and in-game-style horizontal width expansion for tall tooltips.",
        ],
    },
    ChangelogEntry {
        version: "1.2.1",
        date: "2026-12-06",
        title: "Tooltip Requirements Separation, Augmented Value Colours & Live Gem Level/Quality Bonuses",
        changes: &[
            "Separated Properties from Item Level and Requirements with an ornate horizontal divider across Character, Stash, and Goals tooltips, and preserved GGG requirement suffixes such as (gem).",
            "Preserved GGG property value colour codes across all tooltips so Quality, quality-boosted defences (Energy Shield, Armour, Evasion), boosted Gem Levels, and elemental damage render with authentic white, augmented blue, and elemental colours.",
            "Computed live socketed gem Level and Quality breakdowns from matching socket colours (+10% Quality in PoE 3.29), host item local mods, linked Empower/Enhance/Awakened Supports, equipped gear, passive jewels, and passive masteries/Runegraft overrides.",
            "Fixed Vaal Hybrid gem headers (e.g. Cold Snap of Power above Vaal Cold Snap) and added Twice Corrupted badge support.",
        ],
    },
    ChangelogEntry {
        version: "1.2.0",
        date: "2026-12-06",
        title: "Character Equipment Viewer, Official PoE Sockets & Unified Command Header",
        changes: &[
            "Added the Character tab with an authentic Path of Exile inventory paper-doll on the right (equipment slots, flush I | II weapon swap tabs with dimmed 2H offhand silhouettes, unified 5-Flask tray, and dynamic center-aligned Passive Tree Jewel rows fitting up to 10 jewels per row with balanced multi-row wrapping).",
            "Rendered official Path of Exile socket, active/support gem, Abyssal Jewel, and horizontal/vertical link sprites cached from GGG's CDN, with per-socket gem hover inspection.",
            "Added readable floating in-game Path of Exile hover tooltips confined strictly within the Character tab bounds so tooltips never obscure the top navigation bar.",
            "Redesigned the top command header into a pixel-aligned 2-row layout featuring a larger app icon, refined PoE Wealth typography, clickable League link opening the Settings league dropdown, character level/ascendancy beside the character switcher, Sync Char next to Sync Stash, and an auto-hiding sync progress bar.",
            "Upgraded the PoE markup parser to cleanly resolve GGG's hyperlinked [internal_id|Display Text] and [Keyword] tags (Cluster Jewel notables, granted skills such as Aspect of the Spider, keystones, and keywords) across tooltips.",
        ],
    },
    ChangelogEntry {
        version: "1.1.6",
        date: "2026-12-06",
        title: "Window Layout Sizing, Scroll-Free Overview, Tabbed Privacy/Signing & Auto-Fade Modal Scrollbars",
        changes: &[
            "Increased default window size to 1480x940 and enforced a 1240x860 minimum resize threshold so Overview and Settings fit all cards cleanly without spawning outer scrollbars.",
            "Removed the outer vertical scrollbar from Overview, corrected TOP HOLDINGS table height math to eliminate bottom-edge overflow, and made the tab-switch settle animation height-invariant so switching tabs never jerks or flashes a scrollbar.",
            "Added a tabbed Privacy Policy & Code Signing modal (opened from the Settings footer Privacy Policy link) matching the main folder-tab style, with direct PRIVACY.md and CODE_SIGNING.md online document hyperlinks next to Close.",
            "Replaced modal scrollbars with a slim gutter-centered scrollbar positioned midway between the content cards and the outer modal border that only appears while scrolling and smoothly fades out when idle.",
            "Fixed baseline alignment on inline footer/header hyperlinks and Goals card GOAL/ALERT/category rows, and added consistent hover-underlined domain hyperlinks across the Credits window.",
            "Published repository PRIVACY.md and SignPath Foundation CODE_SIGNING.md policies in preparation for signed Windows releases and GGG OAuth verification.",
        ],
    },
    ChangelogEntry {
        version: "1.1.0",
        date: "2026-12-06",
        title: "Full League Support, Guided Onboarding & Credits",
        changes: &[
            "Parse all available Path of Exile leagues — including SSF, Hardcore, Ruthless, Private Leagues, Standard, and outdated character leagues — showing only leagues with characters (with character counts in the dropdown) sorted strictly by relevance.",
            "Map SSF & Ruthless leagues to the matching regular trade league on poe.ninja, and query Private Leagues against their own poe.ninja economy with automatic trade-league fallback.",
            "Aligned top-left league badge directly with the league selected in Settings, upgraded Settings League & Character dropdowns with smooth animated 6-row popups, and removed the outdated top-right location badge.",
            "Added first-start onboarding flow: opens on Settings when unbound, auto-jumps to Stash tab selection on sign-in (with zero pre-queried tabs), glows Sync Stash golden with an instant empty-database tooltip once tabs are selected, and jumps to Overview on first sync.",
            "Added Disconnect Account in Settings (with confirmation) to revoke the local session and reset the database and settings cleanly back to default state.",
            "Added interactive v1.1.0 Changelog window, Credits & External Sources window, and direct GitHub repository link.",
        ],
    },
    ChangelogEntry {
        version: "1.0.0",
        date: "2026-12-06",
        title: "Initial Cross-Platform Release (Linux & Windows)",
        changes: &[
            "Native Rust (eframe/egui) net-worth overview, asset allocation, live currency rate pairs, and net-worth history graph.",
            "Stash valuation with quality-aware Skill Gems, Viscera implicit modifiers, endgame maps, 7-day price trends, and hold-to-inspect in-game tooltips (including Divination Cards).",
            "Full-economy Snapshots separating physical Item Flow from held-item Price Changes with SQLite persistence and Divine/hr tracking.",
            "Goal tracking with poe.ninja historic prices, poedb.tw details, farming ETA, and native desktop arrival notifications.",
            "Native Windows x86_64 port with DirectX 12 / Vulkan / WARP renderer, static CRT, embedded WebView2 sign-in, and Win32 notifications.",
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
        role: "Official account stash & character APIs, item icons, and Divination Card artwork (web.poecdn.com).",
    },
    CreditEntry {
        project: "poe.ninja",
        author: "Rasmus Kromann-Larsen (rasmuskl)",
        url: "https://poe.ninja",
        role: "Live league economy pricing, currency exchange rates, and historical price graphs.",
    },
    CreditEntry {
        project: "PoEDB",
        author: "chuanhsing",
        url: "https://poedb.tw",
        role: "Item tooltip metadata and stash-tab UI icons (cdn.poedb.tw).",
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

pub const FAIR_USE_DISCLAIMER: &str = "PoE Wealth is a free, open-source, non-commercial community tool and is not affiliated with or endorsed by Grinding Gear Games, poe.ninja, PoEDB, or Awakened PoE Trade. All game assets, icons, trademarks, and API data remain the property of their respective owners and are used fairly with local caching and rate-limit compliance; adapted Awakened PoE Trade filter logic is used under the MIT License (Copyright (c) 2020 Alexander Drozdov).";

pub struct PolicySection {
    pub heading: &'static str,
    pub bullets: &'static [&'static str],
}

pub const PRIVACY_POLICY_SUMMARY: &str = "PoE Wealth is a free, open-source, local-first desktop application. It collects zero telemetry, analytics, crash reports, or usage tracking, operates no developer-owned servers, and never shares your Path of Exile credentials or account data with any third party.";

pub const PRIVACY_POLICY_SECTIONS: &[PolicySection] = &[
    PolicySection {
        heading: "1. Local-Only Storage & Session Isolation",
        bullets: &[
            "All data stays strictly on your device in ~/.config/poe-wealth/ (Linux) or %APPDATA%\\poe-wealth\\ (Windows): SQLite snapshots & compressed archives (poe-wealth*.db), preferences (config.json / config.ini), cached icons (icons/), and your isolated session token (session.key).",
            "session.key is written atomically via an owner-only (0600) file on Linux and inside your private Windows user profile directory, separate from config.json. It is never written to logs and is only sent over HTTPS to official pathofexile.com endpoints.",
            "The built-in Sign in with Path of Exile window runs an isolated, ephemeral WebView2 session on Windows, or dynamically loads an installed WebKitGTK runtime (6.0 / 5.0 / 4.1 / 4.0) or isolated ephemeral Chromium-family --app profile on Linux, pointing directly to pathofexile.com/login. Your password and third-party login credentials (Steam/Epic/email) are never accessed or stored.",
        ],
    },
    PolicySection {
        heading: "2. Outbound Network Requests",
        bullets: &[
            "Grinding Gear Games (pathofexile.com, api.pathofexile.com) — official login, league/character lists, and your own stash tabs using your POESESSID cookie while respecting X-Rate-Limit headers.",
            "poe.ninja — public, unauthenticated league economy pricing, currency exchange rates, and historical price graphs. No credentials, account names, or character names are ever sent.",
            "PoEDB (poedb.tw, cdn.poedb.tw), web.poecdn.com, and poewiki.net — public, unauthenticated item tooltip details, stash-tab icons, and Divination Card artwork cached locally on disk.",
            "External links (GitHub, Credits, Privacy Policy, Code Signing) only open in your default system browser when you explicitly click them.",
        ],
    },
    PolicySection {
        heading: "3. Zero Telemetry & Open-Source Auditability",
        bullets: &[
            "No analytics SDKs, telemetry pings, advertising frameworks, or automatic crash uploaders exist anywhere in PoE Wealth.",
            "No account data, stash contents, or session tokens are ever sent to the developer or any third-party relay server.",
            "The full source code is published under the MIT License so every network call and file write can be independently audited.",
        ],
    },
    PolicySection {
        heading: "4. Deleting Your Data",
        bullets: &[
            "Click Disconnect Account in Settings (with confirmation) to immediately delete session.key, wipe and vacuum all SQLite tables, remove local history files, and reset configuration to defaults.",
            "You can also delete the entire local data folder (~/.config/poe-wealth/ or %APPDATA%\\poe-wealth\\) at any time to remove all stored data and cached icons.",
        ],
    },
];

pub const CODE_SIGNING_SUMMARY: &str = "Free Windows code signing policy prepared for SignPath.io, using a certificate by SignPath Foundation. Because open-source certificates are issued to the SignPath Foundation, Windows SmartScreen and file properties will identify SignPath Foundation as the publisher vouching that binaries match this public repository once CI signing is enabled.";

pub const CODE_SIGNING_SECTIONS: &[PolicySection] = &[
    PolicySection {
        heading: "1. Signing Scope",
        bullets: &[
            "Signed artifacts (once active): official versioned Windows release executables (poe-wealth.exe) published in poe-wealth-windows-x86_64.zip on GitHub Releases.",
            "Not signed: local developer builds, pull request artifacts, feature branch builds, or third-party binaries. Linux release binaries are verified via SHA256SUMS.txt.",
        ],
    },
    PolicySection {
        heading: "2. Source & Build Provenance",
        bullets: &[
            "Compiled exclusively from the official public MIT repository (github.com/dwea0935/PoE-Wealth) on GitHub-hosted runners via .github/workflows/build.yml.",
            "Every official release maps strictly to an immutable versioned Git tag (vMAJOR.MINOR.PATCH).",
            "Private signing keys are generated and stored exclusively inside SignPath's Hardware Security Module (HSM) and are never accessible to maintainers or CI logs.",
        ],
    },
    PolicySection {
        heading: "3. Team Roles & Security Safeguards",
        bullets: &[
            "Sole author and maintainer: Dwea (dwea0935) holds the Committer, Reviewer, and Approver roles with Multi-Factor Authentication (MFA) enforced on GitHub and SignPath.",
            "External pull requests are manually audited before merge (including Cargo.toml, Cargo.lock, build.rs, and workflow files), and release signing requests are verified against the tagged commit before approval.",
        ],
    },
    PolicySection {
        heading: "4. Integrity Verification & Incident Response",
        bullets: &[
            "Every GitHub Release publishes SHA256SUMS.txt and release-manifest.json with SHA-256 hashes, CI run provenance, and VirusTotal report links for both release archives and extracted binaries so anyone can verify downloads.",
            "Suspected tampering or security issues can be reported via GitHub Security Advisories or SignPath Support (support@signpath.io), triggering immediate token revocation, signing pause, and a public security advisory.",
        ],
    },
];

/// Standard HTTP User-Agent sent to poe.ninja, PoE CDN, and poedb.tw.
#[cfg(target_os = "windows")]
pub const USER_AGENT: &str = concat!(
    "PoE-Wealth/",
    env!("CARGO_PKG_VERSION"),
    " (developed by Dwea; Windows)"
);

#[cfg(not(target_os = "windows"))]
pub const USER_AGENT: &str = concat!(
    "PoE-Wealth/",
    env!("CARGO_PKG_VERSION"),
    " (developed by Dwea; Linux Wayland)"
);

/// GGG-compliant User-Agent header for Path of Exile stash & character endpoints.
pub const GGG_USER_AGENT: &str = concat!(
    "OAuth poe-wealth/",
    env!("CARGO_PKG_VERSION"),
    " (developed by Dwea)"
);

// ---------------------------------------------------------------------------
// Embedded Linux ELF Binary Header Note (`.note.poe-wealth`)
// Survives `strip = "symbols"` and is directly inspectable via `readelf` & `strings`.
// On Windows, `assets/poe-wealth.rc` embeds native Win32 PE VERSIONINFO instead.
// ---------------------------------------------------------------------------
#[cfg(target_os = "linux")]
const NOTE_OWNER: &[u8] = b"PoE-Wealth\0";
#[cfg(target_os = "linux")]
const NOTE_DESC: &[u8] = concat!(
    "PoE Wealth v",
    env!("CARGO_PKG_VERSION"),
    " | Developed by Dwea | MIT | local.poe.wealth | commit ",
    env!("POE_WEALTH_GIT_SHA"),
    "\0"
)
.as_bytes();

#[cfg(target_os = "linux")]
const NOTE_OWNER_PAD: usize = (NOTE_OWNER.len() + 3) & !3;
#[cfg(target_os = "linux")]
const NOTE_DESC_PAD: usize = (NOTE_DESC.len() + 3) & !3;

#[cfg(target_os = "linux")]
const fn copy_padded<const N: usize>(src: &[u8]) -> [u8; N] {
    let mut buf = [0u8; N];
    let mut i = 0;
    while i < src.len() && i < N {
        buf[i] = src[i];
        i += 1;
    }
    buf
}

#[cfg(target_os = "linux")]
#[repr(C, align(4))]
struct ElfAppNote {
    namesz: u32,
    descsz: u32,
    note_type: u32,
    name: [u8; NOTE_OWNER_PAD],
    desc: [u8; NOTE_DESC_PAD],
}

#[cfg(target_os = "linux")]
#[used]
#[link_section = ".note.poe-wealth"]
static POE_WEALTH_ELF_NOTE: ElfAppNote = ElfAppNote {
    namesz: NOTE_OWNER.len() as u32,
    descsz: NOTE_DESC.len() as u32,
    note_type: 0x504F_4557, // "POEW"
    name: copy_padded::<NOTE_OWNER_PAD>(NOTE_OWNER),
    desc: copy_padded::<NOTE_DESC_PAD>(NOTE_DESC),
};

/// Returns the formatted `--version` output for CLI invocations.
pub fn format_version_banner() -> String {
    format!(
        "{APP_NAME} v{APP_VERSION} ({BUILD_GIT_SHA}, {BUILD_DATE})\n\
         Developed by {APP_DEVELOPER} | License: {APP_LICENSE} | App ID: {APP_ID}\n\
         Target: {BUILD_TARGET}"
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
        "{APP_NAME} v{APP_VERSION} — {APP_CREDIT}\n\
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
        assert_eq!(APP_VERSION, "1.2.8");
        assert!(APP_REPO_URL.contains("PoE-Wealth"));
        assert!(APP_PRIVACY_URL.ends_with("/PRIVACY.md"));
        assert!(APP_CODE_SIGNING_URL.ends_with("/CODE_SIGNING.md"));
        assert!(!CHANGELOG.is_empty());
        assert_eq!(CHANGELOG[0].version, APP_VERSION);
        assert!(CHANGELOG.iter().any(|c| c.version == "1.2.7"));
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
            .any(|b| b.contains("SignPath")));
        #[cfg(target_os = "linux")]
        {
            assert_eq!(POE_WEALTH_ELF_NOTE.namesz as usize, NOTE_OWNER.len());
            assert_eq!(POE_WEALTH_ELF_NOTE.descsz as usize, NOTE_DESC.len());
        }
        assert!(format_version_banner().contains("Developed by Dwea"));
        assert!(format_help_text().contains("--version"));
    }
}
