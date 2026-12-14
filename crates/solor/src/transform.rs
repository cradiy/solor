//! Two-dimensional affine transform matrices resolved from [`crate::style::Transform`] lists.
use crate::{
    Length, Pixels, Result,
    layout::{ComputedLength, Origin, Size},
    length::UnitResolver,
    px,
    style::Transform,
    transition::Interpolate,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Operation {
    Translate(ComputedLength, ComputedLength),
    Scale(f32, f32),
    Rotate(f32),
}

pub(crate) type Operations = smallvec::SmallVec<[Operation; 2]>;

impl Operation {
    pub(crate) fn resolve(op: Transform, units: UnitResolver) -> Result<Self> {
        Ok(match op {
            Transform::Translate(x, y) => {
                let zero = ComputedLength::Pixels(px(0.0));
                Self::Translate(
                    units.offset(x)?.unwrap_or(zero),
                    units.offset(y)?.unwrap_or(zero),
                )
            }
            Transform::Scale(x, y) => {
                anyhow::ensure!(
                    x.is_finite() && y.is_finite(),
                    "transform scale must be finite"
                );
                Self::Scale(x, y)
            }
            Transform::RotateDegrees(deg) => {
                anyhow::ensure!(deg.is_finite(), "transform rotation must be finite");
                Self::Rotate(deg)
            }
        })
    }

    fn identity(self) -> Self {
        match self {
            Self::Translate(..) => {
                let zero = ComputedLength::Pixels(px(0.0));
                Self::Translate(zero, zero)
            }
            Self::Scale(..) => Self::Scale(1.0, 1.0),
            Self::Rotate(_) => Self::Rotate(0.0),
        }
    }
}

impl Interpolate for Operations {
    fn interpolate(&self, target: &Self, t: f32) -> Self {
        use Operation::*;
        (0..self.len().max(target.len()))
            .map(|i| {
                let a = self.get(i).copied().unwrap_or_else(|| target[i].identity());
                let b = target.get(i).copied().unwrap_or_else(|| a.identity());
                match (a, b) {
                    (Translate(x, y), Translate(u, v)) => {
                        Translate(x.interpolate(&u, t), y.interpolate(&v, t))
                    }
                    (Scale(x, y), Scale(u, v)) => Scale(x.interpolate(&u, t), y.interpolate(&v, t)),
                    (Rotate(a), Rotate(b)) => Rotate(a.interpolate(&b, t)),
                    _ => unreachable!("only matching transform operations are animated"),
                }
            })
            .collect()
    }
}

/// Two-dimensional affine matrix mapping `(x, y)` to
/// `(a * x + c * y + tx, b * x + d * y + ty)` in view-local logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    /// Horizontal scale / cosine term.
    pub a: f32,
    /// Vertical shear / sine term.
    pub b: f32,
    /// Horizontal shear / negative sine term.
    pub c: f32,
    /// Vertical scale / cosine term.
    pub d: f32,
    /// Horizontal translation in logical pixels.
    pub tx: f32,
    /// Vertical translation in logical pixels.
    pub ty: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform2D {
    /// The identity transform leaving all coordinates unchanged.
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// Returns `true` when all matrix entries are finite floating-point numbers.
    pub fn is_finite(&self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.c.is_finite()
            && self.d.is_finite()
            && self.tx.is_finite()
            && self.ty.is_finite()
    }

    /// Returns `true` when this transform is within floating-point tolerance of [`Self::IDENTITY`].
    pub fn is_identity(&self) -> bool {
        (self.a - 1.0).abs() <= 1e-6
            && self.b.abs() <= 1e-6
            && self.c.abs() <= 1e-6
            && (self.d - 1.0).abs() <= 1e-6
            && self.tx.abs() <= 1e-5
            && self.ty.abs() <= 1e-5
    }

    /// Computes the determinant `a * d - b * c` of the linear 2x2 submatrix.
    pub fn determinant(&self) -> f64 {
        f64::from(self.a) * f64::from(self.d) - f64::from(self.b) * f64::from(self.c)
    }

    /// Returns `true` when this matrix is finite and non-singular.
    pub fn is_invertible(&self) -> bool {
        let det = self.determinant();
        det.is_finite() && det.abs() > 1e-9
    }

    /// Computes the inverse affine transform when non-singular.
    pub fn inverse(&self) -> Option<Self> {
        let det = self.determinant();
        if !det.is_finite() || det.abs() <= 1e-9 {
            return None;
        }
        let inv_det = 1.0 / det;
        let a = f64::from(self.d) * inv_det;
        let b = -f64::from(self.b) * inv_det;
        let c = -f64::from(self.c) * inv_det;
        let d = f64::from(self.a) * inv_det;
        let tx = f64::from(self.tx);
        let ty = f64::from(self.ty);
        let inv = Self {
            a: a as f32,
            b: b as f32,
            c: c as f32,
            d: d as f32,
            tx: -(a * tx + c * ty) as f32,
            ty: -(b * tx + d * ty) as f32,
        };
        inv.is_finite().then_some(inv)
    }

    /// Returns the matrix product `self * rhs` (applies `rhs` first, then `self`).
    pub fn concat(self, rhs: Self) -> Self {
        let (a0, b0, c0, d0, tx0, ty0) = (
            f64::from(self.a),
            f64::from(self.b),
            f64::from(self.c),
            f64::from(self.d),
            f64::from(self.tx),
            f64::from(self.ty),
        );
        let (a1, b1, c1, d1, tx1, ty1) = (
            f64::from(rhs.a),
            f64::from(rhs.b),
            f64::from(rhs.c),
            f64::from(rhs.d),
            f64::from(rhs.tx),
            f64::from(rhs.ty),
        );
        Self {
            a: (a0 * a1 + c0 * b1) as f32,
            b: (b0 * a1 + d0 * b1) as f32,
            c: (a0 * c1 + c0 * d1) as f32,
            d: (b0 * c1 + d0 * d1) as f32,
            tx: (a0 * tx1 + c0 * ty1 + tx0) as f32,
            ty: (b0 * tx1 + d0 * ty1 + ty0) as f32,
        }
    }

    /// Creates a pure translation matrix.
    pub fn translation(tx: f32, ty: f32) -> Self {
        Self {
            tx,
            ty,
            ..Self::IDENTITY
        }
    }

    /// Creates a pure scale matrix around `(0, 0)`.
    pub fn scale(sx: f32, sy: f32) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::IDENTITY
        }
    }

    /// Creates a clockwise rotation matrix in degrees in Y-down screen coordinates.
    pub fn rotation_degrees(degrees: f32) -> Self {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        Self {
            a: cos as f32,
            b: sin as f32,
            c: -sin as f32,
            d: cos as f32,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// Maps an `(x, y)` pair in `f64` precision.
    pub fn map_xy(&self, x: f64, y: f64) -> (f64, f64) {
        (
            f64::from(self.a) * x + f64::from(self.c) * y + f64::from(self.tx),
            f64::from(self.b) * x + f64::from(self.d) * y + f64::from(self.ty),
        )
    }

    /// Maps a logical [`Origin`] point.
    pub fn map_point(&self, point: Origin) -> Origin {
        let (x, y) = self.map_xy(f64::from(point.x), f64::from(point.y));
        Origin {
            x: px(x as f32),
            y: px(y as f32),
        }
    }

    /// Computes the tight axis-aligned bounding box of a transformed rectangle.
    pub fn map_rect(&self, origin: Origin, size: Size) -> (Origin, Size) {
        let x0 = f64::from(origin.x);
        let y0 = f64::from(origin.y);
        let x1 = x0 + f64::from(size.width);
        let y1 = y0 + f64::from(size.height);
        let corners = [
            self.map_xy(x0, y0),
            self.map_xy(x1, y0),
            self.map_xy(x1, y1),
            self.map_xy(x0, y1),
        ];
        let min_x = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        let max_x = corners
            .iter()
            .map(|c| c.0)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
        let max_y = corners
            .iter()
            .map(|c| c.1)
            .fold(f64::NEG_INFINITY, f64::max);
        (
            Origin {
                x: px(min_x as f32),
                y: px(min_y as f32),
            },
            Size {
                width: px((max_x - min_x).max(0.0) as f32),
                height: px((max_y - min_y).max(0.0) as f32),
            },
        )
    }

    /// Conjugates this transform by `offset` (`T(offset) * self * T(-offset)`), keeping
    /// the transformed geometry shifted by `offset` when its inner primitives shift by `offset`.
    pub fn translate_origin(&self, offset: Origin) -> Self {
        let dx = offset.x.get();
        let dy = offset.y.get();
        Self::translation(dx, dy)
            .concat(*self)
            .concat(Self::translation(-dx, -dy))
    }

    pub(crate) fn from_style(
        ops: &[Operation],
        origin_x: Length,
        origin_y: Length,
        bounds_origin: Origin,
        bounds_size: Size,
        units: UnitResolver,
    ) -> Result<Option<Self>> {
        if ops.is_empty() {
            return Ok(None);
        }
        let ox = resolve_origin_axis(origin_x, bounds_size.width, units)?;
        let oy = resolve_origin_axis(origin_y, bounds_size.height, units)?;
        let px_origin = bounds_origin.x.get() + ox;
        let py_origin = bounds_origin.y.get() + oy;
        anyhow::ensure!(
            px_origin.is_finite() && py_origin.is_finite(),
            "transform origin must be finite"
        );

        let mut acc = Self::translation(px_origin, py_origin);
        for &op in ops {
            let step = match op {
                Operation::Translate(x, y) => Self::translation(
                    x.resolve_at(bounds_size.width).get(),
                    y.resolve_at(bounds_size.height).get(),
                ),
                Operation::Scale(x, y) => Self::scale(x, y),
                Operation::Rotate(deg) => Self::rotation_degrees(deg),
            };
            acc = acc.concat(step);
        }
        acc = acc.concat(Self::translation(-px_origin, -py_origin));
        anyhow::ensure!(acc.is_finite(), "transform matrix must be finite");
        if acc.is_identity() {
            Ok(None)
        } else {
            Ok(Some(acc))
        }
    }
}

fn resolve_origin_axis(length: Length, reference: Pixels, units: UnitResolver) -> Result<f32> {
    let val = match length {
        Length::Auto => reference.get() * 0.5,
        Length::Percent(p) => {
            anyhow::ensure!(p.is_finite(), "transform origin percentage must be finite");
            reference.get() * (p * 0.01)
        }
        Length::Absolute(abs) => units.absolute(abs).get(),
    };
    anyhow::ensure!(val.is_finite(), "transform origin must be finite");
    Ok(val)
}
