use crate::{Origin, Pixels, Size, px};
use std::io::{Error, Result};

/// Integer extent of a raster buffer in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceSize {
    /// Physical width in pixels.
    pub width: u32,
    /// Physical height in pixels.
    pub height: u32,
}

impl DeviceSize {
    /// Fits the content inside logical bounds without enlarging its native pixels.
    pub fn fit_within(self, bounds: Size, scale: RasterScale) -> Size {
        if self.width == 0 || self.height == 0 {
            return Size::default();
        }
        let ratio = scale
            .0
            .recip()
            .min(f64::from(bounds.width) / f64::from(self.width))
            .min(f64::from(bounds.height) / f64::from(self.height));
        Size {
            width: px((f64::from(self.width) * ratio) as f32),
            height: px((f64::from(self.height) * ratio) as f32),
        }
    }

    /// Returns the logical size at one device pixel per logical pixel.
    pub const fn at_unit_scale(self) -> Size {
        Size {
            width: px(self.width as f32),
            height: px(self.height as f32),
        }
    }
}

/// A half-open rectangle in pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clip {
    /// Inclusive left edge.
    pub left: i64,
    /// Inclusive top edge.
    pub top: i64,
    /// Exclusive right edge.
    pub right: i64,
    /// Exclusive bottom edge.
    pub bottom: i64,
}

impl Clip {
    /// Covers the entire target.
    pub fn canvas(size: DeviceSize) -> Self {
        Self {
            left: 0,
            top: 0,
            right: size.width.into(),
            bottom: size.height.into(),
        }
    }

    /// Returns the overlap of both rectangles.
    pub fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    /// Smallest rectangle containing both nonempty input rectangles.
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Whether the rectangle covers no pixels.
    pub fn empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }
}

/// Device pixels per logical unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterScale(pub f64);

impl RasterScale {
    /// One device pixel per logical pixel.
    pub const ONE: Self = Self(1.0);

    /// Rounds each scaled extent to device pixels, with a minimum of one per axis.
    pub fn buffer_size(self, logical: Size) -> Result<DeviceSize> {
        if !self.0.is_finite() || self.0 <= 0.0 {
            return Err(Error::other("invalid raster scale"));
        }
        let dimension = |length: Pixels| {
            let scaled = (f64::from(length) * self.0).round();
            if !length.is_extent() || scaled > f64::from(u32::MAX) {
                return Err(Error::other("scaled dimension out of range"));
            }
            Ok(scaled.max(1.0) as u32)
        };
        Ok(DeviceSize {
            width: dimension(logical.width)?,
            height: dimension(logical.height)?,
        })
    }

    /// Rounds a logical edge to the nearest physical pixel.
    pub fn edge(self, logical: f64) -> i64 {
        (logical * self.0).round() as i64
    }

    /// Converts a logical box to device pixels by rounding its edges.
    pub fn bounds(self, origin: Origin, size: Size) -> Clip {
        let x = f64::from(origin.x);
        let y = f64::from(origin.y);
        Clip {
            left: self.edge(x),
            top: self.edge(y),
            right: self.edge(x + f64::from(size.width)),
            bottom: self.edge(y + f64::from(size.height)),
        }
    }
}
