use super::*;

#[test]
fn restore_on_scaled_left_monitor_with_top_taskbar() -> io::Result<()> {
    let bounds = Clip {
        left: -1920,
        top: -120,
        right: 0,
        bottom: 960,
    };
    let display = DisplayInfo {
        id: "left".into(),
        name: "Left".into(),
        primary: false,
        bounds,
        work_area: Clip { top: -60, ..bounds },
        scale_factor: 1.5,
        refresh_rate_hz: None,
    };
    let chrome = POINT { x: 24, y: 60 };
    let size = Size {
        width: px(800.),
        height: px(500.),
    };
    let origin = Origin {
        x: px(120.),
        y: px(80.),
    };
    let rect = workspace_rect(&display, origin, size, chrome, true)?;
    assert_eq!(
        (rect.left, rect.top, rect.right, rect.bottom),
        (-1740, 0, -516, 810)
    );
    assert_eq!(logical_bounds(&display, rect, chrome), (origin, size));

    let previous = Origin {
        x: px(1800.),
        y: px(900.),
    };
    let fitted = workspace_rect(&display, previous, size, chrome, true)?;
    assert_eq!((fitted.right, fitted.bottom), (0, 900));
    assert_eq!(logical_bounds(&display, fitted, chrome).1, size);
    Ok(())
}
