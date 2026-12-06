use eframe::egui::{self, Color32, ColorImage, CornerRadius, Rect, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};

use crate::config::icons_cache_dir;

struct DecodedIcon {
    url: String,
    image: Option<ColorImage>,
}

/// Non-blocking, disk-cached Path of Exile item/currency/UI icon loader.
///
/// - Caches raw bytes permanently in `~/.config/poe-wealth/icons/<fnv64>.img` so restarts
///   render every icon from local disk in <1ms with zero network traffic.
/// - Downloads missing icons concurrently from `web.poecdn.com` / `cdn.poedb.tw` and uploads
///   them to GPU textures on demand with true RGBA alpha transparency.
pub struct IconCache {
    textures: HashMap<String, TextureHandle>,
    failed_until: HashMap<String, Instant>,
    in_flight: HashSet<String>,
    req_tx: mpsc::UnboundedSender<String>,
    res_rx: mpsc::UnboundedReceiver<DecodedIcon>,
    repaint_ctx: Arc<parking_lot::Mutex<Option<egui::Context>>>,
}

impl IconCache {
    pub fn new() -> Self {
        let (req_tx, mut req_rx) = mpsc::unbounded_channel::<String>();
        let (res_tx, res_rx) = mpsc::unbounded_channel::<DecodedIcon>();
        let repaint_ctx: Arc<parking_lot::Mutex<Option<egui::Context>>> =
            Arc::new(parking_lot::Mutex::new(None));

        let cache_dir = icons_cache_dir();
        let _ = std::fs::create_dir_all(&cache_dir);

        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let ctx_clone = Arc::clone(&repaint_ctx);
            rt.spawn(async move {
                let http = reqwest::Client::builder()
                    .timeout(Duration::from_secs(12))
                    .user_agent(crate::app_info::USER_AGENT)
                    .build()
                    .unwrap_or_default();
                let sem = Arc::new(Semaphore::new(6));

                while let Some(url) = req_rx.recv().await {
                    let permit = match sem.clone().acquire_owned().await {
                        Ok(p) => p,
                        Err(_) => break,
                    };
                    let http_c = http.clone();
                    let dir_c = cache_dir.clone();
                    let tx_c = res_tx.clone();
                    let ctx_c = Arc::clone(&ctx_clone);

                    tokio::spawn(async move {
                        let _permit = permit;
                        let image = load_or_fetch_icon(&http_c, &dir_c, &url).await;
                        let _ = tx_c.send(DecodedIcon { url, image });
                        if let Some(ctx) = ctx_c.lock().as_ref() {
                            ctx.request_repaint();
                        }
                    });
                }
            });
        }

