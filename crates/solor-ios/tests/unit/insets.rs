use super::*;

#[test]
fn maps_safe_area_insets_and_clamps_invalid_values() {
    let insets = window_insets_from_safe_area(59.0, -4.0, 34.0, f64::NAN);
    assert_eq!(
        insets.safe_area,
        Edges {
            top: px(59.0),
            right: px(0.0),
            bottom: px(34.0),
            left: px(0.0),
        }
    );
    assert_eq!(insets.ime, Edges::default());
    assert_eq!(insets.consumed, Edges::default());
    assert_eq!(insets.effective(), insets.safe_area);
}

#[test]
fn clamps_viewport_and_display_scale() {
    assert_eq!(
        viewport_size_from_bounds(393.0, 852.0),
        Size {
            width: px(393.0),
            height: px(852.0),
        }
    );
    assert_eq!(
        viewport_size_from_bounds(-10.0, f64::INFINITY),
        Size {
            width: px(0.0),
            height: px(0.0),
        }
    );
    assert_eq!(scale_from_screen(3.0), RasterScale(3.0));
    assert_eq!(scale_from_screen(0.5), RasterScale(1.0));
    assert_eq!(scale_from_screen(f64::NAN), RasterScale(1.0));
}

#[test]
fn computes_keyboard_overlap_and_merges_ime_inset() {
    let base = window_insets_from_safe_area(59.0, 0.0, 34.0, 0.0);
    // Full-screen view (0, 0, 393, 852), keyboard occupying bottom 336pt (y = 516..852).
    let overlap = compute_keyboard_overlap((0.0, 0.0, 393.0, 852.0), (0.0, 516.0, 393.0, 336.0));
    assert_eq!(overlap, 336.0);

    // Keyboard hidden below the bottom edge.
    assert_eq!(
        compute_keyboard_overlap((0.0, 0.0, 393.0, 852.0), (0.0, 852.0, 393.0, 336.0)),
        0.0
    );

    // iPad Split View: keyboard in another horizontal column does not overlap.
    assert_eq!(
        compute_keyboard_overlap((0.0, 0.0, 400.0, 800.0), (500.0, 500.0, 400.0, 300.0)),
        0.0
    );

    let merged = with_ime_bottom(base, overlap);
    assert_eq!(merged.safe_area.bottom, px(34.0));
    assert_eq!(merged.ime.bottom, px(336.0));
    assert_eq!(merged.effective().bottom, px(336.0));
}
