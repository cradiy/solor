//! Property tri-states, declarations, resolved styles, and invalidation diffs.
use std::rc::Rc;

use solor::{
    Pixels, Rgba,
    style::{BorderStyle, BoxShadow},
};

use crate::{
    style::{BorderMotion, ResolvedGradient, StyleGradient, StyleShadow, StyleType, StyleValue},
    theme::{ResolveContext, StyleError},
};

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

/// Tri-state declaration on a style layer (`Unset` inherits, `Clear` removes lower layers).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum StyleProperty<T: StyleType> {
    /// Inherit whatever value lower layers provide.
    #[default]
    Unset,
    /// Explicitly clear any value inherited from lower layers.
    Clear,
    /// Override lower layers with a symbolic value.
    Set(StyleValue<T>),
}

impl<T: StyleType> StyleProperty<T> {
    /// Returns `true` when this property leaves lower layers untouched.
    pub fn is_unset(&self) -> bool {
        matches!(self, Self::Unset)
    }
}

/// Tri-state box-shadow override on a style layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ShadowOverride {
    /// Inherit shadows from lower layers.
    #[default]
    Unset,
    /// Remove any shadows inherited from lower layers.
    Clear,
    /// Replace lower-layer shadows with the provided slice.
    Set(Rc<[BoxShadow]>),
    /// Replace lower-layer shadows with theme-aware symbolic shadows.
    SetSymbolic(Rc<[StyleShadow]>),
}

/// Resolved property output after applying style layers in context.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Resolved<T> {
    /// No layer specified this property.
    #[default]
    Unset,
    /// A layer explicitly cleared this property.
    Clear,
    /// Final resolved value.
    Value(T),
}

impl<T> Resolved<T> {
    /// Returns the resolved concrete value when present (`None` for `Unset` or `Clear`).
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Unset | Self::Clear => None,
        }
    }
}

