use image::RgbaImage;
use std::sync::OnceLock;

/// Calibrated 8x12 PoE 2 Fontin stack-count digit templates `(aspect_ratio, [u8; 96])` for `0..=9`.
pub(super) const FONTIN_8X12_TEMPLATES: [(f32, [u8; 96]); 10] = [
    (0.719_f32, [0, 33, 56, 99, 114, 88, 52, 0, 16, 126, 163, 147, 151, 186, 175, 38, 86, 186, 120, 64, 64, 131, 228, 165, 190, 161, 48, 0, 0, 59, 200, 247, 255, 96, 19, 1, 1, 32, 132, 255, 255, 57, 4, 0, 0, 4, 59, 255, 255, 66, 7, 0, 0, 0, 49, 255, 255, 101, 21, 0, 0, 0, 49, 255, 255, 163, 44, 3, 3, 13, 81, 253, 226, 216, 67, 3, 3, 48, 156, 174, 139, 227, 127, 65, 65, 117, 189, 65, 0, 184, 246, 232, 232, 215, 106, 0]),
    (0.343_f32, [212, 219, 237, 250, 248, 233, 217, 213, 77, 88, 147, 209, 243, 240, 232, 230, 1, 14, 95, 183, 237, 241, 239, 238, 0, 13, 93, 180, 232, 237, 236, 236, 0, 14, 94, 182, 236, 241, 237, 236, 0, 13, 92, 177, 231, 237, 236, 235, 0, 13, 91, 175, 229, 236, 236, 236, 0, 13, 92, 177, 230, 237, 238, 238, 0, 13, 91, 176, 228, 234, 234, 234, 3, 15, 90, 172, 224, 231, 231, 231, 7, 17, 85, 162, 211, 218, 218, 218, 16, 25, 88, 160, 208, 216, 218, 218]),
    (0.500_f32, [0, 19, 49, 95, 82, 7, 0, 0, 191, 166, 135, 147, 165, 189, 163, 142, 234, 161, 68, 68, 116, 211, 224, 227, 128, 72, 0, 0, 54, 161, 219, 255, 0, 0, 0, 0, 50, 149, 209, 248, 0, 0, 0, 0, 70, 209, 213, 206, 0, 0, 0, 0, 79, 236, 121, 19, 0, 0, 12, 128, 166, 125, 53, 0, 0, 48, 115, 168, 143, 42, 14, 0, 79, 106, 138, 106, 62, 6, 0, 0, 206, 168, 115, 81, 64, 64, 64, 64, 255, 255, 255, 255, 255, 255, 255, 255]),
    (0.491_f32, [57, 66, 86, 96, 86, 64, 35, 18, 169, 165, 137, 129, 156, 214, 162, 102, 122, 102, 49, 31, 83, 213, 226, 213, 29, 25, 10, 13, 72, 211, 212, 186, 3, 1, 7, 81, 150, 213, 142, 63, 2, 2, 14, 124, 214, 234, 145, 58, 3, 2, 7, 58, 145, 231, 209, 172, 7, 4, 2, 3, 51, 171, 226, 250, 25, 15, 8, 7, 39, 136, 209, 255, 36, 23, 9, 4, 47, 161, 208, 233, 15, 24, 30, 32, 83, 204, 184, 147, 98, 127, 165, 203, 198, 153, 82, 18]),
    (0.649_f32, [0, 5, 2, 0, 69, 76, 0, 0, 5, 2, 0, 134, 230, 141, 0, 0, 1, 0, 79, 184, 247, 150, 3, 12, 0, 0, 147, 179, 213, 150, 9, 4, 0, 123, 104, 118, 198, 150, 5, 3, 8, 200, 65, 86, 198, 150, 1, 4, 111, 131, 36, 88, 200, 150, 0, 2, 236, 120, 92, 148, 221, 184, 76, 53, 218, 209, 209, 234, 250, 226, 166, 101, 102, 103, 108, 175, 232, 182, 58, 0, 0, 4, 2, 90, 201, 150, 0, 0, 1, 35, 13, 89, 202, 150, 0, 0]),
    (0.641_f32, [187, 202, 210, 201, 211, 213, 191, 175, 215, 163, 87, 80, 79, 82, 77, 66, 223, 135, 18, 9, 15, 17, 16, 5, 225, 170, 89, 89, 73, 46, 25, 0, 181, 185, 168, 182, 162, 120, 74, 32, 17, 22, 23, 81, 145, 225, 189, 143, 0, 5, 12, 16, 87, 208, 225, 218, 9, 14, 14, 3, 61, 154, 206, 233, 22, 15, 6, 4, 61, 160, 207, 237, 20, 7, 9, 4, 74, 198, 198, 193, 26, 38, 45, 57, 116, 197, 140, 95, 57, 90, 158, 211, 210, 124, 49, 0]),
    (0.798_f32, [0, 24, 70, 133, 155, 117, 70, 50, 10, 78, 167, 140, 59, 29, 62, 98, 30, 154, 158, 61, 33, 12, 29, 24, 92, 192, 112, 32, 61, 41, 33, 8, 166, 215, 108, 61, 116, 106, 69, 12, 194, 222, 130, 48, 104, 152, 154, 46, 200, 215, 127, 24, 49, 120, 209, 139, 203, 198, 112, 21, 9, 69, 214, 196, 186, 179, 112, 26, 0, 51, 203, 178, 119, 163, 121, 49, 6, 58, 194, 115, 35, 149, 146, 89, 48, 101, 142, 16, 41, 130, 176, 143, 139, 127, 50, 10]),
    (0.565_f32, [253, 254, 255, 253, 225, 219, 219, 239, 59, 64, 74, 87, 81, 118, 190, 236, 0, 3, 20, 23, 57, 161, 159, 130, 0, 1, 22, 14, 70, 211, 131, 36, 0, 4, 27, 46, 98, 192, 96, 2, 0, 13, 34, 124, 157, 116, 44, 0, 0, 19, 38, 149, 163, 23, 4, 0, 5, 72, 128, 150, 121, 13, 6, 5, 12, 109, 187, 101, 43, 5, 12, 19, 57, 138, 198, 68, 3, 4, 17, 28, 142, 154, 149, 50, 6, 17, 18, 19, 210, 130, 52, 17, 7, 22, 17, 13]),
    (0.643_f32, [3, 66, 125, 161, 158, 115, 50, 0, 56, 199, 105, 33, 83, 174, 162, 0, 184, 235, 82, 3, 26, 114, 188, 0, 167, 236, 108, 34, 49, 102, 127, 0, 53, 189, 196, 156, 140, 115, 37, 0, 0, 94, 193, 224, 207, 138, 22, 0, 18, 113, 114, 155, 206, 199, 124, 7, 111, 152, 51, 52, 140, 218, 216, 47, 231, 94, 20, 0, 51, 159, 224, 92, 232, 92, 35, 22, 30, 101, 206, 92, 197, 151, 67, 33, 60, 129, 164, 0, 0, 186, 224, 220, 224, 171, 32, 0]),
    (0.624_f32, [0, 0, 4, 76, 73, 0, 0, 0, 0, 187, 165, 150, 192, 195, 91, 0, 139, 187, 76, 23, 81, 180, 192, 0, 232, 153, 42, 0, 12, 99, 223, 85, 255, 161, 44, 0, 0, 80, 236, 154, 255, 208, 62, 0, 0, 80, 250, 228, 143, 222, 169, 103, 84, 143, 242, 187, 35, 82, 127, 102, 57, 108, 231, 125, 6, 26, 50, 42, 43, 122, 216, 47, 0, 0, 15, 14, 78, 187, 192, 17, 125, 101, 80, 116, 178, 177, 79, 0, 29, 58, 92, 99, 99, 89, 44, 0]),
];

