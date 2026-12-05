//! Theme-aware multi-stop gradients and animated border motion descriptors.
use solor::{ColorStop, Gradient, GradientKind, Rgba, color_stop};

use crate::{
    style::StyleValue,
    theme::{ResolveContext, StyleError},
};

/// Ordered stop on a theme-aware [`StyleGradient`].
#[derive(Clone, Debug, PartialEq)]
pub struct GradientStop {
    /// Normalized offset along the ramp in `0.0..=1.0`.
    pub position: f32,
    /// Symbolic color resolved at evaluation time.
    pub color: StyleValue<Rgba>,
}

/// Symbolic multi-stop gradient whose stops follow theme, mode, and scope changes.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleGradient {
    /// Geometry used to project local element coordinates onto the ramp.
    pub kind: GradientKind,
    /// Base clockwise angle in degrees (`0.0` points upward, `180.0` downward).
    pub angle: f32,
    /// Between 2 and 64 ordered color stops.
    pub stops: Vec<GradientStop>,
}

impl StyleGradient {
    /// Builds a gradient with explicit `kind`, `angle`, and `(position, color)` stops.
    pub fn new(
        kind: GradientKind,
        angle: f32,
        stops: impl IntoIterator<Item = (f32, StyleValue<Rgba>)>,
    ) -> Self {
        Self {
            kind,
            angle,
            stops: stops
                .into_iter()
                .map(|(position, color)| GradientStop { position, color })
                .collect(),
        }
    }

    /// Builds a linear gradient oriented at `angle` degrees.
    pub fn linear(angle: f32, stops: impl IntoIterator<Item = (f32, StyleValue<Rgba>)>) -> Self {
        Self::new(GradientKind::Linear, angle, stops)
    }

    /// Builds an angular (conic sweep) gradient starting at `angle` degrees.
    pub fn angular(angle: f32, stops: impl IntoIterator<Item = (f32, StyleValue<Rgba>)>) -> Self {
        Self::new(GradientKind::Angular, angle, stops)
    }

    /// Validates geometry and resolves every stop against `context`.
    pub(crate) fn resolve(
        &self,
        context: &ResolveContext<'_>,
    ) -> Result<ResolvedGradient, StyleError> {
        if !self.angle.is_finite()
            || self.stops.len() < 2
            || self.stops.len() > 64
            || self
                .stops
                .iter()
                .any(|s| !s.position.is_finite() || !(0.0..=1.0).contains(&s.position))
            || self.stops.windows(2).any(|w| w[0].position > w[1].position)
        {
            return Err(StyleError::new(
                "gradient",
                "expected a finite angle and 2..=64 ordered stops in 0.0..=1.0",
            ));
        }
        let mut stops = Vec::with_capacity(self.stops.len());
        for stop in &self.stops {
            stops.push(color_stop(stop.color.resolve(context)?, stop.position));
        }
        Ok(ResolvedGradient {
            kind: self.kind,
            angle: self.angle,
            stops,
        })
    }
}

/// Validated gradient ready to construct a [`solor::Gradient`] at any rotation phase.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedGradient {
    /// Gradient geometry.
    pub kind: GradientKind,
    /// Base clockwise angle in degrees.
    pub angle: f32,
    /// Concrete resolved color stops.
    pub stops: Vec<ColorStop>,
}

impl ResolvedGradient {
    /// Builds a concrete [`solor::Gradient`] rotated by `phase_degrees`.
    pub fn to_solor(&self, phase_degrees: f32) -> Gradient {
        Gradient::new(
            self.kind,
            (self.angle + phase_degrees).rem_euclid(360.0),
            self.stops.iter().copied(),
        )
        .expect("resolved gradient was already validated")
    }
}

/// Animation behavior for a widget's border paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderMotion {
    /// Static border with no frame animation.
    Still,
    /// Rotates a border gradient continuously around the perimeter.
    Flow {
        /// Duration of one full 360-degree cycle in seconds (must be finite and positive).
        seconds_per_cycle: f32,
    },
}
