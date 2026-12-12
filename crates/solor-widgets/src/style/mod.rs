//! Compact widget style enums (`ControlSize`, `FieldChrome`, `LabelPlacement`, `RippleMode`).

mod size;

pub use size::ControlSize;

/// Structural chrome of a text input field (controls corner rounding and floating-label placement).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldChrome {
    /// Enclosed box with uniform corner rounding and border notch cutout for floating labels.
    Outlined,
    /// Filled container with top-only corner rounding, inset floating label, and bottom indicator bar.
    Filled,
}

/// Placement of a field's `.label(...)` caption relative to the input box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelPlacement {
    /// Conventional static form caption rendered above the input box (Neutral default).
    #[default]
    Outside,
    /// Animated caption inside the input box that shrinks and floats upward on focus or non-empty text.
    Floating,
}

/// Ink ripple feedback rendered on pointer press or keyboard activation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RippleMode {
    /// No ink ripple.
    #[default]
    None,
    /// Ripple clipped to the element's border radius (buttons, chips, tabs, list items).
    Bounded,
    /// Circular ripple centered on the control (checkboxes, radios, switches, icon buttons).
    Unbounded,
}
