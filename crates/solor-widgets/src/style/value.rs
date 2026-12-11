//! Symbolic style values, typed token references, and transformations.
use std::{fmt::Debug, marker::PhantomData};

use solor::{Pixels, Rgba, SharedString, px};

use crate::theme::{ModeValues, ResolveContext, StyleError, TokenDefinition};

/// Typed token reference relative to the active style set unless qualified.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Token<T> {
    /// Token identifier within the resolved style set or local scope.
    pub name: SharedString,
    /// Optional explicit style-set qualifier bypassing local scope overrides.
    pub style_set: Option<Box<SharedString>>,
    marker: PhantomData<T>,
}

impl<T> Token<T> {
    /// Creates an unqualified reference to the semantic token `name`.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            style_set: None,
            marker: PhantomData,
        }
    }

    /// Creates an unqualified reference from a static token identifier without allocating.
    pub const fn from_static(name: &'static str) -> Self {
        Self {
            name: SharedString::from_static(name),
            style_set: None,
            marker: PhantomData,
        }
    }

    /// Qualifies this token reference to read directly from `style_set`, bypassing local scopes.
    pub fn in_style_set(mut self, style_set: impl Into<SharedString>) -> Self {
        self.style_set = Some(Box::new(style_set.into()));
        self
    }

    /// Returns the explicit style-set qualifier, if present.
    pub fn style_set_name(&self) -> Option<&str> {
        self.style_set.as_deref().map(SharedString::as_str)
    }
}

/// Symbolic value expression remaining unresolved until evaluated against a [`ResolveContext`].
#[derive(Clone, Debug, PartialEq)]
pub enum StyleValue<T: StyleType> {
    /// Fixed literal value independent of theme mode switches.
    Literal {
        /// Concrete literal value.
        value: T,
    },
    /// Reference to a semantic token resolved dynamically in context.
    Token {
        /// Referenced token descriptor.
        token: Token<T>,
    },
    /// Derived transformation applied to a nested symbolic value.
    Derived {
        /// Source expression being transformed.
        source: Box<Self>,
        /// Typed transformation operation.
        transform: T::Transform,
    },
    /// Linear blend between two resolved expressions (`0.0` = `from`, `1.0` = `to`).
    Mix {
        /// Starting expression.
        from: Box<Self>,
        /// Target expression.
        to: Box<Self>,
        /// Blend weight in `0.0..=1.0`.
        weight: f32,
    },
}

impl<T: StyleType> From<T> for StyleValue<T> {
    fn from(value: T) -> Self {
        Self::Literal { value }
    }
}

impl<T: StyleType> From<Token<T>> for StyleValue<T> {
    fn from(token: Token<T>) -> Self {
        Self::Token { token }
    }
}

impl<T: StyleType> StyleValue<T> {
    /// Linearly mixes this expression toward `other` by `weight` (`0.0..=1.0`).
    pub fn mix(self, other: impl Into<Self>, weight: f32) -> Self {
        Self::Mix {
            from: Box::new(self),
            to: Box::new(other.into()),
            weight,
        }
    }

    /// Resolves this symbolic expression against `context`.
    pub fn resolve(&self, context: &ResolveContext<'_>) -> Result<T, StyleError> {
        context.resolve(self)
    }
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for solor::Rgba {}
    impl Sealed for solor::Pixels {}
    impl Sealed for f32 {}
}

/// Color transformation operations supported on symbolic color values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorTransform {
    /// Multiplies straight alpha by `factor` in `0.0..=1.0`.
    Opacity {
        /// Alpha multiplier in `0.0..=1.0`.
        factor: f32,
    },
}

/// Numeric transformation operations supported on length and scalar values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumericTransform {
    /// Multiplies the resolved number or length by `factor`.
    Scale {
        /// Multiplicative factor (must be finite).
        factor: f32,
    },
}

/// Supported property types for symbolic tokens and expressions.
pub trait StyleType: sealed::Sealed + Clone + Debug + PartialEq + 'static {
    /// Transformation type applicable to values of `Self`.
    type Transform: Clone + Debug + PartialEq;

    /// Returns `true` when the concrete resolved value satisfies numeric bounds.
    fn validate(&self) -> bool;

    /// Linearly interpolates from `self` toward `other` at `weight`.
    fn mix(self, other: Self, weight: f32) -> Self;

    /// Applies `operation` to `self`, returning `None` if parameters are invalid.
    fn transform(self, operation: &Self::Transform) -> Option<Self>;

    /// Extracts matching typed mode values from a [`TokenDefinition`].
    fn definition(value: &TokenDefinition) -> Option<&ModeValues<Self>>;
}

