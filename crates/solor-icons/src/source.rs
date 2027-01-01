use std::{
    borrow::Cow,
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use solor::{
    AnyElement, Context, IntoElement, Length, Rgba, SharedString, Signal, Styled, SvgAsset,
    SvgSource, div,
    style::{PointerEvents, Property},
    svg, text,
};

use crate::BuiltinIcon;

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
    /// Arbitrary custom element builder receiving reactive [`IconContext`].
    Custom(CustomIconBuilder),
}

impl fmt::Debug for IconSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin(icon) => f.debug_tuple("Builtin").field(icon).finish(),
            Self::Svg(_) => f.write_str("Svg(..)"),
            Self::ColorSvg(_) => f.write_str("ColorSvg(..)"),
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
        let glyph = glyph.into();
        Self::custom(move |icon_cx, cx| {
            if cx.text_cell_size().is_some() {
                render_cell_glyph(glyph.clone(), icon_cx)
            } else {
                self.render(icon_cx, cx)
            }
        })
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
            Self::Builtin(glyph) if cx.text_cell_size().is_some() => {
                render_cell_glyph(glyph.cell_glyph().into(), icon_cx)
            }
            Self::Builtin(glyph) => {
                let glyph = *glyph;
                let color_sig = icon_cx.color;
                let fallback = cx
                    .read(color_sig)
                    .copied()
                    .unwrap_or(Rgba::new(0, 0, 0, 255));
                div()
                    .size(icon_cx.size.clone())
                    .flex_shrink(0.0)
                    .when_some(pointer_events, |el, pe| el.pointer_events(pe))
                    .paint(move |paint_cx| {
                        let color = paint_cx.read(color_sig).copied().unwrap_or(fallback);
                        glyph.paint(paint_cx, color)
                    })
                    .into_element()
            }
            Self::Svg(source) | Self::ColorSvg(source) => {
                let el = svg(source.clone())
                    .size(icon_cx.size.clone())
                    .flex_shrink(0.0)
                    .when_some(pointer_events, |el, pe| el.pointer_events(pe));
                if matches!(self, Self::ColorSvg(_)) {
                    el.preserve_colors().into_element()
                } else {
                    el.text_color(Property::from_signal(icon_cx.color, |c| *c))
                        .into_element()
                }
            }
            Self::Custom(builder) => {
                let inner = builder(icon_cx, cx);
                match pointer_events {
                    Some(pe) => div().pointer_events(pe).child(inner).into_element(),
                    None => inner,
                }
            }
        }
    }
}

fn render_cell_glyph(glyph: SharedString, icon_cx: &IconContext) -> AnyElement {
    text(glyph)
        .whitespace_nowrap()
        .flex_shrink(0.0)
        .pointer_events(PointerEvents::None)
        .text_color(Property::from_signal(icon_cx.color, |color| *color))
        .into_element()
}

impl From<BuiltinIcon> for IconSource {
    fn from(value: BuiltinIcon) -> Self {
        Self::Builtin(value)
    }
}

impl From<SvgSource> for IconSource {
    fn from(value: SvgSource) -> Self {
        Self::Svg(value)
    }
}

macro_rules! impl_icon_from_svg {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl From<$ty> for IconSource {
                fn from(value: $ty) -> Self {
                    Self::Svg(value.into())
                }
            }
        )+
    };
}

impl_icon_from_svg!(
    solor::EmbeddedSvg,
    SvgAsset,
    Signal<SvgAsset>,
    &str,
    String,
    SharedString,
    PathBuf,
    &Path,
    Vec<u8>,
    Cow<'static, [u8]>,
    &[u8],
);

impl<const N: usize> From<&'static [u8; N]> for IconSource {
    fn from(value: &'static [u8; N]) -> Self {
        Self::Svg(value.into())
    }
}
