use super::{Fill, GradientError, Rgba};
use std::sync::Arc;

/// A color center in normalized fill coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientPoint {
    /// Horizontal and vertical fractions of the fill bounds.
    pub position: [f32; 2],
    /// Color at the center before blending with the other points.
    pub color: Rgba,
    /// Influence radius as a fraction of the shorter side.
    pub radius: f32,
}

/// Four overlapping Gaussian color fields blended in premultiplied sRGB.
#[derive(Clone, Debug, PartialEq)]
pub struct PointGradient(Arc<[GradientPoint; 4]>);

impl PointGradient {
    /// Positions must be in the unit square and radii finite and at least float epsilon.
    pub fn new(points: [GradientPoint; 4]) -> Result<Self, GradientError> {
        if points.iter().any(|p| {
            !p.position.iter().all(|v| (0.0..=1.0).contains(v))
                || !p.radius.is_finite()
                || p.radius < f32::EPSILON
        }) {
            return Err(GradientError::InvalidParameter);
        }
        Ok(Self(Arc::new(points)))
    }

    /// The four controls in application order.
    pub fn points(&self) -> &[GradientPoint; 4] {
        &self.0
    }
}

impl From<PointGradient> for Fill {
    fn from(value: PointGradient) -> Self {
        Self::PointGradient(value)
    }
}
