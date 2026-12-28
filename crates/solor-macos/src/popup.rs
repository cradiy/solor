use anyhow::{Result, ensure};
use objc2_foundation::{NSPoint, NSRect, NSSize};
pub(crate) use solor::platform::popup_geometry::{InputRegion, validate_popup_size};
#[cfg(test)]
use solor::{
    layout::Origin,
    platform::{SurfaceRect, popup_geometry::clip_anchor_rect},
};
use solor::{
    layout::Size,
    platform::{PopupOptions, popup_geometry::place},
    px,
};
#[cfg(test)]
use std::io;

pub(crate) fn compute_popup_frame(
    options: &PopupOptions,
    parent_content_screen: NSRect,
    screen_visible: NSRect,
) -> Result<NSRect> {
    let parent_size = Size {
        width: px(parent_content_screen.size.width as f32),
        height: px(parent_content_screen.size.height as f32),
    };
    let x = parent_content_screen.origin.x;
    let top = parent_content_screen.origin.y + parent_content_screen.size.height;
    let left = screen_visible.origin.x - x;
    let bottom = top - screen_visible.origin.y;
    let (dx, dy, final_w, final_h) = place(
        options,
        parent_size,
        [
            left,
            bottom - screen_visible.size.height,
            left + screen_visible.size.width,
            bottom,
        ],
    )?;
    let final_x = x + dx;
    let appkit_y = top - (dy + final_h);
    let frame = NSRect::new(
        NSPoint::new(final_x, appkit_y),
        NSSize::new(final_w, final_h),
    );
    ensure!(
        frame.origin.x.is_finite()
            && frame.origin.y.is_finite()
            && frame.size.width.is_finite()
            && frame.size.height.is_finite(),
        "computed popup frame is not finite"
    );
    Ok(frame)
}

#[cfg(test)]
#[path = "../tests/unit/popup.rs"]
mod tests;