/// Calibrated 8x12 PoE 2 Fontin `'K'` suffix template for abbreviated stack counts (`49.5K`, `12K`).
pub(super) const FONTIN_8X12_K: (f32, [u8; 96]) = (
    0.636_f32,
    [
        249, 64, 7, 0, 0, 61, 199, 214,
        254, 165, 45, 0, 0, 78, 215, 71,
        255, 185, 52, 0, 89, 178, 104, 11,
        255, 132, 32, 101, 160, 100, 22, 0,
        255, 90, 124, 156, 101, 21, 0, 0,
        255, 174, 223, 136, 25, 0, 0, 0,
        255, 198, 233, 178, 66, 0, 0, 0,
        255, 100, 147, 224, 173, 48, 0, 0,
        255, 50, 33, 151, 219, 146, 12, 0,
        255, 61, 5, 76, 188, 204, 76, 0,
        255, 93, 17, 0, 99, 234, 213, 32,
        255, 167, 46, 0, 6, 89, 255, 255,
    ],
);

fn normalize_8x12(tmpl: &[u8; 96]) -> [f32; 96] {
    let mut t_sum = 0.0_f32;
    for &b in tmpl {
        t_sum += b as f32 * (1.0 / 255.0);
    }
    let t_mean = t_sum * (1.0 / 96.0);
    let mut unit = [0.0_f32; 96];
    let mut t_sq = 0.0_f32;
    for i in 0..96 {
        let tv = tmpl[i] as f32 * (1.0 / 255.0) - t_mean;
        unit[i] = tv;
        t_sq += tv * tv;
    }
    let inv_t_norm = 1.0 / t_sq.sqrt().max(1e-5);
    for v in &mut unit {
        *v *= inv_t_norm;
    }
    unit
}

fn normalized_fontin_templates() -> &'static [(f32, [f32; 96]); 10] {
    static NORM: OnceLock<[(f32, [f32; 96]); 10]> = OnceLock::new();
    NORM.get_or_init(|| {
        let mut out = [(0.0_f32, [0.0_f32; 96]); 10];
        for (idx, &(t_asp, ref tmpl)) in FONTIN_8X12_TEMPLATES.iter().enumerate() {
            out[idx] = (t_asp, normalize_8x12(tmpl));
        }
        out
    })
}

fn normalized_fontin_k() -> &'static (f32, [f32; 96]) {
    static NORM_K: OnceLock<(f32, [f32; 96])> = OnceLock::new();
    NORM_K.get_or_init(|| (FONTIN_8X12_K.0, normalize_8x12(&FONTIN_8X12_K.1)))
}

struct GlyphMatch {
    digit: u32,
    score: f32,
    k_score: f32,
    y0: usize,
    y1: usize,
}

