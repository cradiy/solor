use super::*;
use solor::{
    layout::{Origin, Size},
    platform::SurfaceRect,
    px,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> SurfaceRect {
    SurfaceRect {
        origin: Origin { x: px(x), y: px(y) },
        size: Size {
            width: px(w),
            height: px(h),
        },
    }
}

#[test]
fn computes_full_and_scroll_clipped_native_view_placements() {
    let viewport = Size {
        width: px(390.0),
        height: px(844.0),
    };

    // Fully visible anchor.
    let full = compute_placement(
        AnchorBounds {
            bounds: rect(20.0, 100.0, 350.0, 200.0),
            visible: rect(20.0, 100.0, 350.0, 200.0),
        },
        viewport,
    )
    .expect("visible placement");
    assert_eq!(
        full,
        NativeViewPlacement {
            clip_x: 20.0,
            clip_y: 100.0,
            clip_w: 350.0,
            clip_h: 200.0,
            child_x: 0.0,
            child_y: 0.0,
            child_w: 350.0,
            child_h: 200.0,
        }
    );

    // Partially scrolled past top and right edges of viewport.
    let clipped = compute_placement(
        AnchorBounds {
            bounds: rect(100.0, -40.0, 350.0, 200.0),
            visible: rect(100.0, -10.0, 350.0, 170.0),
        },
        viewport,
    )
    .expect("clipped placement");
    assert_eq!(clipped.clip_x, 100.0);
    assert_eq!(clipped.clip_y, 0.0);
    assert_eq!(clipped.clip_w, 290.0);
    assert_eq!(clipped.clip_h, 160.0);
    assert_eq!(clipped.child_x, 0.0);
    assert_eq!(clipped.child_y, -40.0);
    assert_eq!(clipped.child_w, 350.0);
    assert_eq!(clipped.child_h, 200.0);

    // Completely scrolled offscreen.
    assert_eq!(
        compute_placement(
            AnchorBounds {
                bounds: rect(0.0, -250.0, 300.0, 200.0),
                visible: rect(0.0, -250.0, 300.0, 200.0),
            },
            viewport,
        ),
        None
    );

    // Invalid viewport dimensions.
    assert_eq!(
        compute_placement(
            AnchorBounds {
                bounds: rect(0.0, 0.0, 100.0, 100.0),
                visible: rect(0.0, 0.0, 100.0, 100.0),
            },
            Size {
                width: px(0.0),
                height: px(844.0),
            },
        ),
        None
    );
}
