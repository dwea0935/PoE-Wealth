use image::RgbaImage;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tokio::sync::Semaphore;

use crate::config::{atomic_write_cache_bytes, icons_cache_dir};
use crate::poe2_pricing::Poe2PriceTable;
use poe_core::icon_keys::{derive_native_hd_icon_url, icon_cache_key};

const TMPL_SZ: usize = 28;
const TMPL_LEN: usize = TMPL_SZ * TMPL_SZ;
/// Number of pixels outside the top-left 14x9 stack-count digit mask (`28*28 - 14*9 = 658`).
const VALID_PIXELS: usize = TMPL_LEN - 14 * 9;
const SHIFT_OFFSETS: [(i32, i32); 5] = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];

/// Packed contiguous SoA icon descriptor with foreground weights pre-multiplied so template
/// scoring runs as a branchless, SIMD-friendly 658-element dot product.
struct CachedIconDesc {
    w_opp_0: [f32; VALID_PIXELS],
    w_opp_1: [f32; VALID_PIXELS],
    w_opp_2: [f32; VALID_PIXELS],
    w_gx: [f32; VALID_PIXELS],
    w_gy: [f32; VALID_PIXELS],
    weight: [f32; VALID_PIXELS],
    inv_opp_norm: f32,
    inv_grad_norm: f32,
}

pub(super) struct IconTemplate {
    pub(super) name: String,
    pub(super) category: String,
    pub(super) icon: String,
    pub(super) unit_exalted: f64,
    pub(super) is_primary_cat: bool,
    desc: Arc<CachedIconDesc>,
}

struct ShiftedPatchPlane {
    opp_0: [f32; VALID_PIXELS],
    opp_1: [f32; VALID_PIXELS],
    opp_2: [f32; VALID_PIXELS],
    opp_sq: [f32; VALID_PIXELS],
    gx: [f32; VALID_PIXELS],
    gy: [f32; VALID_PIXELS],
    grad_sq: [f32; VALID_PIXELS],
}

pub(super) struct PreparedPatch {
    shifts: [ShiftedPatchPlane; 5],
}

type DescriptorCacheMap = HashMap<String, (u64, bool, Arc<CachedIconDesc>)>;

fn descriptor_cache() -> &'static parking_lot::Mutex<DescriptorCacheMap> {
    static CACHE: OnceLock<parking_lot::Mutex<DescriptorCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| parking_lot::Mutex::new(HashMap::new()))
}

/// All 1x1 stackable & tradeable economy categories eligible for `Normal 12x12` / `Quad 24x24` /
/// `Auto` stash scans (deliberately excluding multi-slot or non-currency `Unique*`, `Waystone`,
/// `Lineage Support`, and level-ambiguous `Uncut Gem` items).
const STACKABLE_ECONOMY_CATEGORIES: &[&str] = &[
    "Currency",
    "Forgemark",
    "Rune",
    "Soul Core",
    "Idol",
    "Essence",
    "Delirium",
    "Breach",
    "Ritual",
    "Abyss",
    "Expedition",
    "Verisium",
    "Vaal",
    "Fragment",
];

pub(super) fn primary_categories_for_tab_kind(tab_kind: &str) -> &'static [&'static str] {
    primary_categories_for_tab_kind_sub(tab_kind, "")
}

pub(super) fn primary_categories_for_tab_kind_sub(
    tab_kind: &str,
    sub_tab: &str,
) -> &'static [&'static str] {
    match tab_kind.trim() {
        "Currency" => &["Currency"],
        "Essence" => &["Essence"],
        "Delirium" => &["Delirium"],
        "Socketables" | "Augment" => match sub_tab.trim() {
            "Soul Cores" => &["Soul Core"],
            "Idols" => &["Idol"],
            "Runes" | "Kalguuran Runes" => &["Rune"],
            "Ancient Augments" => &["Abyss", "Soul Core", "Rune", "Idol"],
            _ => &["Rune", "Soul Core", "Idol", "Abyss"],
        },
        "Expedition" => &["Expedition", "Verisium"],
        "Breach" => &["Breach"],
        "Ritual" => &["Ritual"],
        "Abyss" => &["Abyss", "Ritual", "Fragment"],
        "Fragment" => &["Fragment", "Abyss"],
        _ => &[],
    }
}