fn match_fontin_glyph_crop(
    band: &[f32],
    bw: usize,
    bh: usize,
    xa: usize,
    xb: usize,
) -> Option<GlyphMatch> {
    if xb <= xa + 1 || xb > bw {
        return None;
    }
    let gw = xb - xa;
    // Measure total vertical extent and tallest contiguous vertical ink run. If a full-height
    // glyph (`>= 60%` of band height) is separated by a blank row from <= 3 rows of disconnected
    // item-artwork noise (e.g. Artificer's Orb rim), trim the disconnected speck.
    let mut all_y0 = bh;
    let mut all_y1 = 0usize;
    let mut best_y0 = 0usize;
    let mut best_y1 = 0usize;
    let mut active_rows = 0usize;
    let mut cur_start: Option<usize> = None;
    for y in 0..bh {
        let mut rmax = 0.0_f32;
        for x in xa..xb {
            rmax = rmax.max(band[y * bw + x]);
        }
        if rmax > 0.15 {
            active_rows += 1;
            if y < all_y0 {
                all_y0 = y;
            }
            if y + 1 > all_y1 {
                all_y1 = y + 1;
            }
            if cur_start.is_none() {
                cur_start = Some(y);
            }
        } else if let Some(s) = cur_start.take() {
            if (y - s) > (best_y1 - best_y0) {
                best_y0 = s;
                best_y1 = y;
            }
        }
    }
    if let Some(s) = cur_start {
        if (bh - s) > (best_y1 - best_y0) {
            best_y0 = s;
            best_y1 = bh;
        }
    }
    let best_len = best_y1.saturating_sub(best_y0);
    let other_rows = active_rows.saturating_sub(best_len);
    let (y0, y1) = if best_len * 100 >= bh * 60 && other_rows > 0 && other_rows <= 3 {
        (best_y0, best_y1)
    } else {
        (all_y0, all_y1)
    };
    if y1 <= y0 + 3 {
        return None;
    }
    let raw_gh = y1 - y0;

    // Prune tiny disconnected bottom-corner glow specks (e.g. bright blue/purple rune rings
    // sitting below the bottom-left of a Fontin `1`, which otherwise widen `gx0` and skew `1`
    // toward `3`). Real Fontin digits are 8-connected strokes or have serifs in the upper body.
    let mut clean = vec![0.0_f32; gw * raw_gh];
    for ly in 0..raw_gh {
        for lx in 0..gw {
            clean[ly * gw + lx] = band[(y0 + ly) * bw + (xa + lx)];
        }
    }
    let mut labels = vec![0u16; gw * raw_gh];
    let mut comp_stats: Vec<(usize, usize, usize, usize, usize)> = Vec::new(); // (area, min_x, max_x, min_y, max_y)
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for ly in 0..raw_gh {
        for lx in 0..gw {
            let idx = ly * gw + lx;
            if labels[idx] != 0 || clean[idx] <= 0.25 {
                continue;
            }
            let cid = (comp_stats.len() + 1) as u16;
            labels[idx] = cid;
            stack.push((lx, ly));
            let (mut area, mut c_x0, mut c_x1, mut c_y0, mut c_y1) = (0usize, lx, lx, ly, ly);
            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                c_x0 = c_x0.min(cx);
                c_x1 = c_x1.max(cx);
                c_y0 = c_y0.min(cy);
                c_y1 = c_y1.max(cy);
                for dy in -1isize..=1 {
                    let ny = cy as isize + dy;
                    if ny < 0 || ny >= raw_gh as isize {
                        continue;
                    }
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx as isize + dx;
                        if nx < 0 || nx >= gw as isize {
                            continue;
                        }
                        let nidx = ny as usize * gw + nx as usize;
                        if labels[nidx] == 0 && clean[nidx] > 0.25 {
                            labels[nidx] = cid;
                            stack.push((nx as usize, ny as usize));
                        }
                    }
                }
            }
            comp_stats.push((area, c_x0, c_x1, c_y0, c_y1));
        }
    }

    let mut sub_x0 = 0usize;
    let mut sub_x1 = gw;
    let mut sub_y0 = 0usize;
    let mut sub_y1 = raw_gh;
    if comp_stats.len() >= 2 {
        let main_area = comp_stats.iter().map(|c| c.0).max().unwrap_or(0);
        let mut dropped_any = false;
        for (i, &(area, _, _, cy0, _)) in comp_stats.iter().enumerate() {
            if area * 5 <= main_area && cy0 * 100 >= raw_gh * 60 {
                let cid = (i + 1) as u16;
                for (px_i, &lbl) in labels.iter().enumerate() {
                    if lbl == cid {
                        clean[px_i] = 0.0;
                    }
                }
                dropped_any = true;
            }
        }
        if dropped_any {
            let (mut tx0, mut tx1, mut ty0, mut ty1) = (gw, 0usize, raw_gh, 0usize);
            for ly in 0..raw_gh {
                for lx in 0..gw {
                    if clean[ly * gw + lx] > 0.22 {
                        tx0 = tx0.min(lx);
                        tx1 = tx1.max(lx + 1);
                        ty0 = ty0.min(ly);
                        ty1 = ty1.max(ly + 1);
                    }
                }
            }
            if tx1 > tx0 && ty1 > ty0 + 3 {
                sub_x0 = tx0;
                sub_x1 = tx1;
                sub_y0 = ty0;
                sub_y1 = ty1;
            }
        }
    }

    let c_gw = sub_x1 - sub_x0;
    let gh = sub_y1 - sub_y0;
    let y0 = y0 + sub_y0;
    let y1 = y0 + gh;
    let asp = c_gw as f32 / gh as f32;

    // Bilinear resample glyph slice onto canonical 8x12 grid
    let mut g = [0.0_f32; 96];
    for ty in 0..12usize {
        let fy = ((ty as f32 + 0.5) * gh as f32 / 12.0 - 0.5).clamp(0.0, (gh - 1) as f32);
        let iy0 = fy.floor() as usize;
        let iy1 = (iy0 + 1).min(gh - 1);
        let wy = fy - iy0 as f32;
        for tx in 0..8usize {
            let fx = ((tx as f32 + 0.5) * c_gw as f32 / 8.0 - 0.5).clamp(0.0, (c_gw - 1) as f32);
            let ix0 = fx.floor() as usize;
            let ix1 = (ix0 + 1).min(c_gw - 1);
            let wx = fx - ix0 as f32;
            let v00 = clean[(sub_y0 + iy0) * gw + (sub_x0 + ix0)];
            let v10 = clean[(sub_y0 + iy0) * gw + (sub_x0 + ix1)];
            let v01 = clean[(sub_y0 + iy1) * gw + (sub_x0 + ix0)];
            let v11 = clean[(sub_y0 + iy1) * gw + (sub_x0 + ix1)];
            let top = v00 * (1.0 - wx) + v10 * wx;
            let bot = v01 * (1.0 - wx) + v11 * wx;
            g[ty * 8 + tx] = top * (1.0 - wy) + bot * wy;
        }
    }

    let templates = normalized_fontin_templates();
    let &(k_asp, ref k_unit) = normalized_fontin_k();

    let score_grid = |grid: &[f32; 96]| -> (u32, f32, f32) {
        let mut best_sc = f32::NEG_INFINITY;
        let mut best_d = 0u32;
        let mut best_k = f32::NEG_INFINITY;
        // Allow `dx = -1` strictly for digit `4` whose thin right crossbar tip can clip off the
        // run edge (shifting its vertical stem onto cols 6-7), without letting `dx` inflate
        // false-positive specular artwork scores on other digits.
        const SHIFTS: &[(i32, i32)] = &[(0, 0), (0, -1), (0, 1), (-1, 0)];
        for &(dx, dy) in SHIFTS {
            let mut gs = [0.0_f32; 96];
            let mut g_sum = 0.0_f32;
            for ty in 0..12usize {
                let sy = ty as i32 - dy;
                if (0..12).contains(&sy) {
                    let src_off = sy as usize * 8;
                    let dst_off = ty * 8;
                    for tx in 0..8usize {
                        let sx = tx as i32 - dx;
                        if (0..8).contains(&sx) {
                            let v = grid[src_off + sx as usize];
                            gs[dst_off + tx] = v;
                            g_sum += v;
                        }
                    }
                }
            }
            let g_mean = g_sum * (1.0 / 96.0);
            let mut g_sq = 0.0_f32;
            for v in &mut gs {
                let d = *v - g_mean;
                *v = d;
                g_sq += d * d;
            }
            let inv_g_norm = 1.0 / g_sq.sqrt().max(1e-5);
            for v in &mut gs {
                *v *= inv_g_norm;
            }
            let shift_pen = (dx.unsigned_abs() + dy.unsigned_abs()) as f32 * 0.02;

            for (digit_idx, &(t_asp, ref t_unit)) in templates.iter().enumerate() {
                if dx != 0 && digit_idx != 4 {
                    continue;
                }
                let mut ncc = 0.0_f32;
                for i in 0..96 {
                    ncc += gs[i] * t_unit[i];
                }
                let sc = ncc - (asp - t_asp).abs() * 0.25 - shift_pen;
                if sc > best_sc {
                    best_sc = sc;
                    best_d = digit_idx as u32;
                }
            }

            if dx == 0 {
                let mut k_ncc = 0.0_f32;
                for i in 0..96 {
                    k_ncc += gs[i] * k_unit[i];
                }
                let k_sc = k_ncc - (asp - k_asp).abs() * 0.25 - shift_pen;
                if k_sc > best_k {
                    best_k = k_sc;
                }
            }
        }
        (best_d, best_sc, best_k)
    };

    let (mut best_d, mut best_sc, mut best_k) = score_grid(&g);

    // Thin 1px Fontin strokes (e.g. 1440p/4K captures downscaled to ~1024px) have lower fill density
    // than native 1080p bold strokes; gently thicken thin glyphs horizontally and take the cleaner match.
    let raw_mean = g.iter().sum::<f32>() / 96.0;
    if raw_mean < 0.29 {
        let mut g_thick = [0.0_f32; 96];
        for ty in 0..12usize {
            let row = ty * 8;
            for tx in 0..8usize {
                let mut v = g[row + tx];
                if tx > 0 {
                    v = v.max(g[row + tx - 1] * 0.58);
                }
                if tx + 1 < 8 {
                    v = v.max(g[row + tx + 1] * 0.58);
                }
                g_thick[row + tx] = v;
            }
        }
        let (td, tsc, tk) = score_grid(&g_thick);
        if tsc - 0.03 > best_sc {
            best_d = td;
            best_sc = tsc - 0.03;
        }
        if tk - 0.03 > best_k {
            best_k = tk - 0.03;
        }
    }
    Some(GlyphMatch {
        digit: best_d,
        score: best_sc,
        k_score: best_k,
        y0,
        y1,
    })
}

