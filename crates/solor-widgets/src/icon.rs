//! Unified configurable icon system for `solor-widgets`.
//!
//! Widgets resolve built-in glyphs through [`WidgetIcons`] (which can be provided
//! application- or subtree-wide with [`provide_icons`] and overridden per widget
//! instance), falling back to [`BuiltinIcon`] symbols on character grids and vector
//! artwork on pixel displays.
use std::{
    array,
    borrow::Cow,
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use solor::{
    AnyElement, Context, IntoElement, Length, PaintContext, Rgba, SharedString, Signal, Styled,
    SvgAsset, SvgSource, component, div,
    layout::Origin,
    provide_context, px,
    style::{PointerEvents, Property},
    svg, text,
};

/// Default icons shared by widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinIcon {
    /// Magnifying glass glyph for search fields.
    Search,
    /// Cross (`×`) glyph for clearing field contents.
    Clear,
    /// Open eye glyph indicating plaintext visibility / click to show.
    Eye,
    /// Slashed eye glyph indicating masked text / click to hide.
    EyeOff,
    /// Bottom-right diagonal drag grip for resizable multiline fields.
    ResizeGrip,
    /// Checkmark glyph for checked selection controls.
    Check,
    /// Horizontal bar glyph for indeterminate / mixed selection controls.
    Minus,
    /// Downward chevron glyph for closed dropdown triggers.
    ChevronDown,
    /// Upward chevron glyph for open dropdown triggers.
    ChevronUp,
    /// Leftward chevron glyph for previous-page and back triggers.
    ChevronLeft,
    /// Rightward chevron glyph for submenu triggers.
    ChevronRight,
    /// Horizontal minimize glyph for window title bars.
    WindowMinimize,
    /// Single square maximize glyph for window title bars.
    WindowMaximize,
    /// Overlapping double-square restore glyph for maximized window title bars.
    WindowRestore,
    /// Cross (`×`) close glyph for window title bars.
    WindowClose,
    /// Plus (`+`) glyph for adding items or tabs.
    Plus,
    /// Circle-enclosed `i` glyph for informational feedback.
    Info,
    /// Circle-enclosed checkmark glyph for success feedback.
    CircleCheck,
    /// Circle-enclosed `!` glyph for warning feedback.
    CircleAlert,
    /// Circle-enclosed `×` glyph for error feedback.
    CircleX,
    /// Open spinner arc glyph for indeterminate loading feedback.
    Loader,
    /// Calendar glyph for [`super::Calendar`] and [`super::DatePicker`] triggers.
    Calendar,
}

impl BuiltinIcon {
    fn cell_glyph(self) -> &'static str {
        match self {
            Self::Search => "⌕",
            Self::Clear | Self::WindowClose | Self::CircleX => "×",
            Self::Eye => "◉",
            Self::EyeOff => "⊘",
            Self::ResizeGrip => "◢",
            Self::Check | Self::CircleCheck => "✓",
            Self::Minus | Self::WindowMinimize => "−",
            Self::ChevronDown => "▾",
            Self::ChevronUp => "▴",
            Self::ChevronLeft => "‹",
            Self::ChevronRight => "›",
            Self::WindowMaximize => "□",
            Self::WindowRestore => "❐",
            Self::Plus => "+",
            Self::Info => "i",
            Self::CircleAlert => "!",
            Self::Loader => "◌",
            Self::Calendar => "▦",
        }
    }
}

/// Theme-reactive sizing and tint context passed when rendering an [`IconSource`].
#[derive(Clone)]
pub struct IconContext {
    /// Reactive icon box width and height.
    pub size: Property<Length>,
    /// Reactive foreground color resolved from the active theme and widget state.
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

/// Configurable icon source accepted by buttons, inputs, and [`WidgetIcons`].
#[derive(Clone)]
pub enum IconSource {
    /// One of the library's built-in geometric vector glyphs.
    Builtin(BuiltinIcon),
    /// Monochrome vector SVG tinted reactively to the widget's icon color.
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

