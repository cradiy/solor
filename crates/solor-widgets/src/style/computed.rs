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
    ($($variant:ident => $field:ident, $setter:ident: $ty:ty),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        enum PropKey {
            BackgroundGradient = 0,
            BorderGradient,
            BorderMotion,
            BorderStyle,
            FieldChrome,
            LabelPlacement,
            Ripple,
            FontWeight,
            Shadows,
            $($variant,)*
        }

        #[derive(Clone, Debug, PartialEq)]
        enum Declaration {
            BackgroundGradient(Box<StyleGradient>),
            BorderGradient(Box<StyleGradient>),
            BorderMotion(BorderMotion),
            BorderStyle(BorderStyle),
            FieldChrome(FieldChrome),
            LabelPlacement(LabelPlacement),
            Ripple(RippleMode),
            FontWeight(u16),
            Shadows(ShadowOverride),
            $($variant(Option<StyleValue<$ty>>),)*
        }

        impl Declaration {
            fn key(&self) -> u8 {
                match self {
                    Self::BackgroundGradient(_) => PropKey::BackgroundGradient as u8,
                    Self::BorderGradient(_) => PropKey::BorderGradient as u8,
                    Self::BorderMotion(_) => PropKey::BorderMotion as u8,
                    Self::BorderStyle(_) => PropKey::BorderStyle as u8,
                    Self::FieldChrome(_) => PropKey::FieldChrome as u8,
                    Self::LabelPlacement(_) => PropKey::LabelPlacement as u8,
                    Self::Ripple(_) => PropKey::Ripple as u8,
                    Self::FontWeight(_) => PropKey::FontWeight as u8,
                    Self::Shadows(_) => PropKey::Shadows as u8,
                    $(Self::$variant(_) => PropKey::$variant as u8,)*
                }
            }
        }

        /// Sparse symbolic property declarations belonging to a single layer or state rule.
        ///
        /// Stores only explicitly declared entries in canonical property order so empty or
        /// sparse patches avoid allocating unused property slots.
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct Declarations {
            entries: Vec<Declaration>,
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
            /// Empty declarations constant with zero heap allocations.
            pub const EMPTY: Self = Self {
                entries: Vec::new(),
            };

            /// Returns `true` when every declaration on this layer is unset.
            pub fn is_empty(&self) -> bool {
                self.entries.is_empty()
            }

            /// Returns the number of explicitly declared properties on this layer.
            pub fn len(&self) -> usize {
                self.entries.len()
            }

            /// Releases spare capacity in the sparse declaration vector.
            pub fn shrink_to_fit(&mut self) {
                self.entries.shrink_to_fit();
            }

            fn upsert(&mut self, entry: Declaration) {
                let key = entry.key();
                match self.entries.binary_search_by_key(&key, Declaration::key) {
                    Ok(index) => self.entries[index] = entry,
                    Err(index) => self.entries.insert(index, entry),
                }
            }

            fn remove_key(&mut self, key: PropKey) {
                let target = key as u8;
                if let Ok(index) = self.entries.binary_search_by_key(&target, Declaration::key) {
                    self.entries.remove(index);
                }
            }

            fn has_key(&self, key: PropKey) -> bool {
                let target = key as u8;
                self.entries
                    .binary_search_by_key(&target, Declaration::key)
                    .is_ok()
            }

            pub(crate) fn set_background_gradient(&mut self, gradient: Option<StyleGradient>) {
                match gradient {
                    Some(gradient) => {
                        self.remove_key(PropKey::Background);
                        self.upsert(Declaration::BackgroundGradient(Box::new(gradient)));
                    }
                    None => self.remove_key(PropKey::BackgroundGradient),
                }
            }

            pub(crate) fn set_border_gradient(&mut self, gradient: Option<StyleGradient>) {
                match gradient {
                    Some(gradient) => {
                        self.remove_key(PropKey::BorderColor);
                        self.upsert(Declaration::BorderGradient(Box::new(gradient)));
                    }
                    None => self.remove_key(PropKey::BorderGradient),
                }
            }

            pub(crate) fn set_border_motion(&mut self, motion: Option<BorderMotion>) {
                match motion {
                    Some(motion) => self.upsert(Declaration::BorderMotion(motion)),
                    None => self.remove_key(PropKey::BorderMotion),
                }
            }

            /// Returns the border animation mode declared directly on this layer, if any.
            pub fn border_motion(&self) -> Option<BorderMotion> {
                let target = PropKey::BorderMotion as u8;
                let index = self
                    .entries
                    .binary_search_by_key(&target, Declaration::key)
                    .ok()?;
                match self.entries[index] {
                    Declaration::BorderMotion(motion) => Some(motion),
                    _ => None,
                }
            }

            pub(crate) fn set_border_style(&mut self, style: Option<BorderStyle>) {
                match style {
                    Some(style) => self.upsert(Declaration::BorderStyle(style)),
                    None => self.remove_key(PropKey::BorderStyle),
                }
            }

            pub(crate) fn set_field_chrome(&mut self, chrome: Option<FieldChrome>) {
                match chrome {
                    Some(chrome) => self.upsert(Declaration::FieldChrome(chrome)),
                    None => self.remove_key(PropKey::FieldChrome),
                }
            }

            pub(crate) fn set_label_placement(&mut self, placement: Option<LabelPlacement>) {
                match placement {
                    Some(placement) => self.upsert(Declaration::LabelPlacement(placement)),
                    None => self.remove_key(PropKey::LabelPlacement),
                }
            }

            pub(crate) fn set_ripple(&mut self, mode: Option<RippleMode>) {
                match mode {
                    Some(mode) => self.upsert(Declaration::Ripple(mode)),
                    None => self.remove_key(PropKey::Ripple),
                }
            }

            pub(crate) fn set_font_weight(&mut self, weight: Option<u16>) {
                match weight {
                    Some(weight) => self.upsert(Declaration::FontWeight(weight)),
                    None => self.remove_key(PropKey::FontWeight),
                }
            }

            pub(crate) fn set_shadows(&mut self, shadows: ShadowOverride) {
                match shadows {
                    ShadowOverride::Unset => self.remove_key(PropKey::Shadows),
                    other => self.upsert(Declaration::Shadows(other)),
                }
            }

            /// Returns `true` when `height` is explicitly declared or cleared on this layer.
            pub fn has_height(&self) -> bool {
                self.has_key(PropKey::Height)
            }

            /// Returns `true` when `padding_right` is explicitly declared or cleared on this layer.
            pub fn has_padding_right(&self) -> bool {
                self.has_key(PropKey::PaddingRight)
            }

            $(
                pub(crate) fn $setter(&mut self, value: StyleProperty<$ty>) {
                    match value {
                        StyleProperty::Unset => self.remove_key(PropKey::$variant),
                        StyleProperty::Clear => {
                            if PropKey::$variant == PropKey::Background {
                                self.remove_key(PropKey::BackgroundGradient);
                            } else if PropKey::$variant == PropKey::BorderColor {
                                self.remove_key(PropKey::BorderGradient);
                            }
                            self.upsert(Declaration::$variant(None));
                        }
                        StyleProperty::Set(value) => {
                            if PropKey::$variant == PropKey::Background {
                                self.remove_key(PropKey::BackgroundGradient);
                            } else if PropKey::$variant == PropKey::BorderColor {
                                self.remove_key(PropKey::BorderGradient);
                            }
                            self.upsert(Declaration::$variant(Some(value)));
                        }
                    }
                }
            )*

            pub(super) fn apply(
                &self,
                context: &ResolveContext<'_>,
                target: &mut ComputedStyle,
            ) -> Result<(), StyleError> {
                for entry in &self.entries {
                    match entry {
                        Declaration::BackgroundGradient(gradient) => {
                            target.background_gradient = Some(gradient.resolve(context)?);
                        }
                        Declaration::BorderGradient(gradient) => {
                            target.border_gradient = Some(gradient.resolve(context)?);
                        }
                        Declaration::BorderMotion(motion) => {
                            if let BorderMotion::Flow { seconds_per_cycle } = *motion
                                && (!seconds_per_cycle.is_finite() || seconds_per_cycle <= 0.0)
                            {
                                return Err(StyleError::new(
                                    "border_motion",
                                    "cycle duration must be finite and positive",
                                ));
                            }
                            target.border_motion = Some(*motion);
                        }
                        Declaration::BorderStyle(border_style) => {
                            target.border_style = Some(*border_style);
                        }
                        Declaration::FieldChrome(chrome) => {
                            target.field_chrome = Some(*chrome);
                        }
                        Declaration::LabelPlacement(placement) => {
                            target.label_placement = Some(*placement);
                        }
                        Declaration::Ripple(ripple) => {
                            target.ripple = match *ripple {
                                RippleMode::None => None,
                                mode => Some(mode),
                            };
                        }
                        Declaration::FontWeight(weight) => {
                            target.font_weight = Some(*weight);
                        }
                        Declaration::Shadows(shadows) => match shadows {
                            ShadowOverride::Unset => {}
                            ShadowOverride::Clear => target.shadows = Resolved::Clear,
                            ShadowOverride::Set(shadows) => {
                                target.shadows = Resolved::Value(shadows.clone())
                            }
                            ShadowOverride::SetSymbolic(shadows) => {
                                let mut resolved = Vec::with_capacity(shadows.len());
                                for shadow in shadows.iter() {
                                    resolved.push(shadow.resolve(context)?);
                                }
                                target.shadows = Resolved::Value(Rc::from(resolved));
                            }
                        },
                        $(
                            Declaration::$variant(value) => {
                                target.$field = match value {
                                    None => Resolved::Clear,
                                    Some(value) => Resolved::Value(
                                        value.resolve(context).map_err(|e| {
                                            StyleError::new(stringify!($field), e.to_string())
                                        })?,
                                    ),
                                };
                                if PropKey::$variant == PropKey::Background {
                                    target.background_gradient = None;
                                } else if PropKey::$variant == PropKey::BorderColor {
                                    target.border_gradient = None;
                                }
                            }
                        )*
                    }
                }
                Ok(())
            }
        }
    };
}