/// Checks whether a trailing glyph's vertical bounds `(y0, y1)` sit consistently on the text
/// band's baseline rather than being bright upper-half item artwork (Chaos Orb forehead,
/// Crest shield rim, Gemcutter's Prism tip). Anchored to the band height `bh` and `exp_h` so a
/// bright highlight touching the bottom of digit 1 can never cause valid trailing digits to drop.
#[inline]
fn glyph_aligns_with_ref(y0: usize, y1: usize, ref_y0: usize, ref_y1: usize, exp_h: usize) -> bool {
    let ref_h = ref_y1.saturating_sub(ref_y0).clamp(5, exp_h.max(5));
    let gh = y1.saturating_sub(y0);
    let expected_bot = (ref_y0 + ref_h).min(ref_y1);
    // Fontin ascenders (`6`, `8`) rise ~25-28% of cap height above `0`/`1`/`2`; scale tolerance with `exp_h`.
    let max_y_diff = ((exp_h as f32 * 0.30).round() as usize).max(3);
    gh * 100 >= ref_h * 65 && y0.abs_diff(ref_y0) <= max_y_diff && y1 + max_y_diff >= expected_bot
}

/// Detects a small Fontin decimal dot `.` sitting on the bottom baseline of the text band
/// (e.g. `49.5K` on PoE 2 Verisium / high-stack currency slots).
fn is_baseline_decimal_dot(
    band: &[f32],
    bw: usize,
    bh: usize,
    xa: usize,
    xb: usize,
    ref_y0: usize,
    ref_y1: usize,
) -> bool {
    let gw = xb.saturating_sub(xa);
    if gw == 0 || gw > 4 {
        return false;
    }
    let mut y0 = bh;
    let mut y1 = 0usize;
    let mut peak = 0.0_f32;
    for y in 0..bh {
        for x in xa..xb {
            let v = band[y * bw + x];
            if v > 0.22 {
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
                peak = peak.max(v);
            }
        }
    }
    if y1 <= y0 || peak < 0.45 {
        return false;
    }
    let gh = y1 - y0;
    let ref_h = ref_y1.saturating_sub(ref_y0).max(5);
    let min_dot_y = ref_y0 + (ref_h * 55) / 100;
    gh <= 4 && y0 >= min_dot_y && y1 <= ref_y1 + 2
}

