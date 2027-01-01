use std::{fmt, rc::Rc};

use solor::{
    AnyElement, Context, IntoElement, Length, Rgba, SharedString, Signal, Styled, SvgSource, div,
    style::{PointerEvents, Property},
};

use crate::{BuiltinIcon, icon};

/// Reactive size and foreground for an [`IconSource`].
#[derive(Clone)]
pub struct IconContext {
    /// Reactive icon box width and height.
    pub size: Property<Length>,
    /// Reactive foreground color for monochrome icons.
    pub color: Signal<Rgba>,
}

impl fmt::Debug for IconContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IconContext")
            .field("color", &self.color)
            .finish_non_exhaustive()
    }
}

/// Builder closure for [`IconSource::Custom`].
pub type CustomIconBuilder = Rc<dyn Fn(&IconContext, &mut Context<'_>) -> AnyElement>;

/// A built-in glyph, SVG, or custom element with a shared size and color.
#[derive(Clone)]
pub enum IconSource {
    /// One of the library's built-in geometric vector glyphs.
    Builtin(BuiltinIcon),
    /// Monochrome SVG tinted with the foreground color.
    Svg(SvgSource),
    /// Multi-color vector SVG preserving its embedded colors.
    ColorSvg(SvgSource),
    /// A pixel icon paired with a text symbol for character grids.
    WithCellGlyph(Rc<IconSource>, SharedString),
    /// Arbitrary custom element builder receiving reactive [`IconContext`].
    Custom(CustomIconBuilder),
}

impl fmt::Debug for IconSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(icon) => f.debug_tuple("Builtin").field(icon).finish(),
            Self::Svg(_) => f.write_str("Svg(..)"),
            Self::ColorSvg(_) => f.write_str("ColorSvg(..)"),
            Self::WithCellGlyph(source, glyph) => f
                .debug_tuple("WithCellGlyph")
                .field(source)
                .field(glyph)
                .finish(),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

impl IconSource {
    /// Selects a built-in geometric glyph.
    pub fn builtin(icon: BuiltinIcon) -> Self {
        Self::Builtin(icon)
    }

    /// Tints the SVG with the foreground color.
    pub fn svg(source: impl Into<SvgSource>) -> Self {
        Self::Svg(source.into())
    }

    /// Selects a full-color SVG asset preserving its document colors.
    pub fn color_svg(source: impl Into<SvgSource>) -> Self {
        Self::ColorSvg(source.into())
    }

    /// Uses a tinted text symbol on character grids, keeping the artwork on pixel displays.
    pub fn cell_glyph(self, glyph: impl Into<SharedString>) -> Self {
        let source = match self {
            Self::WithCellGlyph(source, _) => source,
            other => Rc::new(other),
        };
        Self::WithCellGlyph(source, glyph.into())
    }

    /// Selects a custom element builder rendered with reactive size and color.
    pub fn custom<E: IntoElement>(
        builder: impl Fn(&IconContext, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        Self::Custom(Rc::new(move |icon_cx, cx| {
            builder(icon_cx, cx).into_element()
        }))
    }

    /// Renders this icon into an [`AnyElement`] bound to `icon_cx`.
    pub fn render(&self, icon_cx: &IconContext, cx: &mut Context<'_>) -> AnyElement {
        self.render_with_pointer_events(icon_cx, cx, None)
    }

    /// Renders this icon with [`PointerEvents::None`] for decorative mirror overlays.
    pub fn render_non_interactive(
        &self,
        icon_cx: &IconContext,
        cx: &mut Context<'_>,
    ) -> AnyElement {
        self.render_with_pointer_events(icon_cx, cx, Some(PointerEvents::None))
    }

    fn render_with_pointer_events(
        &self,
        icon_cx: &IconContext,
        cx: &mut Context<'_>,
        pointer_events: Option<PointerEvents>,
    ) -> AnyElement {
        match self {
            Self::WithCellGlyph(source, _) if cx.text_cell_size().is_none() => {
                return source.render_with_pointer_events(icon_cx, cx, pointer_events);
            }
            Self::Custom(builder) => {
                let inner = builder(icon_cx, cx);
                return match pointer_events {
                    Some(pe) => div().pointer_events(pe).child(inner).into_element(),
                    None => inner,
                };
            }
            _ => {}
        }
        icon(self.clone())
            .size(icon_cx.size.clone())
            .text_color(icon_cx.color)
            .when_some(pointer_events, |el, pe| el.pointer_events(pe))
            .build(cx)
    }
}

impl From<BuiltinIcon> for IconSource {
    fn from(value: BuiltinIcon) -> Self {
        Self::Builtin(value)
    }
}

impl<T: Into<SvgSource>> From<T> for IconSource {
    fn from(value: T) -> Self {
        Self::svg(value)
    }
}
