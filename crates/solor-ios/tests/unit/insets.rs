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