fn secondary_categories_for_tab_kind_sub(tab_kind: &str, sub_tab: &str) -> &'static [&'static str] {
    match tab_kind.trim() {
        // Currency tab has 14 generic bottom slots often holding Abyss bones, Splinters, Runes, Omens, etc.
        "Currency" => &[
            "Forgemark",
            "Abyss",
            "Breach",
            "Delirium",
            "Ritual",
            "Fragment",
            "Rune",
            "Soul Core",
            "Idol",
            "Essence",
            "Expedition",
            "Verisium",
            "Vaal",
        ],
        "Socketables" | "Augment" => match sub_tab.trim() {
            "Soul Cores" => &["Rune", "Idol", "Vaal", "Currency", "Ritual", "Verisium", "Forgemark"],
            "Idols" => &["Rune", "Soul Core", "Vaal", "Currency", "Ritual", "Verisium", "Forgemark"],
            "Runes" | "Kalguuran Runes" => {
                &["Soul Core", "Idol", "Vaal", "Currency", "Ritual", "Verisium", "Forgemark"]
            }
            "Ancient Augments" => &["Vaal", "Currency", "Ritual", "Verisium", "Forgemark"],
            _ => &["Vaal", "Currency", "Ritual", "Verisium", "Forgemark"],
        },
        "Delirium" => &["Fragment"],
        "Expedition" => &["Fragment", "Currency"],
        "Breach" => &["Fragment"],
        "Ritual" => &["Fragment"],
        "Abyss" => &["Currency"],
        "Fragment" => &["Breach", "Delirium", "Ritual", "Expedition", "Verisium", "Forgemark", "Currency"],
        "Essence" => &[
            "Currency",
            "Forgemark",
            "Abyss",
            "Breach",
            "Delirium",
            "Ritual",
            "Fragment",
            "Rune",
            "Soul Core",
            "Idol",
            "Expedition",
            "Verisium",
            "Vaal",
        ],
        _ => &[],
    }
}

/// Items whose icon is identical across 5..20 levels with wildly different prices (e.g. Uncut Gem
/// Lv16 = 0.1 ex vs Lv20 = 15-50 div; Thaumaturgic Flux Lv15 = 18 ex vs Lv20 = 7 div) cannot be
/// safely priced from icon artwork alone.
fn is_level_ambiguous_icon_item(name: &str, category: &str) -> bool {
    category.eq_ignore_ascii_case("Uncut Gem")
        || name.starts_with("Uncut ")
        || name.starts_with("Thaumaturgic Flux (Level ")
}

/// True for genuine 1x1 unstackable tradeable keys/fragments (max stack size = 1) that never
/// display a top-left stack digit in a regular stash tab.
pub(super) fn is_unstackable_tradeable_item(name: &str, category: &str) -> bool {
    let lc = name.to_ascii_lowercase();
    if lc.contains("splinter") || lc == "call of the shadows" {
        return false;
    }
    category.eq_ignore_ascii_case("Fragment")
        || lc.contains("reliquary key")
        || lc == "cryptic key"
        || lc.contains("wombgift")
        || lc == "breachstone"
        || lc == "simulacrum"
        || lc.contains("audience with the king")
        || lc.contains("invitation")
}

/// Disambiguates the 5 tiered PoE 2 currency orbs (`Transmutation`, `Augmentation`, `Regal`,
/// `Exalted`, `Chaos`) whose icons are identical across Normal / Greater (`II`) / Perfect (`III`)
/// tiers by inspecting the bottom-right Roman numeral badge on the slot patch.
pub(super) fn disambiguate_tiered_currency_match<'a>(
    templates: &'a [IconTemplate],
    matched: &'a IconTemplate,
    slot_patch: &RgbaImage,
) -> &'a IconTemplate {
    const TIERED_BASES: &[&str] = &[
        "Orb of Transmutation",
        "Orb of Augmentation",
        "Regal Orb",
        "Exalted Orb",
        "Chaos Orb",
    ];
    let Some(&base) = TIERED_BASES.iter().find(|&&b| {
        matched.name.eq_ignore_ascii_case(b)
            || matched
                .name
                .strip_prefix("Greater ")
                .is_some_and(|rest| rest.eq_ignore_ascii_case(b))
            || matched
                .name
                .strip_prefix("Perfect ")
                .is_some_and(|rest| rest.eq_ignore_ascii_case(b))
    }) else {
        return matched;
    };

    let target_name = match super::ocr::detect_bottom_right_tier_badge(slot_patch) {
        Some(2) => format!("Greater {base}"),
        Some(3) => format!("Perfect {base}"),
        _ => base.to_string(),
    };
    templates
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(&target_name))
        .unwrap_or(matched)
}