macro_rules! declarations {
    ($($field:ident: $ty:ty),* $(,)?) => {
        /// Symbolic property declarations belonging to a single layer or state rule.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Declarations {
            /// Optional theme-aware multi-stop background gradient.
            pub background_gradient: Option<StyleGradient>,
            /// Optional theme-aware multi-stop border gradient.
            pub border_gradient: Option<StyleGradient>,
            /// Optional border animation mode.
            pub border_motion: Option<BorderMotion>,
            /// Optional border stroke style (`Solid`, `Dashed`, `Dotted`, `None`).
            pub border_style: Option<BorderStyle>,
            /// Optional text field structural chrome (`Outlined` or `Filled`).
            pub field_chrome: Option<FieldChrome>,
            /// Optional field label placement (`Outside` above box or `Floating` inside box).
            pub label_placement: Option<LabelPlacement>,
            /// Optional ink ripple feedback mode.
            pub ripple: Option<RippleMode>,
            /// Optional font weight (100..=900).
            pub font_weight: Option<u16>,
            /// Optional box shadow override.
            pub shadows: ShadowOverride,
            $(
                #[doc = concat!("Symbolic `", stringify!($field), "` declaration.")]
                pub $field: StyleProperty<$ty>,
            )*
        }

        /// Concrete resolved properties computed from a [`crate::style::Recipe`] and overrides.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct ComputedStyle {
            /// Resolved multi-stop background gradient, when present and not overridden by `background`.
            pub background_gradient: Option<ResolvedGradient>,
            /// Resolved multi-stop border gradient, when present and not overridden by `border_color`.
            pub border_gradient: Option<ResolvedGradient>,
            /// Resolved border animation behavior.
            pub border_motion: Option<BorderMotion>,
            /// Resolved border stroke style.
            pub border_style: Option<BorderStyle>,
            /// Resolved text field structural chrome.
            pub field_chrome: Option<FieldChrome>,
            /// Resolved field label placement.
            pub label_placement: Option<LabelPlacement>,
            /// Resolved ink ripple feedback mode.
            pub ripple: Option<RippleMode>,
            /// Resolved font weight.
            pub font_weight: Option<u16>,
            /// Resolved box shadows.
            pub shadows: Resolved<Rc<[BoxShadow]>>,
            $(
                #[doc = concat!("Resolved `", stringify!($field), "` value.")]
                pub $field: Resolved<$ty>,
            )*
        }

        impl Declarations {
            pub(super) fn apply(
                &self,
                context: &ResolveContext<'_>,
                target: &mut ComputedStyle,
            ) -> Result<(), StyleError> {
                $(match &self.$field {
                    StyleProperty::Unset => {}
                    StyleProperty::Clear => target.$field = Resolved::Clear,
                    StyleProperty::Set(value) => {
                        target.$field = Resolved::Value(
                            value
                                .resolve(context)
                                .map_err(|e| StyleError::new(stringify!($field), e.to_string()))?,
                        );
                    }
                })*
                if !self.background.is_unset() {
                    target.background_gradient = None;
                }
                if !self.border_color.is_unset() {
                    target.border_gradient = None;
                }
                if let Some(gradient) = &self.background_gradient {
                    target.background_gradient = Some(gradient.resolve(context)?);
                }
                if let Some(gradient) = &self.border_gradient {
                    target.border_gradient = Some(gradient.resolve(context)?);
                }
                if let Some(motion) = self.border_motion {
                    if let BorderMotion::Flow { seconds_per_cycle } = motion {
                        if !seconds_per_cycle.is_finite() || seconds_per_cycle <= 0.0 {
                            return Err(StyleError::new(
                                "border_motion",
                                "cycle duration must be finite and positive",
                            ));
                        }
                    }
                    target.border_motion = Some(motion);
                }
                if let Some(chrome) = self.field_chrome {
                    target.field_chrome = Some(chrome);
                }
                if let Some(placement) = self.label_placement {
                    target.label_placement = Some(placement);
                }
                if let Some(ripple) = self.ripple {
                    target.ripple = match ripple {
                        RippleMode::None => None,
                        mode => Some(mode),
                    };
                }
                if let Some(border_style) = self.border_style {
                    target.border_style = Some(border_style);
                }
                if let Some(weight) = self.font_weight {
                    target.font_weight = Some(weight);
                }
                match &self.shadows {
                    ShadowOverride::Unset => {}
                    ShadowOverride::Clear => target.shadows = Resolved::Clear,
                    ShadowOverride::Set(shadows) => target.shadows = Resolved::Value(shadows.clone()),
                    ShadowOverride::SetSymbolic(shadows) => {
                        let mut resolved = Vec::with_capacity(shadows.len());
                        for shadow in shadows.iter() {
                            resolved.push(shadow.resolve(context)?);
                        }
                        target.shadows = Resolved::Value(Rc::from(resolved));
                    }
                }
                Ok(())
            }

            /// Returns `true` when every declaration on this layer is unset.
            pub fn is_empty(&self) -> bool {
                self.background_gradient.is_none()
                    && self.border_gradient.is_none()
                    && self.border_motion.is_none()
                    && self.border_style.is_none()
                    && self.field_chrome.is_none()
                    && self.label_placement.is_none()
                    && self.ripple.is_none()
                    && self.font_weight.is_none()
                    && matches!(self.shadows, ShadowOverride::Unset)
                    $(&& self.$field.is_unset())*
            }
        }
    };
}

declarations! {
    width: Pixels,
    height: Pixels,
    min_width: Pixels,
    min_height: Pixels,
    font_size: Pixels,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: Pixels,
    border_width: Pixels,
    background: Rgba,
    foreground: Rgba,
    border_color: Rgba,
    focus_ring_color: Rgba,
    focus_ring_width: Pixels,
    focus_ring_offset: Pixels,
    state_layer_color: Rgba,
    state_layer_opacity: f32,
    opacity: f32,
    scale: f32,
}

impl Resolved<Pixels> {
    /// Unwraps the resolved pixel value, `0px` if explicitly cleared, or `px(default)` if unset.
    pub fn px_or(&self, default: f32) -> Pixels {
        match self {
            Self::Value(v) => *v,
            Self::Clear => solor::px(0.0),
            Self::Unset => solor::px(default),
        }
    }
}

