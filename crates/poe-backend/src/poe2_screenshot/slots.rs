use image::RgbaImage;

/// Computes the inner stash crop box `(x0, y0, side, side)` when the image needs cropping,
/// returning `None` when the image is already a tight square stash canvas.
fn detect_poe2_stash_crop_rect(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return None;
    }
    let aspect = w as f32 / h as f32;
    if aspect >= 1.35 {
        // Verified across 16:9, 16:10, and 21:9 PoE 2 viewports: the stash canvas is a
        // 1:1 square anchored at left = 0.014*H, top = 0.114*H, side = 0.5865*H.
        let x0 = ((0.014 * h as f32).round() as u32).min(w.saturating_sub(1));
        let y0 = ((0.114 * h as f32).round() as u32).min(h.saturating_sub(1));
        let side = ((0.5865 * h as f32).round() as u32)
            .min(w.saturating_sub(x0))
            .min(h.saturating_sub(y0))
            .max(1);
        return Some((x0, y0, side, side));
    }

    // Detect crisp silver-gray inner stash frame borders inside Stash-window cutouts
    // (e.g. snips that include the top "STASH" header bar and/or right-hand tab list sidebar).
    if w >= 240 && h >= 240 {
        let wu = w as usize;
        let hu = h as usize;
        let raw = img.as_raw();
        let mut lum = Vec::with_capacity(wu * hu);
        for px in raw.as_chunks::<4>().0 {
            lum.push(0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32);
        }

        let ya = ((hu as f32 * 0.22).round() as usize).min(hu.saturating_sub(2));
        let yb = ((hu as f32 * 0.96).round() as usize).clamp(ya + 1, hu);
        let y_span = (yb - ya) as f32;

        // Row-major vertical edge accumulation (cache-friendly across wide cutouts)
        let mut v_hits = vec![0u32; wu];
        let x_end = wu.saturating_sub(2);
        for y in ya..yb {
            let row = &lum[y * wu..(y + 1) * wu];
            for x in 2..x_end {
                let adj_min = row[x - 2].min(row[x + 2]);
                if adj_min < 42.0 && (row[x] - adj_min) > 22.0 {
                    v_hits[x] += 1;
                }
            }
        }
        let inv_y_span = 1.0 / y_span;
        let v_scores: Vec<f32> = v_hits.iter().map(|&c| c as f32 * inv_y_span).collect();

        let lx_hi = ((wu as f32 * 0.15).round() as usize).clamp(4, wu.saturating_sub(2));
        let (mut left_x, mut left_s) = (2usize, -1.0_f32);
        for (x, &sc) in v_scores.iter().enumerate().take(lx_hi).skip(2) {
            if sc > left_s {
                left_s = sc;
                left_x = x;
            }
        }

        let rx_lo = ((wu as f32 * 0.55).round() as usize).clamp(lx_hi, wu.saturating_sub(2));
        let (mut right_x, mut right_s) = (rx_lo, -1.0_f32);
        for (x, &sc) in v_scores.iter().enumerate().take(wu - 2).skip(rx_lo) {
            if sc > right_s {
                right_s = sc;
                right_x = x;
            }
        }

        let side = right_x.saturating_sub(left_x);
        let min_side = (wu.min(hu) as f32 * 0.55).round() as usize;
        if left_s >= 0.45 && right_s >= 0.45 && side >= min_side && side <= hu {
            let est_y0 = hu.saturating_sub(side);
            let is_tight_crop = est_y0 <= (hu as f32 * 0.04).round() as usize
                && left_x <= (wu as f32 * 0.03).round() as usize
                && right_x >= (wu as f32 * 0.97).round() as usize;
            if !is_tight_crop && right_x > left_x + 24 {
                let y_lo = est_y0.saturating_sub((hu as f32 * 0.06).round() as usize).max(2);
                let y_hi = (est_y0 + (hu as f32 * 0.06).round() as usize).min(hu - 3);
                let xa = left_x + 10;
                let xb = right_x - 10;
                let x_span = (xb - xa) as f32;
                let (mut best_y, mut best_ys) = (est_y0, -1.0_f32);
                for y in y_lo..=y_hi {
                    let row_m2 = &lum[(y - 2) * wu..(y - 1) * wu];
                    let row_0 = &lum[y * wu..(y + 1) * wu];
                    let row_p2 = &lum[(y + 2) * wu..(y + 3) * wu];
                    let mut hits = 0u32;
                    for x in xa..xb {
                        let adj_min = row_m2[x].min(row_p2[x]);
                        if (row_0[x] - adj_min) > 22.0 {
                            hits += 1;
                        }
                    }
                    let sc = hits as f32 / x_span;
                    if sc > best_ys {
                        best_ys = sc;
                        best_y = y;
                    }
                }
                if best_ys >= 0.45 {
                    let side_u32 = (side as u32)
                        .min(w.saturating_sub(left_x as u32))
                        .min(h.saturating_sub(best_y as u32))
                        .max(1);
                    return Some((left_x as u32, best_y as u32, side_u32, side_u32));
                }
            }
        }
    }

    None
}

