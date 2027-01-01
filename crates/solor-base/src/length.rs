use crate::Pixels;

/// A style length that can be resolved without knowing the parent box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AbsoluteLength {
    /// A fixed logical-pixel length.
    Pixels(Pixels),
    /// A multiple of the mounted view's rem basis.
    Rem(f32),
}

/// A multiple of the mounted view's base font size.
pub const fn rem(value: f32) -> AbsoluteLength {
    AbsoluteLength::Rem(value)
}

impl From<Pixels> for AbsoluteLength {
    fn from(value: Pixels) -> Self {
        Self::Pixels(value)
    }
}

/// A layout length with an optional percentage basis or automatic policy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// Use the automatic behavior of the property.
    #[default]
    Auto,
    /// Size in logical pixels or multiples of the view's base font size.
    Absolute(AbsoluteLength),
    /// Percentage of the property's reference dimension, with 100.0 denoting its full extent.
    Percent(f32),
}

/// Declares a percentage of the reference dimension used by the property.
pub const fn percent(value: f32) -> Length {
    Length::Percent(value)
}

impl<T: Into<AbsoluteLength>> From<T> for Length {
    fn from(value: T) -> Self {
        Self::Absolute(value.into())
    }
}
