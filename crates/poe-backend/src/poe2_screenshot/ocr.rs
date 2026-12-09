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

fn normalized_fontin_templates() -> &'static [(f32, [f32; 96]); 10] {
    static NORM: OnceLock<[(f32, [f32; 96]); 10]> = OnceLock::new();
    NORM.get_or_init(|| {
        let mut out = [(0.0_f32, [0.0_f32; 96]); 10];
        for (idx, &(t_asp, ref tmpl)) in FONTIN_8X12_TEMPLATES.iter().enumerate() {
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
            out[idx] = (t_asp, unit);
        }
        out
    })
}

fn match_fontin_glyph_crop(
    band: &[f32],
    bw: usize,
    bh: usize,
    xa: usize,
    xb: usize,
) -> Option<(u32, f32)> {
    if xb <= xa + 1 || xb > bw {
        return None;
    }
    let gw = xb - xa;
    let mut y0 = bh;
    let mut y1 = 0usize;
    for y in 0..bh {
        let mut rmax = 0.0_f32;
        for x in xa..xb {
            rmax = rmax.max(band[y * bw + x]);
        }
        if rmax > 0.15 {
            if y < y0 {
                y0 = y;
            }
            if y + 1 > y1 {
                y1 = y + 1;
            }
        }
    }
    if y1 <= y0 + 3 {
        return None;
    }
    let gh = y1 - y0;
    let asp = gw as f32 / gh as f32;

    // Bilinear resample glyph slice onto canonical 8x12 grid
    let mut g = [0.0_f32; 96];
    for ty in 0..12usize {
        let fy = ((ty as f32 + 0.5) * gh as f32 / 12.0 - 0.5).clamp(0.0, (gh - 1) as f32);
        let iy0 = fy.floor() as usize;
        let iy1 = (iy0 + 1).min(gh - 1);
        let wy = fy - iy0 as f32;
        for tx in 0..8usize {
            let fx = ((tx as f32 + 0.5) * gw as f32 / 8.0 - 0.5).clamp(0.0, (gw - 1) as f32);
            let ix0 = fx.floor() as usize;
            let ix1 = (ix0 + 1).min(gw - 1);
            let wx = fx - ix0 as f32;
            let v00 = band[(y0 + iy0) * bw + (xa + ix0)];
            let v10 = band[(y0 + iy0) * bw + (xa + ix1)];
            let v01 = band[(y0 + iy1) * bw + (xa + ix0)];
            let v11 = band[(y0 + iy1) * bw + (xa + ix1)];
            let top = v00 * (1.0 - wx) + v10 * wx;
            let bot = v01 * (1.0 - wx) + v11 * wx;
            g[ty * 8 + tx] = top * (1.0 - wy) + bot * wy;
        }
    }

    let templates = normalized_fontin_templates();
    let score_grid = |grid: &[f32; 96]| -> (u32, f32) {
        let mut best_sc = f32::NEG_INFINITY;
        let mut best_d = 0u32;
        for dy in -1i32..=1 {
            let mut gs = [0.0_f32; 96];
            let mut g_sum = 0.0_f32;
            for ty in 0..12usize {
                let sy = ty as i32 - dy;
                if (0..12).contains(&sy) {
                    let src_off = sy as usize * 8;
                    let dst_off = ty * 8;
                    for tx in 0..8usize {
                        let v = grid[src_off + tx];
                        gs[dst_off + tx] = v;
                        g_sum += v;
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
            let dy_pen = dy.unsigned_abs() as f32 * 0.02;

            for (digit_idx, &(t_asp, ref t_unit)) in templates.iter().enumerate() {
                let mut ncc = 0.0_f32;
                for i in 0..96 {
                    ncc += gs[i] * t_unit[i];
                }
                let sc = ncc - (asp - t_asp).abs() * 0.25 - dy_pen;
                if sc > best_sc {
                    best_sc = sc;
                    best_d = digit_idx as u32;
                }
            }
        }
        (best_d, best_sc)
    };

    let (mut best_d, mut best_sc) = score_grid(&g);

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
        let (td, tsc) = score_grid(&g_thick);
        if tsc - 0.03 > best_sc {
            best_d = td;
            best_sc = tsc - 0.03;
        }
    }
    Some((best_d, best_sc))
}

/// Reads the top-left white Fontin stack count inside one slot patch using local-contrast white-ink
/// extraction and calibrated 8x12 Fontin digit templates (`0..=9`).
/// Returns `(quantity, uncertain)`. Defaults to `(1, false)` when no clear multi-digit badge exists.
pub fn read_slot_stack_count(slot_patch: &RgbaImage) -> (u32, bool) {
    let sw = slot_patch.width() as usize;
    let sh = slot_patch.height() as usize;
    if sw < 14 || sh < 14 {
        return (1, true);
    }

    let y_lo = ((sh as f32 * 0.06).round() as usize).max(2).min(sh - 1);
    let y_hi = ((sh as f32 * 0.38).round() as usize).min(sh);
    let x_lo = ((sw as f32 * 0.04).round() as usize).max(2).min(sw - 1);
    let x_hi = ((sw as f32 * 0.84).round() as usize).min(sw);
    if y_hi <= y_lo + 4 || x_hi <= x_lo + 4 {
        return (1, true);
    }
    let rw = x_hi - x_lo;
    let rh = y_hi - y_lo;

    let mut lum = vec![0.0_f32; rw * rh];
    let mut vmin_arr = vec![0.0_f32; rw * rh];
    for y in 0..rh {
        for x in 0..rw {
            let p = slot_patch.get_pixel((x_lo + x) as u32, (y_lo + y) as u32);
            let idx = y * rw + x;
            lum[idx] = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            vmin_arr[idx] = p[0].min(p[1]).min(p[2]) as f32;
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
            if (lum[idx] - lmin) >= 62.0 && lmin < 105.0 {
                let v = ((vmin_arr[idx] - 136.0) / 95.0).clamp(0.0, 1.0);
                ink[idx] = v;
                if vmin_arr[idx] >= 182.0 {
                    core[idx] = true;
                }
            }
        }
    }

    // Lock vertical text baseline window onto the top-left 38% of the slot (staying near the top edge
    // so bright artwork in the middle of the icon cannot pull the band downward off the stack digits)
    let exp_h = ((sh as f32 * 0.185).round() as usize).clamp(5, rh);
    let left_w = ((rw as f32 * 0.38).round() as usize).clamp(6, rw);
    let max_yy = ((sh as f32 * 0.075).round() as usize)
        .max(2)
        .min(rh.saturating_sub(exp_h));
    let mut best_y = 0usize;
    let mut best_s = -1.0_f32;
    for yy in 0..=max_yy {
        let mut s = 0.0_f32;
        for r in yy..(yy + exp_h) {
            for x in 0..left_w {
                s += ink[r * rw + x];
            }
        }
        if s > best_s {
            best_s = s;
            best_y = yy;
        }
    }
    if best_s < 1.2 {
        return (1, false);
    }

    let mut ty0 = best_y;
    let mut ty1 = (best_y + exp_h - 1).min(rh - 1);
    if ty0 > 0 && (0..left_w).any(|x| ink[(ty0 - 1) * rw + x] >= 0.40) {
        ty0 -= 1;
    }
    if ty1 + 1 < rh && (0..left_w).any(|x| ink[(ty1 + 1) * rw + x] >= 0.40) {
        ty1 += 1;
    }
    let bh = ty1 - ty0 + 1;
    let bw = rw;
    if bh < 4 {
        return (1, false);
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

    let max_gap = ((bh as f32 * 0.34).round() as usize).max(2);
    let start_limit = ((rw as f32 * 0.28).round() as usize).max(8);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut in_r = false;
    let mut r0 = 0usize;
    for x in 0..bw {
        let active = col_sum[x] >= 0.36 && col_max[x] >= 0.28;
        if active {
            if !in_r {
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
    let min_core = (bh / 3).max(2);
    while let Some(&(a, b)) = runs.first() {
        let mut rows_active = 0usize;
        for y in 0..bh {
            if (a..b).any(|x| band[y * bw + x] > 0.18) {
                rows_active += 1;
            }
        }
        if b.saturating_sub(a) < 2
            || rows_active < ((bh as f32 * 0.50) as usize).max(4)
            || count_core(a, b) < min_core
        {
            runs.remove(0);
        } else {
            break;
        }
    }
    if runs.is_empty() {
        return (1, false);
    }

    let single_max_w = ((bh as f32 * 0.74).round() as usize).max(8);
    let split_max_w = ((bh as f32 * 0.78).round() as usize).max(7);
    let mut digits: Vec<u32> = Vec::with_capacity(5);
    let mut min_sc = 1.0_f32;

    for (a, b) in runs {
        if digits.len() >= 5 {
            break;
        }
        let w_run = b.saturating_sub(a);
        if w_run < 2 {
            continue;
        }
        let mut try_split = w_run > single_max_w;
        if !try_split {
            if count_core(a, b) < min_core {
                if !digits.is_empty() {
                    break;
                }
                continue;
            }
            if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, a, b) {
                let thr = if digits.is_empty() { 0.30 } else { 0.50 };
                if sc >= thr {
                    digits.push(d);
                    min_sc = min_sc.min(sc);
                } else if w_run >= 8 {
                    // Wide single run whose full span failed likely has adjacent specular noise
                    try_split = true;
                } else if !digits.is_empty() {
                    break;
                }
            } else if w_run >= 8 {
                try_split = true;
            } else if !digits.is_empty() {
                break;
            }
        }
        if try_split {
            // Wide run: touching digits or a digit touching faint specular highlight pixels
            let mut cur = a;
            while cur + 1 < b && digits.len() < 5 {
                let rem = b - cur;
                if rem <= single_max_w {
                    if count_core(cur, b) < min_core {
                        break;
                    }
                    if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, cur, b) {
                        let thr = if digits.is_empty() { 0.30 } else { 0.50 };
                        if sc >= thr {
                            digits.push(d);
                            min_sc = min_sc.min(sc);
                            break;
                        }
                    }
                    if rem < 8 {
                        break;
                    }
                }
                let mut best_next: Option<(f32, f32, u32, usize)> = None;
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
                        if let Some((d, sc)) = match_fontin_glyph_crop(band, bw, bh, sx, ex) {
                            let valley = if ex < b {
                                0.08 * (1.0 - (col_sum[ex] / (bh as f32 * 0.45).max(1.0)).min(1.0))
                            } else {
                                0.0
                            };
                            let tot = sc + valley - (sx - cur) as f32 * 0.02;
                            if best_next.is_none_or(|bn| tot > bn.0) {
                                best_next = Some((tot, sc, d, ex));
                            }
                        }
                    }
                }
                let thr = if digits.is_empty() { 0.34 } else { 0.50 };
                let Some((_, sc, d, ex)) = best_next else {
                    break;
                };
                if sc < thr {
                    break;
                }
                digits.push(d);
                min_sc = min_sc.min(sc);
                cur = ex;
                if cur < b && col_sum[cur] < (bh as f32 * 0.12).max(0.50) {
                    cur += 1;
                }
            }
        }
    }

    if digits.is_empty() {
        return (1, true);
    }
    let mut value = 0u32;
    for d in digits {
        value = value.saturating_mul(10).saturating_add(d);
    }
    if value == 0 {
        (1, true)
    } else {
        (value.min(99_999), min_sc < 0.60)
    }
}