/// Crops the square PoE 2 stash canvas out of full-screen / ultrawide captures OR Stash-window
/// cutouts (including the top "STASH" banner and right tab list), while preserving tight inner-grid crops.
#[cfg(test)]
pub fn crop_poe2_stash_canvas(img: &RgbaImage) -> RgbaImage {
    if let Some((x0, y0, cw, ch)) = detect_poe2_stash_crop_rect(img) {
        image::imageops::crop_imm(img, x0, y0, cw, ch).to_image()
    } else {
        img.clone()
    }
}

pub(super) fn crop_poe2_stash_canvas_owned(img: RgbaImage) -> RgbaImage {
    if let Some((x0, y0, cw, ch)) = detect_poe2_stash_crop_rect(&img) {
        image::imageops::crop_imm(&img, x0, y0, cw, ch).to_image()
    } else {
        img
    }
}


/// 2D summed-area table supporting O(1) axis-aligned rectangle sums with clamped bounds.
struct IntegralImage<T> {
    w: usize,
    h: usize,
    stride: usize,
    data: Vec<T>,
}

impl IntegralImage<u32> {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            stride: w + 1,
            data: vec![0u32; (h + 1) * (w + 1)],
        }
    }

    #[inline]
    fn rect_sum(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
        let xa = x0.min(self.w);
        let xb = x1.min(self.w);
        let ya = y0.min(self.h);
        let yb = y1.min(self.h);
        if xb <= xa || yb <= ya {
            return 0.0;
        }
        (self.data[yb * self.stride + xb] + self.data[ya * self.stride + xa]
            - self.data[ya * self.stride + xb]
            - self.data[yb * self.stride + xa]) as f32
    }
}

impl IntegralImage<f32> {
    fn from_rgba(img: &RgbaImage, mut pixel_val: impl FnMut([u8; 4]) -> f32) -> Self {
        let w = img.width() as usize;
        let h = img.height() as usize;
        let stride = w + 1;
        let mut data = vec![0.0_f32; (h + 1) * stride];
        let raw = img.as_raw();
        for y in 0..h {
            let mut row_acc = 0.0_f32;
            let prev = y * stride;
            let cur = (y + 1) * stride;
            let px_row = &raw[y * w * 4..(y + 1) * w * 4];
            for (x, &p) in px_row.as_chunks::<4>().0.iter().enumerate() {
                row_acc += pixel_val(p);
                data[cur + x + 1] = data[prev + x + 1] + row_acc;
            }
        }
        Self { w, h, stride, data }
    }

    #[inline]
    fn rect_sum_signed(&self, x0: isize, y0: isize, x1: isize, y1: isize) -> f32 {
        let xa = x0.clamp(0, self.w as isize) as usize;
        let xb = x1.clamp(0, self.w as isize) as usize;
        let ya = y0.clamp(0, self.h as isize) as usize;
        let yb = y1.clamp(0, self.h as isize) as usize;
        if xb <= xa || yb <= ya {
            return 0.0;
        }
        self.data[yb * self.stride + xb]
            - self.data[ya * self.stride + xb]
            - self.data[yb * self.stride + xa]
            + self.data[ya * self.stride + xa]
    }
}

struct NavySlotMetrics {
    inner: f32,
    ring: f32,
    tlw: f32,
    score: f32,
}