    /// Selects a monochrome SVG asset tinted to the widget's icon foreground color.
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
    pub(crate) fn render_non_interactive(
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
        let wrap = |mut el: solor::Div| -> solor::Div {
            if let Some(pe) = pointer_events {
                el = el.pointer_events(pe);
            }
            el
        };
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
                wrap(
                    div()
                        .w(icon_cx.size.clone())
                        .h(icon_cx.size.clone())
                        .flex_shrink(0.0)
                        .paint(move |paint_cx| {
                            let color = paint_cx.read(color_sig).copied().unwrap_or(fallback);
                            paint_builtin_icon(paint_cx, glyph, color)
                        }),
                )
                .into_element()
            }
            Self::Svg(source) => {
                let mut el = svg(source.clone())
                    .flex_shrink(0.0)
                    .w(icon_cx.size.clone())
                    .h(icon_cx.size.clone())
                    .text_color(Property::from_signal(icon_cx.color, |c| *c));
                if let Some(pe) = pointer_events {
                    el = el.pointer_events(pe);
                }
                el.into_element()
            }
            Self::ColorSvg(source) => {
                let mut el = svg(source.clone())
                    .preserve_colors()
                    .flex_shrink(0.0)
                    .w(icon_cx.size.clone())
                    .h(icon_cx.size.clone());
                if let Some(pe) = pointer_events {
                    el = el.pointer_events(pe);
                }
                el.into_element()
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

/// Configurable icon pack for built-in widget icon slots.
///
/// Unspecified slots fall back to the corresponding [`BuiltinIcon`] glyph.
/// Nested [`provide_icons`] scopes and per-widget overrides merge slot-by-slot.
/// Empty icon packs occupy a single pointer (`8 B`) with zero heap allocation.
#[derive(Clone, Default, Debug)]
pub struct WidgetIcons(Option<Rc<Vec<(BuiltinIcon, IconSource)>>>);

impl WidgetIcons {
    /// Returns `true` when no icon slots are overridden.
    pub fn is_empty(&self) -> bool {
        self.0.as_deref().is_none_or(Vec::is_empty)
    }

    /// Overrides `slot` in place with `icon`.
    pub fn set(&mut self, slot: BuiltinIcon, icon: impl Into<IconSource>) {
        let icon = icon.into();
        let entries = Rc::make_mut(self.0.get_or_insert_with(|| Rc::new(Vec::new())));
        if let Some((_, existing)) = entries.iter_mut().find(|(s, _)| *s == slot) {
            *existing = icon;
        } else {
            entries.push((slot, icon));
        }
    }

    /// Overrides the search glyph.
    pub fn search(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Search, icon);
        self
    }

    /// Overrides the clear button glyph.
    pub fn clear(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Clear, icon);
        self
    }

    /// Overrides the reveal-password ("show") glyph.
    pub fn password_show(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Eye, icon);
        self
    }