        Self {
            textures: HashMap::new(),
            failed_until: HashMap::new(),
            in_flight: HashSet::new(),
            req_tx,
            res_rx,
            repaint_ctx,
        }
    }

    pub fn set_repaint_ctx(&self, ctx: egui::Context) {
        *self.repaint_ctx.lock() = Some(ctx);
    }

    /// Drains freshly decoded icons from background workers into GPU textures.
    /// Transient network/CDN decode failures back off for 15s rather than poisoning the session.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        while let Ok(decoded) = self.res_rx.try_recv() {
            self.in_flight.remove(&decoded.url);
            if let Some(img) = decoded.image {
                self.failed_until.remove(&decoded.url);
                let handle = ctx.load_texture(
                    format!("icon:{}", icon_cache_key(&decoded.url)),
                    img,
                    TextureOptions::LINEAR,
                );
                self.textures.insert(decoded.url, handle);
            } else {
                self.failed_until
                    .insert(decoded.url, now + Duration::from_secs(15));
            }
        }
    }

    /// Returns a GPU texture handle for `url` if ready, or schedules an async disk/CDN load.
    pub fn get_or_request(&mut self, url: &str) -> Option<&TextureHandle> {
        let trimmed = url.trim();
        if trimmed.is_empty() || (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        {
            return None;
        }
        if self.textures.contains_key(trimmed) {
            return self.textures.get(trimmed);
        }
        if let Some(&retry_at) = self.failed_until.get(trimmed) {
            if Instant::now() < retry_at {
                return None;
            }
            self.failed_until.remove(trimmed);
        }
        if self.in_flight.insert(trimmed.to_string()) {
            let _ = self.req_tx.send(trimmed.to_string());
        }
        None
    }

    #[cfg(test)]
    pub fn insert_test_texture(&mut self, ctx: &egui::Context, url: &str, w: usize, h: usize) {
        let img = ColorImage::new([w, h], Color32::from_rgb(90, 120, 160));
        let handle = ctx.load_texture(format!("test:{url}"), img, TextureOptions::LINEAR);
        self.textures.insert(url.to_string(), handle);
    }

    /// Paints a fixed `box_size x box_size` item/currency icon preserving original aspect ratio
    /// and true PNG/WebP alpha transparency (no opaque background fill behind loaded icons).
    pub fn paint_icon(&mut self, ui: &mut egui::Ui, url: &str, box_size: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(box_size), egui::Sense::hover());
        self.paint_icon_in_rect(ui.painter(), rect, url);
    }

    /// Paints an aspect-ratio-preserving transparent icon directly inside `rect` using `painter`.
    pub fn paint_icon_in_rect(&mut self, painter: &egui::Painter, rect: Rect, url: &str) {
        if let Some(tex) = self.get_or_request(url) {
            let tex_sz = tex.size_vec2();
            if tex_sz.x > 0.0 && tex_sz.y > 0.0 {
                let scale = (rect.width() / tex_sz.x).min(rect.height() / tex_sz.y);
                let draw_sz = tex_sz * scale;
                let draw_rect = Rect::from_center_size(rect.center(), draw_sz);
                painter.image(
                    tex.id(),
                    draw_rect,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        } else if !url.trim().is_empty() {
            painter.rect_filled(
                rect.shrink(3.0),
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(148, 160, 180, 18),
            );
        }
    }

    /// Paints the authentic 3-piece in-game Path of Exile item tooltip header texture
    /// (`ItemsHeader*Left`, `ItemsHeader*Middle`, `ItemsHeader*Right`) inside `rect`,
    /// preserving the natural aspect ratio of both ornate filigree endcaps.
    pub fn paint_poe_header(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        item_class: u8,
        fallback_bg: Color32,
        fallback_border: Color32,
    ) {
        let (left_u, mid_u, right_u, _) = poe_tooltip_art_urls(item_class);
        let left_info = self
            .get_or_request(left_u)
            .map(|t| (t.id(), t.size_vec2()));
        let mid_info = self
            .get_or_request(mid_u)
            .map(|t| (t.id(), t.size_vec2()));
        let right_info = self
            .get_or_request(right_u)
            .map(|t| (t.id(), t.size_vec2()));

        if let (Some((lid, lsz)), Some((mid, _)), Some((rid, rsz))) =
            (left_info, mid_info, right_info)
        {
            let h = rect.height().max(1.0);
            let lw = (h * (lsz.x / lsz.y.max(1.0))).min(rect.width() * 0.35);
            let rw = (h * (rsz.x / rsz.y.max(1.0))).min(rect.width() * 0.35);
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

            let l_rect = Rect::from_min_max(rect.min, egui::pos2(rect.left() + lw, rect.bottom()));
            let r_rect =
                Rect::from_min_max(egui::pos2(rect.right() - rw, rect.top()), rect.max);
            let m_rect = Rect::from_min_max(
                egui::pos2(l_rect.right() - 0.5, rect.top()),
                egui::pos2(r_rect.left() + 0.5, rect.bottom()),
            );

            if m_rect.width() > 0.5 {
                painter.image(mid, m_rect, uv, Color32::WHITE);
            }
            painter.image(lid, l_rect, uv, Color32::WHITE);
            painter.image(rid, r_rect, uv, Color32::WHITE);
        } else {
            painter.rect_filled(rect, CornerRadius::ZERO, fallback_bg);
            painter.line_segment(
                [
                    egui::pos2(rect.left(), rect.bottom() - 0.5),
                    egui::pos2(rect.right(), rect.bottom() - 0.5),
                ],
                egui::Stroke::new(1.0_f32, fallback_border),
            );
        }
    }

    /// Paints the authentic in-game Path of Exile tapered ornate separator texture
    /// (`ItemsSeparator*`) centered cleanly inside `rect`.
    pub fn paint_poe_separator(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        item_class: u8,
        fallback_col: Color32,
    ) {
        let (_, _, _, sep_u) = poe_tooltip_art_urls(item_class);
        if let Some(tex) = self.get_or_request(sep_u) {
            let sz = tex.size_vec2();
            if sz.x > 0.0 && sz.y > 0.0 {
                let target_w = (rect.width() - 16.0).clamp(60.0, 260.0);
                let target_h = (target_w * (sz.y / sz.x)).clamp(4.0, rect.height());
                let draw_r = Rect::from_center_size(rect.center(), Vec2::new(target_w, target_h));
                painter.image(
                    tex.id(),
                    draw_r,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                return;
            }
        }
        let half = (rect.width() * 0.42).max(20.0);
        let col = Color32::from_rgba_unmultiplied(
            fallback_col.r(),
            fallback_col.g(),
            fallback_col.b(),
            145,
        );
        painter.line_segment(
            [
                egui::pos2(rect.center().x - half, rect.center().y),
                egui::pos2(rect.center().x + half, rect.center().y),
            ],
            egui::Stroke::new(1.0_f32, col),
        );
    }

    /// Ensures the official GGG Path of Exile socket/gem/link sprite atlas (`213x175`)
    /// is loaded into GPU memory, returning `true` once ready.
    pub fn ensure_poe_socket_sheet(&mut self) -> bool {
        self.get_or_request(POE_SOCKET_SPRITE_URL).is_some()
    }

    /// Paints an official Path of Exile empty socket bezel (`35x35` tile in GGG's `socket.png`)
    /// centered at `center` with exact width/height `socket_size`.
    pub fn paint_poe_socket_sprite(
        &mut self,
        painter: &egui::Painter,
        center: egui::Pos2,
        socket_size: f32,
        socket_colour: &str,
    ) -> bool {
        let Some(tex) = self.get_or_request(POE_SOCKET_SPRITE_URL) else {
            return false;
        };
        let (sx, sy) = match socket_colour.trim().to_ascii_uppercase().as_str() {
            "R" | "S" => (140.0_f32, 35.0_f32),
            "G" | "D" => (70.0_f32, 105.0_f32),
            "B" | "I" => (105.0_f32, 35.0_f32),
            "W" | "G_WHITE" => (140.0_f32, 70.0_f32),
            "A" => (35.0_f32, 70.0_f32),
            "DV" => (105.0_f32, 70.0_f32),
            _ => (140.0_f32, 70.0_f32),
        };
        let uv = sprite_uv(tex.size_vec2(), sx, sy, 35.0, 35.0);
        let dst = Rect::from_center_size(center, Vec2::splat(socket_size));
        painter.image(tex.id(), dst, uv, Color32::WHITE);
        true
    }

    /// Paints an official Path of Exile socketed gem or Abyssal Jewel overlay (`31x31` tile in GGG's
    /// `socket.png`, matching GGG's exact `31/35` ratio inside the socket bezel).
    pub fn paint_poe_gem_sprite(
        &mut self,
        painter: &egui::Painter,
        center: egui::Pos2,
        socket_size: f32,
        gem_colour: &str,
        is_support: bool,
        is_abyss_jewel: bool,
    ) -> bool {
        let Some(tex) = self.get_or_request(POE_SOCKET_SPRITE_URL) else {
            return false;
        };
        let (sx, sy) = if is_abyss_jewel {
            (2.0_f32, 2.0_f32)
        } else {
            let key = gem_colour.trim().to_ascii_uppercase();
            match (is_support, key.as_str()) {
                (false, "R" | "S") => (72.0, 37.0),
                (false, "G" | "D") => (37.0, 37.0),
                (false, "B" | "I") => (2.0, 37.0),
                (false, _) => (2.0, 72.0),
                (true, "R" | "S") => (72.0, 142.0),
                (true, "G" | "D") => (2.0, 142.0),
                (true, "B" | "I") => (142.0, 107.0),
                (true, _) => (107.0, 142.0),
            }
        };
        let uv = sprite_uv(tex.size_vec2(), sx, sy, 31.0, 31.0);
        let gem_sz = socket_size * (31.0 / 35.0);
        let dst = Rect::from_center_size(center, Vec2::splat(gem_sz));
        painter.image(tex.id(), dst, uv, Color32::WHITE);
        true
    }

    /// Paints an official Path of Exile horizontal (`38x15`) or vertical (`15x38`) link bar
    /// from GGG's `socket.png` centered cleanly between two linked socket centers.
    pub fn paint_poe_link_sprite(
        &mut self,
        painter: &egui::Painter,
        c0: egui::Pos2,
        c1: egui::Pos2,
        socket_size: f32,
    ) -> bool {
        let Some(tex) = self.get_or_request(POE_SOCKET_SPRITE_URL) else {
            return false;
        };
        let delta = c1 - c0;
        let mid = egui::pos2((c0.x + c1.x) * 0.5, (c0.y + c1.y) * 0.5);
        // Scale strictly using GGG's native ratio (`38x15` link on a `35px` socket)
        let long_px = socket_size * (38.0 / 35.0);
        let short_px = socket_size * (15.0 / 35.0);
        let (uv, dst_sz) = if delta.x.abs() >= delta.y.abs() {
            (
                sprite_uv(tex.size_vec2(), 175.0, 0.0, 38.0, 15.0),
                Vec2::new(long_px, short_px),
            )
        } else {
            (
                sprite_uv(tex.size_vec2(), 175.0, 15.0, 15.0, 38.0),
                Vec2::new(short_px, long_px),
            )
        };
        let dst = Rect::from_center_size(mid, dst_sz);
        painter.image(tex.id(), dst, uv, Color32::WHITE);
        true
    }
}

/// Computes normalized texture UVs for a packed sprite cell with a `0.5px` half-texel
/// inset so bilinear texture filtering never bleeds neighboring atlas sprites.
fn sprite_uv(tex_size: Vec2, x: f32, y: f32, w: f32, h: f32) -> Rect {
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);
    let pad_x = 0.5_f32.min(w * 0.15);
    let pad_y = 0.5_f32.min(h * 0.15);
    Rect::from_min_max(
        egui::pos2((x + pad_x) / tw, (y + pad_y) / th),
        egui::pos2((x + w - pad_x) / tw, (y + h - pad_y) / th),
    )
}

async fn load_or_fetch_icon(http: &reqwest::Client, dir: &Path, url: &str) -> Option<ColorImage> {
    let path = cache_file_path(dir, url);
    if let Ok(bytes) = tokio::fs::read(&path).await {
        if let Ok(Some(img)) = tokio::task::spawn_blocking(move || decode_image_bytes(&bytes)).await
        {
            return Some(img);
        }
    }

    let resp = http.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let decode_bytes = bytes.clone();
    let img = tokio::task::spawn_blocking(move || decode_image_bytes(&decode_bytes))
        .await
        .ok()??;

    let tmp = path.with_extension("tmp");
    if tokio::fs::write(&tmp, &bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, &path).await;
    }
    Some(img)
}