/// Detects occupied 1x1 PoE 2 specialty stash slots using integer 2D integral images over deep-navy
/// occupied-slot interiors (`r < 36, g < 44, b in 24..=96, b - r >= 12, b - g >= 8`),
/// top-left white Fontin stack ink, and dark/bronze border ring suppression + NMS.
/// Avoids merging adjacent touching slots (e.g. 3-column Runes grids) and returns 0 boxes on empty tabs.
fn detect_specialty_navy_slots(canvas: &RgbaImage, tab_kind: &str) -> Vec<(u32, u32, u32, u32)> {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    let s = ((w as f32 * 0.0858).round() as usize).max(16);
    if w <= s + 6 || h <= s + 6 {
        return Vec::new();
    }

    let mut ii_navy = IntegralImage::<u32>::new(w, h);
    let mut ii_white = IntegralImage::<u32>::new(w, h);
    let mut ii_bright = IntegralImage::<u32>::new(w, h);
    let stride = ii_navy.stride;
    let raw = canvas.as_raw();

    for y in 0..h {
        let mut r_navy = 0u32;
        let mut r_white = 0u32;
        let mut r_bright = 0u32;
        let prev_row = y * stride;
        let cur_row = (y + 1) * stride;
        let px_row = &raw[y * w * 4..(y + 1) * w * 4];
        for (x, p) in px_row.as_chunks::<4>().0.iter().enumerate() {
            let (r, g, b) = (p[0], p[1], p[2]);
            let vmax = r.max(g).max(b);
            let vmin = r.min(g).min(b);
            if r < 36
                && g < 44
                && (24..=96).contains(&b)
                && (b as i32 - r as i32) >= 12
                && (b as i32 - g as i32) >= 8
            {
                r_navy += 1;
            }
            if vmax >= 175 && u32::from(vmax - vmin) * 100 <= u32::from(vmax) * 34 {
                r_white += 1;
            }
            if vmax > 110 {
                r_bright += 1;
            }
            ii_navy.data[cur_row + x + 1] = ii_navy.data[prev_row + x + 1] + r_navy;
            ii_white.data[cur_row + x + 1] = ii_white.data[prev_row + x + 1] + r_white;
            ii_bright.data[cur_row + x + 1] = ii_bright.data[prev_row + x + 1] + r_bright;
        }
    }

    let pad = ((s as f32 * 0.06).round() as usize).max(2);
    let top_cut_frac = match tab_kind.trim() {
        "Socketables" | "Augment" | "Breach" | "Fragment" => 0.115_f32,
        _ => 0.015_f32,
    };
    let top_cut = ((h as f32 * top_cut_frac).round() as usize).max(2);
    let bot_cut = h.saturating_sub(s + 2);
    let right_cut = w.saturating_sub(s + 2);
    if bot_cut <= top_cut || right_cut <= 2 {
        return Vec::new();
    }

    let area = ((s - 2) * (s - 2)) as f32;
    let tl_h = ((s as f32 * 0.38).round() as usize).max(6);
    let tl_w = ((s as f32 * 0.68).round() as usize).max(8);
    let step = (s / 24).max(2);

    let score_navy_slot = |x: usize, y: usize| -> NavySlotMetrics {
        let inner = ii_navy.rect_sum(x + 1, y + 1, x + s - 1, y + s - 1);
        let outer = ii_navy.rect_sum(
            x.saturating_sub(pad),
            y.saturating_sub(pad),
            x + s + pad,
            y + s + pad,
        );
        let ring = (outer - ii_navy.rect_sum(x, y, x + s, y + s)).max(0.0);
        let tlw = ii_white.rect_sum(x + 1, y + 1, x + tl_w, y + tl_h);
        NavySlotMetrics {
            inner,
            ring,
            tlw,
            score: inner - 3.2 * ring + tlw.min(25.0) * 8.0,
        }
    };

    // Pass 1: Coarse grid sweep across the stash canvas
    let mut cands: Vec<(f32, usize, usize)> = Vec::new();
    let mut y = top_cut;
    while y < bot_cut {
        let mut x = 2usize;
        while x < right_cut {
            let inner = ii_navy.rect_sum(x + 1, y + 1, x + s - 1, y + s - 1);
            let navy_frac = inner / area;
            if navy_frac >= 0.14 {
                let m = score_navy_slot(x, y);
                if m.ring <= m.inner * 0.30 {
                    let br_frac = ii_bright.rect_sum(x + 1, y + 1, x + s - 1, y + s - 1) / area;
                    if (m.tlw >= 4.0 && br_frac >= 0.03) || (navy_frac >= 0.28 && br_frac >= 0.15) {
                        cands.push((m.score, x, y));
                    }
                }
            }
            x += step;
        }
        y += step;
    }

    cands.sort_by(|a, b| b.0.total_cmp(&a.0));

    let min_dist = (s as f32 * 0.85).round() as isize;
    let refine_rad = step as isize;
    let overlaps = |picked: &[(u32, u32, u32, u32)], cx: usize, cy: usize| -> bool {
        picked.iter().any(|&(px, py, _, _)| {
            (cx as isize - px as isize).abs() < min_dist
                && (cy as isize - py as isize).abs() < min_dist
        })
    };

    let mut picked: Vec<(u32, u32, u32, u32)> = Vec::new();
    for (sc, cx, cy) in cands {
        if overlaps(&picked, cx, cy) {
            continue;
        }

        // Pass 2: Local 1px refinement around the coarse NMS peak
        let mut best_sc = sc;
        let mut bx = cx;
        let mut by = cy;
        for dy in -refine_rad..=refine_rad {
            let ny = cy as isize + dy;
            if ny < top_cut as isize || ny as usize + s + 2 >= h {
                continue;
            }
            let ny = ny as usize;
            for dx in -refine_rad..=refine_rad {
                let nx = cx as isize + dx;
                if nx < 2 || nx as usize + s + 2 >= w {
                    continue;
                }
                let nx = nx as usize;
                let s2 = score_navy_slot(nx, ny).score;
                if s2 > best_sc {
                    best_sc = s2;
                    bx = nx;
                    by = ny;
                }
            }
        }

        // Pass 3: Final NMS & occupancy verification at the refined coordinate
        let m = score_navy_slot(bx, by);
        let br_v = ii_bright.rect_sum(bx + 1, by + 1, bx + s - 1, by + s - 1);
        let passes_occ =
            (m.inner / area >= 0.14 && m.tlw >= 4.0) || (m.inner / area >= 0.28 && br_v / area >= 0.15);
        if m.ring <= m.inner * 0.30 && passes_occ && !overlaps(&picked, bx, by) {
            picked.push((bx as u32, by as u32, (bx + s) as u32, (by + s) as u32));
        }
    }

    // Sort cleanly top-to-bottom, left-to-right (row-major)
    let row_bin = (s as f32 * 0.65).max(8.0);
    picked.sort_by(|a, b| {
        let ra = ((a.1 + a.3) as f32 * 0.5 / row_bin).round() as i32;
        let rb = ((b.1 + b.3) as f32 * 0.5 / row_bin).round() as i32;
        ra.cmp(&rb).then_with(|| a.0.cmp(&b.0))
    });
    picked
}