fn infer_static_item_category(name_lower: &str) -> Option<&'static str> {
    if name_lower.contains("soul core") {
        Some("Soul Core")
    } else if name_lower.starts_with("idol of ") || name_lower.contains("talisman") {
        Some("Idol")
    } else if name_lower.contains("rune") {
        Some("Rune")
    } else if name_lower.starts_with("omen of ")
        || name_lower.contains("petition splinter")
        || name_lower.contains("audience with the king")
        || name_lower == "sacred bloom"
        || name_lower == "head of the king"
    {
        Some("Ritual")
    } else if name_lower.contains("catalyst") || name_lower.contains("breach") {
        Some("Breach")
    } else if name_lower.contains("liquid ") || name_lower.contains("distilled ") {
        Some("Delirium")
    } else if name_lower.contains("essence") {
        Some("Essence")
    } else if name_lower.contains("jawbone")
        || name_lower.contains("collarbone")
        || name_lower.contains("cranium")
        || name_lower.contains("vertebrae")
        || name_lower.contains(" rib")
        || name_lower.ends_with("'s gaze")
    {
        Some("Abyss")
    } else if name_lower.contains("verisium")
        || name_lower.contains("alloy")
        || name_lower.contains("starlit ore")
        || name_lower.contains("crest of ")
    {
        Some("Verisium")
    } else if name_lower.contains("bloodvial")
        || name_lower.contains("bloodstone")
        || name_lower.ends_with(" iron")
        || name_lower.ends_with(" copper")
        || name_lower.ends_with(" hide")
        || name_lower.ends_with(" leather")
        || name_lower.ends_with(" gold")
        || name_lower.ends_with(" silver")
    {
        Some("Forgemark")
    } else if name_lower.contains("expedition")
        || name_lower.contains(" flux")
        || name_lower.contains("'s saga")
        || name_lower.contains("emergent ")
        || name_lower.contains("carved ")
    {
        Some("Expedition")
    } else if name_lower.contains("vaal ")
        || name_lower.contains("architect's orb")
        || name_lower.contains("thesis")
        || name_lower.contains("orb of sacrifice")
    {
        Some("Vaal")
    } else if name_lower.contains("simulacrum")
        || name_lower.contains("reliquary key")
        || name_lower.contains("crisis fragment")
        || name_lower.contains("calamity fragment")
        || name_lower.contains("runic splinter")
        || name_lower.contains("triskelion")
        || name_lower.contains("invitation")
        || name_lower.ends_with(" fate")
    {
        Some("Fragment")
    } else if name_lower.starts_with("uncut ") {
        Some("Uncut Gem")
    } else if name_lower.starts_with("waystone") {
        Some("Waystone")
    } else if name_lower.contains(" orb")
        || name_lower.starts_with("orb of ")
        || name_lower.contains(" shard")
        || name_lower.contains("scroll of ")
        || name_lower.contains("whetstone")
        || name_lower.contains("scrap")
        || name_lower.contains("etcher")
        || name_lower.contains("bauble")
        || name_lower.contains("prism")
        || name_lower.contains("kalandra")
        || name_lower.contains("hinekora")
        || name_lower.contains("cryptic key")
    {
        Some("Currency")
    } else {
        None
    }
}

