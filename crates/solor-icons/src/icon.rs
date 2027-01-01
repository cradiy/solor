use std::rc::Rc;

use solor::{
    AnyElement, Context, Ink, IntoElement, Length, Render, SharedString, StyleRefinement, Styled,
    div, percent, rem, rgb,
    style::{Foreground, PointerEvents},
    svg, text,
};

use crate::{IconContext, IconSource};

/// A standalone icon that inherits the foreground of its parent.
pub struct Icon {
    source: IconSource,
    style: StyleRefinement,
    cell_glyph: Option<SharedString>,
    preserve_colors: bool,
}

/// Displays a built-in or SVG at one rem by default. Use [`Styled::size`] to override it.
///
/// ```
/// use solor::{Styled, px, rgb};
/// use solor_icons::{BuiltinIcon, icon};
///
/// let sidebar = icon(BuiltinIcon::SidebarLeft).size(px(20.)).text_color(rgb(0x9d9ea1));
/// ```
pub fn icon(source: impl Into<IconSource>) -> Icon {
    Icon {
        source: source.into(),
        style: StyleRefinement::default().size(rem(1.)).flex_shrink(0.),
        cell_glyph: None,
        preserve_colors: false,
    }
}

impl Icon {
    /// Uses the SVG's original colors instead of the foreground tint.
    pub fn preserve_colors(mut self) -> Self {
        self.preserve_colors = true;
        self
    }

    /// Shows this symbol on character grids, overriding a built-in icon's default.
    pub fn cell_glyph(mut self, glyph: impl Into<SharedString>) -> Self {
        self.cell_glyph = Some(glyph.into());
        self
    }

    pub(crate) fn build(mut self, cx: &mut Context<'_>) -> AnyElement {
        if cx.text_cell_size().is_some() {
            let glyph = self.cell_glyph.take().or_else(|| match &self.source {
                IconSource::Builtin(icon) => Some(icon.cell_glyph().into()),
                IconSource::WithCellGlyph(_, glyph) => Some(glyph.clone()),
                _ => None,
            });
            if let Some(glyph) = glyph {
                return styled(text(glyph), self.style)
                    .size(Length::Auto)
                    .whitespace_nowrap()
                    .pointer_events(PointerEvents::None)
                    .into_element();
            }
        }

        let preserve = self.preserve_colors || matches!(self.source, IconSource::ColorSvg(_));
        match self.source {
            IconSource::Builtin(icon) => styled(div(), self.style)
                .paint(move |cx| icon.paint(cx, cx.text_color()?))
                .into_element(),
            IconSource::Svg(source) | IconSource::ColorSvg(source) => {
                styled(svg(source), self.style)
                    .when(preserve, |svg| svg.preserve_colors())
                    .into_element()
            }
            IconSource::WithCellGlyph(source, _) => {
                self.source = Rc::unwrap_or_clone(source);
                self.build(cx)
            }
            IconSource::Custom(builder) => {
                let context = IconContext {
                    size: percent(100.).into(),
                    color: custom_color(self.style.text.color.as_ref(), cx),
                };
                styled(div(), self.style)
                    .child(builder(&context, cx))
                    .into_element()
            }
        }
    }
}

fn styled<E: Styled>(mut element: E, style: StyleRefinement) -> E {
    *element.style() = style;
    element
}

fn custom_color(color: Option<&Foreground>, cx: &mut Context<'_>) -> solor::Signal<solor::Rgba> {
    match color {
        Some(Foreground::Fixed(Ink::Solid(color))) => cx.signal(*color),
        Some(Foreground::Bound(color)) => {
            let color = color.clone();
            cx.derived(move |read| Ok(read.read_prop(&color)?))
                .unwrap_or_else(|_| cx.signal(rgb(0)))
        }
        _ => cx.signal(rgb(0)),
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Render for Icon {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        self.build(cx)
    }
}
