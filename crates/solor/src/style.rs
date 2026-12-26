//! Resolved box properties and field-wise declaration refinements.
mod binding;
pub use binding::Bindings;
pub use binding::Property;
mod properties;
mod styled;
mod values;

use crate::length::UnitResolver;
use crate::{AbsoluteLength, Edges, Fill, Length, Pixels, Rgba, Signal, px};
use properties::overlay_group;
pub use properties::{Appearance, LayoutProperties, TextAttributes};
use std::rc::Rc;
pub use styled::Styled;
pub use values::*;

/// Resolved per-edge paint for a border drawn inside an element's bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct BorderPaint {
    /// Border widths in logical pixels.
    pub widths: Edges<Pixels>,
    /// Paint mapped across the border box on each visible side.
    pub fills: Edges<Option<Fill>>,
    /// Stroke pattern on each side of the border box.
    pub styles: Edges<BorderStyle>,
    /// Outer corner radii in logical pixels.
    pub radii: Corners<Pixels>,
    /// Profile of both border edges.
    pub corner_curve: CornerCurve,
}

impl BorderPaint {
    /// Creates a square-cornered border with one width and fill on all four sides.
    pub fn solid(width: Pixels, fill: impl Into<Fill>) -> Self {
        let fill = Some(fill.into());
        Self {
            widths: Edges::all(width),
            styles: Edges::all(BorderStyle::Solid),
            fills: Edges {
                top: fill.clone(),
                right: fill.clone(),
                bottom: fill.clone(),
                left: fill,
            },
            radii: Corners::default(),
            corner_curve: CornerCurve::Circular,
        }
    }

    pub(crate) fn solid_color(&self, side: usize) -> Option<Rgba> {
        let fills = &self.fills;
        match [&fills.top, &fills.right, &fills.bottom, &fills.left][side] {
            Some(Fill::Solid(color)) => Some(*color),
            _ => None,
        }
    }

    /// Returns the painted sides in top, right, bottom, left order.
    pub fn visible_fills(&self) -> [Option<&Fill>; 4] {
        let widths = self.widths;
        let styles = self.styles;
        let fills = &self.fills;
        [
            visible_fill(widths.top, styles.top, &fills.top),
            visible_fill(widths.right, styles.right, &fills.right),
            visible_fill(widths.bottom, styles.bottom, &fills.bottom),
            visible_fill(widths.left, styles.left, &fills.left),
        ]
    }
}

fn visible_fill(width: Pixels, style: BorderStyle, fill: &Option<Fill>) -> Option<&Fill> {
    fill.as_ref()
        .filter(|_| width > px(0.) && style != BorderStyle::None)
}