fn decode_image_bytes(bytes: &[u8]) -> Option<ColorImage> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

fn cache_file_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}.img", icon_cache_key(url)))
}

/// Deterministic 64-bit FNV-1a hex key for an icon URL.
pub fn icon_cache_key(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Official Path of Exile Divination Card ornate frame (`440x668` transparent art window) and
/// tapered card separator (`256x3`), permanently disk-cached in `~/.config/poe-wealth/icons/`.
pub const POE_DIV_CARD_FRAME_URL: &str =
    "https://www.poewiki.net/images/e/ec/Divination_card_frame.png";
pub const POE_DIV_CARD_SEP_URL: &str =
    "https://www.poewiki.net/images/a/a5/Divination_card_separator.png";
/// Official Grinding Gear Games Path of Exile socket, active/support gem, Abyssal Jewel,
/// and horizontal/vertical link sprite atlas (`213x175` RGBA), disk-cached in `~/.config/poe-wealth/icons/`.
pub const POE_SOCKET_SPRITE_URL: &str =
    "https://web.poecdn.com/protected/image/gen/socket.png?v=1795664687656&key=mf1B3nj-F9flN8KRLcBQ8A";

/// Official in-game Path of Exile item tooltip header caps, middle tile, and ornate separator URLs.
pub fn poe_tooltip_art_urls(
    item_class: u8,
) -> (&'static str, &'static str, &'static str, &'static str) {
    match item_class {
        // Unique / Relic / Foil / Foulborn Unique
        3 | 9 | 10 => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderUniqueLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderUniqueMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderUniqueRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorUnique.webp",
        ),
        // Skill Gem
        4 => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderGemLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderGemMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderGemRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorGem.webp",
        ),
        // Magic
        1 => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderMagicLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderMagicMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderMagicRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorMagic.webp",
        ),
        // Divination Card / Normal / Map
        0 | 6 => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderWhiteLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderWhiteMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderWhiteRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorWhite.webp",
        ),
        // Rare / Valdo Map / Cluster Jewel
        2 => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderRareLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderRareMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderRareRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorRare.webp",
        ),
        // Currency / Fragment / Stackable
        _ => (
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderCurrencyLeft.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderCurrencyMiddle.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsHeaderCurrencyRight.webp",
            "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/ItemsSeparatorCurrency.webp",
        ),
    }
}