/// Detects occupied item bounding boxes `(x0, y0, x1, y1)` inside the cropped stash canvas.
pub(super) fn detect_occupied_slot_boxes(canvas: &RgbaImage, tab_kind: &str) -> Vec<(u32, u32, u32, u32)> {
    let w = canvas.width();
    let h = canvas.height();
    if w < 32 || h < 32 {
        return Vec::new();
    }

    // 1. Uniform grid tabs (`Normal 12x12` or `Quad 24x24`)
    if matches!(tab_kind, "Normal 12x12" | "Quad 24x24") {
        let n: u32 = if tab_kind == "Quad 24x24" { 24 } else { 12 };
        let cell_w = w as f32 / n as f32;
        let cell_h = h as f32 / n as f32;
        let mut boxes = Vec::new();
        for row in 0..n {
            for col in 0..n {
                let x0 = (col as f32 * cell_w).round() as u32;
                let y0 = (row as f32 * cell_h).round() as u32;
                let x1 = (((col + 1) as f32 * cell_w).round() as u32).min(w);
                let y1 = (((row + 1) as f32 * cell_h).round() as u32).min(h);
                if x1 <= x0 + 4 || y1 <= y0 + 4 {
                    continue;
                }
                let pad_x = ((x1 - x0) / 8).max(1);
                let pad_y = ((y1 - y0) / 8).max(1);
                let mut active = 0u32;
                let mut total = 0u32;
                for y in (y0 + pad_y)..(y1 - pad_y) {
                    for x in (x0 + pad_x)..(x1 - pad_x) {
                        let p = canvas.get_pixel(x, y);
                        let vmax = p[0].max(p[1]).max(p[2]);
                        let vmin = p[0].min(p[1]).min(p[2]);
                        let sat = if vmax > 0 {
                            (vmax - vmin) as f32 / vmax as f32
                        } else {
                            0.0
                        };
                        if (vmax > 88 && sat > 0.20) || vmax > 165 {
                            active += 1;
                        }
                        total += 1;
                    }
                }
                if total > 0 && (active as f32 / total as f32) >= 0.08 {
                    boxes.push((x0, y0, x1, y1));
                }
            }
        }
        return boxes;
    }

    // 2. High-res PoE 2 specialty tabs: exact 2D integral-image deep-navy slot detection
    if w >= 180 && h >= 180 {
        return detect_specialty_navy_slots(canvas, tab_kind);
    }

    // 3. Low-resolution fallback (< 180px): morphological connected-component detection
    let s = w.min(h) as f32;
    let top_cut_frac = match tab_kind {
        "Socketables" | "Breach" | "Fragment" => 0.105_f32,
        _ => 0.032_f32,
    };
    let bot_cut_frac = match tab_kind {
        "Essence" | "Socketables" => 0.885_f32,
        _ => 0.980_f32,
    };
    let min_x_cut = (w as f32 * 0.022).round() as u32;
    let max_x_cut = (w as f32 * 0.978).round() as u32;
    let min_y_cut = (h as f32 * top_cut_frac).round() as u32;
    let max_y_cut = (h as f32 * bot_cut_frac).round() as u32;

    let wu = w as usize;
    let hu = h as usize;
    let mut raw_mask = vec![false; wu * hu];
    for y in min_y_cut..max_y_cut.min(h) {
        for x in min_x_cut..max_x_cut.min(w) {
            let p = canvas.get_pixel(x, y);
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            let sat = if vmax > 0 {
                (vmax - vmin) as f32 / vmax as f32
            } else {
                0.0
            };
            if (vmax > 102 && sat > 0.22) || vmax > 175 {
                raw_mask[y as usize * wu + x as usize] = true;
            }
        }
    }

    // Separable dilation so stack-count digits and item artwork merge into a single slot blob
    let rad = (s * 0.0085).round().clamp(2.0, 6.0) as isize;
    let mut tmp_mask = vec![false; wu * hu];
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if !raw_mask[row + x] {
                continue;
            }
            let x_lo = (x as isize - rad).max(0) as usize;
            let x_hi = (x as isize + rad).min((wu - 1) as isize) as usize;
            for nx in x_lo..=x_hi {
                tmp_mask[row + nx] = true;
            }
        }
    }
    let mut dil_mask = vec![false; wu * hu];
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            if !tmp_mask[row + x] {
                continue;
            }
            let y_lo = (y as isize - rad).max(0) as usize;
            let y_hi = (y as isize + rad).min((hu - 1) as isize) as usize;
            for ny in y_lo..=y_hi {
                dil_mask[ny * wu + x] = true;
            }
        }
    }

    let mut visited = vec![false; wu * hu];
    let mut raw_blobs: Vec<(u32, u32, u32, u32, usize)> = Vec::new();
    let min_side = (s * 0.022).round().max(5.0) as u32;
    let max_side = (s * 0.165).round().max(24.0) as u32;
    let min_area = ((s * 0.018).powi(2)).round().max(20.0) as usize;

    let mut stack = Vec::with_capacity(256);
    for y in 0..hu {
        for x in 0..wu {
            let start = y * wu + x;
            if !dil_mask[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            stack.push((x, y));
            let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
            let mut area = 0usize;
            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                if cx < x0 {
                    x0 = cx;
                }
                if cx > x1 {
                    x1 = cx;
                }
                if cy < y0 {
                    y0 = cy;
                }
                if cy > y1 {
                    y1 = cy;
                }
                if cx > 0 {
                    let ni = cy * wu + (cx - 1);
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx - 1, cy));
                    }
                }
                if cx + 1 < wu {
                    let ni = cy * wu + (cx + 1);
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx + 1, cy));
                    }
                }
                if cy > 0 {
                    let ni = (cy - 1) * wu + cx;
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy - 1));
                    }
                }
                if cy + 1 < hu {
                    let ni = (cy + 1) * wu + cx;
                    if dil_mask[ni] && !visited[ni] {
                        visited[ni] = true;
                        stack.push((cx, cy + 1));
                    }
                }
            }
            let bw = (x1 - x0 + 1) as u32;
            let bh = (y1 - y0 + 1) as u32;
            if area >= min_area && bw >= min_side && bh >= min_side && bw <= max_side && bh <= max_side
            {
                raw_blobs.push((x0 as u32, y0 as u32, (x1 + 1) as u32, (y1 + 1) as u32, area));
            }
        }
    }

    // Snap each blob onto a standard PoE 2 specialty slot box (~1/11.5 of canvas) and deduplicate
    let std_slot = (s / 11.5).round().max(16.0);
    let mut snapped: Vec<(u32, u32, u32, u32)> = Vec::new();
    raw_blobs.sort_by_key(|a| std::cmp::Reverse(a.4));
    for (bx0, by0, bx1, by1, _) in raw_blobs {
        let cx = (bx0 + bx1) as f32 * 0.5;
        let cy = (by0 + by1) as f32 * 0.5;
        let half_w = ((bx1 - bx0) as f32 * 0.55).max(std_slot * 0.5);
        let half_h = ((by1 - by0) as f32 * 0.55).max(std_slot * 0.5);
        let sx0 = (cx - half_w).round().max(0.0) as u32;
        let sy0 = (cy - half_h).round().max(0.0) as u32;
        let sx1 = (cx + half_w).round().min(w as f32) as u32;
        let sy1 = (cy + half_h).round().min(h as f32) as u32;

        // Skip duplicates whose center falls inside an already accepted slot
        let duplicate = snapped.iter().any(|&(ox0, oy0, ox1, oy1)| {
            let ocx = (ox0 + ox1) as f32 * 0.5;
            let ocy = (oy0 + oy1) as f32 * 0.5;
            (cx - ocx).hypot(cy - ocy) < std_slot * 0.58
        });
        if !duplicate && sx1 > sx0 + 6 && sy1 > sy0 + 6 {
            snapped.push((sx0, sy0, sx1, sy1));
        }
    }

    // Sort cleanly top-to-bottom, left-to-right (row-major)
    let row_bin = (std_slot * 0.65).max(8.0);
    snapped.sort_by(|a, b| {
        let ra = ((a.1 + a.3) as f32 * 0.5 / row_bin).round() as i32;
        let rb = ((b.1 + b.3) as f32 * 0.5 / row_bin).round() as i32;
        ra.cmp(&rb).then_with(|| a.0.cmp(&b.0))
    });
    snapped
}