fn title_case_item_name(name_lower: &str) -> String {
    const MINOR: &[&str] = &["of", "the", "with", "in", "to", "and", "a", "an"];
    name_lower
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| {
            if i > 0 && MINOR.contains(&word) {
                word.to_string()
            } else {
                let mut chars = word.chars();
                match chars.next() {
                    Some(c) => {
                        let mut s = c.to_uppercase().to_string();
                        s.push_str(chars.as_str());
                        s
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct CandidateCatalogItem {
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary: bool,
}

fn collect_candidate_catalog_items(
    prices: &Poe2PriceTable,
    tab_kind: &str,
    sub_tab: &str,
) -> Vec<CandidateCatalogItem> {
    let primary = primary_categories_for_tab_kind_sub(tab_kind, sub_tab);
    let secondary = secondary_categories_for_tab_kind_sub(tab_kind, sub_tab);
    let matches_cats = |name: &str, cat: &str| -> (bool, bool) {
        if is_level_ambiguous_icon_item(name, cat) {
            return (false, false);
        }
        if primary.is_empty() {
            let keep = STACKABLE_ECONOMY_CATEGORIES
                .iter()
                .any(|c| c.eq_ignore_ascii_case(cat));
            return (keep, keep);
        }
        let is_p = primary.iter().any(|c| c.eq_ignore_ascii_case(cat));
        let is_s = secondary.iter().any(|c| c.eq_ignore_ascii_case(cat));
        (is_p || is_s, is_p)
    };

    let mut out = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // 1. All live-priced PoE 2 items matching the target tab categories
    for entry in prices.by_name.values() {
        let (keep, is_primary) = matches_cats(&entry.name, &entry.category);
        if !keep {
            continue;
        }
        let icon_url = prices.icon_for(&entry.name).unwrap_or(&entry.icon).trim();
        if icon_url.is_empty() {
            continue;
        }
        let lc = entry.name.to_ascii_lowercase();
        if seen_names.insert(lc) {
            out.push(CandidateCatalogItem {
                name: entry.name.clone(),
                category: entry.category.clone(),
                icon: icon_url.to_string(),
                unit_exalted: entry.exalted_value,
                is_primary,
            });
        }
    }

    // 2. Unpriced official GGG trade2/data/static items (so icons not yet listed on poe.ninja still match!)
    if !prices.static_catalog.is_empty() {
        for item in &prices.static_catalog {
            let lc = item.name.to_ascii_lowercase();
            if seen_names.contains(&lc) {
                continue;
            }
            let (keep, is_primary) = matches_cats(&item.name, &item.category);
            if !keep || item.icon.trim().is_empty() {
                continue;
            }
            seen_names.insert(lc);
            out.push(CandidateCatalogItem {
                name: item.name.clone(),
                category: item.category.clone(),
                icon: item.icon.clone(),
                unit_exalted: 0.0,
                is_primary,
            });
        }
    } else {
        // Fallback for caches written before `static_catalog` existed: use `icons_by_name`
        for (lc, icon_url) in &prices.icons_by_name {
            if seen_names.contains(lc) || icon_url.trim().is_empty() {
                continue;
            }
            let Some(cat) = infer_static_item_category(lc) else {
                continue;
            };
            let title_name = title_case_item_name(lc);
            let (keep, is_primary) = matches_cats(&title_name, cat);
            if !keep {
                continue;
            }
            seen_names.insert(lc.clone());
            out.push(CandidateCatalogItem {
                name: title_name,
                category: cat.to_string(),
                icon: icon_url.clone(),
                unit_exalted: 0.0,
                is_primary,
            });
        }
    }

    out.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| b.unit_exalted.total_cmp(&a.unit_exalted))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

enum FetchCacheResult {
    Saved,
    PermanentMiss,
    TransientFail,
}

async fn fetch_and_cache_icon_bytes(
    client: &reqwest::Client,
    url: &str,
    out_path: &Path,
    timeout_secs: u64,
) -> FetchCacheResult {
    let Ok(resp) = client
        .get(url)
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .send()
        .await
    else {
        return FetchCacheResult::TransientFail;
    };
    if !resp.status().is_success() {
        return if matches!(resp.status().as_u16(), 403 | 404 | 410) {
            FetchCacheResult::PermanentMiss
        } else {
            FetchCacheResult::TransientFail
        };
    }
    let Ok(bytes) = resp.bytes().await else {
        return FetchCacheResult::TransientFail;
    };
    let raw = bytes.to_vec();
    let dst = out_path.to_path_buf();
    let saved = tokio::task::spawn_blocking(move || {
        image::load_from_memory(&raw).is_ok() && atomic_write_cache_bytes(&dst, &raw).is_ok()
    })
    .await
    .unwrap_or(false);
    if saved {
        FetchCacheResult::Saved
    } else {
        FetchCacheResult::TransientFail
    }
}

/// Ensures high-resolution cached PoE 2 CDN icon files exist locally for both priced and static
/// candidate items before offline matching. Upgrades low-res cached icons to native 108x108 HD
/// icons when available; skipped when offline or already warm.
pub async fn warm_poe2_icons_for_tab_kind(
    client: &reqwest::Client,
    prices: &Poe2PriceTable,
    tab_kind: &str,
) {
    let dir = icons_cache_dir();
    let _ = tokio::fs::create_dir_all(&dir).await;

    // Single async directory snapshot replaces hundreds of synchronous `Path::exists()` syscalls.
    let mut existing_files: HashSet<OsString> = HashSet::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            existing_files.insert(entry.file_name());
        }
    }

    let candidates = collect_candidate_catalog_items(prices, tab_kind, "");
    let mut jobs: Vec<(String, String, bool, bool)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for item in candidates {
        let url = item.icon.trim();
        if url.is_empty() || (!url.starts_with("https://") && !url.starts_with("http://")) {
            continue;
        }
        let key = icon_cache_key(url);
        let has_hd = existing_files.contains(std::ffi::OsStr::new(&format!("{key}_hd.img")));
        let has_std = existing_files.contains(std::ffi::OsStr::new(&format!("{key}.img")));
        let has_nohd = existing_files.contains(std::ffi::OsStr::new(&format!("{key}.nohd")));
        if has_hd || (has_std && has_nohd) {
            continue;
        }
        if seen.insert(url.to_string()) {
            jobs.push((url.to_string(), key, has_std, has_nohd));
        }
        let max_jobs = if primary_categories_for_tab_kind(tab_kind).is_empty()
            || tab_kind.eq_ignore_ascii_case("Currency")
            || tab_kind.eq_ignore_ascii_case("Essence")
        {
            720
        } else if poe_core::models::storage::is_poe2_augment_tab_kind(tab_kind) {
            400
        } else {
            260
        };
        if jobs.len() >= max_jobs {
            break;
        }
    }

    if jobs.is_empty() {
        return;
    }

    let sem = Arc::new(Semaphore::new(14));
    let mut handles = Vec::with_capacity(jobs.len());
    for (url, key, has_std, has_nohd) in jobs {
        let Ok(permit) = sem.clone().acquire_owned().await else {
            break;
        };
        let c = client.clone();
        let d = dir.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let hd_path = d.join(format!("{key}_hd.img"));
            let std_path = d.join(format!("{key}.img"));
            let nohd_path = d.join(format!("{key}.nohd"));

            if !has_nohd {
                match derive_native_hd_icon_url(&url) {
                    Some((hd_url, _)) => {
                        match fetch_and_cache_icon_bytes(&c, &hd_url, &hd_path, 5).await {
                            FetchCacheResult::Saved => return,
                            FetchCacheResult::PermanentMiss => {
                                let _ = tokio::fs::write(&nohd_path, b"").await;
                            }
                            FetchCacheResult::TransientFail => {}
                        }
                    }
                    None => {
                        let _ = tokio::fs::write(&nohd_path, b"").await;
                    }
                }
            }

            if !has_std {
                let _ = fetch_and_cache_icon_bytes(&c, &url, &std_path, 6).await;
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
}


#[inline]
fn is_in_digit_mask(x: usize, y: usize) -> bool {
    // Top-left stack-count badge zone (~50% x 32% at 28x28) excluded from icon template correlation
    x < 14 && y < 9
}

#[inline]
fn rgb_to_opponent(r: f32, g: f32, b: f32) -> [f32; 3] {
    let lum = (0.299 * r + 0.587 * g + 0.114 * b - 0.055).max(0.0);
    let rg = (r - g) * 1.6;
    let yb = (0.5 * (r + g) - b) * 1.4;
    [lum, rg, yb]
}

fn compute_sobel_gradients(lum: &[f32; TMPL_LEN]) -> [[f32; 2]; TMPL_LEN] {
    let mut grad_xy = [[0.0_f32; 2]; TMPL_LEN];
    for y in 1..(TMPL_SZ - 1) {
        let row = y * TMPL_SZ;
        for x in 1..(TMPL_SZ - 1) {
            let idx = row + x;
            let gx = (lum[idx + 1] - lum[idx - 1])
                + 0.5 * (lum[idx - TMPL_SZ + 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx + TMPL_SZ - 1]);
            let gy = (lum[idx + TMPL_SZ] - lum[idx - TMPL_SZ])
                + 0.5 * (lum[idx + TMPL_SZ - 1] - lum[idx - TMPL_SZ - 1])
                + 0.5 * (lum[idx + TMPL_SZ + 1] - lum[idx - TMPL_SZ + 1]);
            grad_xy[idx] = [gx, gy];
        }
    }
    grad_xy
}

fn build_icon_descriptor_from_rgba(rgba: &RgbaImage) -> Option<CachedIconDesc> {
    let resized = image::imageops::resize(
        rgba,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::CatmullRom,
    );
    let raw = resized.as_raw();
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    let mut weight = [0.0_f32; TMPL_LEN];
    let mut valid_count = 0usize;
    let mut opaque_count = 0usize;

    for (idx, p) in raw.as_chunks::<4>().0.iter().take(TMPL_LEN).enumerate() {
        let x = idx % TMPL_SZ;
        let y = idx / TMPL_SZ;
        let a = p[3] as f32 * (1.0 / 255.0);
        // Composite onto authentic PoE 2 occupied-slot navy `(12, 20, 44)` so transparent margins align
        let inv_a = 1.0 - a;
        let r = (p[0] as f32 * a + 12.0 * inv_a) * (1.0 / 255.0);
        let g = (p[1] as f32 * a + 20.0 * inv_a) * (1.0 / 255.0);
        let b = (p[2] as f32 * a + 44.0 * inv_a) * (1.0 / 255.0);
        opp[idx] = rgb_to_opponent(r, g, b);
        lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
        weight[idx] = 0.22 + 0.78 * a;
        if !is_in_digit_mask(x, y) {
            valid_count += 1;
            if p[3] >= 36 {
                opaque_count += 1;
            }
        }
    }
    if opaque_count < 24 || valid_count < 64 {
        return None;
    }

    let grad_xy = compute_sobel_gradients(&lum);

    let mut w_opp_0 = [0.0_f32; VALID_PIXELS];
    let mut w_opp_1 = [0.0_f32; VALID_PIXELS];
    let mut w_opp_2 = [0.0_f32; VALID_PIXELS];
    let mut w_gx = [0.0_f32; VALID_PIXELS];
    let mut w_gy = [0.0_f32; VALID_PIXELS];
    let mut packed_w = [0.0_f32; VALID_PIXELS];
    let mut opp_sq = 0.0_f32;
    let mut grad_sq = 0.0_f32;
    let mut k = 0usize;

    for y in 0..TMPL_SZ {
        let row = y * TMPL_SZ;
        for x in 0..TMPL_SZ {
            if is_in_digit_mask(x, y) {
                continue;
            }
            let i = row + x;
            let w = weight[i];
            let o = opp[i];
            let g = grad_xy[i];
            w_opp_0[k] = w * o[0];
            w_opp_1[k] = w * o[1];
            w_opp_2[k] = w * o[2];
            w_gx[k] = w * g[0];
            w_gy[k] = w * g[1];
            packed_w[k] = w;
            opp_sq += w * (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]);
            grad_sq += w * (g[0] * g[0] + g[1] * g[1]);
            k += 1;
        }
    }

    Some(CachedIconDesc {
        w_opp_0,
        w_opp_1,
        w_opp_2,
        w_gx,
        w_gy,
        weight: packed_w,
        inv_opp_norm: 1.0 / opp_sq.sqrt().max(1e-5),
        inv_grad_norm: 1.0 / grad_sq.sqrt().max(1e-5),
    })
}

#[cfg(test)]
pub(super) fn build_template_from_rgba(
    rgba: &RgbaImage,
    name: String,
    category: String,
    icon: String,
    unit_exalted: f64,
    is_primary_cat: bool,
) -> Option<IconTemplate> {
    let desc = Arc::new(build_icon_descriptor_from_rgba(rgba)?);
    Some(IconTemplate {
        name,
        category,
        icon,
        unit_exalted,
        is_primary_cat,
        desc,
    })
}

pub(super) fn load_template_bank(
    prices: &Poe2PriceTable,
    tab_kind: &str,
    sub_tab: &str,
    cache_dir: &Path,
) -> Vec<IconTemplate> {
    let candidates = collect_candidate_catalog_items(prices, tab_kind, sub_tab);
    let mut bank = Vec::with_capacity(candidates.len());

    // Single directory snapshot replaces 2 * N per-file stat syscalls on every parse.
    let mut cached_files: HashMap<OsString, u64> = HashMap::new();
    if let Ok(rd) = std::fs::read_dir(cache_dir) {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    cached_files.insert(entry.file_name(), meta.len());
                }
            }
        }
    }

    for item in candidates {
        let key = icon_cache_key(&item.icon);
        let hd_name = OsString::from(format!("{key}_hd.img"));
        let std_name = OsString::from(format!("{key}.img"));
        let chosen = if let Some(&len) = cached_files.get(&hd_name) {
            Some((cache_dir.join(&hd_name), len, true))
        } else if let Some(&len) = cached_files.get(&std_name) {
            Some((cache_dir.join(&std_name), len, false))
        } else {
            None
        };
        let Some((path, file_len, is_hd)) = chosen else {
            continue;
        };

        let cached = {
            let guard = descriptor_cache().lock();
            guard.get(&key).and_then(|(len, hd, desc)| {
                (*len == file_len && *hd == is_hd).then(|| Arc::clone(desc))
            })
        };

        let desc = if let Some(hit) = cached {
            hit
        } else {
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            let Ok(dyn_img) = image::load_from_memory(&raw) else {
                continue;
            };
            let rgba = dyn_img.into_rgba8();
            let Some(built) = build_icon_descriptor_from_rgba(&rgba) else {
                continue;
            };
            let arc = Arc::new(built);
            let mut guard = descriptor_cache().lock();
            if guard.len() >= 2048 {
                guard.clear();
            }
            guard.insert(key, (file_len, is_hd, Arc::clone(&arc)));
            arc
        };

        bank.push(IconTemplate {
            name: item.name,
            category: item.category,
            icon: item.icon,
            unit_exalted: item.unit_exalted,
            is_primary_cat: item.is_primary,
            desc,
        });
    }
    bank
}

pub(super) fn prepare_slot_patch(patch: &RgbaImage) -> PreparedPatch {
    let resized = image::imageops::resize(
        patch,
        TMPL_SZ as u32,
        TMPL_SZ as u32,
        image::imageops::FilterType::CatmullRom,
    );
    let raw = resized.as_raw();
    let mut opp = [[0.0_f32; 3]; TMPL_LEN];
    let mut lum = [0.0_f32; TMPL_LEN];
    for (idx, px) in raw.as_chunks::<4>().0.iter().take(TMPL_LEN).enumerate() {
        let r = px[0] as f32 * (1.0 / 255.0);
        let g = px[1] as f32 * (1.0 / 255.0);
        let b = px[2] as f32 * (1.0 / 255.0);
        opp[idx] = rgb_to_opponent(r, g, b);
        lum[idx] = 0.299 * r + 0.587 * g + 0.114 * b;
    }
    let grad_xy = compute_sobel_gradients(&lum);

    let build_plane = |(dx, dy): (i32, i32)| -> ShiftedPatchPlane {
        let mut opp_0 = [0.0_f32; VALID_PIXELS];
        let mut opp_1 = [0.0_f32; VALID_PIXELS];
        let mut opp_2 = [0.0_f32; VALID_PIXELS];
        let mut opp_sq = [0.0_f32; VALID_PIXELS];
        let mut gx = [0.0_f32; VALID_PIXELS];
        let mut gy = [0.0_f32; VALID_PIXELS];
        let mut grad_sq = [0.0_f32; VALID_PIXELS];
        let mut k = 0usize;
        for y in 0..TMPL_SZ {
            let sy = (y as i32 + dy).clamp(0, (TMPL_SZ - 1) as i32) as usize;
            let s_row = sy * TMPL_SZ;
            for x in 0..TMPL_SZ {
                if is_in_digit_mask(x, y) {
                    continue;
                }
                let sx = (x as i32 + dx).clamp(0, (TMPL_SZ - 1) as i32) as usize;
                let si = s_row + sx;
                let po = opp[si];
                let pg = grad_xy[si];
                opp_0[k] = po[0];
                opp_1[k] = po[1];
                opp_2[k] = po[2];
                opp_sq[k] = po[0] * po[0] + po[1] * po[1] + po[2] * po[2];
                gx[k] = pg[0];
                gy[k] = pg[1];
                grad_sq[k] = pg[0] * pg[0] + pg[1] * pg[1];
                k += 1;
            }
        }
        ShiftedPatchPlane {
            opp_0,
            opp_1,
            opp_2,
            opp_sq,
            gx,
            gy,
            grad_sq,
        }
    };

    PreparedPatch {
        shifts: [
            build_plane(SHIFT_OFFSETS[0]),
            build_plane(SHIFT_OFFSETS[1]),
            build_plane(SHIFT_OFFSETS[2]),
            build_plane(SHIFT_OFFSETS[3]),
            build_plane(SHIFT_OFFSETS[4]),
        ],
    }
}

#[inline]
fn score_template_shift(d: &CachedIconDesc, p: &ShiftedPatchPlane) -> f32 {
    let mut opp_dot = 0.0_f32;
    let mut p_opp_sq = 0.0_f32;
    let mut g_dot = 0.0_f32;
    let mut pg_sq = 0.0_f32;
    for k in 0..VALID_PIXELS {
        opp_dot +=
            d.w_opp_0[k] * p.opp_0[k] + d.w_opp_1[k] * p.opp_1[k] + d.w_opp_2[k] * p.opp_2[k];
        p_opp_sq += d.weight[k] * p.opp_sq[k];
        g_dot += d.w_gx[k] * p.gx[k] + d.w_gy[k] * p.gy[k];
        pg_sq += d.weight[k] * p.grad_sq[k];
    }
    let opp_cos = opp_dot * d.inv_opp_norm / p_opp_sq.sqrt().max(1e-5);
    let grad_cos = g_dot * d.inv_grad_norm / pg_sq.sqrt().max(1e-5);
    0.62 * opp_cos + 0.38 * grad_cos
}

pub(super) fn score_template_against_prepared(tmpl: &IconTemplate, prepared: &PreparedPatch) -> f32 {
    let mut best = -1.0_f32;
    for plane in &prepared.shifts {
        let sc = score_template_shift(&tmpl.desc, plane);
        if sc > best {
            best = sc;
        }
    }
    best
}

/// Two-stage coarse-to-fine template matcher: evaluates `(0, 0)` alignment across the full bank
/// first, then runs the `+-1px` 4-neighbor refinement strictly on the top 24 candidates.
pub(super) fn match_best_template<'a>(
    templates: &'a [IconTemplate],
    prepared: &PreparedPatch,
    primary_bonus: f32,
) -> Option<(&'a IconTemplate, f32)> {
    if templates.is_empty() {
        return None;
    }
    let center = &prepared.shifts[0];
    let mut coarse: Vec<(f32, usize)> = Vec::with_capacity(templates.len());
    for (idx, tmpl) in templates.iter().enumerate() {
        let bonus = if tmpl.is_primary_cat {
            primary_bonus
        } else {
            0.0
        };
        let sc0 = score_template_shift(&tmpl.desc, center) + bonus;
        coarse.push((sc0, idx));
    }

    const REFINE_TOP_K: usize = 24;
    let top_n = coarse.len().min(REFINE_TOP_K);
    if coarse.len() > REFINE_TOP_K {
        coarse.select_nth_unstable_by(REFINE_TOP_K - 1, |a, b| b.0.total_cmp(&a.0));
    }

    let mut best: Option<(&'a IconTemplate, f32)> = None;
    for &(sc0, idx) in coarse.iter().take(top_n) {
        let tmpl = &templates[idx];
        let bonus = if tmpl.is_primary_cat {
            primary_bonus
        } else {
            0.0
        };
        let mut best_sc = sc0;
        for plane in &prepared.shifts[1..] {
            let sc = score_template_shift(&tmpl.desc, plane) + bonus;
            if sc > best_sc {
                best_sc = sc;
            }
        }
        if best.is_none_or(|(_, bsc)| best_sc > bsc) {
            best = Some((tmpl, best_sc));
        }
    }
    best
}