/// Official in-game Path of Exile stash tab icon URLs (`Art/2DArt/UIImages/InGame/MTX/*.webp`),
/// cached locally on disk in `~/.config/poe-wealth/icons/` with full alpha transparency.
pub fn official_stash_tab_icon_url(tab_type: &str) -> &'static str {
    match tab_type {
        "CurrencyStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/CurrencyTabIcon.webp",
        "FragmentStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/FragmentTabIcon.webp",
        "MapStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/MapTabIcon.webp",
        "EssenceStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/EssenceTabIcon.webp",
        "DivinationCardStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/DivinationTabIcon.webp",
        "FlaskStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/FlaskStash.webp",
        "GemStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/GemStash.webp",
        "BlightStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/BlightTabIcon.webp",
        "UltimatumStash" | "MetamorphStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/MetamorphTabIcon.webp",
        "DeliriumStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/DeliriumTabIcon.webp",
        "BreachStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/BreachTabIcon.webp",
        "DelveStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/DelveTabIcon.webp",
        "UniqueStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/UniqueTabIcon.webp",
        "QuadStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/QuadTabIcon.webp",
        "PremiumStash" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/PremiumTabIcon.webp",
        "Folder" => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/StashFolderTabIcon.webp",
        _ => "https://cdn.poedb.tw/image/Art/2DArt/UIImages/InGame/MTX/BlankTabIcon.webp",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_cache_key_is_stable_and_decodes_png() {
        let k1 = icon_cache_key("https://web.poecdn.com/gen/image/abc/ChaosOrb.png");
        let k2 = icon_cache_key("https://web.poecdn.com/gen/image/abc/ChaosOrb.png");
        let k3 = icon_cache_key("https://web.poecdn.com/gen/image/xyz/DivineOrb.png");
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1.len(), 16);

        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([212, 169, 91, 255]));
        img.write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
        let decoded = decode_image_bytes(&png_bytes).expect("decode png");
        assert_eq!(decoded.size, [2, 2]);

        // Verify transient CDN failure backs off and retries cleanly once expired
        let mut cache = IconCache::new();
        let url = "https://web.poecdn.com/gen/image/transient/Test.png";
        cache
            .failed_until
            .insert(url.to_string(), Instant::now() + Duration::from_secs(10));
        assert!(cache.get_or_request(url).is_none());
        assert!(!cache.in_flight.contains(url));

        cache
            .failed_until
            .insert(url.to_string(), Instant::now() - Duration::from_millis(10));
        assert!(cache.get_or_request(url).is_none());
        assert!(cache.in_flight.contains(url));
    }
}
