use super::*;
use solor::platform::{PopupAdjustment, PopupAnchor};

#[test]
fn validate_popup_size_accepts_positive_and_rejects_nonpositive_or_nonfinite() {
    assert_eq!(
        validate_popup_size(Size {
            width: px(120.4),
            height: px(64.6),
        })
        .unwrap(),
        Size {
            width: px(120.0),
            height: px(65.0),
        }
    );
    assert!(
        validate_popup_size(Size {
            width: px(0.0),
            height: px(40.0),
        })
        .is_err()
    );
    assert!(
        validate_popup_size(Size {
            width: px(40.0),
            height: px(-5.0),
        })
        .is_err()
    );
    assert!(
        validate_popup_size(Size {
            width: px(f32::NAN),
            height: px(40.0),
        })
        .is_err()
    );
}

#[test]
fn clip_anchor_rect_clips_to_parent_bounds_and_rejects_outside() {
    let parent = Size {
        width: px(100.0),
        height: px(30.0),
    };
    let clipped = clip_anchor_rect(
        SurfaceRect::new(px(-1.5), px(25.25), px(8.2), px(12.0)),
        parent,
    )
    .unwrap();
    assert_eq!(clipped, (0.0, 25.0, 7.0, 5.0));

    assert!(
        clip_anchor_rect(
            SurfaceRect::new(px(100.0), px(5.0), px(3.0), px(2.0)),
            parent,
        )
        .is_err()
    );
    assert!(
        clip_anchor_rect(
            SurfaceRect::new(px(10.0), px(10.0), px(0.0), px(5.0)),
            parent,
        )
        .is_err()
    );
}

#[test]
fn compute_popup_frame_handles_placement_flip_slide_and_resize() {
    // Screen: 0..1000 x, 0..800 y (menu bar / dock excluded visible frame: 0..1000 x, 40..760 y)
    let screen = NSRect::new(NSPoint::new(0.0, 40.0), NSSize::new(1000.0, 720.0));
    // Parent window at x=100..500, y_down=100..400 -> appkit screen_top = 760:
    // parent appkit bottom = 760 - 400 = 360, height = 300.
    let parent = NSRect::new(NSPoint::new(100.0, 360.0), NSSize::new(400.0, 300.0));

    // Default placement: below anchor bottom-left edge.
    let mut options = PopupOptions::new(
        SurfaceRect::new(px(20.0), px(30.0), px(80.0), px(24.0)),
        Size {
            width: px(150.0),
            height: px(120.0),
        },
    );
    let below = compute_popup_frame(&options, parent, screen).unwrap();
    // Anchor top in y_down = 100 + 30 = 130; anchor bottom = 154.
    // Popup y_down = 154..274 -> appkit y = 760 - 274 = 486.
    assert_eq!(
        below,
        NSRect::new(NSPoint::new(120.0, 486.0), NSSize::new(150.0, 120.0))
    );

    // Bottom edge overflow triggers vertical flip above anchor.
    options.anchor_rect = SurfaceRect::new(px(20.0), px(250.0), px(80.0), px(24.0));
    // anchor y_down = 350..374; below would reach 374 + 120 = 494 (<= 720), so place parent near bottom.
    let low_parent = NSRect::new(NSPoint::new(100.0, 50.0), NSSize::new(400.0, 300.0));
    // low_parent y_down: top = 760 - 350 = 410, bottom = 710. anchor y_down = 660..684.
    // Below would end at 684 + 120 = 804 (> 720). Flipped above: 660 - 120 = 540..660 -> appkit y = 760 - 660 = 100.
    let flipped_v = compute_popup_frame(&options, low_parent, screen).unwrap();
    assert_eq!(
        flipped_v,
        NSRect::new(NSPoint::new(120.0, 100.0), NSSize::new(150.0, 120.0))
    );

    // Right edge flip for horizontal `beside` submenu.
    let right_parent = NSRect::new(NSPoint::new(620.0, 360.0), NSSize::new(350.0, 300.0));
    let beside = PopupOptions {
        anchor_rect: SurfaceRect::new(px(280.0), px(20.0), px(60.0), px(24.0)),
        size: Size {
            width: px(160.0),
            height: px(80.0),
        },
        anchor: PopupAnchor::TopRight,
        attachment: PopupAnchor::TopLeft,
        horizontal: PopupAdjustment {
            flip: true,
            slide: true,
            resize: false,
        },
        vertical: PopupAdjustment::default(),
        ..PopupOptions::new(
            SurfaceRect::new(px(0.0), px(0.0), px(1.0), px(1.0)),
            Size {
                width: px(160.0),
                height: px(80.0),
            },
        )
    };
    // Anchor x = 620 + 280 = 900..960. Right of anchor = 960..1120 (overflows 1000).
    // Flipped to left of anchor: 900 - 160 = 740..900. y_down = 120..200 -> appkit y = 560.
    let flipped_h = compute_popup_frame(&beside, right_parent, screen).unwrap();
    assert_eq!(
        flipped_h,
        NSRect::new(NSPoint::new(740.0, 560.0), NSSize::new(160.0, 80.0))
    );

    // Slide + resize when popup exceeds remaining screen height even after constraints.
    let oversized = PopupOptions {
        size: Size {
            width: px(1200.0),
            height: px(900.0),
        },
        horizontal: PopupAdjustment {
            flip: false,
            slide: true,
            resize: true,
        },
        vertical: PopupAdjustment {
            flip: false,
            slide: true,
            resize: true,
        },
        anchor: PopupAnchor::Center,
        attachment: PopupAnchor::Center,
        ..options
    };
    let clamped = compute_popup_frame(&oversized, parent, screen).unwrap();
    assert_eq!(clamped, screen);
}

#[test]
fn input_region_validates_rectangles_and_hit_tests_points() {
    let pt = |x, y| Origin { x: px(x), y: px(y) };

    let full = InputRegion::from_rects(None).unwrap();
    assert!(!full.is_empty());
    assert!(full.contains(pt(999.0, 999.0)));

    let empty = InputRegion::from_rects(Some(&[])).unwrap();
    assert!(empty.is_empty());
    assert!(!empty.contains(pt(0.0, 0.0)));

    let zero_only = InputRegion::from_rects(Some(&[SurfaceRect::new(
        px(10.0),
        px(10.0),
        px(0.0),
        px(20.0),
    )]))
    .unwrap();
    assert!(zero_only.is_empty());

    let region = InputRegion::from_rects(Some(&[SurfaceRect::new(
        px(10.0),
        px(20.0),
        px(30.0),
        px(40.0),
    )]))
    .unwrap();
    assert!(!region.is_empty());
    assert!(region.contains(pt(10.0, 20.0)));
    assert!(region.contains(pt(39.0, 59.0)));
    assert!(!region.contains(pt(40.0, 20.0)));
    assert!(!region.contains(pt(10.0, 60.0)));

    let bad = SurfaceRect::new(px(0.0), px(0.0), px(-1.0), px(10.0));
    assert_eq!(
        InputRegion::from_rects(Some(&[bad])).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
}