/// Reads the top-left white Fontin stack count inside one slot patch, returning
/// `(quantity, uncertain, has_badge)`.
///
/// Supports integers (`1`..`99999`), abbreviated `K` stacks (`12K`, `49.5K`), and distinguishes
/// genuine `x1` stackable items (`has_badge = true`) from unstacked non-currency items such as
/// Waystones, gear, and Inscribed Ultimatums (`has_badge = false`).
pub(super) fn read_slot_stack_count_ex(slot_patch: &RgbaImage) -> (u32, bool, bool) {
    let sw = slot_patch.width() as usize;
    let sh = slot_patch.height() as usize;
    if sw < 14 || sh < 14 {
        return (1, true, false);
    }

    let y_lo = ((sh as f32 * 0.06).round() as usize).max(2).min(sh - 1);
    let y_hi = ((sh as f32 * 0.44).round() as usize).min(sh);
    let x_lo = ((sw as f32 * 0.04).round() as usize).max(2).min(sw - 1);
    let x_hi = ((sw as f32 * 0.95).round() as usize).min(sw);
    if y_hi <= y_lo + 4 || x_hi <= x_lo + 4 {
        return (1, true, false);
    }
    let rw = x_hi - x_lo;
    let rh = y_hi - y_lo;

    let mut lum = vec![0.0_f32; rw * rh];
    let mut vmin_arr = vec![0.0_f32; rw * rh];
    let mut chroma_arr = vec![0.0_f32; rw * rh];
    for y in 0..rh {
        for x in 0..rw {
            let p = slot_patch.get_pixel((x_lo + x) as u32, (y_lo + y) as u32);
            let idx = y * rw + x;
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            lum[idx] = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            vmin_arr[idx] = vmin as f32;
            chroma_arr[idx] = (vmax - vmin) as f32;
        }
    }

    // Separable 5x5 local minimum luminance (detects dark drop shadow around crisp Fontin strokes)
    let mut tmp_min = vec![255.0_f32; rw * rh];
    for y in 0..rh {
        let row = y * rw;
        for x in 0..rw {
            let xa = x.saturating_sub(2);
            let xb = (x + 2).min(rw - 1);
            let mut m = 255.0_f32;
            for nx in xa..=xb {
                m = m.min(lum[row + nx]);
            }
            tmp_min[row + x] = m;
        }
    }
    let mut ink = vec![0.0_f32; rw * rh];
    let mut core = vec![false; rw * rh];
    for y in 0..rh {
        let ya = y.saturating_sub(2);
        let yb = (y + 2).min(rh - 1);
        for x in 0..rw {
            let mut lmin = 255.0_f32;
            for ny in ya..=yb {
                lmin = lmin.min(tmp_min[ny * rw + x]);
            }
            let idx = y * rw + x;
            let chroma = chroma_arr[idx];
            if (lum[idx] - lmin) >= 62.0 && lmin < 105.0 && chroma <= 44.0 {
                let chroma_scale = if chroma <= 26.0 {
                    1.0_f32
                } else {
                    ((44.0 - chroma) / 18.0).clamp(0.0, 1.0)
                };
                let v = ((vmin_arr[idx] - 136.0) / 95.0).clamp(0.0, 1.0) * chroma_scale;
                ink[idx] = v;
                if vmin_arr[idx] >= 182.0 && chroma <= 30.0 {
                    core[idx] = true;
                }
            }
        }
    }

    // Lock vertical text baseline window onto the crisp white Fontin `core` pixels so faint or
    // warm-tinted orb artwork (Exalted/Divine forehead/chin) cannot drag the window downward.
    // Never slide the top of the window past the first row containing crisp white `core` strokes
    // across `left_w` (covering both 1st and 2nd digits so pairs like `26` or `38` where a tall
    // ascender `6`/`8` follows a shorter digit never lose their top hook to lower orb highlights).
    let exp_h = ((sh as f32 * 0.205).round() as usize).clamp(6, rh);
    let left_w = ((rw as f32 * 0.36).round() as usize).clamp(6, rw);
    let mut max_yy = ((sh as f32 * 0.11).round() as usize)
        .max(5)
        .min(rh.saturating_sub(exp_h));
    if let Some(first_core_y) = (0..=max_yy).find(|&r| {
        let row_off = r * rw;
        (0..left_w).filter(|&x| core[row_off + x]).count() >= 2
    }) {
        max_yy = max_yy.min(first_core_y);
    }
    let mut best_y = 0usize;
    let mut best_s = -1.0_f32;
    let mut best_raw_ink = 0.0_f32;
    for yy in 0..=max_yy {
        let mut s = 0.0_f32;
        let mut raw_ink = 0.0_f32;
        for r in yy..(yy + exp_h) {
            let row_off = r * rw;
            for x in 0..left_w {
                let v = ink[row_off + x];
                raw_ink += v;
                if core[row_off + x] {
                    s += v + 1.0;
                } else {
                    s += v * 0.25;
                }
            }
        }
        let biased = s - yy as f32 * 0.15;
        if biased > best_s {
            best_s = biased;
            best_y = yy;
            best_raw_ink = raw_ink;
        }
    }
    if best_raw_ink < 1.2 {
        return (1, false, false);
    }

    let mut ty0 = best_y;
    let mut ty1 = (best_y + exp_h - 1).min(rh - 1);
    if ty0 > 0 && (0..left_w).any(|x| ink[(ty0 - 1) * rw + x] >= 0.42) {
        ty0 -= 1;
    }
    // Extend `ty1` downward ONLY when a crisp white stroke continues through 3 consecutive rows
    // `(ty1 - 1) -> ty1 -> (ty1 + 1)` across up to the first 3 digits (`0..ext_w`).
    // On standard slots (`sh >= 56`), require vertical continuity (`same column x` or at most 1px
    // curve shift on the final row) so diagonal glowing rune rings below `1` never trigger extension,
    // while genuine descenders (`9` in `69`) extend cleanly. On compact slots (`sh < 56`, e.g.
    // displaced 50x48 Augment runes whose Fontin digits remain 12px tall), allow 8-connected
    // extension up to 2 rows.
    let ext_w = ((rw as f32 * 0.55).round() as usize).clamp(left_w, rw);
    let max_ext = if sh < 56 { 2 } else { 1 };
    for _ in 0..max_ext {
        if ty1 + 1 >= rh || ty1 == 0 {
            break;
        }
        let connected = if sh < 56 {
            (0..left_w).any(|x| {
                if ink[(ty1 + 1) * rw + x] < 0.42 {
                    return false;
                }
                let xa = x.saturating_sub(1);
                let xb = (x + 1).min(left_w - 1);
                (xa..=xb).any(|px| {
                    if !(core[ty1 * rw + px] || ink[ty1 * rw + px] >= 0.50) {
                        return false;
                    }
                    let pa = px.saturating_sub(1);
                    let pb = (px + 1).min(left_w - 1);
                    (pa..=pb)
                        .any(|p2| core[(ty1 - 1) * rw + p2] || ink[(ty1 - 1) * rw + p2] >= 0.50)
                })
            })
        } else {
            (0..ext_w).any(|x| {
                if !core[(ty1 + 1) * rw + x] {
                    return false;
                }
                let xa = x.saturating_sub(1);
                let xb = (x + 1).min(ext_w - 1);
                (xa..=xb).any(|px| core[ty1 * rw + px] && core[(ty1 - 1) * rw + px])
            })
        };
        if connected {
            ty1 += 1;
        } else {
            break;
        }
    }
    let bh = ty1 - ty0 + 1;
    let bw = rw;
    if bh < 4 {
        return (1, false, false);
    }

    // Slice `ink` and `core` directly without copying band buffers
    let band = &ink[ty0 * rw..(ty1 + 1) * rw];
    let core_b = &core[ty0 * rw..(ty1 + 1) * rw];
    let mut col_sum = vec![0.0_f32; bw];
    let mut col_max = vec![0.0_f32; bw];
    for y in 0..bh {
        let row = &band[y * bw..(y + 1) * bw];
        for x in 0..bw {
            let v = row[x];
            col_sum[x] += v;
            if v > col_max[x] {
                col_max[x] = v;
            }
        }
    }

    let cols_8_connected = |x_prev: usize, x_cur: usize| -> bool {
        for y in 0..bh {
            if band[y * bw + x_cur] > 0.18 {
                let ya = y.saturating_sub(1);
                let yb = (y + 1).min(bh - 1);
                for py in ya..=yb {
                    if band[py * bw + x_prev] > 0.18 {
                        return true;
                    }
                }
            }
        }
        false
    };
    let max_gap = ((bh as f32 * 0.34).round() as usize).max(2);
    let start_limit = ((rw as f32 * 0.28).round() as usize).max(8);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut in_r = false;
    let mut r0 = 0usize;
    for x in 0..bw {
        let active = col_sum[x] >= 0.36 && col_max[x] >= 0.28;
        if active {
            if in_r && x > r0 && !cols_8_connected(x - 1, x) {
                runs.push((r0, x));
                r0 = x;
            } else if !in_r {
                if runs.is_empty() && x > start_limit {
                    break;
                }
                if let Some(&(_, prev_end)) = runs.last() {
                    if x.saturating_sub(prev_end) > max_gap {
                        break;
                    }
                }
                r0 = x;
                in_r = true;
            }
        } else if in_r {
            runs.push((r0, x));
            in_r = false;
        }
    }
    if in_r {
        runs.push((r0, bw));
    }

    let count_core = |xa: usize, xb: usize| -> usize {
        let mut c = 0usize;
        for y in 0..bh {
            for x in xa..xb {
                if core_b[y * bw + x] {
                    c += 1;
                }
            }
        }
        c
    };
    // Rejects solid neutral-white item artwork (such as Perfect Essence crystal spikes) that
    // pierces continuously past the bottom of the Fontin text baseline instead of ending on a dark
    // outline, while ignoring colored backgrounds such as blue rune rings directly below digits.
    let pierces_below_baseline = |xa: usize, xb: usize| -> bool {
        if ty1 + 2 >= rh || xb <= xa {
            return false;
        }
        let w = xb - xa;
        let mut bright_cols = 0usize;
        for x in xa..xb {
            let i1 = (ty1 + 1) * rw + x;
            let i2 = (ty1 + 2) * rw + x;
            if vmin_arr[i1] >= 140.0
                && chroma_arr[i1] <= 44.0
                && vmin_arr[i2] >= 140.0
                && chroma_arr[i2] <= 44.0
            {
                bright_cols += 1;
            }
        }
        bright_cols * 2 >= w && bright_cols >= 2
    };
    let min_core = (bh / 3).max(2);
    while let Some(&(a, b)) = runs.first() {
        let mut rows_active = 0usize;
        for y in 0..bh {
            if (a..b).any(|x| band[y * bw + x] > 0.18) {
                rows_active += 1;
            }
        }
        if b.saturating_sub(a) < 2
            || rows_active < ((bh as f32 * 0.45) as usize).max(4)
            || count_core(a, b) < min_core
        {
            runs.remove(0);
        } else {
            break;
        }
    }
    if runs.is_empty() {
        return (1, false, false);
    }

    let single_max_w = ((bh as f32 * 0.74).round() as usize).max(8);
    let split_max_w = ((bh as f32 * 0.78).round() as usize).max(7);
    let mut digits: Vec<u32> = Vec::with_capacity(6);
    let mut min_sc = 1.0_f32;
    let mut ref_bounds: Option<(usize, usize)> = None;
    let mut dot_digit_idx: Option<usize> = None;
    let mut saw_k = false;

    for (a, b) in runs {
        if digits.len() >= 6 || saw_k {
            break;
        }
        let w_run = b.saturating_sub(a);
        if w_run == 0 {
            continue;
        }

        // Check for a low-baseline decimal point `.` (e.g. `49.5K`) once at least one digit is matched
        if let Some((ry0, ry1)) = ref_bounds {
            if dot_digit_idx.is_none() && is_baseline_decimal_dot(band, bw, bh, a, b, ry0, ry1) {
                dot_digit_idx = Some(digits.len());
                continue;
            }
        }

        if w_run < 2 {
            continue;
        }

        let mut try_split = w_run > single_max_w;
        let mut first_fallback: Option<GlyphMatch> = None;
        if !try_split {
            if count_core(a, b) < min_core {
                if !digits.is_empty() {
                    break;
                }
                continue;
            }
            if let Some(m) = match_fontin_glyph_crop(band, bw, bh, a, b) {
                if let Some((ry0, ry1)) = ref_bounds {
                    if !glyph_aligns_with_ref(m.y0, m.y1, ry0, ry1, exp_h) {
                        if w_run >= 8 {
                            try_split = true;
                        } else {
                            break;
                        }
                    } else if m.k_score >= 0.50 && m.k_score > m.score + 0.04 {
                        saw_k = true;
                        min_sc = min_sc.min(m.k_score);
                        break;
                    } else if m.score >= 0.55 && !pierces_below_baseline(a, b) {
                        digits.push(m.digit);
                        min_sc = min_sc.min(m.score);
                    } else if w_run >= 8 {
                        try_split = true;
                    } else {
                        break;
                    }
                } else if m.score >= 0.34 {
                    // When a wide first-digit run (`w_run >= 8`) has a weak score (`< 0.56`), bright
                    // item highlights may be touching the digit's right edge (e.g. Armourer's Scrap).
                    // Try splitting off the highlight and fall back to `m` only if splitting fails.
                    if w_run >= 6 && m.score < 0.56 {
                        try_split = true;
                        first_fallback = Some(m);
                    } else {
                        digits.push(m.digit);
                        min_sc = min_sc.min(m.score);
                        ref_bounds = Some((m.y0, m.y1));
                    }
                } else if w_run >= 6 {
                    try_split = true;
                }
            } else if w_run >= 6 {
                try_split = true;
            } else if !digits.is_empty() {
                break;
            }
        }

        if try_split {
            // Wide run: touching digits or a digit touching faint specular highlight pixels
            let mut cur = a;
            while cur + 1 < b && digits.len() < 6 && !saw_k {
                let rem = b - cur;
                if cur > a && rem <= single_max_w {
                    if let Some((ry0, ry1)) = ref_bounds {
                        if dot_digit_idx.is_none()
                            && is_baseline_decimal_dot(band, bw, bh, cur, b, ry0, ry1)
                        {
                            dot_digit_idx = Some(digits.len());
                            break;
                        }
                    }
                    if count_core(cur, b) < min_core {
                        break;
                    }
                    if let Some(m) = match_fontin_glyph_crop(band, bw, bh, cur, b) {
                        if let Some((ry0, ry1)) = ref_bounds {
                            if glyph_aligns_with_ref(m.y0, m.y1, ry0, ry1, exp_h) {
                                if m.k_score >= 0.50 && m.k_score > m.score + 0.04 {
                                    saw_k = true;
                                    min_sc = min_sc.min(m.k_score);
                                    break;
                                }
                                if m.score >= 0.55 && !pierces_below_baseline(cur, b) {
                                    digits.push(m.digit);
                                    min_sc = min_sc.min(m.score);
                                    break;
                                }
                            }
                        } else if m.score >= 0.34 {
                            digits.push(m.digit);
                            min_sc = min_sc.min(m.score);
                            ref_bounds = Some((m.y0, m.y1));
                            break;
                        }
                    }
                    if rem < 8 {
                        break;
                    }
                }

                // Wide run: touching digits or a digit touching faint specular highlight pixels
                let mut best_next: Option<(f32, f32, Option<u32>, usize, usize, usize)> = None;
                let max_sx = if col_sum[cur] < 1.35 && cur + 2 < b {
                    cur + 1
                } else {
                    cur
                };
                for sx in cur..=max_sx {
                    let srem = b - sx;
                    let max_w = srem.min(split_max_w);
                    for ww in 2..=max_w {
                        let ex = sx + ww;
                        if count_core(sx, ex) < min_core {
                            continue;
                        }
                        if ref_bounds.is_some() {
                            // Never carve a fake trailing digit (especially `1`) out of a solid
                            // crystal/highlight mass where the cut boundary has no valley or the
                            // mass pierces straight below the Fontin text baseline.
                            if ex < b && col_sum[ex] >= bh as f32 * 0.38 {
                                continue;
                            }
                            if pierces_below_baseline(sx, ex) {
                                continue;
                            }
                        }
                        if let Some(m) = match_fontin_glyph_crop(band, bw, bh, sx, ex) {
                            if let Some((ry0, ry1)) = ref_bounds {
                                if !glyph_aligns_with_ref(m.y0, m.y1, ry0, ry1, exp_h) {
                                    continue;
                                }
                            }
                            let valley = if ex < b {
                                0.08 * (1.0 - (col_sum[ex] / (bh as f32 * 0.45).max(1.0)).min(1.0))
                            } else {
                                0.0
                            };
                            let is_k = ref_bounds.is_some()
                                && m.k_score >= 0.50
                                && m.k_score > m.score + 0.04;
                            let base_sc = if is_k { m.k_score } else { m.score };
                            let tot = base_sc + valley - (sx - cur) as f32 * 0.02;
                            if best_next.is_none_or(|bn| tot > bn.0) {
                                best_next = Some((
                                    tot,
                                    base_sc,
                                    if is_k { None } else { Some(m.digit) },
                                    ex,
                                    m.y0,
                                    m.y1,
                                ));
                            }
                        }
                    }
                }
                let thr = if digits.is_empty() { 0.34 } else { 0.54 };
                let Some((_, sc, d_opt, ex, gy0, gy1)) = best_next else {
                    break;
                };
                if sc < thr {
                    break;
                }
                match d_opt {
                    None => {
                        saw_k = true;
                        min_sc = min_sc.min(sc);
                        break;
                    }
                    Some(d) => {
                        digits.push(d);
                        min_sc = min_sc.min(sc);
                        if ref_bounds.is_none() {
                            ref_bounds = Some((gy0, gy1));
                        }
                    }
                }
                cur = ex;
                if cur < b && col_sum[cur] < (bh as f32 * 0.12).max(0.50) {
                    cur += 1;
                }
            }
            if digits.is_empty() {
                if let Some(fb) = first_fallback {
                    digits.push(fb.digit);
                    min_sc = min_sc.min(fb.score);
                    ref_bounds = Some((fb.y0, fb.y1));
                }
            }
        }
    }

    if digits.is_empty() || (digits.len() == 1 && !saw_k && min_sc < 0.37) {
        return (1, true, false);
    }

    let value: u32 = if saw_k {
        if let Some(d_idx) = dot_digit_idx {
            let int_digits = &digits[..d_idx.min(digits.len())];
            let frac_digits = &digits[d_idx.min(digits.len())..];
            let mut int_val = 0u64;
            for &d in int_digits {
                int_val = int_val.saturating_mul(10).saturating_add(u64::from(d));
            }
            let mut scaled = int_val.saturating_mul(1000);
            let mut mult = 100u64;
            for &d in frac_digits.iter().take(3) {
                scaled = scaled.saturating_add(u64::from(d).saturating_mul(mult));
                mult /= 10;
            }
            scaled.min(9_999_999) as u32
        } else {
            let mut int_val = 0u64;
            for &d in &digits {
                int_val = int_val.saturating_mul(10).saturating_add(u64::from(d));
            }
            int_val.saturating_mul(1000).min(9_999_999) as u32
        }
    } else {
        // Without a `K` suffix, any tiny baseline speck between runs was not a decimal point:
        // keep all valid matched digits intact.
        let mut int_val = 0u32;
        for &d in &digits {
            int_val = int_val.saturating_mul(10).saturating_add(d);
        }
        int_val
    };

    if value == 0 {
        (1, true, true)
    } else {
        (value.min(9_999_999), min_sc < 0.58, true)
    }
}

