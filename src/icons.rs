use eframe::egui::{self, Color32, ColorImage, CornerRadius, Rect, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};

use crate::config::{atomic_write_cache_bytes, icons_cache_dir};

const MAX_UPLOADS_PER_FRAME: usize = 8;
const MAX_CACHED_TEXTURES: usize = 768;
const EVICT_TARGET_TEXTURES: usize = 640;

struct DecodedIconImages {
    full: ColorImage,
    mip56: Option<ColorImage>,
    mip34: Option<ColorImage>,
    mip22: Option<ColorImage>,
}

struct DecodedIcon {
    url: String,
    images: Option<DecodedIconImages>,
}

struct CachedIconTextures {
    full: TextureHandle,
    mip56: Option<TextureHandle>,
    mip34: Option<TextureHandle>,
    mip22: Option<TextureHandle>,
    last_used_frame: u64,
}

static SRGB_TO_LINEAR_LUT: LazyLock<[f32; 256]> = LazyLock::new(|| {
    let mut lut = [0.0_f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let s = i as f32 / 255.0;
        *slot = if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        };
    }
    lut
});

const LINEAR_LUT_LEN: usize = 8192;
static LINEAR_TO_SRGB_LUT: LazyLock<[u8; LINEAR_LUT_LEN]> = LazyLock::new(|| {
    let mut lut = [0u8; LINEAR_LUT_LEN];
    let inv = 1.0 / (LINEAR_LUT_LEN - 1) as f32;
    for (i, slot) in lut.iter_mut().enumerate() {
        let c = (i as f32 * inv).clamp(0.0, 1.0);
        let s = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        *slot = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }
    lut
});

static HD_UPGRADE_ATTEMPTED: LazyLock<parking_lot::Mutex<HashSet<String>>> =
    LazyLock::new(|| parking_lot::Mutex::new(HashSet::new()));

#[inline]
fn is_pinned_chrome_url(url: &str) -> bool {
    url == POE_SOCKET_SPRITE_URL
        || url == POE_DIV_CARD_FRAME_URL
        || url == POE_DIV_CARD_SEP_URL
        || url.contains("/UIImages/InGame/")
}

