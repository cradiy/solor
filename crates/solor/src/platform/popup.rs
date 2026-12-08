use super::{SurfaceRect, WindowBackground, WindowHandle};
use crate::{Pixels, layout::Size, pointer::PointerEvent, px};

/// A point on the bounds of the parent anchor or the popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupAnchor {
    /// Center.
    Center,
    /// Top edge midpoint.
    Top,
    /// Bottom edge midpoint.
    Bottom,
    /// Left edge midpoint.
    Left,
    /// Right edge midpoint.
    Right,
    /// Top left corner.
    TopLeft,
    /// Top right corner.
    TopRight,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom right corner.
    BottomRight,
}

/// Ways the host may fit a popup along one axis. By default it may slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupAdjustment {
    /// Mirror the anchor and attachment points along this axis.
    pub flip: bool,
    /// Move the popup inside the available bounds.
    pub slide: bool,
    /// Reduce the popup size to fit inside the available bounds.
    pub resize: bool,
}

impl Default for PopupAdjustment {
    fn default() -> Self {
        Self {
            flip: false,
            slide: true,
            resize: false,
        }
    }
}

/// Placement of a popup relative to its parent's content.
#[derive(Clone, Debug)]
pub struct PopupOptions {
    /// Parent window or popup. Defaults to the triggering input's window.
    pub parent: Option<WindowHandle>,
    /// Requests a grab using the parent window's triggering pointer, touch or key press.
    pub grab: bool,
    /// Lets pointer and touch input pass through the entire popup surface.
    pub input_transparent: bool,
    /// Origin and extent of the anchor rectangle in parent-local logical pixels.
    pub anchor_rect: SurfaceRect,
    /// Preferred logical popup size.
    pub size: Size,
    /// Point on the anchor rectangle used for placement.
    pub anchor: PopupAnchor,
    /// Point on the popup aligned to the parent anchor.
    pub attachment: PopupAnchor,
    /// Adjustments allowed at the left and right screen edges.
    pub horizontal: PopupAdjustment,
    /// Adjustments allowed at the top and bottom screen edges.
    pub vertical: PopupAdjustment,
    /// Composition of the popup background with the desktop.
    pub background: WindowBackground,
}

impl PopupOptions {
    /// Places a popup below the anchor rectangle, aligned with its left edge.
    pub fn new(anchor_rect: SurfaceRect, size: Size) -> Self {
        Self {
            parent: None,
            grab: true,
            input_transparent: false,
            anchor_rect,
            size,
            anchor: PopupAnchor::BottomLeft,
            attachment: PopupAnchor::TopLeft,
            horizontal: PopupAdjustment::default(),
            vertical: PopupAdjustment {
                flip: true,
                ..Default::default()
            },
            background: WindowBackground::Opaque,
        }
    }

    /// Opens a context menu at the pointer, allowing it to flip at screen edges.
    pub fn at_pointer(event: &PointerEvent, width: Pixels, height: Pixels) -> Self {
        let point = event.sample.position;
        let mut options = Self::new(
            SurfaceRect::new(point.x, point.y, px(1.), px(1.)),
            Size { width, height },
        );
        options.anchor = PopupAnchor::TopLeft;
        options.horizontal.flip = true;
        options
    }

    /// Anchors a popup to the element receiving a pointer event.
    pub fn below(event: &PointerEvent, width: Pixels, height: Pixels) -> Self {
        Self::new(event.bounds(), Size { width, height })
    }

    /// Places a submenu to the right of its triggering item, with aligned top edges.
    pub fn beside(event: &PointerEvent, width: Pixels, height: Pixels) -> Self {
        Self {
            anchor: PopupAnchor::TopRight,
            horizontal: PopupAdjustment {
                flip: true,
                ..Default::default()
            },
            vertical: PopupAdjustment::default(),
            ..Self::below(event, width, height)
        }
    }
}
