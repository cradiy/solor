use std::cell::RefCell;

const MAX_RETAINED_PIXELS: usize = 4_194_304;

#[derive(Default)]
pub(super) struct Scratch {
    pub(super) source: Vec<[u8; 4]>,
    pub(super) blur_a: Vec<[u8; 4]>,
    pub(super) blur_b: Vec<[u8; 4]>,
    pub(super) blur_c: Vec<[u8; 4]>,
    pub(super) col_sum: Vec<[i32; 4]>,
}

impl Scratch {
    pub(super) fn shrink_if_oversized(&mut self) {
        if self.source.capacity() > MAX_RETAINED_PIXELS {
            self.source.clear();
            self.source.shrink_to(0);
        }
        if self.blur_a.capacity() > MAX_RETAINED_PIXELS {
            self.blur_a.clear();
            self.blur_a.shrink_to(0);
        }
        if self.blur_b.capacity() > MAX_RETAINED_PIXELS {
            self.blur_b.clear();
            self.blur_b.shrink_to(0);
        }
        if self.blur_c.capacity() > MAX_RETAINED_PIXELS {
            self.blur_c.clear();
            self.blur_c.shrink_to(0);
        }
        if self.col_sum.capacity() > 8192 {
            self.col_sum.clear();
            self.col_sum.shrink_to(0);
        }
    }
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

pub(super) fn with_scratch<R>(f: impl FnOnce(&mut Scratch) -> R) -> R {
    SCRATCH.with(|cell| f(&mut cell.borrow_mut()))
}

pub(super) fn prepare_blur(
    scratch: &mut Scratch,
    width: usize,
    height: usize,
    scale: f32,
    frost: f32,
) -> (Option<(usize, f32, usize, usize)>, bool) {
    if frost > 0.005 {
        let raw_blur_px = if frost <= 0.30 {
            frost * 7.5 * scale
        } else if frost <= 0.62 {
            (15.5 + (frost - 0.30) * 6.0) * scale
        } else {
            (11.7 + (frost - 0.62) * 12.0) * scale
        };
        let ds = if (raw_blur_px >= 16.0 && width >= 32 && height >= 32)
            || (scale >= 1.75 && width >= 48 && height >= 48 && frost > 0.30)
        {
            8_usize
        } else if frost > 0.30 && width >= 16 && height >= 16 {
            4_usize
        } else if width >= 8 && height >= 8 {
            2_usize
        } else {
            1_usize
        };
        let blur_radius = (raw_blur_px / ds as f32).round().max(1.0) as usize;
        let (bw, bh, all_opaque) = {
            let Scratch { source, blur_a, .. } = scratch;
            downsample_box(source, width, height, ds, blur_a)
        };
        {
            let Scratch {
                blur_a,
                blur_b,
                blur_c,
                col_sum,
                ..
            } = scratch;
            box_blur_separable_into(blur_a, blur_b, blur_c, col_sum, bw, bh, blur_radius);
            box_blur_separable_into(blur_b, blur_a, blur_c, col_sum, bw, bh, blur_radius);
        }
        (Some((ds, 1.0 / (ds as f32), bw, bh)), all_opaque)
    } else {
        (None, scratch.source.iter().all(|p| p[3] == 255))
    }
}

fn downsample_box(
    src: &[[u8; 4]],
    width: usize,
    height: usize,
    ds: usize,
    dst: &mut Vec<[u8; 4]>,
) -> (usize, usize, bool) {
    let bw = width.div_ceil(ds);
    let bh = height.div_ceil(ds);
    dst.resize(bw * bh, [0; 4]);
    if ds <= 1 {
        dst.copy_from_slice(src);
        let all_opaque = src.iter().all(|p| p[3] == 255);
        return (bw, bh, all_opaque);
    }
    let mut all_opaque = true;
    if ds == 8 {
        let full_bw = width / 8;
        let full_bh = height / 8;
        for by in 0..bh {
            let y0 = by * 8;
            if by < full_bh {
                let rows = [
                    &src[y0 * width..],
                    &src[(y0 + 1) * width..],
                    &src[(y0 + 2) * width..],
                    &src[(y0 + 3) * width..],
                    &src[(y0 + 4) * width..],
                    &src[(y0 + 5) * width..],
                    &src[(y0 + 6) * width..],
                    &src[(y0 + 7) * width..],
                ];
                for bx in 0..full_bw {
                    let x0 = bx * 8;
                    let mut sum = [0_u32; 4];
                    for row in rows {
                        for p in &row[x0..x0 + 8] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                    }
                    all_opaque &= sum[3] == 64 * 255;
                    dst[by * bw + bx] = [
                        ((sum[0] + 32) >> 6) as u8,
                        ((sum[1] + 32) >> 6) as u8,
                        ((sum[2] + 32) >> 6) as u8,
                        ((sum[3] + 32) >> 6) as u8,
                    ];
                }
                for bx in full_bw..bw {
                    let x0 = bx * 8;
                    let x1 = (x0 + 8).min(width);
                    let mut sum = [0_u32; 4];
                    let cnt = ((x1 - x0) * 8) as u32;
                    for row in rows {
                        for p in &row[x0..x1] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                    }
                    all_opaque &= sum[3] == cnt * 255;
                    let half = cnt / 2;
                    dst[by * bw + bx] = [
                        ((sum[0] + half) / cnt) as u8,
                        ((sum[1] + half) / cnt) as u8,
                        ((sum[2] + half) / cnt) as u8,
                        ((sum[3] + half) / cnt) as u8,
                    ];
                }
            } else {
                let y1 = height;
                for bx in 0..bw {
                    let x0 = bx * 8;
                    let x1 = (x0 + 8).min(width);
                    let mut sum = [0_u32; 4];
                    let mut cnt = 0_u32;
                    for y in y0..y1 {
                        for p in &src[y * width + x0..y * width + x1] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                        cnt += (x1 - x0) as u32;
                    }
                    all_opaque &= sum[3] == cnt * 255;
                    let half = cnt / 2;
                    dst[by * bw + bx] = [
                        ((sum[0] + half) / cnt) as u8,
                        ((sum[1] + half) / cnt) as u8,
                        ((sum[2] + half) / cnt) as u8,
                        ((sum[3] + half) / cnt) as u8,
                    ];
                }
            }
        }
        return (bw, bh, all_opaque);
    }
    if ds == 4 {
        let full_bw = width / 4;
        let full_bh = height / 4;
        for by in 0..bh {
            let y0 = by * 4;
            if by < full_bh {
                let r0 = &src[y0 * width..];
                let r1 = &src[(y0 + 1) * width..];
                let r2 = &src[(y0 + 2) * width..];
                let r3 = &src[(y0 + 3) * width..];
                for bx in 0..full_bw {
                    let x0 = bx * 4;
                    let mut sum = [0_u32; 4];
                    for row in [r0, r1, r2, r3] {
                        for p in &row[x0..x0 + 4] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                    }
                    all_opaque &= sum[3] == 16 * 255;
                    dst[by * bw + bx] = [
                        ((sum[0] + 8) >> 4) as u8,
                        ((sum[1] + 8) >> 4) as u8,
                        ((sum[2] + 8) >> 4) as u8,
                        ((sum[3] + 8) >> 4) as u8,
                    ];
                }
                for bx in full_bw..bw {
                    let x0 = bx * 4;
                    let x1 = (x0 + 4).min(width);
                    let mut sum = [0_u32; 4];
                    let cnt = ((x1 - x0) * 4) as u32;
                    for row in [r0, r1, r2, r3] {
                        for p in &row[x0..x1] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                    }
                    all_opaque &= sum[3] == cnt * 255;
                    let half = cnt / 2;
                    dst[by * bw + bx] = [
                        ((sum[0] + half) / cnt) as u8,
                        ((sum[1] + half) / cnt) as u8,
                        ((sum[2] + half) / cnt) as u8,
                        ((sum[3] + half) / cnt) as u8,
                    ];
                }
            } else {
                let y1 = height;
                for bx in 0..bw {
                    let x0 = bx * 4;
                    let x1 = (x0 + 4).min(width);
                    let mut sum = [0_u32; 4];
                    let mut cnt = 0_u32;
                    for y in y0..y1 {
                        for p in &src[y * width + x0..y * width + x1] {
                            sum[0] += u32::from(p[0]);
                            sum[1] += u32::from(p[1]);
                            sum[2] += u32::from(p[2]);
                            sum[3] += u32::from(p[3]);
                        }
                        cnt += (x1 - x0) as u32;
                    }
                    all_opaque &= sum[3] == cnt * 255;
                    let half = cnt / 2;
                    dst[by * bw + bx] = [
                        ((sum[0] + half) / cnt) as u8,
                        ((sum[1] + half) / cnt) as u8,
                        ((sum[2] + half) / cnt) as u8,
                        ((sum[3] + half) / cnt) as u8,
                    ];
                }
            }
        }
        return (bw, bh, all_opaque);
    }
    for by in 0..bh {
        let y0 = by * ds;
        let y1 = (y0 + ds).min(height);
        for bx in 0..bw {
            let x0 = bx * ds;
            let x1 = (x0 + ds).min(width);
            let mut sum = [0_u32; 4];
            let mut cnt = 0_u32;
            for y in y0..y1 {
                let row = &src[y * width + x0..y * width + x1];
                for p in row {
                    sum[0] += u32::from(p[0]);
                    sum[1] += u32::from(p[1]);
                    sum[2] += u32::from(p[2]);
                    sum[3] += u32::from(p[3]);
                }
                cnt += (x1 - x0) as u32;
            }
            all_opaque &= sum[3] == cnt * 255;
            let half = cnt / 2;
            dst[by * bw + bx] = [
                ((sum[0] + half) / cnt) as u8,
                ((sum[1] + half) / cnt) as u8,
                ((sum[2] + half) / cnt) as u8,
                ((sum[3] + half) / cnt) as u8,
            ];
        }
    }
    (bw, bh, all_opaque)
}

fn box_blur_separable_into(
    src: &[[u8; 4]],
    dst: &mut Vec<[u8; 4]>,
    horiz: &mut Vec<[u8; 4]>,
    col_sum: &mut Vec<[i32; 4]>,
    width: usize,
    height: usize,
    radius: usize,
) {
    dst.resize(src.len(), [0; 4]);
    if radius == 0 || width == 0 || height == 0 {
        dst.copy_from_slice(src);
        return;
    }
    horiz.resize(src.len(), [0; 4]);
    let r = radius as isize;
    let w = width as isize;
    let h = height as isize;
    let full_count = (2 * radius + 1) as i64;
    let inv_full = (1_i64 << 24) / full_count;

    let interior_x_start = (radius + 1).min(width);
    let interior_x_end = width.saturating_sub(radius + 1);
    let has_horiz_interior = w > 2 * r + 2 && interior_x_start < interior_x_end;

    for y in 0..height {
        let row = &src[y * width..(y + 1) * width];
        let h_dst = &mut horiz[y * width..(y + 1) * width];
        let mut sum = [0_i32; 4];
        let mut count = 0_i32;
        for p in &row[..=r.min(w - 1) as usize] {
            sum[0] += i32::from(p[0]);
            sum[1] += i32::from(p[1]);
            sum[2] += i32::from(p[2]);
            sum[3] += i32::from(p[3]);
            count += 1;
        }
        if has_horiz_interior {
            for x in 0..interior_x_start as isize {
                let ux = x as usize;
                let half_cnt = count >> 1;
                h_dst[ux] = [
                    ((sum[0] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[1] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[2] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[3] + half_cnt) / count).clamp(0, 255) as u8,
                ];
                let out_idx = x - r;
                if out_idx >= 0 {
                    let p = row[out_idx as usize];
                    sum[0] -= i32::from(p[0]);
                    sum[1] -= i32::from(p[1]);
                    sum[2] -= i32::from(p[2]);
                    sum[3] -= i32::from(p[3]);
                    count -= 1;
                }
                let in_idx = x + r + 1;
                if in_idx < w {
                    let p = row[in_idx as usize];
                    sum[0] += i32::from(p[0]);
                    sum[1] += i32::from(p[1]);
                    sum[2] += i32::from(p[2]);
                    sum[3] += i32::from(p[3]);
                    count += 1;
                }
            }
            // Constant-width interior uses reciprocal multiplication instead of per-pixel division.
            for ux in interior_x_start..interior_x_end {
                h_dst[ux] = [
                    ((i64::from(sum[0]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8,
                    ((i64::from(sum[1]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8,
                    ((i64::from(sum[2]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8,
                    ((i64::from(sum[3]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8,
                ];
                let p_out = row[ux - radius];
                let p_in = row[ux + radius + 1];
                sum[0] += i32::from(p_in[0]) - i32::from(p_out[0]);
                sum[1] += i32::from(p_in[1]) - i32::from(p_out[1]);
                sum[2] += i32::from(p_in[2]) - i32::from(p_out[2]);
                sum[3] += i32::from(p_in[3]) - i32::from(p_out[3]);
            }
            for x in interior_x_end as isize..w {
                let ux = x as usize;
                let half_cnt = count >> 1;
                h_dst[ux] = [
                    ((sum[0] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[1] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[2] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[3] + half_cnt) / count).clamp(0, 255) as u8,
                ];
                let out_idx = x - r;
                if out_idx >= 0 {
                    let p = row[out_idx as usize];
                    sum[0] -= i32::from(p[0]);
                    sum[1] -= i32::from(p[1]);
                    sum[2] -= i32::from(p[2]);
                    sum[3] -= i32::from(p[3]);
                    count -= 1;
                }
                let in_idx = x + r + 1;
                if in_idx < w {
                    let p = row[in_idx as usize];
                    sum[0] += i32::from(p[0]);
                    sum[1] += i32::from(p[1]);
                    sum[2] += i32::from(p[2]);
                    sum[3] += i32::from(p[3]);
                    count += 1;
                }
            }
        } else {
            for x in 0..w {
                let ux = x as usize;
                let half_cnt = count >> 1;
                h_dst[ux] = [
                    ((sum[0] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[1] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[2] + half_cnt) / count).clamp(0, 255) as u8,
                    ((sum[3] + half_cnt) / count).clamp(0, 255) as u8,
                ];
                let out_idx = x - r;
                if out_idx >= 0 {
                    let p = row[out_idx as usize];
                    sum[0] -= i32::from(p[0]);
                    sum[1] -= i32::from(p[1]);
                    sum[2] -= i32::from(p[2]);
                    sum[3] -= i32::from(p[3]);
                    count -= 1;
                }
                let in_idx = x + r + 1;
                if in_idx < w {
                    let p = row[in_idx as usize];
                    sum[0] += i32::from(p[0]);
                    sum[1] += i32::from(p[1]);
                    sum[2] += i32::from(p[2]);
                    sum[3] += i32::from(p[3]);
                    count += 1;
                }
            }
        }
    }

    // Row-major vertical pass keeps memory access sequential across rows.
    col_sum.resize(width, [0; 4]);
    col_sum.fill([0; 4]);
    let init_end = r.min(h - 1) as usize;
    for y in 0..=init_end {
        let row = &horiz[y * width..(y + 1) * width];
        for (s, p) in col_sum.iter_mut().zip(row) {
            s[0] += i32::from(p[0]);
            s[1] += i32::from(p[1]);
            s[2] += i32::from(p[2]);
            s[3] += i32::from(p[3]);
        }
    }
    let mut count = (init_end + 1) as i32;
    let interior_y_start = (r + 1) as usize;
    let interior_y_end = height.saturating_sub(radius);
    let has_vert_interior = h > 2 * r + 2 && interior_y_start < interior_y_end;

    for y in 0..h {
        let uy = y as usize;
        let v_dst = &mut dst[uy * width..(uy + 1) * width];
        if has_vert_interior && uy >= interior_y_start && uy < interior_y_end {
            for (out_px, s) in v_dst.iter_mut().zip(col_sum.iter()) {
                out_px[0] = ((i64::from(s[0]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8;
                out_px[1] = ((i64::from(s[1]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8;
                out_px[2] = ((i64::from(s[2]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8;
                out_px[3] = ((i64::from(s[3]) * inv_full + (1 << 23)) >> 24).clamp(0, 255) as u8;
            }
        } else {
            let half_cnt = count >> 1;
            for (out_px, s) in v_dst.iter_mut().zip(col_sum.iter()) {
                out_px[0] = ((s[0] + half_cnt) / count).clamp(0, 255) as u8;
                out_px[1] = ((s[1] + half_cnt) / count).clamp(0, 255) as u8;
                out_px[2] = ((s[2] + half_cnt) / count).clamp(0, 255) as u8;
                out_px[3] = ((s[3] + half_cnt) / count).clamp(0, 255) as u8;
            }
        }
        let out_idx = y - r;
        if out_idx >= 0 {
            let row = &horiz[out_idx as usize * width..(out_idx as usize + 1) * width];
            for (s, p) in col_sum.iter_mut().zip(row) {
                s[0] -= i32::from(p[0]);
                s[1] -= i32::from(p[1]);
                s[2] -= i32::from(p[2]);
                s[3] -= i32::from(p[3]);
            }
            count -= 1;
        }
        let in_idx = y + r + 1;
        if in_idx < h {
            let row = &horiz[in_idx as usize * width..(in_idx as usize + 1) * width];
            for (s, p) in col_sum.iter_mut().zip(row) {
                s[0] += i32::from(p[0]);
                s[1] += i32::from(p[1]);
                s[2] += i32::from(p[2]);
                s[3] += i32::from(p[3]);
            }
            count += 1;
        }
    }
}