/// Non-blocking, disk-cached Path of Exile item/currency/UI icon loader.
///
/// - Automatically upgrades plain GGG `/gen/image/` thumbnails (`47px/slot` PoE 1, `64px` PoE 2)
///   to native full-resolution game-client art from `cdn.poedb.tw` (`78px/slot`) and
///   `cdn.poe2db.tw` (`108px/slot`), falling back seamlessly to `web.poecdn.com` for composite
///   overlays (Shaper/Elder/Foil/Foulborn) or missing assets.
/// - Caches raw bytes permanently in `~/.config/poe-wealth/icons/` so restarts render from disk
///   in <1ms with zero network traffic.
/// - Pre-filters exact crisp Lanczos3 mip tiers (`56px`, `34px`, `22px`) in premultiplied linear
///   light and uploads with `TextureOptions::LINEAR` (zero GPU box-mipmap double-blurring) for
///   in-game crispness across both Linux (OpenGL) and Windows (DirectX 12 / wgpu).
pub struct IconCache {
    textures: HashMap<String, CachedIconTextures>,
    failed_until: HashMap<String, Instant>,
    in_flight: HashSet<String>,
    req_tx: mpsc::UnboundedSender<String>,
    res_rx: mpsc::UnboundedReceiver<DecodedIcon>,
    repaint_ctx: Arc<parking_lot::Mutex<Option<egui::Context>>>,
    frame_counter: u64,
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
                let sem = Arc::new(Semaphore::new(8));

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
                        let images = load_or_fetch_icon(&http_c, &dir_c, &url).await;
                        let _ = tx_c.send(DecodedIcon { url, images });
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
            frame_counter: 1,
        }
    }

    pub fn set_repaint_ctx(&self, ctx: egui::Context) {
        *self.repaint_ctx.lock() = Some(ctx);
    }

    /// Drains freshly decoded icons from background workers into GPU textures with a bounded
    /// per-frame upload budget so tab switches never stall a frame, and enforces an LRU cap.
    /// Uploads with `TextureOptions::LINEAR` (`mipmap_mode: None`) so OpenGL never double-blurs
    /// native HD art or pre-filtered Lanczos3 mip tiers with a GPU 2x2 box mipmap.
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
        let now = Instant::now();
        let mut uploaded = 0usize;
        while uploaded < MAX_UPLOADS_PER_FRAME {
            let Ok(decoded) = self.res_rx.try_recv() else {
                break;
            };
            self.in_flight.remove(&decoded.url);
            if let Some(imgs) = decoded.images {
                self.failed_until.remove(&decoded.url);
                let key = icon_cache_key(&decoded.url);
                let tex_opts = TextureOptions::LINEAR;
                let full = ctx.load_texture(format!("icon:{key}"), imgs.full, tex_opts);
                let mip56 = imgs
                    .mip56
                    .map(|m| ctx.load_texture(format!("icon:{key}:m56"), m, tex_opts));
                let mip34 = imgs
                    .mip34
                    .map(|m| ctx.load_texture(format!("icon:{key}:m34"), m, tex_opts));
                let mip22 = imgs
                    .mip22
                    .map(|m| ctx.load_texture(format!("icon:{key}:m22"), m, tex_opts));
                self.textures.insert(
                    decoded.url,
                    CachedIconTextures {
                        full,
                        mip56,
                        mip34,
                        mip22,
                        last_used_frame: self.frame_counter,
                    },
                );
                uploaded += 1;
            } else {
                self.failed_until
                    .insert(decoded.url, now + Duration::from_secs(15));
            }
        }
        if uploaded >= MAX_UPLOADS_PER_FRAME {
            ctx.request_repaint();
        }
        if self.failed_until.len() > 64 {
            self.failed_until.retain(|_, until| *until > now);
        }
        if self.textures.len() > MAX_CACHED_TEXTURES {
            self.evict_lru_textures();
        }
    }

    fn evict_lru_textures(&mut self) {
        let mut evictable: Vec<(u64, String)> = self
            .textures
            .iter()
            .filter(|(url, _)| !is_pinned_chrome_url(url))
            .map(|(url, entry)| (entry.last_used_frame, url.clone()))
            .collect();
        if evictable.len() <= EVICT_TARGET_TEXTURES {
            return;
        }
        let drop_count = self.textures.len().saturating_sub(EVICT_TARGET_TEXTURES);
        let to_evict = drop_count.min(evictable.len());
        evictable.select_nth_unstable_by_key(to_evict.saturating_sub(1), |e| e.0);
        for (_, url) in evictable.into_iter().take(to_evict) {
            self.textures.remove(&url);
        }
    }

    fn get_or_request_entry(&mut self, url: &str) -> Option<&CachedIconTextures> {
        let trimmed = url.trim();
        if trimmed.is_empty() || (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        {
            return None;
        }
        if let Some(entry) = self.textures.get_mut(trimmed) {
            entry.last_used_frame = self.frame_counter;
            return Some(entry);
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

    /// Returns a GPU texture handle for `url` if ready, or schedules an async disk/CDN load.
    pub fn get_or_request(&mut self, url: &str) -> Option<&TextureHandle> {
        self.get_or_request_entry(url).map(|e| &e.full)
    }

    #[cfg(test)]
    pub fn insert_test_texture(&mut self, ctx: &egui::Context, url: &str, w: usize, h: usize) {
        let img = ColorImage::new([w, h], Color32::from_rgb(90, 120, 160));
        let full = ctx.load_texture(format!("test:{url}"), img, TextureOptions::LINEAR);
        self.textures.insert(
            url.to_string(),
            CachedIconTextures {
                full,
                mip56: None,
                mip34: None,
                mip22: None,
                last_used_frame: self.frame_counter,
            },
        );
    }

    /// Paints a fixed `box_size x box_size` item/currency icon preserving original aspect ratio
    /// and true PNG/WebP alpha transparency (no opaque background fill behind loaded icons).
    pub fn paint_icon(&mut self, ui: &mut egui::Ui, url: &str, box_size: f32) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(box_size), egui::Sense::hover());
        self.paint_icon_in_rect(ui.painter(), rect, url);
    }

    /// Paints an aspect-ratio-preserving transparent icon directly inside `rect` using `painter`,
    /// picking the closest Lanczos3 mip tier and snapping to physical pixels for 1:1 sharpness.
    pub fn paint_icon_in_rect(&mut self, painter: &egui::Painter, rect: Rect, url: &str) {
        if let Some(entry) = self.get_or_request_entry(url) {
            let tex_sz = entry.full.size_vec2();
            if tex_sz.x > 0.0 && tex_sz.y > 0.0 {
                let scale = (rect.width() / tex_sz.x).min(rect.height() / tex_sz.y);
                let draw_sz = tex_sz * scale;
                let ppp = painter.ctx().pixels_per_point().max(1.0);
                let phys_max = draw_sz.x.max(draw_sz.y) * ppp;
                let tex = if phys_max <= 25.0 {
                    entry
                        .mip22
                        .as_ref()
                        .or(entry.mip34.as_ref())
                        .or(entry.mip56.as_ref())
                        .unwrap_or(&entry.full)
                } else if phys_max <= 39.0 {
                    entry
                        .mip34
                        .as_ref()
                        .or(entry.mip56.as_ref())
                        .unwrap_or(&entry.full)
                } else if phys_max <= 58.0 {
                    entry.mip56.as_ref().unwrap_or(&entry.full)
                } else {
                    &entry.full
                };
                // Snap origin and dimensions cleanly to integer physical pixels; when within
                // +-0.75px of the chosen mip's native pixel dimensions, lock to exact 1:1 texels!
                let mip_sz = tex.size_vec2();
                let target_phys_w = draw_sz.x * ppp;
                let target_phys_h = draw_sz.y * ppp;
                let snapped_phys_w = if (target_phys_w - mip_sz.x).abs() <= 0.75 {
                    mip_sz.x
                } else {
                    target_phys_w.round().max(1.0)
                };
                let snapped_phys_h = if (target_phys_h - mip_sz.y).abs() <= 0.75 {
                    mip_sz.y
                } else {
                    target_phys_h.round().max(1.0)
                };
                let min_x = ((rect.center().x * ppp) - snapped_phys_w * 0.5).round() / ppp;
                let min_y = ((rect.center().y * ppp) - snapped_phys_h * 0.5).round() / ppp;
                let draw_rect = Rect::from_min_size(
                    egui::pos2(min_x, min_y),
                    Vec2::new(snapped_phys_w / ppp, snapped_phys_h / ppp),
                );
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

fn decode_base64_flex(input: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(input.len());
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 1 < vals.len() {
        let b0 = vals[i];
        let b1 = vals[i + 1];
        out.push((b0 << 2) | (b1 >> 4));
        if i + 2 < vals.len() {
            let b2 = vals[i + 2];
            out.push((b1 << 4) | (b2 >> 2));
            if i + 3 < vals.len() {
                let b3 = vals[i + 3];
                out.push((b2 << 6) | b3);
            }
        }
        i += 4;
    }
    Some(out)
}

/// Decodes a GGG `web.poecdn.com/gen/image/<base64>/...` URL into its native game-client
/// full-resolution `cdn.poedb.tw` (`78px/slot`) or `cdn.poe2db.tw` (`108px/slot`) asset URL.
/// Returns `None` for non-GGG URLs or items with GGG-composited visual overlays
/// (`shaper`, `elder`, `foil`, `relic`, `mutated`, `synthesised`, `gd`, conqueror influences).
pub fn derive_native_hd_icon_url(url: &str) -> Option<(String, Option<(u32, u32)>)> {
    if !url.contains("web.poecdn.com") {
        return None;
    }
    let marker = "/gen/image/";
    let after = &url[url.find(marker)? + marker.len()..];
    let b64 = after.split('/').next()?;
    if b64.is_empty() || b64.len() > 2048 {
        return None;
    }
    let decoded = decode_base64_flex(b64)?;
    let root: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    let obj = root.as_array()?.get(2)?.as_object()?;

    // Keep GGG's composite PNG whenever special visual overlays/tints are baked in
    const COMPOSITE_FLAGS: &[&str] = &[
        "shaper",
        "elder",
        "relic",
        "foil",
        "mutated",
        "synthesised",
        "crusader",
        "redeemer",
        "hunter",
        "warlord",
        "gd",
        "stackSize",
    ];
    for flag in COMPOSITE_FLAGS {
        if let Some(v) = obj.get(*flag) {
            let active = v.as_bool().unwrap_or(false)
                || v.as_u64().is_some_and(|n| n > 0)
                || v.as_str().is_some_and(|s| !s.is_empty());
            if active {
                return None;
            }
        }
    }

    let art_path = obj.get("f")?.as_str()?.trim();
    if !art_path.starts_with("2DItems/")
        || art_path.contains("..")
        || !art_path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'))
    {
        return None;
    }

    let expected_grid = match (
        obj.get("w").and_then(|v| v.as_u64()),
        obj.get("h").and_then(|v| v.as_u64()),
    ) {
        (Some(w), Some(h)) if (1..=4).contains(&w) && (1..=4).contains(&h) => {
            Some((w as u32, h as u32))
        }
        _ => None,
    };

    let is_poe2 = obj
        .get("realm")
        .and_then(|v| v.as_str())
        .is_some_and(|r| r.eq_ignore_ascii_case("poe2"));
    let host = if is_poe2 {
        "https://cdn.poe2db.tw"
    } else {
        "https://cdn.poedb.tw"
    };
    Some((format!("{host}/image/Art/{art_path}.webp"), expected_grid))
}

fn hd_aspect_matches_grid(img_w: usize, img_h: usize, expected_grid: Option<(u32, u32)>) -> bool {
    let Some((gw, gh)) = expected_grid else {
        return true;
    };
    if img_w == 0 || img_h == 0 || gw == 0 || gh == 0 {
        return false;
    }
    let got_ratio = img_w as f32 / img_h as f32;
    let exp_ratio = gw as f32 / gh as f32;
    let rel = (got_ratio / exp_ratio).max(exp_ratio / got_ratio);
    rel <= 1.38
}

async fn write_icon_cache_atomic(path: PathBuf, bytes: Vec<u8>) {
    let _ = tokio::task::spawn_blocking(move || atomic_write_cache_bytes(&path, &bytes)).await;
}

async fn try_fetch_and_cache_hd(
    http: &reqwest::Client,
    hd_path: &Path,
    nohd_path: &Path,
    hd_url: &str,
    expected_grid: Option<(u32, u32)>,
) -> Option<DecodedIconImages> {
    let resp = http
        .get(hd_url)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    let status = resp.status();
    if status.is_success() {
        let bytes = resp.bytes().await.ok()?;
        let raw_vec = bytes.to_vec();
        let decode_vec = raw_vec.clone();
        if let Ok(Some(imgs)) =
            tokio::task::spawn_blocking(move || decode_icon_with_mips(&decode_vec, true)).await
        {
            let [fw, fh] = imgs.full.size;
            if hd_aspect_matches_grid(fw, fh, expected_grid) {
                write_icon_cache_atomic(hd_path.to_path_buf(), raw_vec).await;
                return Some(imgs);
            } else {
                let _ = tokio::fs::write(nohd_path, b"").await;
            }
        }
    } else if matches!(status.as_u16(), 403 | 404 | 410) {
        let _ = tokio::fs::write(nohd_path, b"").await;
    }
    None
}

async fn load_or_fetch_icon(
    http: &reqwest::Client,
    dir: &Path,
    url: &str,
) -> Option<DecodedIconImages> {
    let is_atlas = url == POE_SOCKET_SPRITE_URL;
    let hd_path = cache_hd_file_path(dir, url);
    let nohd_path = cache_nohd_marker_path(dir, url);
    let path = cache_file_path(dir, url);

    // 1. Instant local disk load of cached native game-client HD art (`<key>_hd.img`)
    if let Ok(bytes) = tokio::fs::read(&hd_path).await {
        if let Ok(Some(imgs)) =
            tokio::task::spawn_blocking(move || decode_icon_with_mips(&bytes, !is_atlas)).await
        {
            return Some(imgs);
        }
    }

    // 2. If standard `<key>.img` is already warm on disk, return it immediately without stalling
    //    on a slow/offline remote HD CDN, and opportunistically upgrade `<key>_hd.img` in background.
    if let Ok(bytes) = tokio::fs::read(&path).await {
        if let Ok(Some(imgs)) =
            tokio::task::spawn_blocking(move || decode_icon_with_mips(&bytes, !is_atlas)).await
        {
            if !is_atlas && !tokio::fs::try_exists(&nohd_path).await.unwrap_or(false) {
                if let Some((hd_url, expected_grid)) = derive_native_hd_icon_url(url) {
                    if HD_UPGRADE_ATTEMPTED.lock().insert(hd_url.clone()) {
                        let http_bg = http.clone();
                        tokio::spawn(async move {
                            let _ = try_fetch_and_cache_hd(
                                &http_bg,
                                &hd_path,
                                &nohd_path,
                                &hd_url,
                                expected_grid,
                            )
                            .await;
                        });
                    }
                }
            }
            return Some(imgs);
        }
    }

    // 3. Fresh uncached icon: prefer native HD (`poedb.tw` / `poe2db.tw`) before GGG thumbnail
    if !is_atlas && !tokio::fs::try_exists(&nohd_path).await.unwrap_or(false) {
        if let Some((hd_url, expected_grid)) = derive_native_hd_icon_url(url) {
            if let Some(imgs) =
                try_fetch_and_cache_hd(http, &hd_path, &nohd_path, &hd_url, expected_grid).await
            {
                return Some(imgs);
            }
        }
    }

    // 4. Direct CDN fallback (`web.poecdn.com` or direct URL)
    let resp = http.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let raw_vec = bytes.to_vec();
    let decode_vec = raw_vec.clone();
    let imgs = tokio::task::spawn_blocking(move || decode_icon_with_mips(&decode_vec, !is_atlas))
        .await
        .ok()??;

    write_icon_cache_atomic(path, raw_vec).await;
    Some(imgs)
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let lut = &*LINEAR_TO_SRGB_LUT;
    let idx = (v.clamp(0.0, 1.0) * (LINEAR_LUT_LEN - 1) as f32 + 0.5) as usize;
    lut[idx.min(LINEAR_LUT_LEN - 1)]
}

/// Lanczos3 (`a = 3`) windowed-sinc reconstruction kernel: eliminates high-frequency aliasing
/// while preserving razor-sharp in-game metallic edges and highlights without Gaussian softness.
#[inline]
fn lanczos3_weight(x: f32) -> f32 {
    const A: f32 = 3.0;
    let ax = x.abs();
    if ax < 1e-6 {
        1.0
    } else if ax < A {
        let px = std::f32::consts::PI * ax;
        let p_xa = px / A;
        (px.sin() / px) * (p_xa.sin() / p_xa)
    } else {
        0.0
    }
}

/// Pre-decodes sRGB RGBA8 bytes once into premultiplied linear-light `[f32; 4]` so all Lanczos3
/// mip tiers share a single linear conversion pass.
fn decode_rgba_to_premul_linear(src_rgba: &[u8], pixel_count: usize) -> Vec<[f32; 4]> {
    let srgb_lut = &*SRGB_TO_LINEAR_LUT;
    let mut src_lin = Vec::with_capacity(pixel_count);
    for px in src_rgba.as_chunks::<4>().0.iter().take(pixel_count) {
        let a = px[3] as f32 * (1.0 / 255.0);
        src_lin.push([
            srgb_lut[px[0] as usize] * a,
            srgb_lut[px[1] as usize] * a,
            srgb_lut[px[2] as usize] * a,
            a,
        ]);
    }
    src_lin
}

/// Separable 2-pass cache-friendly linear-light premultiplied-alpha Lanczos3 downsampler.
/// Filtering in premultiplied linear light prevents dark fringes on transparent orb borders
/// while delivering sharp, crisp downscales for Path of Exile HUD icons.
fn downsample_linear_lanczos3(
    src_lin: &[[f32; 4]],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> ColorImage {
    // Precompute normalized horizontal taps
    let scale_x = (src_w as f32 / dst_w as f32).max(1.0);
    let support_x = 3.0 * scale_x;
    let mut h_taps: Vec<(usize, usize, usize)> = Vec::with_capacity(dst_w);
    let mut h_weights: Vec<f32> = Vec::with_capacity(dst_w * 8);
    for dx in 0..dst_w {
        let center = (dx as f32 + 0.5) * scale_x - 0.5;
        let left = (center - support_x).floor().max(0.0) as usize;
        let right = (center + support_x).ceil().min((src_w - 1) as f32) as usize;
        let w_start = h_weights.len();
        let mut w_sum = 0.0_f32;
        for sx in left..=right {
            let w = lanczos3_weight((sx as f32 - center) / scale_x);
            h_weights.push(w);
            w_sum += w;
        }
        let inv_w = if w_sum.abs() > 1e-6 { 1.0 / w_sum } else { 1.0 };
        for w in &mut h_weights[w_start..] {
            *w *= inv_w;
        }
        h_taps.push((left, w_start, right - left + 1));
    }

    // Pass 1 (row-major): horizontal Lanczos3 filter (`src_w x src_h` -> `dst_w x src_h`)
    let mut tmp = vec![[0.0_f32; 4]; dst_w * src_h];
    for sy in 0..src_h {
        let src_row = &src_lin[sy * src_w..(sy + 1) * src_w];
        let dst_row = &mut tmp[sy * dst_w..(sy + 1) * dst_w];
        for (dx, &(left, w_start, w_len)) in h_taps.iter().enumerate() {
            let ws = &h_weights[w_start..w_start + w_len];
            let slice = &src_row[left..left + w_len];
            let mut acc = [0.0_f32; 4];
            for (p, &w) in slice.iter().zip(ws.iter()) {
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            dst_row[dx] = acc;
        }
    }

    // Pass 2 (row-major): vertical Lanczos3 filter (`dst_w x src_h` -> `dst_w x dst_h`) + unpremultiply -> sRGB
    let scale_y = (src_h as f32 / dst_h as f32).max(1.0);
    let support_y = 3.0 * scale_y;
    let mut pixels = Vec::with_capacity(dst_w * dst_h);
    let mut row_acc = vec![[0.0_f32; 4]; dst_w];
    let mut v_weights = Vec::with_capacity(16);

    for dy in 0..dst_h {
        let center = (dy as f32 + 0.5) * scale_y - 0.5;
        let top = (center - support_y).floor().max(0.0) as usize;
        let bottom = (center + support_y).ceil().min((src_h - 1) as f32) as usize;
        v_weights.clear();
        let mut w_sum = 0.0_f32;
        for sy in top..=bottom {
            let w = lanczos3_weight((sy as f32 - center) / scale_y);
            v_weights.push(w);
            w_sum += w;
        }
        let inv_w = if w_sum.abs() > 1e-6 { 1.0 / w_sum } else { 1.0 };
        row_acc.fill([0.0_f32; 4]);
        for (i, &raw_w) in v_weights.iter().enumerate() {
            let w = raw_w * inv_w;
            let src_row = &tmp[(top + i) * dst_w..(top + i + 1) * dst_w];
            for (acc, p) in row_acc.iter_mut().zip(src_row.iter()) {
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
        }
        for acc in &row_acc {
            let a = acc[3].clamp(0.0, 1.0);
            if a <= 1e-4 {
                pixels.push(Color32::TRANSPARENT);
            } else {
                let inv_a = 1.0 / a;
                let r = acc[0].clamp(0.0, a) * inv_a;
                let g = acc[1].clamp(0.0, a) * inv_a;
                let b = acc[2].clamp(0.0, a) * inv_a;
                pixels.push(Color32::from_rgba_unmultiplied(
                    linear_to_srgb_u8(r),
                    linear_to_srgb_u8(g),
                    linear_to_srgb_u8(b),
                    (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
                ));
            }
        }
    }

    ColorImage {
        size: [dst_w, dst_h],
        pixels,
    }
}

fn mip_dimensions_for_max_edge(w: usize, h: usize, max_edge: usize) -> (usize, usize) {
    if w >= h {
        let dw = max_edge.min(w).max(1);
        let dh = ((h as f32 * dw as f32) / w.max(1) as f32)
            .round()
            .max(1.0) as usize;
        (dw, dh)
    } else {
        let dh = max_edge.min(h).max(1);
        let dw = ((w as f32 * dh as f32) / h.max(1) as f32)
            .round()
            .max(1.0) as usize;
        (dw, dh)
    }
}

fn decode_icon_with_mips(bytes: &[u8], generate_mips: bool) -> Option<DecodedIconImages> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.into_rgba8();
    let w = rgba.width() as usize;
    let h = rgba.height() as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let raw = rgba.as_raw();
    let full = ColorImage::from_rgba_unmultiplied([w, h], raw);

    let max_dim = w.max(h);
    let min_dim = w.min(h).max(1);
    let aspect = max_dim as f32 / min_dim as f32;
    let allow_mips = generate_mips && aspect <= 4.0 && max_dim <= 420;

    let (mip56, mip34, mip22) = if allow_mips && max_dim > 34 {
        let src_lin = decode_rgba_to_premul_linear(raw, w * h);
        let m56 = if max_dim > 84 {
            let (dw, dh) = mip_dimensions_for_max_edge(w, h, 56);
            Some(downsample_linear_lanczos3(&src_lin, w, h, dw, dh))
        } else {
            None
        };
        let m34 = if max_dim > 46 {
            let (dw, dh) = mip_dimensions_for_max_edge(w, h, 34);
            Some(downsample_linear_lanczos3(&src_lin, w, h, dw, dh))
        } else {
            None
        };
        let m22 = {
            let (dw, dh) = mip_dimensions_for_max_edge(w, h, 22);
            Some(downsample_linear_lanczos3(&src_lin, w, h, dw, dh))
        };
        (m56, m34, m22)
    } else {
        (None, None, None)
    };

    Some(DecodedIconImages {
        full,
        mip56,
        mip34,
        mip22,
    })
}

#[cfg(test)]
fn decode_image_bytes(bytes: &[u8]) -> Option<ColorImage> {
    decode_icon_with_mips(bytes, false).map(|imgs| imgs.full)
}

fn cache_file_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}.img", icon_cache_key(url)))
}

fn cache_hd_file_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}_hd.img", icon_cache_key(url)))
}

fn cache_nohd_marker_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}.nohd", icon_cache_key(url)))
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

    #[test]
    fn lanczos3_linear_mip_pipeline_and_native_hd_url_derivation_work() {
        // 1. Verify native game-client HD URL derivation for PoE 1, PoE 2, gear, and composite skips
        let poe2_div = "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQ3VycmVuY3kvQ3VycmVuY3lNb2RWYWx1ZXMiLCJzY2FsZSI6MSwicmVhbG0iOiJwb2UyIn1d/2986e220b3/CurrencyModValues.png";
        let (hd_p2, grid_p2) = derive_native_hd_icon_url(poe2_div).expect("PoE 2 HD URL");
        assert_eq!(
            hd_p2,
            "https://cdn.poe2db.tw/image/Art/2DItems/Currency/CurrencyModValues.webp"
        );
        assert_eq!(grid_p2, None);

        let poe1_belt = "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQmVsdHMvSW5qZWN0b3JCZWx0IiwidyI6MiwiaCI6MSwic2NhbGUiOjF9XQ/abc/InjectorBelt.png";
        let (hd_p1, grid_p1) = derive_native_hd_icon_url(poe1_belt).expect("PoE 1 HD URL");
        assert_eq!(
            hd_p1,
            "https://cdn.poedb.tw/image/Art/2DItems/Belts/InjectorBelt.webp"
        );
        assert_eq!(grid_p1, Some((2, 1)));

        // Foulborn / mutated composite items stay on GGG CDN to preserve custom tinting
        let foulborn = "https://web.poecdn.com/gen/image/WzI1LDE0LHsiZiI6IjJESXRlbXMvQmVsdHMvSW5qZWN0b3JCZWx0IiwidyI6MiwiaCI6MSwic2NhbGUiOjEsIm11dGF0ZWQiOnRydWV9XQ/abc/InjectorBelt.png";
        assert!(derive_native_hd_icon_url(foulborn).is_none());

        // 2. High-res 108x108 PoE 2 orb: bright golden center disk on transparent background
        let mut rgba = image::RgbaImage::from_pixel(108, 108, image::Rgba([0, 0, 0, 0]));
        for y in 0..108u32 {
            for x in 0..108u32 {
                let dx = x as f32 - 53.5;
                let dy = y as f32 - 53.5;
                if dx * dx + dy * dy <= 40.0 * 40.0 {
                    rgba.put_pixel(x, y, image::Rgba([232, 186, 98, 255]));
                }
            }
        }
        let mut png = Vec::new();
        rgba.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        let decoded = decode_icon_with_mips(&png, true).expect("decode 108x108 with Lanczos3 mips");
        assert_eq!(decoded.full.size, [108, 108]);
        let m56 = decoded.mip56.expect("108x108 icon must generate 56px mip");
        let m34 = decoded.mip34.expect("108x108 icon must generate 34px mip");
        let m22 = decoded.mip22.expect("108x108 icon must generate 22px mip");
        assert_eq!(m56.size, [56, 56]);
        assert_eq!(m34.size, [34, 34]);
        assert_eq!(m22.size, [22, 22]);

        let center = m34[(17, 17)];
        assert!(
            (center.r() as i32 - 232).abs() <= 2
                && (center.g() as i32 - 186).abs() <= 2
                && (center.b() as i32 - 98).abs() <= 2
                && center.a() == 255,
            "Center pixel drifted under linear Lanczos3 downsample: {center:?}"
        );
        assert_eq!(m34[(0, 0)].a(), 0);
        let has_aa_edge = m34.pixels.iter().any(|p| p.a() > 10 && p.a() < 245);
        assert!(has_aa_edge, "Expected crisp anti-aliased edge ramp along orb boundary");
    }
}
