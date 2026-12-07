//! Theme-aware symbolic box shadows and conversions for style layers.
use std::rc::Rc;

use solor::{Pixels, Rgba, px, style::BoxShadow};

use crate::{
    style::{ShadowOverride, StyleValue},
    theme::{ResolveContext, StyleError},
};

/// Symbolic box-shadow descriptor whose color resolves dynamically against the active theme context.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleShadow {
    /// Horizontal displacement.
    pub x: Pixels,
    /// Vertical displacement.
    pub y: Pixels,
    /// Blur radius (must be finite and nonnegative).
    pub blur: Pixels,
    /// Expansion before blurring (negative lengths contract).
    pub spread: Pixels,
    /// Symbolic shadow color resolved against the active theme context.
    pub color: StyleValue<Rgba>,
    /// Cast shadow inside the border box when `true`.
    pub inset: bool,
}

impl StyleShadow {
    /// Creates an outer symbolic box shadow with the given offset and theme-aware color.
    pub fn new(x: Pixels, y: Pixels, color: impl Into<StyleValue<Rgba>>) -> Self {
        Self {
            x,
            y,
            blur: px(0.0),
            spread: px(0.0),
            color: color.into(),
            inset: false,
        }
    }

    /// Softens the shadow edge by the given blur radius.
    pub fn blur(mut self, radius: Pixels) -> Self {
        self.blur = radius;
        self
    }

    /// Expands the shadow before blurring. Negative lengths contract it.
    pub fn spread(mut self, length: Pixels) -> Self {
        self.spread = length;
        self
    }

    /// Casts the shadow inside the border box.
    pub fn inset(mut self) -> Self {
        self.inset = true;
        self
    }

    /// Validates numeric parameters and resolves `color` against `context`.
    pub(crate) fn resolve(&self, context: &ResolveContext<'_>) -> Result<BoxShadow, StyleError> {
        if !self.x.get().is_finite()
            || !self.y.get().is_finite()
            || !self.spread.get().is_finite()
            || !self.blur.get().is_finite()
            || self.blur.get() < 0.0
        {
            return Err(StyleError::new(
                "shadow",
                "expected finite offsets and nonnegative blur",
            ));
        }
        let color = self
            .color
            .resolve(context)
            .map_err(|e| StyleError::new("shadow", e.to_string()))?;
        Ok(BoxShadow {
            x: self.x.into(),
            y: self.y.into(),
            blur: self.blur.into(),
            spread: self.spread.into(),
            color,
            inset: self.inset,
        })
    }
}

/// Converts concrete [`BoxShadow`] or symbolic [`StyleShadow`] values into a [`ShadowOverride`].
pub trait IntoStyleShadows {
    /// Converts `self` into a style layer shadow override.
    fn into_shadow_override(self) -> ShadowOverride;
}

impl IntoStyleShadows for BoxShadow {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::Set(Rc::from([self]))
    }
}

impl IntoStyleShadows for Rc<[BoxShadow]> {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::Set(self)
    }
}

impl IntoStyleShadows for Vec<BoxShadow> {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::Set(Rc::from(self))
    }
}

impl IntoStyleShadows for &[BoxShadow] {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::Set(Rc::from(self))
    }
}

impl<const N: usize> IntoStyleShadows for [BoxShadow; N] {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::Set(Rc::from(self))
    }
}

impl IntoStyleShadows for StyleShadow {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::SetSymbolic(Rc::from([self]))
    }
}

impl IntoStyleShadows for Rc<[StyleShadow]> {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::SetSymbolic(self)
    }
}

impl IntoStyleShadows for Vec<StyleShadow> {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::SetSymbolic(Rc::from(self))
    }
}

impl IntoStyleShadows for &[StyleShadow] {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::SetSymbolic(Rc::from(self))
    }
}

impl<const N: usize> IntoStyleShadows for [StyleShadow; N] {
    fn into_shadow_override(self) -> ShadowOverride {
        ShadowOverride::SetSymbolic(Rc::from(self))
    }
}
