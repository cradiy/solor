use solor::{layout::Size, platform::BackdropRegion};

/// Rasterize only the curved bands and coalesce adjacent rows into wl_region rectangles.
pub(super) fn rounded(region: &BackdropRegion, size: Size, mut emit: impl FnMut([i32; 4])) {
    let b = region.bounds;
    let (left, top) = (f64::from(b.origin.x), f64::from(b.origin.y));
    let (width, height) = (f64::from(b.size.width), f64::from(b.size.height));
    let (right, bottom) = (left + width, top + height);
    let max_radius = width.min(height) * 0.5;
    let r = region.radii.map(|v| f64::from(v).min(max_radius));
    let exponent = f64::from(region.corner_exponent.min(8.0));
    let inset = |radius: f64, depth: f64| {
        if depth >= radius {
            0.0
        } else {
            let t = 1.0 - depth / radius;
            radius * (1.0 - (1.0 - t.powf(exponent)).powf(exponent.recip()))
        }
    };
    let start = (top + r.top_left.max(r.top_right)).ceil() as i32;
    let end = (bottom - r.bottom_left.max(r.bottom_right)).floor() as i32;
    let mut y = top.round().max(0.0) as i32;
    let limit = bottom.round().min(f64::from(size.height)) as i32;
    let mut pending: Option<[i32; 4]> = None;
    while y < limit {
        let dy = f64::from(y) + 0.5 - top;
        let row_left = left + inset(r.top_left, dy) + inset(r.bottom_left, height - dy);
        let row_right = right - inset(r.top_right, dy) - inset(r.bottom_right, height - dy);
        let x = row_left.round().max(0.0) as i32;
        let w = row_right.round().min(f64::from(size.width)) as i32 - x;
        let next = if y >= start && y < end {
            end.min(limit)
        } else {
            y + 1
        };
        if let Some(rect) = &mut pending
            && rect[0] == x
            && rect[2] == w
        {
            rect[3] += next - y;
        } else {
            if let Some(rect) = pending.take() {
                emit(rect);
            }
            if w > 0 {
                pending = Some([x, y, w, next - y]);
            }
        }
        y = next;
    }
    if let Some(rect) = pending {
        emit(rect);
    }
}
