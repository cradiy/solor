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
/// into Solor [`WindowInsets`].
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
