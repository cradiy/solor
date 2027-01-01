use crate::{Pixels, px};

/// Extent on both axes in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Horizontal extent.
    pub width: Pixels,
    /// Vertical extent.
    pub height: Pixels,
}

impl Size {
    /// Whether both dimensions are finite and nonnegative.
    pub fn is_valid(self) -> bool {
        self.width.is_extent() && self.height.is_extent()
    }
}

/// Position relative to the parent's origin in layout units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Origin {
    /// Horizontal offset.
    pub x: Pixels,
    /// Vertical offset.
    pub y: Pixels,
}

impl Origin {
    /// Adds an offset when both resulting coordinates are finite.
    pub fn checked_add(self, offset: Self) -> Option<Self> {
        Some(Self {
            x: self.x.checked_add(offset.x)?,
            y: self.y.checked_add(offset.y)?,
        })
    }
}

/// Values for the four sides of a box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges<T = Pixels> {
    /// Value on the upper edge.
    pub top: T,
    /// Value on the right edge.
    pub right: T,
    /// Value on the lower edge.
    pub bottom: T,
    /// Value on the left edge.
    pub left: T,
}

impl<T: Copy> Edges<T> {
    /// Assigns one value to all four sides.
    pub const fn all(value: T) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

impl<T> Edges<T> {
    /// Combines corresponding sides of two boxes.
    pub fn zip_map(self, target: Self, mut f: impl FnMut(T, T) -> T) -> Self {
        Self {
            top: f(self.top, target.top),
            right: f(self.right, target.right),
            bottom: f(self.bottom, target.bottom),
            left: f(self.left, target.left),
        }
    }
}

/// Profile joining the straight edges of a rounded box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CornerCurve {
    /// Circular arcs.
    #[default]
    Circular,
    /// Fourth-power superellipse with zero curvature at the straight edges.
    G2,
}

impl CornerCurve {
    /// Tests a point inside the corner square, measured from its outer vertex.
    pub fn contains(self, x: f64, y: f64, radius: f64) -> bool {
        if x >= radius || y >= radius {
            return true;
        }
        let dx = radius - x;
        let dy = radius - y;
        match self {
            Self::Circular => dx * dx + dy * dy <= radius * radius,
            Self::G2 => dx.powi(4) + dy.powi(4) <= radius.powi(4),
        }
    }

    /// Horizontal inset at a distance from a horizontal edge.
    pub fn inset(self, rx: f64, ry: f64, dy: f64) -> f64 {
        if dy >= ry {
            return 0.;
        }
        let k = 1. - dy / ry;
        let x = match self {
            Self::Circular => (1. - k * k).sqrt(),
            Self::G2 => (1. - k.powi(4)).sqrt().sqrt(),
        };
        rx * (1. - x)
    }
}

/// Values at each corner of a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners<T> {
    /// Upper left corner.
    pub top_left: T,
    /// Upper right corner.
    pub top_right: T,
    /// Lower right corner.
    pub bottom_right: T,
    /// Lower left corner.
    pub bottom_left: T,
}

impl<T: Copy> Corners<T> {
    /// Assigns the same value to every corner.
    pub const fn all(value: T) -> Self {
        Self {
            top_left: value,
            top_right: value,
            bottom_right: value,
            bottom_left: value,
        }
    }
}

impl<T> Corners<T> {
    /// Transforms each value while preserving its corner.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Corners<U> {
        Corners {
            top_left: f(self.top_left),
            top_right: f(self.top_right),
            bottom_right: f(self.bottom_right),
            bottom_left: f(self.bottom_left),
        }
    }
}

impl From<Pixels> for Corners<Pixels> {
    fn from(radius: Pixels) -> Self {
        Self::all(radius)
    }
}

impl Corners<Pixels> {
    /// Whether all four radii are finite and nonnegative.
    pub fn valid_radii(self) -> bool {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
        .into_iter()
        .all(Pixels::is_extent)
    }

    /// Scales all radii proportionally until adjacent corners fit each edge.
    pub fn fit_to(self, size: Size) -> Self {
        let r = self.map(f64::from);
        let horizontal = (r.top_left + r.top_right).max(r.bottom_left + r.bottom_right);
        let vertical = (r.top_left + r.bottom_left).max(r.top_right + r.bottom_right);
        let mut factor = 1.0_f64;
        if horizontal > f64::from(size.width) {
            factor = f64::from(size.width) / horizontal;
        }
        if vertical > f64::from(size.height) {
            factor = factor.min(f64::from(size.height) / vertical);
        }
        if factor == 1.0 {
            self
        } else {
            r.map(|radius| px((radius * factor) as f32))
        }
    }
}
