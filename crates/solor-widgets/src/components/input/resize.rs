//! Drag-resize axes, dimension bounds, and drag tracking for [`super::TextArea`].
use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
    style::Cursor,
};

/// Axes along which a [`super::TextArea`]'s bottom-right drag handle can resize the field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAreaResize {
    /// Hide the resize handle and disallow drag resizing.
    Disabled,
    /// Allow dragging vertically to adjust height only (the default for [`super::TextArea`]).
    #[default]
    Vertical,
    /// Allow dragging horizontally to adjust width only.
    Horizontal,
    /// Allow dragging both width and height simultaneously.
    Both,
}

impl TextAreaResize {
    pub(crate) fn is_enabled(self) -> bool {
        !matches!(self, Self::Disabled)
    }

    pub(crate) fn allows_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }

    pub(crate) fn allows_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }

    pub(crate) fn cursor(self) -> Cursor {
        match self {
            Self::Disabled => Cursor::Default,
            Self::Vertical => Cursor::NsResize,
            Self::Horizontal => Cursor::EwResize,
            Self::Both => Cursor::NwseResize,
        }
    }
}

/// Minimum and maximum outer dimensions enforced when drag-resizing a [`super::TextArea`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizeLimits {
    /// Minimum allowed border-box dimensions.
    pub min: Size,
    /// Maximum allowed border-box dimensions.
    pub max: Size,
}

impl Default for ResizeLimits {
    fn default() -> Self {
        Self {
            min: Size {
                width: px(120.0),
                height: px(64.0),
            },
            max: Size {
                width: px(4096.0),
                height: px(2048.0),
            },
        }
    }
}

impl ResizeLimits {
    /// Builds validated resize bounds, ensuring all extents are positive, finite, and `min <= max`.
    pub fn new(min: Size, max: Size) -> Self {
        assert!(
            [min.width, min.height, max.width, max.height]
                .iter()
                .all(|value| value.get().is_finite() && *value > px(0.0)),
            "input resize limits must be finite and positive"
        );
        assert!(
            min.width <= max.width && min.height <= max.height,
            "input resize minimum must not exceed maximum"
        );
        Self { min, max }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ResizedSize {
    pub width: Option<Pixels>,
    pub height: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DragSession {
    origin: Origin,
    initial: Size,
}

#[derive(Debug, Default)]
pub(crate) struct ResizeTracker {
    pub axes: TextAreaResize,
    pub limits: ResizeLimits,
    pub measured: Size,
    dragging: Option<DragSession>,
}

impl ResizeTracker {
    pub(crate) fn new(axes: TextAreaResize, limits: ResizeLimits) -> Self {
        Self {
            axes,
            limits,
            measured: limits.min,
            dragging: None,
        }
    }

    pub(crate) fn begin(&mut self, pointer: Origin) {
        self.dragging = Some(DragSession {
            origin: pointer,
            initial: Size {
                width: self.measured.width.max(px(1.0)),
                height: self.measured.height.max(px(1.0)),
            },
        });
    }

    pub(crate) fn end(&mut self) {
        self.dragging = None;
    }

    pub(crate) fn update(&self, pointer: Origin, current: ResizedSize) -> Option<ResizedSize> {
        let session = self.dragging?;
        let dx = pointer.x - session.origin.x;
        let dy = pointer.y - session.origin.y;
        let next = ResizedSize {
            width: if self.axes.allows_horizontal() {
                Some(px((session.initial.width + dx).get().clamp(
                    self.limits.min.width.get(),
                    self.limits.max.width.get(),
                )))
            } else {
                current.width
            },
            height: if self.axes.allows_vertical() {
                Some(px((session.initial.height + dy).get().clamp(
                    self.limits.min.height.get(),
                    self.limits.max.height.get(),
                )))
            } else {
                current.height
            },
        };
        (next != current).then_some(next)
    }
}
