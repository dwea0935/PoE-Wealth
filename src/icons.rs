use eframe::egui::{self, Color32, ColorImage, CornerRadius, Rect, TextureHandle, TextureOptions, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Semaphore};

use crate::config::icons_cache_dir;

struct DecodedIcon {
    url: String,
    image: Option<ColorImage>,
}

/// Non-blocking, disk-cached Path of Exile item/currency icon loader.
///
/// - Caches raw icon bytes permanently in `~/.config/poe-wealth/icons/<fnv64>.img` so restarts
///   render every icon from local disk in <1ms with zero network traffic.
/// - Downloads missing icons concurrently from `web.poecdn.com` (completely separate from GGG's
///   rate-limited character/stash API) and uploads them to GPU textures on demand.
pub struct IconCache {
    textures: HashMap<String, Option<TextureHandle>>,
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
                    .user_agent("poe-wealth-local/0.1.0")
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
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(decoded) = self.res_rx.try_recv() {
            self.in_flight.remove(&decoded.url);
            let handle = decoded.image.map(|img| {
                ctx.load_texture(
                    format!("icon:{}", icon_cache_key(&decoded.url)),
                    img,
                    TextureOptions::LINEAR,
                )
            });
            self.textures.insert(decoded.url, handle);
        }
    }

    /// Returns a GPU texture handle for `url` if ready, or schedules an async disk/CDN load.
    pub fn get_or_request(&mut self, url: &str) -> Option<&TextureHandle> {
        let trimmed = url.trim();
        if trimmed.is_empty() || (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        {
            return None;
        }
        if let Some(entry) = self.textures.get(trimmed) {
            return entry.as_ref();
        }
        if self.in_flight.insert(trimmed.to_string()) {
            let _ = self.req_tx.send(trimmed.to_string());
        }
        None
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
            // Subtle translucent placeholder only while the icon is still downloading
            painter.rect_filled(
                rect.shrink(3.0),
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(148, 160, 180, 18),
            );
        }
    }
}

async fn load_or_fetch_icon(http: &reqwest::Client, dir: &Path, url: &str) -> Option<ColorImage> {
    let path = cache_file_path(dir, url);
    if let Ok(bytes) = tokio::fs::read(&path).await {
        if let Some(img) = decode_image_bytes(&bytes) {
            return Some(img);
        }
    }

    let resp = http.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let img = decode_image_bytes(&bytes)?;

    // Persist atomically so future launches decode straight from disk with zero CDN calls.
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

        // Minimal valid 1x1 RGBA PNG
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([212, 169, 91, 255]));
        img.write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
        let decoded = decode_image_bytes(&png_bytes).expect("decode png");
        assert_eq!(decoded.size, [2, 2]);
    }
}