    /// Overrides the mask-password ("hide") glyph.
    pub fn password_hide(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::EyeOff, icon);
        self
    }

    /// Overrides the resizable text area grip glyph.
    pub fn resize_handle(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ResizeGrip, icon);
        self
    }

    /// Overrides the checked [`super::Checkbox`] checkmark glyph.
    pub fn check(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Check, icon);
        self
    }

    /// Overrides the indeterminate [`super::Checkbox`] bar glyph.
    pub fn indeterminate(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Minus, icon);
        self
    }

    /// Overrides the downward chevron glyph on closed dropdowns.
    pub fn chevron_down(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronDown, icon);
        self
    }

    /// Overrides the upward chevron glyph on open dropdowns.
    pub fn chevron_up(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronUp, icon);
        self
    }

    /// Overrides the leftward chevron glyph on previous-page triggers.
    pub fn chevron_left(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronLeft, icon);
        self
    }

    /// Overrides the rightward chevron glyph on submenu rows.
    pub fn chevron_right(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::ChevronRight, icon);
        self
    }

    /// Overrides the minimize caption button glyph on [`super::TitleBar`].
    pub fn window_minimize(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowMinimize, icon);
        self
    }

    /// Overrides the maximize caption button glyph on [`super::TitleBar`].
    pub fn window_maximize(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowMaximize, icon);
        self
    }

    /// Overrides the restore caption button glyph on [`super::TitleBar`] when maximized.
    pub fn window_restore(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowRestore, icon);
        self
    }

    /// Overrides the close caption button glyph on [`super::TitleBar`].
    pub fn window_close(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::WindowClose, icon);
        self
    }

    /// Overrides the add (`+`) glyph used on triggers such as [`super::TabStrip`].
    pub fn plus(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Plus, icon);
        self
    }

    /// Overrides the informational (`i`) glyph used on [`super::Toast`].
    pub fn info(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Info, icon);
        self
    }

    /// Overrides the circle checkmark glyph used on [`super::Toast`].
    pub fn circle_check(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleCheck, icon);
        self
    }

    /// Overrides the circle alert (`!`) glyph used on [`super::Toast`].
    pub fn circle_alert(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleAlert, icon);
        self
    }

    /// Overrides the circle cross (`×`) glyph used on [`super::Toast`].
    pub fn circle_x(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::CircleX, icon);
        self
    }

    /// Overrides the circular spinner glyph used on loading [`super::Toast`] entries.
    pub fn loader(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Loader, icon);
        self
    }

    /// Overrides the calendar glyph used on [`super::DatePicker`] triggers.
    pub fn calendar(mut self, icon: impl Into<IconSource>) -> Self {
        self.set(BuiltinIcon::Calendar, icon);
        self
    }

    /// Returns a copy of `self` with every overridden slot in `overrides` applied on top.
    pub fn merge(&self, overrides: &Self) -> Self {
        match (&self.0, &overrides.0) {
            (_, None) => self.clone(),
            (None, Some(_)) => overrides.clone(),
            (Some(base), Some(over)) => {
                if over.is_empty() {
                    return self.clone();
                }
                if base.is_empty() {
                    return overrides.clone();
                }
                let mut merged = (**base).clone();
                for (slot, icon) in over.iter() {
                    if let Some((_, existing)) = merged.iter_mut().find(|(s, _)| *s == *slot) {
                        *existing = icon.clone();
                    } else {
                        merged.push((*slot, icon.clone()));
                    }
                }
                Self(Some(Rc::new(merged)))
            }
        }
    }

    /// Resolves `slot` to its configured [`IconSource`], or [`IconSource::Builtin`] by default.
    pub fn resolve(&self, slot: BuiltinIcon) -> IconSource {
        if let Some(entries) = self.0.as_deref()
            && let Some((_, icon)) = entries.iter().find(|(s, _)| *s == slot)
        {
            return icon.clone();
        }
        IconSource::Builtin(slot)
    }
}

/// Provides [`WidgetIcons`] overrides for a widget subtree, merging with any outer [`provide_icons`].
pub fn provide_icons(icons: WidgetIcons, child: impl IntoElement + 'static) -> impl IntoElement {
    component(move |cx| {
        let merged = cx
            .use_context::<WidgetIcons>()
            .map_or_else(|| icons.clone(), |parent| parent.merge(&icons));
        provide_context(merged, child)
    })
}

/// Resolves effective [`WidgetIcons`] by layering `overrides` onto the nearest ancestor [`provide_icons`].
pub fn resolve_icons(cx: &Context<'_>, overrides: &WidgetIcons) -> WidgetIcons {
    cx.use_context::<WidgetIcons>()
        .map_or_else(|| overrides.clone(), |parent| parent.merge(overrides))
}

