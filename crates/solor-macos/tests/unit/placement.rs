use super::*;

#[test]
fn rect_to_physical_clip_converts_primary_and_secondary_cocoa_coords() {
    let primary_height = 1080.0;
    let primary_work = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1920.0, 1055.0));
    assert_eq!(
        rect_to_physical_clip(primary_work, primary_height, 2.0),
        Clip {
            left: 0,
            top: 50,
            right: 3840,
            bottom: 2160,
        }
    );

    // Secondary monitor stacked above primary (Cocoa y = 1080..2160 -> Solor y = -1080..0)
    let upper = NSRect::new(NSPoint::new(-320.0, 1080.0), NSSize::new(2560.0, 1440.0));
    assert_eq!(
        rect_to_physical_clip(upper, primary_height, 1.0),
        Clip {
            left: -320,
            top: -1440,
            right: 2240,
            bottom: 0,
        }
    );
}

#[test]
fn placement_round_trip_and_clamping() {
    // Cocoa work area with 25pt top menu bar and 70pt left dock on a 1920x1080 primary display.
    let visible = NSRect::new(NSPoint::new(70.0, 0.0), NSSize::new(1850.0, 1055.0));
    let outer_size = NSSize::new(800.0, 528.0);
    let content_size = Size {
        width: px(800.0),
        height: px(500.0),
    };
    let pos = Origin {
        x: px(120.0),
        y: px(80.0),
    };

    let frame = target_appkit_frame(visible, pos, outer_size, false).unwrap();
    assert_eq!(frame.origin.x, 190.0);
    // Top of visibleFrame = 1055; top of window = 1055 - 80 = 975; origin.y = 975 - 528 = 447.
    assert_eq!(frame.origin.y, 447.0);

    let read_back = placement_from_bounds("1".into(), frame, content_size, visible, false, true);
    assert_eq!(read_back.position, pos);
    assert_eq!(read_back.size, content_size);
    assert!(!read_back.maximized);
    assert!(read_back.fullscreen);

    // Moving onto a smaller display clamps origin cleanly inside visibleFrame.
    let moved = target_appkit_frame(
        NSRect::new(NSPoint::new(1920.0, 100.0), NSSize::new(1280.0, 720.0)),
        Origin {
            x: px(2000.0),
            y: px(900.0),
        },
        outer_size,
        true,
    )
    .unwrap();
    assert_eq!(moved.origin.x, 1920.0 + (1280.0 - 800.0));
    assert_eq!(moved.origin.y, 100.0);
}

#[test]
fn clamp_content_size_rejects_invalid_and_enforces_limits() {
    assert!(
        clamp_content_size(
            Size {
                width: px(0.0),
                height: px(100.0),
            },
            None,
            None,
        )
        .is_err()
    );
    assert!(
        clamp_content_size(
            Size {
                width: px(f32::NAN),
                height: px(100.0),
            },
            None,
            None,
        )
        .is_err()
    );

    let clamped = clamp_content_size(
        Size {
            width: px(50.0),
            height: px(2000.0),
        },
        Some(Size {
            width: px(200.0),
            height: px(120.0),
        }),
        Some(Size {
            width: px(1000.0),
            height: px(900.0),
        }),
    )
    .unwrap();
    assert_eq!(clamped.width, px(200.0));
    assert_eq!(clamped.height, px(900.0));
}