/// Normalized interior width/height of every square slot on the PoE 2 Currency Stash Tab.
pub(super) const POE2_CURRENCY_SLOT_SIZE: f32 = 0.0855;

/// Exact normalized `(x0, y0)` coordinates for all 37 dedicated slots on the PoE 2 Currency Tab,
/// cleanly separating Normal / Greater (`II`) / Perfect (`III`) orb tiers and low-saturation metallic items.
pub(super) const POE2_CURRENCY_DEDICATED_SLOTS: &[(&str, f32, f32)] = &[
    ("Orb of Transmutation", 0.029, 0.049),
    ("Greater Orb of Transmutation", 0.127, 0.049),
    ("Perfect Orb of Transmutation", 0.225, 0.049),
    ("Orb of Augmentation", 0.029, 0.156),
    ("Greater Orb of Augmentation", 0.127, 0.156),
    ("Perfect Orb of Augmentation", 0.225, 0.156),
    ("Regal Orb", 0.029, 0.263),
    ("Greater Regal Orb", 0.127, 0.263),
    ("Perfect Regal Orb", 0.225, 0.263),
    ("Exalted Orb", 0.029, 0.370),
    ("Greater Exalted Orb", 0.127, 0.370),
    ("Perfect Exalted Orb", 0.225, 0.370),
    ("Chaos Orb", 0.029, 0.477),
    ("Greater Chaos Orb", 0.127, 0.477),
    ("Perfect Chaos Orb", 0.225, 0.477),
    ("Orb of Alchemy", 0.353, 0.049),
    ("Vaal Orb", 0.460, 0.049),
    ("Orb of Annulment", 0.568, 0.049),
    ("Orb of Chance", 0.353, 0.156),
    ("Fracturing Orb", 0.460, 0.156),
    ("Divine Orb", 0.568, 0.156),
    ("Mirror of Kalandra", 0.406, 0.263),
    ("Hinekora's Lock", 0.514, 0.263),
    ("Lesser Jeweller's Orb", 0.699, 0.049),
    ("Greater Jeweller's Orb", 0.797, 0.049),
    ("Perfect Jeweller's Orb", 0.894, 0.049),
    ("Artificer's Orb", 0.894, 0.156),
    ("Blacksmith's Whetstone", 0.677, 0.294),
    ("Armourer's Scrap", 0.785, 0.294),
    ("Arcanist's Etcher", 0.894, 0.294),
    ("Glassblower's Bauble", 0.785, 0.402),
    ("Gemcutter's Prism", 0.894, 0.402),
    ("Scroll of Wisdom", 0.894, 0.540),
    ("Transmutation Shard", 0.300, 0.679),
    ("Regal Shard", 0.408, 0.679),
    ("Chance Shard", 0.515, 0.679),
    ("Artificer's Shard", 0.623, 0.679),
];