fn paint_builtin_icon(cx: &mut PaintContext<'_>, icon: BuiltinIcon, color: Rgba) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    let side = w.min(h);
    if side <= 0.0 {
        return Ok(());
    }

    let unit = side / 24.;
    let pt = |x: f32, y: f32| Origin {
        x: px((w - side) * 0.5 + x * unit),
        y: px((h - side) * 0.5 + y * unit),
    };
    // Keep thin strokes visible without closing the gaps in the smallest icons.
    let stroke = px((1.9 * unit).max(1.4).min(2.5 * unit));
    let window_stroke = px(2. * unit);
    let polar = |x: f32, y: f32, radius: f32, degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        pt(x + radius * cos, y + radius * sin)
    };
    // Chord error scales with radius divided by the square of the segment count.
    let quarter_steps = |radius: f32| (2. * (radius * unit).sqrt()).round().clamp(2., 16.) as usize;
    let ring = |cx: &mut PaintContext<'_>| {
        let n = quarter_steps(9.5);
        let step = 90. / n as f32;
        cx.stroke_polygon(
            points(4 * n, |i| polar(12., 12., 9.5, i as f32 * step)),
            stroke,
            color,
        )
    };
    let rounded_rect = |[left, top, right, bottom]: [f32; 4], r, corner_count| {
        let corners = [
            (left + r, top + r),
            (right - r, top + r),
            (right - r, bottom - r),
            (left + r, bottom - r),
        ];
        let n = quarter_steps(r);
        let step = 90. / n as f32;
        points((n + 1) * corner_count, |i| {
            let corner = i / (n + 1);
            let (x, y) = corners[corner];
            let start = (corner as f32 - 2.) * 90.;
            polar(x, y, r, start + (i % (n + 1)) as f32 * step)
        })
    };
    // Both arms share one coverage mask so a translucent cross has uniform opacity.
    let cross = |dx: f32, dy: f32| {
        [
            pt(12. - dx, 12. - dy),
            pt(12. + dx, 12. + dy),
            pt(12., 12.),
            pt(12. - dy, 12. + dx),
            pt(12. + dy, 12. - dx),
        ]
    };

    match icon {
        BuiltinIcon::Search => {
            let n = quarter_steps(7.5);
            let step = 90. / n as f32;
            let lens = points(4 * n + 2, |i| match i {
                0 => pt(21., 21.),
                _ => polar(10.5, 10.5, 7.5, 45. + (i - 1) as f32 * step),
            });
            cx.stroke_polyline(lens, stroke, color)?;
        }
        BuiltinIcon::Clear => cx.stroke_polyline(cross(5.8, 5.8), stroke * 1.08, color)?,
        BuiltinIcon::Eye | BuiltinIcon::EyeOff => {
            // Mirror the upper lid through the center for the lower lid.
            let lid = |i: usize| {
                let t = (i % 16) as f32 / 8. - 1.;
                let sign = if i < 16 { 1. } else { -1. };
                pt(
                    12. + sign * t * (12.25 - 2.25 * t * t),
                    12. - sign * 6.75 * (1. - t * t),
                )
            };
            if icon == BuiltinIcon::Eye {
                let eye = points(32, lid);
                let pupil = points(16, |i| polar(12., 12., 3., i as f32 * 22.5));
                cx.stroke_contours([eye, pupil], stroke, color)?;
            } else {
                let upper: [_; 12] = array::from_fn(|i| lid(i + 7));
                let lower: [_; 12] = array::from_fn(|i| lid((i + 23) % 32));
                let slash: [_; 11] = array::from_fn(|i| match i {
                    0 => pt(21., 21.),
                    1 => pt(3., 3.),
                    _ => polar(12., 12., 3., 225. - (i - 2) as f32 * 22.5),
                });
                cx.stroke_polyline(upper, stroke, color)?;
                cx.stroke_polyline(lower, stroke, color)?;
                cx.stroke_polyline(slash, stroke, color)?;
            }
        }
        BuiltinIcon::ResizeGrip => {
            cx.stroke_polyline([pt(6., 21.), pt(21., 6.)], stroke * 0.9, color)?;
            cx.stroke_polyline([pt(14., 21.), pt(21., 14.)], stroke * 0.9, color)?;
        }
        BuiltinIcon::Check => cx.stroke_polyline(
            [pt(3.8, 12.3), pt(9.3, 17.8), pt(20.2, 6.4)],
            stroke * 1.22,
            color,
        )?,
        BuiltinIcon::Minus => {
            cx.stroke_polyline([pt(5., 12.), pt(19., 12.)], stroke * 1.1, color)?
        }
        BuiltinIcon::Plus => cx.stroke_polyline(cross(7., 0.), stroke * 1.1, color)?,
        BuiltinIcon::ChevronDown => cx.stroke_polyline(
            [pt(6., 9.5), pt(12., 15.5), pt(18., 9.5)],
            stroke * 1.08,
            color,
        )?,
        BuiltinIcon::ChevronUp => cx.stroke_polyline(
            [pt(6., 14.5), pt(12., 8.5), pt(18., 14.5)],
            stroke * 1.08,
            color,
        )?,
        BuiltinIcon::ChevronLeft => cx.stroke_polyline(
            [pt(14.5, 6.), pt(8.5, 12.), pt(14.5, 18.)],
            stroke * 1.08,
            color,
        )?,
        BuiltinIcon::ChevronRight => cx.stroke_polyline(
            [pt(9.5, 6.), pt(15.5, 12.), pt(9.5, 18.)],
            stroke * 1.08,
            color,
        )?,
        BuiltinIcon::WindowMinimize => {
            cx.stroke_polyline([pt(3., 13.), pt(21., 13.)], window_stroke, color)?
        }
        BuiltinIcon::WindowMaximize => cx.stroke_polygon(
            rounded_rect([3., 3., 21., 21.], 2., 4),
            window_stroke,
            color,
        )?,
        BuiltinIcon::WindowRestore => {
            let back = rounded_rect([7., 3., 21., 17.], 2., 3);
            cx.stroke_polyline(back, window_stroke, color)?;
            cx.stroke_polygon(
                rounded_rect([3., 7., 17., 21.], 2., 4),
                window_stroke,
                color,
            )?;
        }
        BuiltinIcon::WindowClose => cx.stroke_polyline(cross(8., 8.), window_stroke, color)?,
        BuiltinIcon::Info | BuiltinIcon::CircleAlert => {
            ring(cx)?;
            let (dot, start, end) = if icon == BuiltinIcon::Info {
                (7.5, 11.5, 16.5)
            } else {
                (16.5, 7.5, 12.5)
            };
            cx.fill_circle(pt(12., dot), stroke * 0.62, color)?;
            cx.stroke_polyline([pt(12., start), pt(12., end)], stroke, color)?;
        }
        BuiltinIcon::CircleCheck => {
            ring(cx)?;
            cx.stroke_polyline([pt(7.8, 12.1), pt(10.7, 15.), pt(16.5, 9.1)], stroke, color)?;
        }
        BuiltinIcon::CircleX => {
            ring(cx)?;
            cx.stroke_polyline(cross(3.15, 3.15), stroke, color)?;
        }
        BuiltinIcon::Loader => {
            let count = 3 * quarter_steps(9.3);
            let step = 288. / count as f32;
            let arc = points(count + 1, |i| polar(12., 12., 9.3, -18. + i as f32 * step));
            cx.stroke_polyline(arc, stroke * 1.1, color)?;
        }
        BuiltinIcon::Calendar => {
            let pin = |x| Rc::<[Origin]>::from([pt(x, 2.), pt(x, 4.5), pt(x, 6.5)]);
            cx.stroke_contours(
                [
                    rounded_rect([3., 4.5, 21., 21.], 3., 4),
                    Rc::from([pt(3., 9.5), pt(12., 9.5), pt(21., 9.5)]),
                    pin(7.5),
                    pin(16.5),
                ],
                stroke,
                color,
            )?;
            cx.fill_circle(pt(16., 15.5), px(1.85 * unit), color)?;
        }
    }
    Ok(())
}

fn points(count: usize, at: impl Fn(usize) -> Origin) -> Rc<[Origin]> {
    (0..count).map(at).collect()
}
