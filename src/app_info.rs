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
pub const BUILD_GIT_SHA: &str = env!("POE_WEALTH_GIT_SHA");
pub const BUILD_TARGET: &str = env!("POE_WEALTH_TARGET");
pub const BUILD_DATE: &str = env!("POE_WEALTH_BUILD_DATE");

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
        "Internal isolated Edge/Chrome Path of Exile sign-in helper",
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

/// Compact single-line credit badge rendered in Settings / About.
pub fn about_footer_line() -> String {
    format!(
        "{APP_NAME} v{APP_VERSION} ({BUILD_GIT_SHA}) · {APP_CREDIT} · {APP_LICENSE} License"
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
        assert_eq!(APP_VERSION, "1.0.0");
        #[cfg(target_os = "linux")]
        {
            assert_eq!(POE_WEALTH_ELF_NOTE.namesz as usize, NOTE_OWNER.len());
            assert_eq!(POE_WEALTH_ELF_NOTE.descsz as usize, NOTE_DESC.len());
        }
        assert!(format_version_banner().contains("Developed by Dwea"));
        assert!(format_help_text().contains("--version"));
        assert!(about_footer_line().contains("v1.0.0"));
    }
}