/// Reads the top-left white Fontin stack count inside one slot patch using local-contrast white-ink
/// extraction and calibrated 8x12 Fontin digit templates (`0..=9`, plus decimal + `K` suffix).
/// Returns `(quantity, uncertain)`. Defaults to `(1, false)` when no clear stack badge exists.
pub fn read_slot_stack_count(slot_patch: &RgbaImage) -> (u32, bool) {
    let (qty, uncertain, _) = read_slot_stack_count_ex(slot_patch);
    (qty, uncertain)
}

/// Detects the white Roman numeral tier badge (`II` -> `Some(2)`, `III` -> `Some(3)`) in the
/// bottom-right corner of tiered PoE 2 Currency orbs (`Transmutation`, `Augmentation`, `Regal`,
/// `Exalted`, `Chaos`) so Normal 12x12 tabs never confuse base orbs with Greater/Perfect tiers.
pub(super) fn detect_bottom_right_tier_badge(slot_patch: &RgbaImage) -> Option<u8> {
    let sw = slot_patch.width() as usize;
    let sh = slot_patch.height() as usize;
    if sw < 24 || sh < 24 {
        return None;
    }
    let x0 = (sw as f32 * 0.60).round() as usize;
    let x1 = (sw as f32 * 0.96).round() as usize;
    let y0 = (sh as f32 * 0.64).round() as usize;
    let y1 = (sh as f32 * 0.95).round() as usize;
    if x1 <= x0 + 4 || y1 <= y0 + 5 {
        return None;
    }
    let rw = x1 - x0;
    let rh = y1 - y0;
    let mut col_hits = vec![0usize; rw];
    for y in 0..rh {
        for (x, hits) in col_hits.iter_mut().enumerate() {
            let p = slot_patch.get_pixel((x0 + x) as u32, (y0 + y) as u32);
            let vmax = p[0].max(p[1]).max(p[2]);
            let vmin = p[0].min(p[1]).min(p[2]);
            if vmin >= 185 && (vmax - vmin) <= 36 {
                *hits += 1;
            }
        }
    }
    let min_bar_h = ((rh as f32 * 0.42).round() as usize).max(4);
    let mut bars = 0u8;
    let mut in_bar = false;
    let mut bar_w = 0usize;
    for &h in &col_hits {
        if h >= min_bar_h {
            if !in_bar {
                in_bar = true;
                bar_w = 1;
            } else {
                bar_w += 1;
            }
        } else if in_bar {
            if bar_w <= 4 {
                bars = bars.saturating_add(1);
            }
            in_bar = false;
        }
    }
    if in_bar && bar_w <= 4 {
        bars = bars.saturating_add(1);
    }
    match bars {
        2 => Some(2),
        3 => Some(3),
        _ => None,
    }
}
