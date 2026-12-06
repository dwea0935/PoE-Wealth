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
        project: "Fontin Typeface",
        author: "Jos Buivenga (exljbris Font Foundry)",
        url: "https://www.exljbris.com/fontin.html",
        role: "Free-to-use serif typeface used for Path of Exile-style headers and tooltips.",
    },
];

pub const FAIR_USE_DISCLAIMER: &str = "PoE Wealth is a free, open-source, non-commercial community tool and is not affiliated with or endorsed by Grinding Gear Games, poe.ninja, or PoEDB. All game assets, icons, trademarks, and API data remain the property of their respective owners and are used fairly with local caching and rate-limit compliance.";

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
        "Internal ephemeral GTK4/WebKitGTK Path of Exile sign-in helper",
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
        assert_eq!(APP_VERSION, "1.1.0");
        assert!(APP_REPO_URL.contains("PoE-Wealth"));
        assert!(!CHANGELOG.is_empty());
        assert_eq!(CHANGELOG[0].version, APP_VERSION);
        assert!(CREDITS.len() >= 4);
        #[cfg(target_os = "linux")]
        {
            assert_eq!(POE_WEALTH_ELF_NOTE.namesz as usize, NOTE_OWNER.len());
            assert_eq!(POE_WEALTH_ELF_NOTE.descsz as usize, NOTE_DESC.len());
        }
        assert!(format_version_banner().contains("Developed by Dwea"));
        assert!(format_help_text().contains("--version"));
    }
}
