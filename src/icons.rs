use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Rect, TextureFilter, TextureHandle, TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};

use crate::config::icons_cache_dir;

struct DecodedIconImages {
    full: ColorImage,
    mip64: Option<ColorImage>,
    mip36: Option<ColorImage>,
}

struct DecodedIcon {
    url: String,
    images: Option<DecodedIconImages>,
}

struct CachedIconTextures {
    full: TextureHandle,
    mip64: Option<TextureHandle>,
    mip36: Option<TextureHandle>,
}

/// Non-blocking, disk-cached Path of Exile item/currency/UI icon loader.
///
/// - Caches raw bytes permanently in `~/.config/poe-wealth/icons/<fnv64>.img` so restarts
///   render every icon from local disk in <1ms with zero network traffic.
/// - Downloads missing icons concurrently from `web.poecdn.com` / `cdn.poedb.tw` and uploads
///   them with hardware trilinear mipmaps plus linear-light premultiplied Mitchell-Netravali
///   CPU mip tiers (`64px` and `36px`) so high-res PoE 1 & PoE 2 icons render smoothly at
///   small sizes on both Linux (OpenGL) and Windows (DirectX 12 / wgpu).
pub struct IconCache {
    textures: HashMap<String, CachedIconTextures>,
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
            if let Some(imgs) = decoded.images {
                self.failed_until.remove(&decoded.url);
                let key = icon_cache_key(&decoded.url);
                // Sprite sheets (`socket.png`) must skip mipmaps to prevent bleeding across cells.
                let tex_opts = if decoded.url == POE_SOCKET_SPRITE_URL {
                    TextureOptions::LINEAR
                } else {
                    TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))
                };
                let full = ctx.load_texture(format!("icon:{key}"), imgs.full, tex_opts);
                let mip64 = imgs
                    .mip64
                    .map(|m| ctx.load_texture(format!("icon:{key}:m64"), m, tex_opts));
                let mip36 = imgs
                    .mip36
                    .map(|m| ctx.load_texture(format!("icon:{key}:m36"), m, tex_opts));
                self.textures.insert(
                    decoded.url,
                    CachedIconTextures { full, mip64, mip36 },
                );
            } else {
                self.failed_until
                    .insert(decoded.url, now + Duration::from_secs(15));
            }
        }
    }

    fn get_or_request_entry(&mut self, url: &str) -> Option<&CachedIconTextures> {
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

    /// Returns a GPU texture handle for `url` if ready, or schedules an async disk/CDN load.
    pub fn get_or_request(&mut self, url: &str) -> Option<&TextureHandle> {
        self.get_or_request_entry(url).map(|e| &e.full)
    }

    #[cfg(test)]
    pub fn insert_test_texture(&mut self, ctx: &egui::Context, url: &str, w: usize, h: usize) {
        let img = ColorImage::new([w, h], Color32::from_rgb(90, 120, 160));
        let tex_opts = TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
        let full = ctx.load_texture(format!("test:{url}"), img, tex_opts);
        self.textures.insert(
            url.to_string(),
            CachedIconTextures {
                full,
                mip64: None,
                mip36: None,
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
    /// picking the closest pre-filtered Mitchell-Netravali mip tier for smooth anti-aliasing.
    pub fn paint_icon_in_rect(&mut self, painter: &egui::Painter, rect: Rect, url: &str) {
        if let Some(entry) = self.get_or_request_entry(url) {
            let tex_sz = entry.full.size_vec2();
            if tex_sz.x > 0.0 && tex_sz.y > 0.0 {
                let scale = (rect.width() / tex_sz.x).min(rect.height() / tex_sz.y);
                let draw_sz = tex_sz * scale;
                let ppp = painter.ctx().pixels_per_point().max(1.0);
                let phys_max = draw_sz.x.max(draw_sz.y) * ppp;
                let tex = if phys_max <= 38.0 {
                    entry
                        .mip36
                        .as_ref()
                        .or(entry.mip64.as_ref())
                        .unwrap_or(&entry.full)
                } else if phys_max <= 68.0 {
                    entry.mip64.as_ref().unwrap_or(&entry.full)
                } else {
                    &entry.full
                };
                let raw_rect = Rect::from_center_size(rect.center(), draw_sz);
                // Snap min/max to physical pixel grid for crisp, consistent subpixel alignment
                let snap = |v: f32| (v * ppp).round() / ppp;
                let draw_rect = Rect::from_min_max(
                    egui::pos2(snap(raw_rect.min.x), snap(raw_rect.min.y)),
                    egui::pos2(snap(raw_rect.max.x), snap(raw_rect.max.y)),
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

async fn load_or_fetch_icon(
    http: &reqwest::Client,
    dir: &Path,
    url: &str,
) -> Option<DecodedIconImages> {
    let is_atlas = url == POE_SOCKET_SPRITE_URL;
    let path = cache_file_path(dir, url);
    if let Ok(bytes) = tokio::fs::read(&path).await {
        if let Ok(Some(imgs)) =
            tokio::task::spawn_blocking(move || decode_icon_with_mips(&bytes, !is_atlas)).await
        {
            return Some(imgs);
        }
    }

    let resp = http.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let decode_bytes = bytes.clone();
    let imgs = tokio::task::spawn_blocking(move || decode_icon_with_mips(&decode_bytes, !is_atlas))
        .await
        .ok()??;

    let tmp = path.with_extension("tmp");
    if tokio::fs::write(&tmp, &bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, &path).await;
    }
    Some(imgs)
}

#[inline]
fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = v as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Mitchell-Netravali cubic reconstruction filter (`B = 1/3`, `C = 1/3`): eliminates moire and
/// jagged aliasing while preserving fine orb/item highlights without Lanczos ringing halos.
#[inline]
fn mitchell_weight(x: f32) -> f32 {
    let ax = x.abs();
    if ax < 1.0 {
        ((7.0 * ax - 12.0) * ax * ax + (16.0 / 3.0)) / 6.0
    } else if ax < 2.0 {
        ((((-7.0 / 3.0) * ax + 12.0) * ax - 20.0) * ax + (32.0 / 3.0)) / 6.0
    } else {
        0.0
    }
}

/// Separable 2-pass linear-light premultiplied-alpha Mitchell-Netravali downsampler.
/// Filtering in premultiplied linear light prevents dark fringes around glowing transparent edges
/// and preserves highlight luminance across high downscale ratios (e.g. `128x128` -> `36x36`).
fn downsample_rgba_mitchell_linear(
    src_rgba: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> ColorImage {
    let mut srgb_lut = [0.0_f32; 256];
    for (i, slot) in srgb_lut.iter_mut().enumerate() {
        *slot = srgb_u8_to_linear(i as u8);
    }

    // Pass 0: decode sRGB u8 -> linear premultiplied RGBA f32
    let mut src_lin = vec![[0.0_f32; 4]; src_w * src_h];
    for (px, dst) in src_rgba.as_chunks::<4>().0.iter().zip(src_lin.iter_mut()) {
        let a = px[3] as f32 / 255.0;
        *dst = [
            srgb_lut[px[0] as usize] * a,
            srgb_lut[px[1] as usize] * a,
            srgb_lut[px[2] as usize] * a,
            a,
        ];
    }

    // Pass 1: horizontal Mitchell filter (`src_w x src_h` -> `dst_w x src_h`)
    let scale_x = (src_w as f32 / dst_w as f32).max(1.0);
    let support_x = 2.0 * scale_x;
    let mut tmp = vec![[0.0_f32; 4]; dst_w * src_h];
    for dx in 0..dst_w {
        let center = (dx as f32 + 0.5) * scale_x - 0.5;
        let left = (center - support_x).floor().max(0.0) as usize;
        let right = (center + support_x).ceil().min((src_w - 1) as f32) as usize;
        let mut weights = Vec::with_capacity(right - left + 1);
        let mut w_sum = 0.0_f32;
        for sx in left..=right {
            let w = mitchell_weight((sx as f32 - center) / scale_x);
            weights.push(w);
            w_sum += w;
        }
        let inv_w = if w_sum.abs() > 1e-6 { 1.0 / w_sum } else { 1.0 };
        for sy in 0..src_h {
            let row_off = sy * src_w;
            let mut acc = [0.0_f32; 4];
            for (i, &w) in weights.iter().enumerate() {
                let p = src_lin[row_off + left + i];
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            tmp[sy * dst_w + dx] = [
                acc[0] * inv_w,
                acc[1] * inv_w,
                acc[2] * inv_w,
                acc[3] * inv_w,
            ];
        }
    }

    // Pass 2: vertical Mitchell filter (`dst_w x src_h` -> `dst_w x dst_h`) + unpremultiply -> sRGB
    let scale_y = (src_h as f32 / dst_h as f32).max(1.0);
    let support_y = 2.0 * scale_y;
    let mut out_bytes = vec![0u8; dst_w * dst_h * 4];
    for dy in 0..dst_h {
        let center = (dy as f32 + 0.5) * scale_y - 0.5;
        let top = (center - support_y).floor().max(0.0) as usize;
        let bottom = (center + support_y).ceil().min((src_h - 1) as f32) as usize;
        let mut weights = Vec::with_capacity(bottom - top + 1);
        let mut w_sum = 0.0_f32;
        for sy in top..=bottom {
            let w = mitchell_weight((sy as f32 - center) / scale_y);
            weights.push(w);
            w_sum += w;
        }
        let inv_w = if w_sum.abs() > 1e-6 { 1.0 / w_sum } else { 1.0 };
        for dx in 0..dst_w {
            let mut acc = [0.0_f32; 4];
            for (i, &w) in weights.iter().enumerate() {
                let p = tmp[(top + i) * dst_w + dx];
                acc[0] += p[0] * w;
                acc[1] += p[1] * w;
                acc[2] += p[2] * w;
                acc[3] += p[3] * w;
            }
            let a = (acc[3] * inv_w).clamp(0.0, 1.0);
            let out_idx = (dy * dst_w + dx) * 4;
            if a <= 1e-4 {
                out_bytes[out_idx..out_idx + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else {
                let r = (acc[0] * inv_w).clamp(0.0, a) / a;
                let g = (acc[1] * inv_w).clamp(0.0, a) / a;
                let b = (acc[2] * inv_w).clamp(0.0, a) / a;
                out_bytes[out_idx] = linear_to_srgb_u8(r);
                out_bytes[out_idx + 1] = linear_to_srgb_u8(g);
                out_bytes[out_idx + 2] = linear_to_srgb_u8(b);
                out_bytes[out_idx + 3] = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }

    ColorImage::from_rgba_unmultiplied([dst_w, dst_h], &out_bytes)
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
    let rgba = dyn_img.to_rgba8();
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

    let mip64 = if allow_mips && max_dim > 72 {
        let (dw, dh) = mip_dimensions_for_max_edge(w, h, 64);
        Some(downsample_rgba_mitchell_linear(raw, w, h, dw, dh))
    } else {
        None
    };
    let mip36 = if allow_mips && max_dim > 40 {
        let (dw, dh) = mip_dimensions_for_max_edge(w, h, 36);
        Some(downsample_rgba_mitchell_linear(raw, w, h, dw, dh))
    } else {
        None
    };

    Some(DecodedIconImages { full, mip64, mip36 })
}

#[cfg(test)]
fn decode_image_bytes(bytes: &[u8]) -> Option<ColorImage> {
    decode_icon_with_mips(bytes, false).map(|imgs| imgs.full)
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

    #[test]
    fn mitchell_linear_mip_pipeline_generates_smooth_fringe_free_tiers() {
        // High-res 94x94 PoE 2 orb: bright golden center disk on transparent background
        let mut rgba = image::RgbaImage::from_pixel(94, 94, image::Rgba([0, 0, 0, 0]));
        for y in 0..94u32 {
            for x in 0..94u32 {
                let dx = x as f32 - 46.5;
                let dy = y as f32 - 46.5;
                if dx * dx + dy * dy <= 34.0 * 34.0 {
                    rgba.put_pixel(x, y, image::Rgba([232, 186, 98, 255]));
                }
            }
        }
        let mut png = Vec::new();
        rgba.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        let decoded = decode_icon_with_mips(&png, true).expect("decode 94x94 with mips");
        assert_eq!(decoded.full.size, [94, 94]);
        let m64 = decoded.mip64.expect("94x94 icon must generate 64px mip");
        let m36 = decoded.mip36.expect("94x94 icon must generate 36px mip");
        assert_eq!(m64.size, [64, 64]);
        assert_eq!(m36.size, [36, 36]);

        // Center pixel of 36x36 mip must remain exact golden color (no gamma darkening)
        let center = m36[(18, 18)];
        assert!(
            (center.r() as i32 - 232).abs() <= 2
                && (center.g() as i32 - 186).abs() <= 2
                && (center.b() as i32 - 98).abs() <= 2
                && center.a() == 255,
            "Center pixel drifted under linear Mitchell downsample: {center:?}"
        );
        // Corner pixel must remain fully transparent
        assert_eq!(m36[(0, 0)].a(), 0);
        // Edge must have smooth semi-transparent anti-aliased pixels (0 < alpha < 255)
        let has_aa_edge = m36.pixels.iter().any(|p| p.a() > 10 && p.a() < 245);
        assert!(has_aa_edge, "Expected smooth anti-aliased alpha ramp along orb edge");
    }
}
