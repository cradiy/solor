//! Unified configurable icon system for `solor-widgets`.
//!
//! Widgets resolve built-in glyphs through [`WidgetIcons`] (which can be provided
//! application- or subtree-wide with [`provide_icons`] and overridden per widget
//! instance), falling back to [`BuiltinIcon`] symbols on character grids and vector
//! artwork on pixel displays.
use std::{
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
    /// Grid calendar glyph for [`super::Calendar`] and [`super::DatePicker`] triggers.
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

pub(crate) fn paint_builtin_icon(
    cx: &mut PaintContext<'_>,
    icon: BuiltinIcon,
    color: Rgba,
) -> Result<()> {
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    let s = w.min(h);
    if s <= 0.0 {
        return Ok(());
    }
    let ox = (w - s) * 0.5;
    let oy = (h - s) * 0.5;
    let pt = |u: f32, v: f32| Origin {
        x: px(ox + u * s),
        y: px(oy + v * s),
    };
    let stroke = px((s * 0.11).max(1.25));

    match icon {
        BuiltinIcon::Search => {
            let r = 0.28 * s;
            let thin = px((s * 0.092).max(1.25));
            let circle = circle_points(ox + 0.44 * s, oy + 0.44 * s, r, 28);
            cx.stroke_polygon(circle, thin, color)?;
            let joint = 0.44 + ((r + thin.get() * 0.85) / s) * std::f32::consts::FRAC_1_SQRT_2;
            cx.stroke_polyline([pt(joint, joint), pt(0.87, 0.87)], thin, color)?;
        }
        BuiltinIcon::Clear => {
            cx.stroke_polyline([pt(0.28, 0.28), pt(0.72, 0.72)], stroke, color)?;
            cx.stroke_polyline([pt(0.72, 0.28), pt(0.28, 0.72)], stroke, color)?;
        }
        BuiltinIcon::Eye | BuiltinIcon::EyeOff => {
            let upper = [
                pt(0.14, 0.50),
                pt(0.28, 0.34),
                pt(0.50, 0.28),
                pt(0.72, 0.34),
                pt(0.86, 0.50),
            ];
            let lower = [
                pt(0.14, 0.50),
                pt(0.28, 0.66),
                pt(0.50, 0.72),
                pt(0.72, 0.66),
                pt(0.86, 0.50),
            ];
            let pupil = circle_points(ox + 0.50 * s, oy + 0.50 * s, 0.11 * s, 12);
            cx.stroke_polyline(upper, stroke, color)?;
            cx.stroke_polyline(lower, stroke, color)?;
            cx.stroke_polygon(pupil, stroke, color)?;
            if icon == BuiltinIcon::EyeOff {
                cx.stroke_polyline([pt(0.20, 0.80), pt(0.80, 0.20)], stroke, color)?;
            }
        }
        BuiltinIcon::ResizeGrip => {
            let grip_stroke = px(1.35);
            cx.stroke_polyline([pt(0.24, 0.88), pt(0.88, 0.24)], grip_stroke, color)?;
            cx.stroke_polyline([pt(0.58, 0.88), pt(0.88, 0.58)], grip_stroke, color)?;
        }
        BuiltinIcon::Check => {
            let check_stroke = px((s * 0.14).max(1.6));
            cx.stroke_polyline(
                [pt(0.18, 0.53), pt(0.41, 0.75), pt(0.83, 0.27)],
                check_stroke,
                color,
            )?;
        }
        BuiltinIcon::Minus => {
            let minus_stroke = px((s * 0.14).max(1.6));
            cx.stroke_polyline([pt(0.20, 0.50), pt(0.80, 0.50)], minus_stroke, color)?;
        }
        BuiltinIcon::ChevronDown => {
            cx.stroke_polyline(
                [pt(0.24, 0.38), pt(0.50, 0.64), pt(0.76, 0.38)],
                stroke,
                color,
            )?;
        }
        BuiltinIcon::ChevronUp => {
            cx.stroke_polyline(
                [pt(0.24, 0.62), pt(0.50, 0.36), pt(0.76, 0.62)],
                stroke,
                color,
            )?;
        }
        BuiltinIcon::ChevronLeft => {
            cx.stroke_polyline(
                [pt(0.62, 0.24), pt(0.36, 0.50), pt(0.62, 0.76)],
                stroke,
                color,
            )?;
        }
        BuiltinIcon::ChevronRight => {
            cx.stroke_polyline(
                [pt(0.38, 0.24), pt(0.64, 0.50), pt(0.38, 0.76)],
                stroke,
                color,
            )?;
        }
        BuiltinIcon::WindowMinimize => {
            let win_stroke = px((s * 0.10).max(1.2));
            cx.stroke_polyline([pt(0.22, 0.54), pt(0.78, 0.54)], win_stroke, color)?;
        }
        BuiltinIcon::WindowMaximize => {
            let win_stroke = px((s * 0.10).max(1.2));
            cx.stroke_polygon(
                [
                    pt(0.22, 0.22),
                    pt(0.78, 0.22),
                    pt(0.78, 0.78),
                    pt(0.22, 0.78),
                ],
                win_stroke,
                color,
            )?;
        }
        BuiltinIcon::WindowRestore => {
            let win_stroke = px((s * 0.10).max(1.2));
            cx.stroke_polygon(
                [
                    pt(0.20, 0.32),
                    pt(0.68, 0.32),
                    pt(0.68, 0.80),
                    pt(0.20, 0.80),
                ],
                win_stroke,
                color,
            )?;
            cx.stroke_polyline(
                [
                    pt(0.32, 0.32),
                    pt(0.32, 0.20),
                    pt(0.80, 0.20),
                    pt(0.80, 0.68),
                    pt(0.68, 0.68),
                ],
                win_stroke,
                color,
            )?;
        }
        BuiltinIcon::WindowClose => {
            let win_stroke = px((s * 0.10).max(1.2));
            cx.stroke_polyline([pt(0.24, 0.24), pt(0.76, 0.76)], win_stroke, color)?;
            cx.stroke_polyline([pt(0.76, 0.24), pt(0.24, 0.76)], win_stroke, color)?;
        }
        BuiltinIcon::Plus => {
            let plus_stroke = px((s * 0.12).max(1.3));
            cx.stroke_polyline([pt(0.22, 0.50), pt(0.78, 0.50)], plus_stroke, color)?;
            cx.stroke_polyline([pt(0.50, 0.22), pt(0.50, 0.78)], plus_stroke, color)?;
        }
        BuiltinIcon::Info => {
            let ring = circle_points(ox + 0.50 * s, oy + 0.50 * s, 0.37 * s, 20);
            cx.stroke_polygon(ring, stroke, color)?;
            cx.fill_circle(pt(0.50, 0.34), px((s * 0.055).max(0.9)), color)?;
            cx.stroke_polyline([pt(0.50, 0.46), pt(0.50, 0.68)], stroke, color)?;
        }
        BuiltinIcon::CircleCheck => {
            let ring = circle_points(ox + 0.50 * s, oy + 0.50 * s, 0.37 * s, 20);
            cx.stroke_polygon(ring, stroke, color)?;
            cx.stroke_polyline(
                [pt(0.34, 0.51), pt(0.45, 0.62), pt(0.67, 0.39)],
                stroke,
                color,
            )?;
        }
        BuiltinIcon::CircleAlert => {
            let ring = circle_points(ox + 0.50 * s, oy + 0.50 * s, 0.37 * s, 20);
            cx.stroke_polygon(ring, stroke, color)?;
            cx.stroke_polyline([pt(0.50, 0.31), pt(0.50, 0.55)], stroke, color)?;
            cx.fill_circle(pt(0.50, 0.67), px((s * 0.055).max(0.9)), color)?;
        }
        BuiltinIcon::CircleX => {
            let ring = circle_points(ox + 0.50 * s, oy + 0.50 * s, 0.37 * s, 20);
            cx.stroke_polygon(ring, stroke, color)?;
            cx.stroke_polyline([pt(0.37, 0.37), pt(0.63, 0.63)], stroke, color)?;
            cx.stroke_polyline([pt(0.63, 0.37), pt(0.37, 0.63)], stroke, color)?;
        }
        BuiltinIcon::Loader => {
            let radius = 0.35 * s;
            let cx_pt = ox + 0.50 * s;
            let cy_pt = oy + 0.50 * s;
            let steps = 18;
            let sweep = std::f32::consts::TAU * 0.75;
            let start = -std::f32::consts::FRAC_PI_2;
            let arc: Vec<Origin> = (0..=steps)
                .map(|i| {
                    let angle = start + sweep * (i as f32 / steps as f32);
                    Origin {
                        x: px(cx_pt + radius * angle.cos()),
                        y: px(cy_pt + radius * angle.sin()),
                    }
                })
                .collect();
            cx.stroke_polyline(arc, stroke, color)?;
        }
        BuiltinIcon::Calendar => {
            cx.stroke_polygon(
                [
                    pt(0.17, 0.24),
                    pt(0.83, 0.24),
                    pt(0.83, 0.84),
                    pt(0.17, 0.84),
                ],
                stroke,
                color,
            )?;
            cx.stroke_polyline([pt(0.17, 0.43), pt(0.83, 0.43)], stroke, color)?;
            cx.stroke_polyline([pt(0.34, 0.14), pt(0.34, 0.30)], stroke, color)?;
            cx.stroke_polyline([pt(0.66, 0.14), pt(0.66, 0.30)], stroke, color)?;
            let dot = px((s * 0.055).max(0.9));
            cx.fill_circle(pt(0.37, 0.56), dot, color)?;
            cx.fill_circle(pt(0.63, 0.56), dot, color)?;
            cx.fill_circle(pt(0.37, 0.71), dot, color)?;
            cx.fill_circle(pt(0.63, 0.71), dot, color)?;
        }
    }
    Ok(())
}

fn circle_points(cx: f32, cy: f32, radius: f32, steps: usize) -> Vec<Origin> {
    (0..steps)
        .map(|i| {
            let angle = (i as f32 / steps as f32) * std::f32::consts::TAU;
            Origin {
                x: px(cx + radius * angle.cos()),
                y: px(cy + radius * angle.sin()),
            }
        })
        .collect()
}