declarations! {
    Width => width, set_width: Pixels,
    Height => height, set_height: Pixels,
    MinWidth => min_width, set_min_width: Pixels,
    MinHeight => min_height, set_min_height: Pixels,
    FontSize => font_size, set_font_size: Pixels,
    PaddingTop => padding_top, set_padding_top: Pixels,
    PaddingRight => padding_right, set_padding_right: Pixels,
    PaddingBottom => padding_bottom, set_padding_bottom: Pixels,
    PaddingLeft => padding_left, set_padding_left: Pixels,
    Gap => gap, set_gap: Pixels,
    Radius => radius, set_radius: Pixels,
    BorderWidth => border_width, set_border_width: Pixels,
    Background => background, set_background: Rgba,
    Foreground => foreground, set_foreground: Rgba,
    BorderColor => border_color, set_border_color: Rgba,
    FocusRingColor => focus_ring_color, set_focus_ring_color: Rgba,
    FocusRingWidth => focus_ring_width, set_focus_ring_width: Pixels,
    FocusRingOffset => focus_ring_offset, set_focus_ring_offset: Pixels,
    StateLayerColor => state_layer_color, set_state_layer_color: Rgba,
    StateLayerOpacity => state_layer_opacity, set_state_layer_opacity: f32,
    Opacity => opacity, set_opacity: f32,
    Scale => scale, set_scale: f32,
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