impl Resolved<Rgba> {
    /// Unwraps the resolved color, transparent if explicitly cleared, or `default` if unset.
    pub fn color_or(&self, default: Rgba) -> Rgba {
        match self {
            Self::Value(c) => *c,
            Self::Clear => Rgba::new(0, 0, 0, 0),
            Self::Unset => default,
        }
    }
}

impl ComputedStyle {
    /// Extracts `(outline_style, outline_width, outline_offset, outline_color)` for keyboard focus rings.
    pub fn focus_ring(
        &self,
        focus_visible: bool,
        disabled: bool,
    ) -> (
        BorderStyle,
        solor::AbsoluteLength,
        solor::AbsoluteLength,
        Rgba,
    ) {
        let transparent = Rgba::new(0, 0, 0, 0);
        if focus_visible && !disabled {
            let width = self.focus_ring_width.px_or(2.0);
            if width.get() > 0.0 {
                let color = self.focus_ring_color.color_or(Rgba::new(40, 102, 199, 255));
                let offset = self.focus_ring_offset.px_or(2.0);
                return (BorderStyle::Solid, width.into(), offset.into(), color);
            }
        }
        (
            BorderStyle::None,
            solor::px(0.0).into(),
            solor::px(0.0).into(),
            transparent,
        )
    }

    /// Validates resolved numeric invariants across lengths, opacity, and transform scale.
    pub fn validate(&self) -> Result<(), StyleError> {
        for (name, property) in [
            ("width", &self.width),
            ("height", &self.height),
            ("min_width", &self.min_width),
            ("min_height", &self.min_height),
            ("font_size", &self.font_size),
            ("padding_top", &self.padding_top),
            ("padding_right", &self.padding_right),
            ("padding_bottom", &self.padding_bottom),
            ("padding_left", &self.padding_left),
            ("gap", &self.gap),
            ("radius", &self.radius),
            ("border_width", &self.border_width),
            ("focus_ring_width", &self.focus_ring_width),
        ] {
            if let Resolved::Value(value) = property
                && (!value.get().is_finite() || value.get() < 0.0)
            {
                return Err(StyleError::new(
                    name,
                    "expected a finite nonnegative length",
                ));
            }
        }
        if let Resolved::Value(value) = self.focus_ring_offset
            && !value.get().is_finite()
        {
            return Err(StyleError::new(
                "focus_ring_offset",
                "expected a finite length",
            ));
        }
        if let Resolved::Value(value) = self.state_layer_opacity
            && (!value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err(StyleError::new(
                "state_layer_opacity",
                "expected a number in 0.0..=1.0",
            ));
        }
        if let Resolved::Value(value) = self.opacity
            && (!value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err(StyleError::new("opacity", "expected a number in 0.0..=1.0"));
        }
        if let Resolved::Value(value) = self.scale
            && (!value.is_finite() || value <= 0.0)
        {
            return Err(StyleError::new("scale", "expected a finite positive scale"));
        }
        Ok(())
    }

    /// Classifies differences relative to `previous` into layout-affecting and paint-affecting changes.
    pub fn changes_from(&self, previous: &Self) -> StyleChanges {
        let layout = self.font_size != previous.font_size
            || self.font_weight != previous.font_weight
            || self.width != previous.width
            || self.height != previous.height
            || self.min_width != previous.min_width
            || self.min_height != previous.min_height
            || self.padding_top != previous.padding_top
            || self.padding_right != previous.padding_right
            || self.padding_bottom != previous.padding_bottom
            || self.padding_left != previous.padding_left
            || self.gap != previous.gap
            || self.border_width != previous.border_width;
        StyleChanges {
            layout,
            paint: layout || self != previous,
        }
    }
}

/// Classification of style differences between two resolved snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleChanges {
    /// True when dimensions, typography metrics, padding, gap, or border width changed.
    pub layout: bool,
    /// True when any visual or layout property changed.
    pub paint: bool,
}
