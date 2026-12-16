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

    // Detect crisp outer stash frame borders inside Stash-window cutouts:
    // - Snips that include the top tab strip (`Currency | Fragments | Maps`, aspect ~0.86..0.97),
    //   the full "STASH" header bar (aspect < 0.93), or the right-hand tab list sidebar
    //   (which can even land near 1:1 aspect, e.g. 1024x981 = 1.044, when both top header and
    //   right sidebar are included).
    // - Tight inner stash cutouts (`0.975 <= aspect <= 1.06`) must NOT be sub-cropped on ornate
    //   inner borders or Normal 12x12 internal grid lines, so inside that near-square band we only
    //   accept a crop when all 4 borders are ultra-crisp AND a clear header + right sidebar exist.
    let near_square_guard = (0.975..=1.06).contains(&aspect);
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
        let min_side = (wu.min(hu) as f32 * 0.55).round() as usize;

        // Collect up to 8 separated right-border peaks so right-hand tab-list scrollbars
        // (e.g. x=1013 on a 1024x981 STASH+sidebar snip) do not shadow the true inner right
        // stash border (e.g. x=786).
        let mut right_cands: Vec<(usize, f32)> = v_scores
            .iter()
            .enumerate()
            .take(wu - 2)
            .skip(rx_lo)
            .filter_map(|(x, &sc)| {
                let side = x.saturating_sub(left_x);
                (sc >= 0.45 && side >= min_side && side <= hu && x > left_x + 24)
                    .then_some((x, sc))
            })
            .collect();
        right_cands.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut right_peaks: Vec<(usize, f32)> = Vec::new();
        for (rx, sc) in right_cands {
            if !right_peaks
                .iter()
                .any(|&(px, _)| (px as isize - rx as isize).abs() < 12)
            {
                right_peaks.push((rx, sc));
                if right_peaks.len() >= 8 {
                    break;
                }
            }
        }

        if left_s >= 0.45 && !right_peaks.is_empty() {
            let mut best_choice: Option<(usize, usize, usize, f32, f32, f32, f32)> = None;

            for &(right_x, right_s) in &right_peaks {
                let side = right_x.saturating_sub(left_x);
                let est_y0 = hu.saturating_sub(side);
                let y_lo = 2usize;
                let y_hi = (est_y0 + (hu as f32 * 0.04).round() as usize).min(hu.saturating_sub(3));
                let xa = left_x + 10;
                let xb = right_x - 10;
                if xb <= xa + 12 {
                    continue;
                }
                let x_span = (xb - xa) as f32;

                let horiz_edge = |y: usize| -> (f32, f32) {
                    let row_m2 = &lum[(y - 2) * wu..(y - 1) * wu];
                    let row_0 = &lum[y * wu..(y + 1) * wu];
                    let row_p2 = &lum[(y + 2) * wu..(y + 3) * wu];
                    let mut hits = 0u32;
                    let mut bright = 0u32;
                    for x in xa..xb {
                        let adj_min = row_m2[x].min(row_p2[x]);
                        if (row_0[x] - adj_min) > 22.0 {
                            hits += 1;
                        }
                        if row_0[x] >= 90.0 {
                            bright += 1;
                        }
                    }
                    (hits as f32 / x_span, bright as f32 / x_span)
                };

                let (mut best_y, mut best_rank, mut best_top_sc, mut best_bot_sc) =
                    (est_y0, -1.0_f32, -1.0_f32, 0.0_f32);
                for y in y_lo..=y_hi {
                    let (top_sc, top_br) = horiz_edge(y);
                    if top_sc < 0.45 {
                        continue;
                    }
                    let bot_y = y + side;
                    let (bot_sc, bot_bonus) = if bot_y >= 2 && bot_y + 2 < hu {
                        let by_lo = bot_y.saturating_sub(2).max(2);
                        let by_hi = (bot_y + 2).min(hu - 3);
                        let mut bs = 0.0_f32;
                        for by in by_lo..=by_hi {
                            bs = bs.max(horiz_edge(by).0);
                        }
                        (bs, bs * 0.65)
                    } else if bot_y + 2 >= hu && bot_y <= hu + (hu as f32 * 0.02).round() as usize {
                        // Bottom border sits flush with the bottom edge of the snip
                        (0.75, 0.35)
                    } else {
                        (0.0, 0.0)
                    };
                    let rank = right_s * 0.40 + top_sc + bot_bonus + top_br * 0.15;
                    if rank > best_rank {
                        best_rank = rank;
                        best_y = y;
                        best_top_sc = top_sc;
                        best_bot_sc = bot_sc;
                    }
                }

                if best_top_sc < 0.45 {
                    continue;
                }
                let is_tight_crop = best_y <= (hu as f32 * 0.03).round() as usize
                    && left_x <= (wu as f32 * 0.03).round() as usize
                    && right_x >= (wu as f32 * 0.97).round() as usize
                    && (best_y + side) >= (hu as f32 * 0.96).round() as usize;
                if is_tight_crop {
                    continue;
                }
                if near_square_guard {
                    // Inside near-square aspect ratios, only crop genuine "STASH header + right
                    // tab-list sidebar" captures where the stash square sits below the header,
                    // fills most of the height down toward the bottom edge, and all 4 frame borders
                    // are unmistakably crisp (never sub-crop tight Normal 12x12 / Quad 24x24 grids).
                    let has_header_and_sidebar = best_y >= (hu as f32 * 0.10).round() as usize
                        && right_x <= (wu as f32 * 0.88).round() as usize
                        && side >= (hu as f32 * 0.65).round() as usize
                        && (best_y + side) >= (hu as f32 * 0.82).round() as usize;
                    let ultra_crisp = (left_s >= 0.70
                        && right_s >= 0.70
                        && best_top_sc >= 0.75
                        && best_bot_sc >= 0.75)
                        || (left_s >= 0.85
                            && right_s >= 0.85
                            && best_top_sc >= 0.85
                            && best_bot_sc >= 0.45);
                    if !(has_header_and_sidebar && ultra_crisp) {
                        continue;
                    }
                }
                if best_choice.is_none_or(|(_, _, _, _, _, _, r)| best_rank > r) {
                    best_choice = Some((
                        right_x,
                        best_y,
                        side,
                        right_s,
                        best_top_sc,
                        best_bot_sc,
                        best_rank,
                    ));
                }
            }

            if let Some((_, best_y, side, _, _, _, _)) = best_choice {
                if near_square_guard
                    && (align_uniform_grid(img, 12).is_grid || align_uniform_grid(img, 24).is_grid)
                {
                    return None;
                }
                let side_u32 = (side as u32)
                    .min(w.saturating_sub(left_x as u32))
                    .min(h.saturating_sub(best_y as u32))
                    .max(1);
                return Some((left_x as u32, best_y as u32, side_u32, side_u32));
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

pub(super) fn crop_poe2_stash_canvas_owned(img: RgbaImage, tab_kind: &str) -> RgbaImage {
    if let Some((x0, y0, cw, mut ch)) = detect_poe2_stash_crop_rect(&img) {
        // PoE 2 1.0 renders a displaced rune slot (e.g. Greater Vision Rune) just below the
        // Augment tab's bottom border next to the `UPGRADE` button; keep up to 14% footer margin
        // below the frame when present so it stays visible and scannable.
        if poe_core::models::storage::is_poe2_augment_tab_kind(tab_kind) {
            let extra = ((cw as f32 * 0.14).round() as u32).min(img.height().saturating_sub(y0 + ch));
            ch = ch.saturating_add(extra);
        }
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
    let main_h = if poe_core::models::storage::is_poe2_augment_tab_kind(tab_kind) && h > w {
        w
    } else {
        h
    };
    let top_cut = ((main_h as f32 * top_cut_frac).round() as usize).max(2);
    let bot_cut = main_h.saturating_sub(s + 2);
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
            picked.push(trim_slot_to_navy_interior(&ii_navy, bx, by, bx + s, by + s));
        }
    }

    // Secondary compact footer scan on `Augment` tabs when the extended bottom strip below the
    // main border is present: catches PoE 2 1.0's displaced outside-border rune slot (drawn at
    // ~0.064 * W next to `UPGRADE`) while ignoring the borderless `UPGRADE` button itself.
    if poe_core::models::storage::is_poe2_augment_tab_kind(tab_kind) && h > w + 24 {
        let s_small = ((w as f32 * 0.064).round() as usize).max(16);
        let pad_sm = ((s_small as f32 * 0.06).round() as usize).max(2);
        let area_sm = ((s_small - 2) * (s_small - 2)) as f32;
        let tl_h_sm = ((s_small as f32 * 0.42).round() as usize).max(6);
        let tl_w_sm = ((s_small as f32 * 0.68).round() as usize).max(8);
        let y_start_sm = w.saturating_sub(s / 4).max(2);
        let y_end_sm = h.saturating_sub(s_small + 2);
        let x_end_sm = w.saturating_sub(s_small + 2);

        if y_end_sm > y_start_sm && x_end_sm > 2 {
            let score_sm = |x: usize, y: usize| -> NavySlotMetrics {
                let inner = ii_navy.rect_sum(x + 1, y + 1, x + s_small - 1, y + s_small - 1);
                let outer = ii_navy.rect_sum(
                    x.saturating_sub(pad_sm),
                    y.saturating_sub(pad_sm),
                    x + s_small + pad_sm,
                    y + s_small + pad_sm,
                );
                let ring = (outer - ii_navy.rect_sum(x, y, x + s_small, y + s_small)).max(0.0);
                let tlw = ii_white.rect_sum(x + 1, y + 1, x + tl_w_sm, y + tl_h_sm);
                NavySlotMetrics {
                    inner,
                    ring,
                    tlw,
                    score: inner - 3.2 * ring + tlw.min(25.0) * 8.0,
                }
            };

            let step_sm = (s_small / 18).max(2);
            let mut sm_cands: Vec<(f32, usize, usize)> = Vec::new();
            let mut ys = y_start_sm;
            while ys < y_end_sm {
                let mut xs = 2usize;
                while xs < x_end_sm {
                    let inner = ii_navy.rect_sum(xs + 1, ys + 1, xs + s_small - 1, ys + s_small - 1);
                    if inner / area_sm >= 0.14 {
                        let m = score_sm(xs, ys);
                        let br = ii_bright
                            .rect_sum(xs + 1, ys + 1, xs + s_small - 1, ys + s_small - 1)
                            / area_sm;
                        if m.ring <= m.inner * 0.35 && m.tlw >= 4.0 && br >= 0.03 {
                            sm_cands.push((m.score, xs, ys));
                        }
                    }
                    xs += step_sm;
                }
                ys += step_sm;
            }
            sm_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
            let min_dist_sm = (s_small as f32 * 0.85).round() as isize;
            let ref_sm = step_sm as isize;
            for (sc, cx, cy) in sm_cands {
                let dup = picked.iter().any(|&(px0, py0, px1, py1)| {
                    let pcx = ((px0 + px1) / 2) as isize;
                    let pcy = ((py0 + py1) / 2) as isize;
                    let ncx = (cx + s_small / 2) as isize;
                    let ncy = (cy + s_small / 2) as isize;
                    (ncx - pcx).abs() < min_dist_sm && (ncy - pcy).abs() < min_dist_sm
                });
                if dup {
                    continue;
                }
                let (mut best_sc, mut bx, mut by) = (sc, cx, cy);
                for dy in -ref_sm..=ref_sm {
                    let ny = cy as isize + dy;
                    if ny < y_start_sm as isize || ny as usize + s_small + 2 >= h {
                        continue;
                    }
                    for dx in -ref_sm..=ref_sm {
                        let nx = cx as isize + dx;
                        if nx < 2 || nx as usize + s_small + 2 >= w {
                            continue;
                        }
                        let s2 = score_sm(nx as usize, ny as usize).score;
                        if s2 > best_sc {
                            best_sc = s2;
                            bx = nx as usize;
                            by = ny as usize;
                        }
                    }
                }
                let m = score_sm(bx, by);
                if m.inner / area_sm >= 0.14 && m.tlw >= 4.0 && m.ring <= m.inner * 0.35 {
                    picked.push(trim_slot_to_navy_interior(
                        &ii_navy,
                        bx,
                        by,
                        bx + s_small,
                        by + s_small,
                    ));
                }
            }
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

/// Trims outer frame border pixels off a detected specialty slot box so it hugs the exact
/// deep-navy occupied interior and keeps Fontin stack digits aligned at their native top-left offset.
fn trim_slot_to_navy_interior(
    ii_navy: &IntegralImage<u32>,
    mut x0: usize,
    mut y0: usize,
    mut x1: usize,
    mut y1: usize,
) -> (u32, u32, u32, u32) {
    let max_trim_x = (x1.saturating_sub(x0) / 5).max(2);
    let max_trim_y = (y1.saturating_sub(y0) / 5).max(2);

    let mut t = 0;
    while t < max_trim_y && y0 + 16 < y1 {
        let row_w = (x1 - x0) as f32;
        if ii_navy.rect_sum(x0, y0, x1, y0 + 1) < row_w * 0.10 {
            y0 += 1;
            t += 1;
        } else {
            break;
        }
    }
    t = 0;
    while t < max_trim_y && y0 + 16 < y1 {
        let row_w = (x1 - x0) as f32;
        if ii_navy.rect_sum(x0, y1 - 1, x1, y1) < row_w * 0.10 {
            y1 -= 1;
            t += 1;
        } else {
            break;
        }
    }
    t = 0;
    while t < max_trim_x && x0 + 16 < x1 {
        let col_h = (y1 - y0) as f32;
        if ii_navy.rect_sum(x0, y0, x0 + 1, y1) < col_h * 0.10 {
            x0 += 1;
            t += 1;
        } else {
            break;
        }
    }
    t = 0;
    while t < max_trim_x && x0 + 16 < x1 {
        let col_h = (y1 - y0) as f32;
        if ii_navy.rect_sum(x1 - 1, y0, x1, y1) < col_h * 0.10 {
            x1 -= 1;
            t += 1;
        } else {
            break;
        }
    }

    (x0 as u32, y0 as u32, x1 as u32, y1 as u32)
}

/// Sub-pixel inner bounding box and periodicity fit for uniform `Normal 12x12` / `Quad 24x24` grids.
#[derive(Debug, Clone, Copy)]
pub(super) struct UniformGridAlignment {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub is_grid: bool,
}

/// Aligns a uniform `n x n` PoE 2 stash grid (`12x12` or `24x24`) to the exact inner bronze/dark
/// grid lines using 35th-percentile row/column luminance profiles, eliminating outer border drift
/// and cleanly separating uniform grids (`>= 10/13` line hits per axis) from specialty tabs.
pub(super) fn align_uniform_grid(canvas: &RgbaImage, n: u32) -> UniformGridAlignment {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    let total_lines = (n + 1) as usize;
    if w < (n as usize * 8) || h < (n as usize * 8) {
        return UniformGridAlignment {
            x0: 0,
            y0: 0,
            x1: canvas.width(),
            y1: canvas.height(),
            is_grid: false,
        };
    }

    let raw = canvas.as_raw();
    let mut lum = Vec::with_capacity(w * h);
    for px in raw.as_chunks::<4>().0 {
        lum.push(0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32);
    }

    // 35th-percentile column/row luminance preserves grid lines even when >60% of cells are occupied
    let mut col_prof = vec![0.0_f32; w];
    let mut col_buf = vec![0.0_f32; h];
    let col_k = (h * 35) / 100;
    for x in 0..w {
        for y in 0..h {
            col_buf[y] = lum[y * w + x];
        }
        let (_, nth, _) = col_buf.select_nth_unstable_by(col_k, |a, b| a.total_cmp(b));
        col_prof[x] = *nth;
    }

    let mut row_prof = vec![0.0_f32; h];
    let mut row_buf = vec![0.0_f32; w];
    let row_k = (w * 35) / 100;
    for y in 0..h {
        row_buf.copy_from_slice(&lum[y * w..(y + 1) * w]);
        let (_, nth, _) = row_buf.select_nth_unstable_by(row_k, |a, b| a.total_cmp(b));
        row_prof[y] = *nth;
    }

    let find_best_span = |prof: &[f32]| -> (usize, usize, usize, f32) {
        let len = prof.len();
        let max_pad = (len / 8).min(28);
        let min_span = ((len as f32 * 0.88).round() as usize).max(n as usize * 6);
        let probe_off = ((len as f32 / n as f32) * 0.08).round().clamp(2.0, 5.0) as usize;
        let mut best_sc = f32::NEG_INFINITY;
        let mut best = (0usize, len - 1, 0usize, 0.0_f32);
        for s in 0..=max_pad {
            for e in (len.saturating_sub(max_pad + 1))..len {
                if e <= s + min_span {
                    continue;
                }
                let span = (e - s) as f32;
                let mut sc = 0.0_f32;
                let mut hits = 0usize;
                for k in 0..=n {
                    let pos = ((s as f32 + k as f32 * span / n as f32).round() as usize)
                        .clamp(1, len - 2);
                    let p_line = prof[pos].max(prof[pos - 1]).max(prof[pos + 1]);
                    let p_l = prof[pos.saturating_sub(probe_off)];
                    let p_r = prof[(pos + probe_off).min(len - 1)];
                    let diff = if k == 0 {
                        p_line - p_r
                    } else if k == n {
                        p_line - p_l
                    } else {
                        p_line - 0.5 * (p_l + p_r)
                    };
                    sc += diff;
                    if diff >= 6.0 {
                        hits += 1;
                    }
                }
                if sc > best_sc {
                    best_sc = sc;
                    best = (s, e, hits, sc);
                }
            }
        }
        best
    };

    let (x0, x1, x_hits, x_sc) = find_best_span(&col_prof);
    let (y0, y1, y_hits, y_sc) = find_best_span(&row_prof);
    let min_hits = ((total_lines as f32 * 0.72).ceil() as usize).max(9);
    let min_axis_sc = n as f32 * 22.0;
    let is_grid = x_hits >= min_hits && y_hits >= min_hits && x_sc >= min_axis_sc && y_sc >= min_axis_sc;

    if is_grid {
        UniformGridAlignment {
            x0: x0 as u32,
            y0: y0 as u32,
            x1: (x1 + 1).min(w) as u32,
            y1: (y1 + 1).min(h) as u32,
            is_grid: true,
        }
    } else {
        UniformGridAlignment {
            x0: 0,
            y0: 0,
            x1: canvas.width(),
            y1: canvas.height(),
            is_grid: false,
        }
    }
}

/// Detects occupied item bounding boxes `(x0, y0, x1, y1)` inside the cropped stash canvas.
pub(super) fn detect_occupied_slot_boxes(canvas: &RgbaImage, tab_kind: &str) -> Vec<(u32, u32, u32, u32)> {
    let w = canvas.width();
    let h = canvas.height();
    if w < 32 || h < 32 {
        return Vec::new();
    }

    // 1. Uniform grid tabs (`Normal 12x12` or `Quad 24x24`) with sub-pixel grid line snapping
    if matches!(tab_kind, "Normal 12x12" | "Quad 24x24") {
        let n: u32 = if tab_kind == "Quad 24x24" { 24 } else { 12 };
        let grid = align_uniform_grid(canvas, n);
        let gx0 = grid.x0 as f32;
        let gy0 = grid.y0 as f32;
        let cell_w = grid.x1.saturating_sub(grid.x0) as f32 / n as f32;
        let cell_h = grid.y1.saturating_sub(grid.y0) as f32 / n as f32;
        let mut boxes = Vec::new();
        for row in 0..n {
            for col in 0..n {
                let x0 = (gx0 + col as f32 * cell_w).round().max(0.0) as u32;
                let y0 = (gy0 + row as f32 * cell_h).round().max(0.0) as u32;
                let x1 = (gx0 + (col + 1) as f32 * cell_w).round().min(w as f32) as u32;
                let y1 = (gy0 + (row + 1) as f32 * cell_h).round().min(h as f32) as u32;
                if x1 <= x0 + 4 || y1 <= y0 + 4 {
                    continue;
                }
                let pad_x = ((x1 - x0) / 8).max(1);
                let pad_y = ((y1 - y0) / 8).max(1);
                let mut active = 0u32;
                let mut navy = 0u32;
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
                        if p[0] < 48 && p[1] < 58 && p[2] > 20 && (p[2] as i32 - p[0] as i32) >= 7 {
                            navy += 1;
                        }
                        total += 1;
                    }
                }
                if total > 0
                    && ((active as f32 / total as f32) >= 0.08
                        || ((navy as f32 / total as f32) >= 0.14
                            && (active as f32 / total as f32) >= 0.03))
                {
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
        "Socketables" | "Augment" | "Breach" | "Fragment" => 0.105_f32,
        _ => 0.032_f32,
    };
    let bot_cut_frac = match tab_kind {
        "Essence" | "Socketables" | "Augment" => 0.885_f32,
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

/// Normalized interior width/height of every square slot on the PoE 2 Essence Stash Tab.
pub(super) const POE2_ESSENCE_SLOT_SIZE: f32 = 0.0775;

/// Exact normalized `(x0, y0)` coordinates for all 82 dedicated slots on the PoE 2 Essence Tab:
/// Left 10 rows x 4 tiers (Lesser / Normal / Greater / Perfect), Right 9 rows x 4 tiers,
/// and Bottom-Center 3 rows x 2 Corrupted/Special Essences.
pub(super) const POE2_ESSENCE_DEDICATED_SLOTS: &[(&str, f32, f32)] = &[
    // Left side: 10 Essence families (rows 0..=9)
    ("Lesser Essence of the Body", 0.045, 0.027),
    ("Essence of the Body", 0.131, 0.027),
    ("Greater Essence of the Body", 0.217, 0.027),
    ("Perfect Essence of the Body", 0.309, 0.027),
    ("Lesser Essence of the Mind", 0.045, 0.125),
    ("Essence of the Mind", 0.131, 0.125),
    ("Greater Essence of the Mind", 0.217, 0.125),
    ("Perfect Essence of the Mind", 0.309, 0.125),
    ("Lesser Essence of Enhancement", 0.045, 0.222),
    ("Essence of Enhancement", 0.131, 0.222),
    ("Greater Essence of Enhancement", 0.217, 0.222),
    ("Perfect Essence of Enhancement", 0.309, 0.222),
    ("Lesser Essence of Flames", 0.045, 0.319),
    ("Essence of Flames", 0.131, 0.319),
    ("Greater Essence of Flames", 0.217, 0.319),
    ("Perfect Essence of Flames", 0.309, 0.319),
    ("Lesser Essence of Insulation", 0.045, 0.415),
    ("Essence of Insulation", 0.131, 0.415),
    ("Greater Essence of Insulation", 0.217, 0.415),
    ("Perfect Essence of Insulation", 0.309, 0.415),
    ("Lesser Essence of Ice", 0.045, 0.513),
    ("Essence of Ice", 0.131, 0.513),
    ("Greater Essence of Ice", 0.217, 0.513),
    ("Perfect Essence of Ice", 0.309, 0.513),
    ("Lesser Essence of Thawing", 0.045, 0.610),
    ("Essence of Thawing", 0.131, 0.610),
    ("Greater Essence of Thawing", 0.217, 0.610),
    ("Perfect Essence of Thawing", 0.309, 0.610),
    ("Lesser Essence of Electricity", 0.045, 0.708),
    ("Essence of Electricity", 0.131, 0.708),
    ("Greater Essence of Electricity", 0.217, 0.708),
    ("Perfect Essence of Electricity", 0.309, 0.708),
    ("Lesser Essence of Grounding", 0.045, 0.804),
    ("Essence of Grounding", 0.131, 0.804),
    ("Greater Essence of Grounding", 0.217, 0.804),
    ("Perfect Essence of Grounding", 0.309, 0.804),
    ("Lesser Essence of Ruin", 0.045, 0.901),
    ("Essence of Ruin", 0.131, 0.901),
    ("Greater Essence of Ruin", 0.217, 0.901),
    ("Perfect Essence of Ruin", 0.309, 0.901),
    // Right side: 9 Essence families (rows 0..=8)
    ("Lesser Essence of Command", 0.619, 0.027),
    ("Essence of Command", 0.705, 0.027),
    ("Greater Essence of Command", 0.791, 0.027),
    ("Perfect Essence of Command", 0.887, 0.027),
    ("Lesser Essence of Abrasion", 0.619, 0.125),
    ("Essence of Abrasion", 0.705, 0.125),
    ("Greater Essence of Abrasion", 0.791, 0.125),
    ("Perfect Essence of Abrasion", 0.887, 0.125),
    ("Lesser Essence of Sorcery", 0.619, 0.222),
    ("Essence of Sorcery", 0.705, 0.222),
    ("Greater Essence of Sorcery", 0.791, 0.222),
    ("Perfect Essence of Sorcery", 0.887, 0.222),
    ("Lesser Essence of Haste", 0.619, 0.319),
    ("Essence of Haste", 0.705, 0.319),
    ("Greater Essence of Haste", 0.791, 0.319),
    ("Perfect Essence of Haste", 0.887, 0.319),
    ("Lesser Essence of Alacrity", 0.619, 0.415),
    ("Essence of Alacrity", 0.705, 0.415),
    ("Greater Essence of Alacrity", 0.791, 0.415),
    ("Perfect Essence of Alacrity", 0.887, 0.415),
    ("Lesser Essence of Seeking", 0.619, 0.513),
    ("Essence of Seeking", 0.705, 0.513),
    ("Greater Essence of Seeking", 0.791, 0.513),
    ("Perfect Essence of Seeking", 0.887, 0.513),
    ("Lesser Essence of Battle", 0.619, 0.610),
    ("Essence of Battle", 0.705, 0.610),
    ("Greater Essence of Battle", 0.791, 0.610),
    ("Perfect Essence of Battle", 0.887, 0.610),
    ("Lesser Essence of the Infinite", 0.619, 0.708),
    ("Essence of the Infinite", 0.705, 0.708),
    ("Greater Essence of the Infinite", 0.791, 0.708),
    ("Perfect Essence of the Infinite", 0.887, 0.708),
    ("Lesser Essence of Opulence", 0.619, 0.804),
    ("Essence of Opulence", 0.705, 0.804),
    ("Greater Essence of Opulence", 0.791, 0.804),
    ("Perfect Essence of Opulence", 0.887, 0.804),
    // Bottom-center 2x3 Corrupted / Special Essences (rows 7..=9)
    ("Essence of Hysteria", 0.423, 0.708),
    ("Essence of Horror", 0.509, 0.708),
    ("Essence of Delirium", 0.423, 0.806),
    ("Essence of Insanity", 0.509, 0.806),
    ("Essence of the Abyss", 0.423, 0.904),
    ("Essence of the Breach", 0.509, 0.904),
];

/// Center-middle 2x2 generic free-form slots on the PoE 2 Essence Tab.
pub(super) const POE2_ESSENCE_GENERIC_SLOTS: &[(f32, f32)] = &[
    (0.423, 0.415),
    (0.509, 0.415),
    (0.423, 0.513),
    (0.509, 0.513),
];

/// Normalized interior width/height of every square slot on the PoE 2 Abyss Stash Tab.
pub(super) const POE2_ABYSS_SLOT_SIZE: f32 = 0.0828;

/// Exact normalized `(x0, y0)` coordinates for all 21 dedicated slots on the PoE 2 Abyss Tab:
/// Upper 13-slot bone/invitation diamond (`Kulemak's Invitation`, Cranium, Jawbones, Collarbones,
/// Ribs, Vertebrae) + bottom 8-slot Abyssal Omen row.
pub(super) const POE2_ABYSS_DEDICATED_SLOTS: &[(&str, f32, f32)] = &[
    // Upper 13 Abyss invitation & bone slots
    ("Kulemak's Invitation", 0.461, 0.098),
    ("Preserved Cranium", 0.461, 0.254),
    ("Gnawed Jawbone", 0.357, 0.358),
    ("Preserved Jawbone", 0.461, 0.358),
    ("Ancient Jawbone", 0.565, 0.358),
    ("Gnawed Collarbone", 0.305, 0.462),
    ("Preserved Collarbone", 0.409, 0.462),
    ("Ancient Collarbone", 0.513, 0.462),
    ("Altered Collarbone", 0.617, 0.462),
    ("Gnawed Rib", 0.357, 0.566),
    ("Preserved Rib", 0.461, 0.566),
    ("Ancient Rib", 0.565, 0.566),
    ("Preserved Vertebrae", 0.461, 0.670),
    // Bottom 8 Abyssal Omen slots
    ("Omen of Abyssal Echoes", 0.097, 0.826),
    ("Omen of the Sovereign", 0.201, 0.826),
    ("Omen of the Liege", 0.305, 0.826),
    ("Omen of the Blackblooded", 0.409, 0.826),
    ("Omen of Putrefaction", 0.513, 0.826),
    ("Omen of Light", 0.617, 0.826),
    ("Omen of Sinistral Necromancy", 0.721, 0.826),
    ("Omen of Dextral Necromancy", 0.825, 0.826),
];

/// Detects which of the 5 PoE 2 `Augment` sub-tabs (`Runes`, `Kalguuran Runes`, `Soul Cores`,
/// `Idols`, `Ancient Augments`) is currently highlighted in the top icon selector bar by measuring
/// the warm amber/orange bottom border glow across the 5 canonical button slots.
pub(super) fn detect_augment_active_sub_tab(canvas: &RgbaImage) -> Option<&'static str> {
    const SUB_TABS: [&str; 5] = [
        "Runes",
        "Kalguuran Runes",
        "Soul Cores",
        "Idols",
        "Ancient Augments",
    ];
    const CENTERS: [f32; 5] = [0.304, 0.402, 0.500, 0.598, 0.696];

    let cw = canvas.width() as usize;
    let ch = canvas.height() as usize;
    if cw < 200 || ch < 160 {
        return None;
    }
    let ya = ((cw as f32 * 0.010).round() as usize).min(ch.saturating_sub(1));
    let yb = ((cw as f32 * 0.095).round() as usize).clamp(ya + 1, ch);
    let half_w = ((cw as f32 * 0.042).round() as usize).max(4);
    let raw = canvas.as_raw();

    let mut scores = [0u32; 5];
    for (idx, &cx_frac) in CENTERS.iter().enumerate() {
        let cx = (cx_frac * cw as f32).round() as usize;
        let xa = cx.saturating_sub(half_w);
        let xb = (cx + half_w).min(cw);
        let mut warm = 0u32;
        for y in ya..yb {
            let row_off = y * cw * 4;
            for x in xa..xb {
                let i = row_off + x * 4;
                let (r, g, b) = (raw[i], raw[i + 1], raw[i + 2]);
                if r > 120
                    && g > 55
                    && b < 85
                    && (r as i32 - b as i32) > 65
                    && (r as i32 - g as i32) > 20
                {
                    warm += 1;
                }
            }
        }
        scores[idx] = warm;
    }

    let (best_idx, &best_sc) = scores.iter().enumerate().max_by_key(|&(_, s)| s)?;
    let second_sc = scores
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != best_idx)
        .map(|(_, &s)| s)
        .max()
        .unwrap_or(0);
    let min_warm = ((cw as f32 * 0.025).round() as u32).max(16);
    if best_sc >= min_warm && best_sc >= second_sc.saturating_mul(3).max(min_warm) {
        Some(SUB_TABS[best_idx])
    } else {
        None
    }
}

/// Sub-pixel alignment offset, 2D scale, and structural fit metrics for fixed specialty grids
/// (51-slot Currency Tab, 86-slot Essence Tab, and 21-slot Abyss Tab).
#[derive(Debug, Clone, Copy)]
pub(super) struct FixedGridAlignment {
    pub dx: f32,
    pub dy: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Fraction (`0.0..=1.0`) of fixed slots whose interior is darker/navier than its border ring.
    pub fit_fraction: f32,
    /// Mean `(inner_mean - ring_mean)` across all fixed slots.
    pub mean_contrast: f32,
}

impl FixedGridAlignment {
    #[inline]
    pub(super) fn slot_bounds(
        &self,
        sx: f32,
        sy: f32,
        slot_size: f32,
        cw: u32,
        ch: u32,
    ) -> Option<(u32, u32, u32, u32)> {
        let x0 = ((sx * self.scale_x + self.dx) * cw as f32).round().max(0.0) as u32;
        let y0 = ((sy * self.scale_y + self.dy) * ch as f32).round().max(0.0) as u32;
        let x1 = (((sx + slot_size) * self.scale_x + self.dx) * cw as f32)
            .round()
            .min(cw as f32) as u32;
        let y1 = (((sy + slot_size) * self.scale_y + self.dy) * ch as f32)
            .round()
            .min(ch as f32) as u32;
        (x1 > x0 + 6 && y1 > y0 + 6).then_some((x0, y0, x1, y1))
    }
}

fn align_fixed_slot_grid(
    canvas: &RgbaImage,
    dedicated: &[(&str, f32, f32)],
    generic: &[(f32, f32)],
    slot_size: f32,
    ring_pad_frac: f32,
    search_scale: bool,
) -> FixedGridAlignment {
    let w = canvas.width() as usize;
    let h = canvas.height() as usize;
    if w < 64 || h < 64 {
        return FixedGridAlignment {
            dx: 0.0,
            dy: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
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

    let pad = ((ring_pad_frac * w as f32).round() as isize).max(2);
    let score_offset = |dx: f32, dy: f32, scale_x: f32, scale_y: f32| -> f32 {
        let eval_one = |sx: f32, sy: f32| -> f32 {
            let x0 = ((sx * scale_x + dx) * w as f32).round() as isize;
            let y0 = ((sy * scale_y + dy) * h as f32).round() as isize;
            let x1 = (((sx + slot_size) * scale_x + dx) * w as f32).round() as isize;
            let y1 = (((sy + slot_size) * scale_y + dy) * h as f32).round() as isize;
            let inner = ii.rect_sum_signed(x0 + pad, y0 + pad, x1 - pad, y1 - pad);
            let outer = ii.rect_sum_signed(x0 - pad, y0 - pad, x1 + pad, y1 + pad);
            let full = ii.rect_sum_signed(x0, y0, x1, y1);
            inner - 1.4 * (outer - full)
        };
        let mut sc = 0.0_f32;
        for &(_, sx, sy) in dedicated {
            sc += eval_one(sx, sy);
        }
        for &(sx, sy) in generic {
            sc += eval_one(sx, sy);
        }
        sc
    };

    let search = |cx: f32, cy: f32, half: i32, step: f32, scale_x: f32, scale_y: f32| -> (f32, f32, f32) {
        let mut best_sc = f32::NEG_INFINITY;
        let mut best = (cx, cy);
        for dy_i in -half..=half {
            let dy = cy + dy_i as f32 * step;
            for dx_i in -half..=half {
                let dx = cx + dx_i as f32 * step;
                let sc = score_offset(dx, dy, scale_x, scale_y);
                if sc > best_sc {
                    best_sc = sc;
                    best = (dx, dy);
                }
            }
        }
        (best.0, best.1, best_sc)
    };

    let (cdx, cdy, _) = search(0.0, 0.0, 10, 0.003, 1.0, 1.0);
    let mut best_scale_x = 1.0_f32;
    let mut best_scale_y = 1.0_f32;
    let (mut dx, mut dy, mut best_sc) = search(cdx, cdy, 4, 0.0008, 1.0, 1.0);
    if search_scale {
        // Pass 1: isotropic scale sweep (handles outer-frame padding vs tight inner cutouts cleanly)
        for &cand_s in &[
            0.935_f32, 0.945, 0.955, 0.965, 0.975, 0.985, 0.992, 1.008, 1.016, 1.024,
        ] {
            let init_dx = dx + 0.5 * (best_scale_x - cand_s);
            let init_dy = dy + 0.5 * (best_scale_y - cand_s);
            let (tx, ty, sc) = search(init_dx, init_dy, 4, 0.0014, cand_s, cand_s);
            if sc > best_sc {
                best_sc = sc;
                dx = tx;
                dy = ty;
                best_scale_x = cand_s;
                best_scale_y = cand_s;
            }
        }
        // Pass 2: fine decoupled X and Y scale refinement for slightly non-square cutouts
        let base_sx = best_scale_x;
        for &delta in &[-0.016_f32, -0.008, -0.004, 0.004, 0.008, 0.016] {
            let cand_sx = (base_sx + delta).clamp(0.925, 1.035);
            let init_dx = dx + 0.5 * (best_scale_x - cand_sx);
            let (tx, ty, sc) = search(init_dx, dy, 3, 0.0010, cand_sx, best_scale_y);
            if sc > best_sc {
                best_sc = sc;
                dx = tx;
                dy = ty;
                best_scale_x = cand_sx;
            }
        }
        let base_sy = best_scale_y;
        for &delta in &[-0.016_f32, -0.008, -0.004, 0.004, 0.008, 0.016] {
            let cand_sy = (base_sy + delta).clamp(0.925, 1.035);
            let init_dy = dy + 0.5 * (best_scale_y - cand_sy);
            let (tx, ty, sc) = search(dx, init_dy, 3, 0.0010, best_scale_x, cand_sy);
            if sc > best_sc {
                best_sc = sc;
                dx = tx;
                dy = ty;
                best_scale_y = cand_sy;
            }
        }
        let (rx, ry, _) = search(dx, dy, 3, 0.0006, best_scale_x, best_scale_y);
        dx = rx;
        dy = ry;
    }

    // Measure area-normalized interior-vs-ring fit across all fixed slots
    let mut fitting = 0usize;
    let mut total_slots = 0usize;
    let mut contrast_sum = 0.0_f32;
    let mut eval_fit = |sx: f32, sy: f32| {
        let x0 = ((sx * best_scale_x + dx) * w as f32).round() as isize;
        let y0 = ((sy * best_scale_y + dy) * h as f32).round() as isize;
        let x1 = (((sx + slot_size) * best_scale_x + dx) * w as f32).round() as isize;
        let y1 = (((sy + slot_size) * best_scale_y + dy) * h as f32).round() as isize;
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
    for &(_, sx, sy) in dedicated {
        eval_fit(sx, sy);
    }
    for &(sx, sy) in generic {
        eval_fit(sx, sy);
    }

    let denom = total_slots.max(1) as f32;
    FixedGridAlignment {
        dx,
        dy,
        scale_x: best_scale_x,
        scale_y: best_scale_y,
        fit_fraction: fitting as f32 / denom,
        mean_contrast: contrast_sum / denom,
    }
}

/// Snaps the 51-slot PoE 2 Currency Tab grid to sub-pixel alignment across full-screen and
/// region-snipped captures using a 2D integral image over dark/navy slot interiors.
pub(super) fn align_poe2_currency_grid(canvas: &RgbaImage) -> FixedGridAlignment {
    align_fixed_slot_grid(
        canvas,
        POE2_CURRENCY_DEDICATED_SLOTS,
        POE2_CURRENCY_GENERIC_SLOTS,
        POE2_CURRENCY_SLOT_SIZE,
        0.007,
        true,
    )
}

/// Snaps the 86-slot PoE 2 Essence Tab grid (82 dedicated + 4 center wildcard slots) to sub-pixel
/// alignment, compensating for tight left/right cutout margins via horizontal scale refinement.
pub(super) fn align_poe2_essence_grid(canvas: &RgbaImage) -> FixedGridAlignment {
    align_fixed_slot_grid(
        canvas,
        POE2_ESSENCE_DEDICATED_SLOTS,
        POE2_ESSENCE_GENERIC_SLOTS,
        POE2_ESSENCE_SLOT_SIZE,
        0.0045,
        true,
    )
}

/// Snaps the 21-slot PoE 2 Abyss Tab grid (13 invitation/bone + 8 Abyssal Omen slots) to
/// sub-pixel alignment across full-screen, STASH+sidebar, and tab-strip captures.
pub(super) fn align_poe2_abyss_grid(canvas: &RgbaImage) -> FixedGridAlignment {
    align_fixed_slot_grid(
        canvas,
        POE2_ABYSS_DEDICATED_SLOTS,
        &[],
        POE2_ABYSS_SLOT_SIZE,
        0.006,
        true,
    )
}

/// Classifies whether a cropped PoE 2 dedicated tab slot (Currency / Essence) is occupied vs
/// showing an empty ghost silhouette or a hover tooltip overlay (`ALT INSPECT / USE / CTRL`).
pub(super) fn is_currency_slot_occupied(patch: &RgbaImage) -> bool {
    let pw = patch.width() as usize;
    let ph = patch.height() as usize;
    let total = pw * ph;
    if total == 0 {
        return false;
    }

    let mut navy_cnt = 0usize;
    let mut hover_green_cnt = 0usize;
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
        // Cursor-hovered occupied slot uses a dark forest-green highlight interior
        if p[0] < 44 && (24..=92).contains(&p[1]) && p[2] < 52 && (p[1] as i32 - p[0] as i32) >= 8 {
            hover_green_cnt += 1;
        }
        if vmax > 105 {
            bright_cnt += 1;
        }
        if idx / pw < tl_h
            && idx % pw < tl_w
            && vmax >= 175
            && u32::from(vmax - vmin) * 100 <= u32::from(vmax) * 35
        {
            tl_white += 1;
        }
    }

    let navy_frac = navy_cnt as f32 / total as f32;
    let green_frac = hover_green_cnt as f32 / total as f32;
    let bright_frac = bright_cnt as f32 / total as f32;
    (navy_frac >= 0.06 || green_frac >= 0.06) && (bright_frac >= 0.035 || tl_white >= 2)
}