/// Exact normalized `(x0, y0)` coordinates for the 14 bottom 2x7 generic free-form Currency Tab slots.
pub(super) const POE2_CURRENCY_GENERIC_SLOTS: &[(f32, f32)] = &[
    (0.169, 0.796),
    (0.266, 0.796),
    (0.363, 0.796),
    (0.460, 0.796),
    (0.557, 0.796),
    (0.654, 0.796),
    (0.751, 0.796),
    (0.169, 0.893),
    (0.266, 0.893),
    (0.363, 0.893),
    (0.460, 0.893),
    (0.557, 0.893),
    (0.654, 0.893),
    (0.751, 0.893),
];

/// Sub-pixel alignment offset and structural fit metrics for the fixed 51-slot PoE 2 Currency Tab grid.
#[derive(Debug, Clone, Copy)]
pub(super) struct CurrencyGridAlignment {
    pub dx: f32,
    pub dy: f32,
    /// Fraction (`0.0..=1.0`) of the 51 fixed Currency slots whose interior is significantly
    /// darker/navier than its immediate border ring.
    pub fit_fraction: f32,
    /// Mean `(inner_mean - ring_mean)` across all 51 fixed Currency slots.
    pub mean_contrast: f32,
}

/// Snaps the 51-slot PoE 2 Currency Tab grid to sub-pixel alignment across full-screen and
/// region-snipped captures using a 2D integral image over dark/navy slot interiors.
pub(super) fn align_poe2_currency_grid(canvas: &RgbaImage) -> CurrencyGridAlignment {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    if w < 64 || h < 64 {
        return CurrencyGridAlignment {
            dx: 0.0,
            dy: 0.0,
            fit_fraction: 0.0,
            mean_contrast: 0.0,
        };
    }

    let ii = IntegralImage::<f32>::from_rgba(canvas, |p| {
        let lum = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        let dark = if lum < 32.0 { 1.0_f32 } else { 0.0_f32 };
        let navy = if p[0] < 50 && p[1] < 60 && p[2] < 105 && p[2] as i32 - p[0] as i32 >= 6 {
            2.0_f32
        } else {
            0.0_f32
        };
        dark + navy
    });

    let pad = ((0.007 * w as f32).round() as isize).max(2);
    let score_offset = |dx: f32, dy: f32| -> f32 {
        let eval_one = |sx: f32, sy: f32| -> f32 {
            let x0 = ((sx + dx) * w as f32).round() as isize;
            let y0 = ((sy + dy) * h as f32).round() as isize;
            let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * w as f32).round() as isize;
            let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * h as f32).round() as isize;
            let inner = ii.rect_sum_signed(x0 + pad, y0 + pad, x1 - pad, y1 - pad);
            let outer = ii.rect_sum_signed(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
            let full = ii.rect_sum_signed(x0, y0, x1, y1);
            inner - 1.4 * (outer - full)
        };
        let mut sc = 0.0_f32;
        for &(_, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
            sc += eval_one(sx, sy);
        }
        for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
            sc += eval_one(sx, sy);
        }
        sc
    };

    let search = |cx: f32, cy: f32, half: i32, step: f32| -> (f32, f32) {
        let mut best_sc = f32::NEG_INFINITY;
        let mut best = (cx, cy);
        for dy_i in -half..=half {
            let dy = cy + dy_i as f32 * step;
            for dx_i in -half..=half {
                let dx = cx + dx_i as f32 * step;
                let sc = score_offset(dx, dy);
                if sc > best_sc {
                    best_sc = sc;
                    best = (dx, dy);
                }
            }
        }
        best
    };

    let (cdx, cdy) = search(0.0, 0.0, 10, 0.003);
    let (dx, dy) = search(cdx, cdy, 4, 0.0008);

    // Measure area-normalized interior-vs-ring fit across all 51 fixed Currency slots
    let mut fitting = 0usize;
    let mut total_slots = 0usize;
    let mut contrast_sum = 0.0_f32;
    let mut eval_fit = |sx: f32, sy: f32| {
        let x0 = ((sx + dx) * w as f32).round() as isize;
        let y0 = ((sy + dy) * h as f32).round() as isize;
        let x1 = ((sx + POE2_CURRENCY_SLOT_SIZE + dx) * w as f32).round() as isize;
        let y1 = ((sy + POE2_CURRENCY_SLOT_SIZE + dy) * h as f32).round() as isize;
        let in_w = ((x1 - pad) - (x0 + pad)).max(0);
        let in_h = ((y1 - pad) - (y0 + pad)).max(0);
        let full_w = (x1 - x0).max(0);
        let full_h = (y1 - y0).max(0);
        let out_w = ((x1 + pad) - (x0 - pad)).max(0);
        let out_h = ((y1 + pad) - (y0 - pad)).max(0);
        let in_area = (in_w * in_h) as f32;
        let ring_area = (out_w * out_h - full_w * full_h).max(1) as f32;
        if in_area <= 4.0 {
            return;
        }
        let inner_mean = ii.rect_sum_signed(x0 + pad, y0 + pad, x1 - pad, y1 - pad) / in_area;
        let outer = ii.rect_sum_signed(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
        let full = ii.rect_sum_signed(x0, y0, x1, y1);
        let ring_mean = (outer - full) / ring_area;
        let contrast = inner_mean - ring_mean;
        total_slots += 1;
        contrast_sum += contrast;
        if inner_mean >= 0.35 && contrast >= 0.16 {
            fitting += 1;
        }
    };
    for &(_, sx, sy) in POE2_CURRENCY_DEDICATED_SLOTS {
        eval_fit(sx, sy);
    }
    for &(sx, sy) in POE2_CURRENCY_GENERIC_SLOTS {
        eval_fit(sx, sy);
    }

    let denom = total_slots.max(1) as f32;
    CurrencyGridAlignment {
        dx,
        dy,
        fit_fraction: fitting as f32 / denom,
        mean_contrast: contrast_sum / denom,
    }
}

