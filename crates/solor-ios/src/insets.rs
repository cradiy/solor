//! Safe area inset, viewport size, and display scale conversions for UIKit views.
use solor::{
    layout::{Edges, Size},
    platform::WindowInsets,
    px,
    raster::RasterScale,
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

#[cfg(test)]
#[path = "../tests/unit/insets.rs"]
mod tests;