impl StyleType for Rgba {
    type Transform = ColorTransform;

    fn validate(&self) -> bool {
        true
    }

    fn mix(self, other: Self, weight: f32) -> Self {
        let lerp = |a: u8, b: u8| -> u8 {
            let a = f32::from(a);
            let b = f32::from(b);
            (a + (b - a) * weight).round().clamp(0.0, 255.0) as u8
        };
        Self::new(
            lerp(self.red, other.red),
            lerp(self.green, other.green),
            lerp(self.blue, other.blue),
            lerp(self.alpha, other.alpha),
        )
    }

    fn transform(self, operation: &Self::Transform) -> Option<Self> {
        let ColorTransform::Opacity { factor } = *operation;
        if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
            return None;
        }
        let alpha = (f32::from(self.alpha) * factor).round().clamp(0.0, 255.0) as u8;
        Some(Self::new(self.red, self.green, self.blue, alpha))
    }

    fn definition(value: &TokenDefinition) -> Option<&ModeValues<Self>> {
        match value {
            TokenDefinition::Color(values) => Some(values),
            _ => None,
        }
    }
}

impl StyleType for Pixels {
    type Transform = NumericTransform;

    fn validate(&self) -> bool {
        self.get().is_finite()
    }

    fn mix(self, other: Self, weight: f32) -> Self {
        let a = self.get();
        let b = other.get();
        px(a + (b - a) * weight)
    }

    fn transform(self, operation: &Self::Transform) -> Option<Self> {
        let NumericTransform::Scale { factor } = *operation;
        if !factor.is_finite() {
            return None;
        }
        let scaled = self * factor;
        scaled.validate().then_some(scaled)
    }

    fn definition(value: &TokenDefinition) -> Option<&ModeValues<Self>> {
        match value {
            TokenDefinition::Length(values) => Some(values),
            _ => None,
        }
    }
}

impl StyleType for f32 {
    type Transform = NumericTransform;

    fn validate(&self) -> bool {
        self.is_finite()
    }

    fn mix(self, other: Self, weight: f32) -> Self {
        self + (other - self) * weight
    }

    fn transform(self, operation: &Self::Transform) -> Option<Self> {
        let NumericTransform::Scale { factor } = *operation;
        if !factor.is_finite() {
            return None;
        }
        let scaled = self * factor;
        scaled.validate().then_some(scaled)
    }

    fn definition(value: &TokenDefinition) -> Option<&ModeValues<Self>> {
        match value {
            TokenDefinition::Number(values) => Some(values),
            _ => None,
        }
    }
}

impl StyleValue<Rgba> {
    /// Multiplies the resolved color's alpha by `factor` (`0.0..=1.0`).
    pub fn opacity(self, factor: f32) -> Self {
        Self::Derived {
            source: Box::new(self),
            transform: ColorTransform::Opacity { factor },
        }
    }
}

impl Token<Rgba> {
    /// Scales the resolved token color's alpha by `factor` (`0.0..=1.0`).
    pub fn opacity(self, factor: f32) -> StyleValue<Rgba> {
        StyleValue::from(self).opacity(factor)
    }
}

impl StyleValue<Pixels> {
    /// Multiplies the resolved length by `factor`.
    pub fn scale(self, factor: f32) -> Self {
        Self::Derived {
            source: Box::new(self),
            transform: NumericTransform::Scale { factor },
        }
    }
}

impl Token<Pixels> {
    /// Multiplies the resolved length token by `factor`.
    pub fn scale(self, factor: f32) -> StyleValue<Pixels> {
        StyleValue::from(self).scale(factor)
    }
}

impl StyleValue<f32> {
    /// Multiplies the resolved scalar by `factor`.
    pub fn scale(self, factor: f32) -> Self {
        Self::Derived {
            source: Box::new(self),
            transform: NumericTransform::Scale { factor },
        }
    }
}

impl Token<f32> {
    /// Multiplies the resolved scalar token by `factor`.
    pub fn scale(self, factor: f32) -> StyleValue<f32> {
        StyleValue::from(self).scale(factor)
    }
}