/// Classifies whether a cropped PoE 2 Currency Tab slot is occupied vs showing an empty ghost silhouette.
pub(super) fn is_currency_slot_occupied(patch: &RgbaImage) -> bool {
    let pw = patch.width() as usize;
    let ph = patch.height() as usize;
    let total = pw * ph;
    if total == 0 {
        return false;
    }

    let mut navy_cnt = 0usize;
    let mut bright_cnt = 0usize;
    let mut tl_white = 0usize;
    let tl_w = ((pw as f32 * 0.75).round() as usize).max(4).min(pw);
    let tl_h = ((ph as f32 * 0.40).round() as usize).max(4).min(ph);

    let raw = patch.as_raw();
    for (idx, p) in raw.as_chunks::<4>().0.iter().take(total).enumerate() {
        let vmax = p[0].max(p[1]).max(p[2]);
        let vmin = p[0].min(p[1]).min(p[2]);
        if p[0] < 48 && p[1] < 58 && p[2] > 20 && (p[2] as i32 - p[0] as i32) >= 7 {
            navy_cnt += 1;
        }
        if vmax > 105 {
            bright_cnt += 1;
        }
        if idx / pw < tl_h && idx % pw < tl_w && vmax >= 175 && u32::from(vmax - vmin) * 100 <= u32::from(vmax) * 35 {
            tl_white += 1;
        }
    }

    let navy_frac = navy_cnt as f32 / total as f32;
    let bright_frac = bright_cnt as f32 / total as f32;
    (navy_frac >= 0.08 && (bright_frac >= 0.04 || tl_white >= 2))
        || (tl_white >= 4 && bright_frac >= 0.05)
        || bright_frac >= 0.14
}

