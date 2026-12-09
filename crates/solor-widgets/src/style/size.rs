//! Control size presets selected per widget and defined by each design pack.

/// Control size preset shared across `solor-widgets` controls.
///
/// A design pack supplies the geometry for each preset through
/// [`crate::style::Recipe::sizes`]. A preset absent from a recipe leaves the
/// recipe's base geometry in effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ControlSize {
    /// Compact height, padding, and typography for dense toolbars or tables.
    Sm,
    /// Standard size; neutral recipes use their base geometry.
    #[default]
    Md,
    /// Prominent size for primary calls to action or touch-friendly layouts.
    Lg,
}

impl ControlSize {
    /// Every preset in ascending order.
    pub const ALL: [Self; 3] = [Self::Sm, Self::Md, Self::Lg];
}
