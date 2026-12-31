//! Safe area inset, viewport size, display metadata, and color conversions for UIKit views.
use solor::{
    Rgba,
    layout::{Edges, Size},
    platform::{DisplayInfo, WindowInsets},
    px,
    raster::{Clip, RasterScale},
    rgba,
};

fn sanitize_extent(value: f64) -> f32 {
    if value.is_finite() && value > 0.0 {
        value as f32
    } else {
        0.0
    }
}

/// Converts UIKit `UIEdgeInsets` (`top`, `left`, `bottom`, `right`) in logical points
/// into Solor [`WindowInsets`], preserving any active IME inset.
pub(crate) fn window_insets_from_safe_area(
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> WindowInsets {
    WindowInsets {
        safe_area: Edges {
            top: px(sanitize_extent(top)),
            right: px(sanitize_extent(right)),
            bottom: px(sanitize_extent(bottom)),
            left: px(sanitize_extent(left)),
        },
        ime: Edges::default(),
        consumed: Edges::default(),
    }
}

/// Returns `insets` with its bottom IME inset replaced by `ime_bottom` logical points.
pub(crate) fn with_ime_bottom(insets: WindowInsets, ime_bottom: f64) -> WindowInsets {
    WindowInsets {
        ime: Edges {
            bottom: px(sanitize_extent(ime_bottom)),
            ..Edges::default()
        },
        ..insets
    }
}

/// Computes the vertical overlap (in logical points) between a view's bottom edge and a software
/// keyboard rectangle, both expressed in the same window/screen coordinate space (`(x, y, w, h)`).
pub(crate) fn compute_keyboard_overlap(
    view_frame: (f64, f64, f64, f64),
    keyboard_frame: (f64, f64, f64, f64),
) -> f64 {
    let (vx, vy, vw, vh) = view_frame;
    let (kx, ky, kw, kh) = keyboard_frame;
    if ![vx, vy, vw, vh, kx, ky, kw, kh]
        .iter()
        .all(|v| v.is_finite())
        || vw <= 0.0
        || vh <= 0.0
        || kw <= 0.0
        || kh <= 0.0
    {
        return 0.0;
    }
    let horiz_overlap = (vx + vw).min(kx + kw) - vx.max(kx);
    if horiz_overlap <= 0.0 {
        return 0.0;
    }
    let view_bottom = vy + vh;
    let kb_top = ky;
    let kb_bottom = ky + kh;
    if kb_top >= view_bottom || kb_bottom <= vy {
        return 0.0;
    }
    (view_bottom - kb_top).clamp(0.0, vh)
}

/// Converts `UIView.bounds.size` logical points into a non-negative Solor [`Size`].
pub(crate) fn viewport_size_from_bounds(width: f64, height: f64) -> Size {
    Size {
        width: px(sanitize_extent(width)),
        height: px(sanitize_extent(height)),
    }
}

/// Converts `UIScreen.scale` into a valid [`RasterScale`] (`>= 1.0`).
pub(crate) fn scale_from_screen(scale: f64) -> RasterScale {
    let clamped = if scale.is_finite() && scale >= 1.0 {
        scale
    } else {
        1.0
    };
    RasterScale(clamped)
}

/// Builds [`DisplayInfo`] from UIKit screen dimensions, safe-area insets (in logical points),
/// display scale factor, and maximum refresh rate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn display_info_from_screen(
    width: f64,
    height: f64,
    safe_top: f64,
    safe_left: f64,
    safe_bottom: f64,
    safe_right: f64,
    scale_factor: f64,
    refresh_rate_hz: Option<u32>,
) -> DisplayInfo {
    let scale = scale_from_screen(scale_factor).0;
    let logical_w = f64::from(sanitize_extent(width));
    let logical_h = f64::from(sanitize_extent(height));
    let phys_w = (logical_w * scale).round() as i64;
    let phys_h = (logical_h * scale).round() as i64;
    let left = (f64::from(sanitize_extent(safe_left)) * scale).round() as i64;
    let top = (f64::from(sanitize_extent(safe_top)) * scale).round() as i64;
    let right_inset = (f64::from(sanitize_extent(safe_right)) * scale).round() as i64;
    let bottom_inset = (f64::from(sanitize_extent(safe_bottom)) * scale).round() as i64;
    let work_left = left.clamp(0, phys_w);
    let work_top = top.clamp(0, phys_h);
    let work_right = (phys_w - right_inset).clamp(work_left, phys_w);
    let work_bottom = (phys_h - bottom_inset).clamp(work_top, phys_h);
    DisplayInfo {
        id: "ios-main".to_owned(),
        name: "Built-in Display".to_owned(),
        primary: true,
        bounds: Clip {
            left: 0,
            top: 0,
            right: phys_w,
            bottom: phys_h,
        },
        work_area: Clip {
            left: work_left,
            top: work_top,
            right: work_right,
            bottom: work_bottom,
        },
        scale_factor: scale,
        refresh_rate_hz: refresh_rate_hz.filter(|&hz| hz > 0),
    }
}

/// Converts UIKit extended sRGB floating-point components into a Solor [`Rgba`].
pub(crate) fn rgba_from_srgb_components(r: f64, g: f64, b: f64, a: f64) -> Option<Rgba> {
    if ![r, g, b, a].iter().all(|v| v.is_finite()) {
        return None;
    }
    let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let packed = (u32::from(to_u8(r)) << 24)
        | (u32::from(to_u8(g)) << 16)
        | (u32::from(to_u8(b)) << 8)
        | u32::from(to_u8(a));
    Some(rgba(packed))
}

#[cfg(test)]
#[path = "../tests/unit/insets.rs"]
mod tests;