macro_rules! background_sources {
    ($($(#[$doc:meta])* $variant:ident($ty:ty)),+ $(,)?) => {
        /// Paint source used when recording a background.
        #[derive(Clone, Debug)]
        pub enum Background {
            /// Paint stored directly on the declaration.
            Fixed(Fill),
            /// Solid color sampled during paint.
            Color(Property<Rgba>),
            /// A uniform color sampled at a normalized position along a gradient.
            GradientColor(crate::GradientColor<f32>),
            $($(#[$doc])* $variant(Signal<$ty>)),+
        }

        $(impl From<Signal<$ty>> for Background {
            fn from(signal: Signal<$ty>) -> Self {
                Self::$variant(signal)
            }
        })+

        impl Background {
            pub(crate) fn sample(&self, cx: &crate::PaintContext<'_>) -> crate::Result<Fill> {
                fn read<T: Clone + Into<Fill> + 'static>(
                    cx: &crate::PaintContext<'_>, signal: Signal<T>,
                ) -> crate::Result<Fill> {
                    Ok(cx.read(signal)?.clone().into())
                }
                match self {
                    Self::Fixed(fill) => Ok(fill.clone()),
                    Self::Color(color) => Ok(cx.read_property(color)?.into()),
                    Self::GradientColor(color) => Ok(color.palette.sample(color.position)?.into()),
                    $(Self::$variant(signal) => read(cx, *signal)),+
                }
            }
        }
    };
}

background_sources! {
    /// Fill sampled during paint.
    Bound(Fill),
    /// Gradient sampled during paint.
    Gradient(crate::Gradient),
    /// Four color fields sampled during paint.
    PointGradient(crate::PointGradient),
    /// Checkerboard sampled during paint.
    Checkerboard(crate::Checkerboard),
    /// Diagonal stripes sampled during paint.
    DiagonalStripes(crate::DiagonalStripes),
    /// Shared bitmap sampled during paint.
    Image(crate::ImageAsset),
    /// Selected region of a shared bitmap sampled during paint.
    ImageRegion(crate::ImageFill),
    /// Application-rendered image sampled during paint.
    CustomImage(crate::CustomImage),
}

impl From<Signal<Rgba>> for Background {
    fn from(signal: Signal<Rgba>) -> Self {
        Self::Color(signal.into())
    }
}

impl<T: Into<Fill>> From<T> for Background {
    fn from(fill: T) -> Self {
        Self::Fixed(fill.into())
    }
}

/// Inherited foreground sampled by text and custom content during paint.
#[derive(Clone, Debug, PartialEq)]
pub enum Foreground {
    /// Use this color for the lifetime of the declaration.
    Fixed(crate::Ink),
    /// Read the current color when an element paints with the foreground.
    Bound(Property<Rgba>),
    /// Read the current gradient when painting.
    Gradient(Signal<crate::Gradient>),
    /// Read the current ink when painting.
    Ink(Signal<crate::Ink>),
    /// Fragment effect with a scalar parameter sampled during paint.
    #[cfg(feature = "shader")]
    ScalarShader(crate::ShaderFill<Signal<f32>>),
    /// Fragment effect with four parameters sampled together during paint.
    #[cfg(feature = "shader")]
    VectorShader(crate::ShaderFill<Signal<[f32; 4]>>),
}

impl<T: Into<crate::Ink>> From<T> for Foreground {
    fn from(color: T) -> Self {
        Self::Fixed(color.into())
    }
}

#[cfg(feature = "shader")]
impl From<crate::ShaderFill<Signal<f32>>> for Foreground {
    fn from(fill: crate::ShaderFill<Signal<f32>>) -> Self {
        Self::ScalarShader(fill)
    }
}

#[cfg(feature = "shader")]
impl From<crate::ShaderFill<Signal<[f32; 4]>>> for Foreground {
    fn from(fill: crate::ShaderFill<Signal<[f32; 4]>>) -> Self {
        Self::VectorShader(fill)
    }
}

impl From<Signal<Rgba>> for Foreground {
    fn from(signal: Signal<Rgba>) -> Self {
        Self::Bound(signal.into())
    }
}

impl From<Signal<crate::Gradient>> for Foreground {
    fn from(signal: Signal<crate::Gradient>) -> Self {
        Self::Gradient(signal)
    }
}
impl From<Signal<crate::Ink>> for Foreground {
    fn from(signal: Signal<crate::Ink>) -> Self {
        Self::Ink(signal)
    }
}

/// Font metrics and foreground color for content.
#[derive(Clone, Debug, PartialEq)]
pub struct Typography {
    /// Cascaded font, paragraph and decoration declarations.
    pub attributes: Option<Rc<TextAttributes>>,
    /// Em size in logical pixels.
    pub size: Pixels,
    /// Vertical distance between successive lines.
    pub line_height: Pixels,
    /// Additional horizontal advance per shaped glyph, in logical pixels.
    pub letter_spacing: Pixels,
    /// Underline thickness in logical pixels, defaulting to the font metric.
    pub underline_thickness: Option<Pixels>,
    /// Strikethrough thickness in logical pixels, defaulting to the font metric.
    pub strikethrough_thickness: Option<Pixels>,
    /// Text insertion caret width in logical pixels, defaulting to `1px`.
    pub caret_width: Option<Pixels>,
    /// Foreground used to record glyphs.
    pub color: Foreground,
}
impl Default for Typography {
    fn default() -> Self {
        let metrics = crate::text::TextStyle::default();
        Self {
            attributes: None,
            size: metrics.size,
            line_height: metrics.line_height,
            letter_spacing: px(0.0),
            underline_thickness: None,
            strikethrough_thickness: None,
            caret_width: None,
            color: Rgba::new(0, 0, 0, 255).into(),
        }
    }
}

/// Inheritable typography declarations applied per property.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyleRefinement {
    /// Font, paragraph and decoration overrides.
    pub attributes: Option<Rc<TextAttributes>>,
    /// Local font-size override.
    pub size: Option<AbsoluteLength>,
    /// Line height, with percentages relative to this element's font size.
    pub line_height: Option<Length>,
    /// Local foreground-color override.
    pub color: Option<Foreground>,
}
impl TextStyleRefinement {
    pub(crate) fn overlay(&self, higher: &Self) -> Self {
        let mut attributes = self.attributes.clone();
        overlay_group(&mut attributes, &higher.attributes);
        Self {
            attributes,
            size: higher.size.or(self.size),
            line_height: higher.line_height.or(self.line_height),
            color: higher.color.clone().or_else(|| self.color.clone()),
        }
    }
}

/// Timing declarations keyed by the property whose target changes.
pub type TransitionRules = std::collections::BTreeMap<crate::TransitionProperty, crate::Transition>;

impl properties::Overlay for TransitionRules {
    fn overlay(&mut self, later: &Self) {
        for (&property, &timing) in later {
            property.declare(self, timing);
        }
    }
}

/// Local box properties after cascading. An automatic dimension follows the content.
#[derive(Clone, Debug, Default)]
pub struct Style {
    /// Local placement and container layout declarations.
    pub layout: Option<Rc<LayoutProperties>>,
    /// Local paint and interaction declarations.
    pub appearance: Option<Rc<Appearance>>,
    /// Timing for transitions on this element.
    pub transitions: Option<Rc<TransitionRules>>,
    /// Space between the border box and content on each side.
    pub padding: Edges<Pixels>,
    /// Preferred horizontal size before the parent's constraint.
    pub width: Length,
    /// Preferred vertical size.
    pub height: Length,
    /// Space between adjacent items in column layout.
    pub row_gap: Pixels,
    /// Space between adjacent columns.
    pub column_gap: Pixels,
    /// Optional paint covering the assigned box.
    pub background: Option<Background>,
    /// Radius applied to background corners.
    pub corner_radii: Corners<Pixels>,
    /// Profile of the rounded box.
    pub corner_curve: CornerCurve,
    /// Resolved typography for this body.
    pub text: Typography,
}

/// Each outer option denotes a declaration. For nullable properties, Some(None) clears it.
#[derive(Clone, Debug, Default)]
pub struct StyleRefinement {
    /// Signal sources installed by the property builders.
    pub bindings: Bindings,
    /// Local placement and container layout declarations.
    pub layout: Option<Rc<LayoutProperties>>,
    /// Local paint and interaction declarations.
    pub appearance: Option<Rc<Appearance>>,
    /// Timing for transitions on this element.
    pub transitions: Option<Rc<TransitionRules>>,
    /// Independently specified padding edges.
    pub padding: Edges<Option<AbsoluteLength>>,
    /// Horizontal size declaration.
    pub width: Option<Length>,
    /// Vertical size declaration.
    pub height: Option<Length>,
    /// Inter-item spacing declaration.
    pub row_gap: Option<AbsoluteLength>,
    /// Inter-column spacing declaration.
    pub column_gap: Option<AbsoluteLength>,
    /// Sets or clears the background when specified.
    pub background: Option<Option<Background>>,
    /// Background corner-radius declaration.
    pub corner_radii: Corners<Option<AbsoluteLength>>,
    /// Local corner profile.
    pub corner_curve: Option<CornerCurve>,
    /// Inheritable typography overrides.
    pub text: TextStyleRefinement,
}

impl Style {
    pub(crate) fn border_widths(
        &self,
        units: UnitResolver,
    ) -> crate::layout::Result<Edges<Pixels>> {
        let Some(a) = self.appearance.as_deref() else {
            return Ok(Edges::default());
        };
        let width = |v: Option<AbsoluteLength>| {
            let value = v.map_or(Pixels::default(), |v| units.absolute(v));
            if value.is_extent() {
                Ok(value)
            } else {
                Err(crate::layout::LayoutError::InvalidSize)
            }
        };
        Ok(Edges {
            top: width(a.border_width.top)?,
            right: width(a.border_width.right)?,
            bottom: width(a.border_width.bottom)?,
            left: width(a.border_width.left)?,
        })
    }

    pub(crate) fn border_paint(&self, widths: Edges) -> Option<Rc<BorderPaint>> {
        let a = self.appearance.as_deref()?;
        let animate_width = self
            .transitions
            .as_deref()
            .is_some_and(|rules| rules.contains_key(&crate::TransitionProperty::BorderWidth));
        if widths == Edges::default() && !animate_width {
            return None;
        }
        let styles = Edges {
            top: a.border_style.top.unwrap_or(BorderStyle::Solid),
            right: a.border_style.right.unwrap_or(BorderStyle::Solid),
            bottom: a.border_style.bottom.unwrap_or(BorderStyle::Solid),
            left: a.border_style.left.unwrap_or(BorderStyle::Solid),
        };
        let fill = |width, style, declared: &Option<Fill>| {
            declared
                .as_ref()
                .filter(|_| style != BorderStyle::None && (animate_width || width > px(0.)))
                .cloned()
        };
        let fills = Edges {
            top: fill(widths.top, styles.top, &a.border_fill.top),
            right: fill(widths.right, styles.right, &a.border_fill.right),
            bottom: fill(widths.bottom, styles.bottom, &a.border_fill.bottom),
            left: fill(widths.left, styles.left, &a.border_fill.left),
        };
        (fills != Edges::default()).then(|| {
            Rc::new(BorderPaint {
                widths,
                fills,
                styles,
                radii: self.corner_radii,
                corner_curve: self.corner_curve,
            })
        })
    }

    pub(crate) fn display_none(&self) -> bool {
        self.layout.as_deref().and_then(|layout| layout.display) == Some(Display::None)
    }

    pub(crate) fn refine(
        &mut self,
        later: &StyleRefinement,
        inherited: &TextStyleRefinement,
        units: UnitResolver,
    ) -> TextStyleRefinement {
        macro_rules! resolve {
            ($($($field:ident).+),+) => {$(if let Some(value) = later.$($field).+ {
                self.$($field).+ = units.absolute(value);
            })+};
        }
        self.corner_curve = later.corner_curve.unwrap_or(self.corner_curve);
        resolve!(
            padding.top,
            padding.right,
            padding.bottom,
            padding.left,
            row_gap,
            column_gap,
            corner_radii.top_left,
            corner_radii.top_right,
            corner_radii.bottom_right,
            corner_radii.bottom_left
        );
        overlay_group(&mut self.layout, &later.layout);
        overlay_group(&mut self.appearance, &later.appearance);
        overlay_group(&mut self.transitions, &later.transitions);
        if let Some(background) = &later.background {
            self.background.clone_from(background);
        }
        self.width = later.width.unwrap_or(self.width);
        self.height = later.height.unwrap_or(self.height);
        let text = inherited.overlay(&later.text);
        if let Some(size) = text.size {
            self.text.size = units.absolute(size);
        }
        self.text.line_height = match text.line_height {
            Some(Length::Percent(value)) => self.text.size * (value / 100.0),
            Some(Length::Absolute(height)) => units.absolute(height),
            None if text.size.is_none() => self.text.line_height,
            None | Some(Length::Auto) => {
                crate::text::TextStyle::default_line_height(self.text.size)
            }
        };
        if let Some(color) = &text.color {
            self.text.color = color.clone();
        }
        overlay_group(&mut self.text.attributes, &text.attributes);
        if let Some(attrs) = self.text.attributes.as_deref() {
            if let Some(spacing) = attrs.letter_spacing {
                self.text.letter_spacing = units.absolute(spacing);
            }
            if let Some(width) = attrs.underline_thickness {
                self.text.underline_thickness = Some(units.absolute(width));
            }
            if let Some(width) = attrs.strikethrough_thickness {
                self.text.strikethrough_thickness = Some(units.absolute(width));
            }
            if let Some(width) = attrs.caret_width {
                self.text.caret_width = Some(units.absolute(width));
            }
        }
        text
    }
}

impl StyleRefinement {
    fn layout_mut(&mut self) -> &mut LayoutProperties {
        Rc::make_mut(self.layout.get_or_insert_with(Rc::default))
    }

    fn appearance_mut(&mut self) -> &mut Appearance {
        Rc::make_mut(self.appearance.get_or_insert_with(Rc::default))
    }

    fn attributes_mut(&mut self) -> &mut TextAttributes {
        Rc::make_mut(self.text.attributes.get_or_insert_with(Rc::default))
    }

    /// Overlays specified fixed fields onto `self` without touching `self.bindings`.
    pub(crate) fn overlay_fixed(&mut self, later: &Self) {
        macro_rules! overlay {
            ($($($field:ident).+),+) => {$(if later.$($field).+.is_some() {
                self.$($field).+ = later.$($field).+.clone();
            })+};
        }
        overlay!(
            padding.top,
            padding.right,
            padding.bottom,
            padding.left,
            width,
            height,
            row_gap,
            column_gap,
            background,
            corner_curve,
            corner_radii.top_left,
            corner_radii.top_right,
            corner_radii.bottom_right,
            corner_radii.bottom_left
        );
        overlay_group(&mut self.layout, &later.layout);
        overlay_group(&mut self.appearance, &later.appearance);
        overlay_group(&mut self.transitions, &later.transitions);
        self.text = self.text.overlay(&later.text);
    }

    /// Overlays specified fields while retaining other declarations.
    pub fn refine(&mut self, later: &Self) {
        let higher = later.bindings.without_fixed_overrides(later);
        let mut bindings = self
            .bindings
            .without_fixed_overrides(self)
            .unshadowed(later);
        bindings.extend(&higher);
        self.bindings = bindings;
        higher.clear_fixed(self);
        self.overlay_fixed(later);
    }

    /// Overlays only inheritable typography, caret, and selection declarations (both fixed and
    /// signal-bound) from `later`.
    pub fn refine_text(&mut self, later: &Self) {
        let text_only = Self {
            bindings: later.bindings.inherited(),
            text: later.text.clone(),
            ..Self::default()
        };
        if text_only.bindings.is_empty()
            && text_only.text.attributes.is_none()
            && text_only.text.size.is_none()
            && text_only.text.line_height.is_none()
            && text_only.text.color.is_none()
        {
            return;
        }
        self.refine(&text_only);
    }
}
