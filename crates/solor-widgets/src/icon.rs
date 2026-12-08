//! Unified configurable icon system for `solor-widgets`.
//!
//! Widgets resolve built-in glyphs through [`WidgetIcons`] (which can be provided
//! application- or subtree-wide with [`provide_icons`] and overridden per widget
//! instance), falling back to Solor's built-in crisp vector [`BuiltinIcon`] glyphs.
use std::{
    borrow::Cow,
    fmt,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::Result;
use solor::{
    AnyElement, Context, IntoElement, Length, PaintContext, Rgba, SharedString, Signal, Styled,
    SvgAsset, SvgSource, component, div, layout::Origin, provide_context, px, style::Property, svg,
};

/// Built-in crisp geometric vector icons used as default fallbacks across widgets.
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
        match self {
            Self::Builtin(glyph) => {
                let glyph = *glyph;
                let color_sig = icon_cx.color;
                let fallback = cx
                    .read(color_sig)
                    .copied()
                    .unwrap_or(Rgba::new(0, 0, 0, 255));
                div()
                    .w(icon_cx.size.clone())
                    .h(icon_cx.size.clone())
                    .flex_shrink(0.0)
                    .paint(move |paint_cx| {
                        let color = paint_cx.read(color_sig).copied().unwrap_or(fallback);
                        paint_builtin_icon(paint_cx, glyph, color)
                    })
                    .into_element()
            }
            Self::Svg(source) => svg(source.clone())
                .flex_shrink(0.0)
                .w(icon_cx.size.clone())
                .h(icon_cx.size.clone())
                .text_color(Property::from_signal(icon_cx.color, |c| *c))
                .into_element(),
            Self::ColorSvg(source) => svg(source.clone())
                .preserve_colors()
                .flex_shrink(0.0)
                .w(icon_cx.size.clone())
                .h(icon_cx.size.clone())
                .into_element(),
            Self::Custom(builder) => builder(icon_cx, cx),
        }
    }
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
/// Unspecified slots (`None`) fall back to the corresponding [`BuiltinIcon`] glyph.
/// Nested [`provide_icons`] scopes and per-widget overrides merge field-by-field.
#[derive(Clone, Default, Debug)]
pub struct WidgetIcons {
    /// Icon rendered by [`super::TextInput::search_icon`].
    pub search: Option<IconSource>,
    /// Icon rendered inside clear action buttons on inputs and text areas.
    pub clear: Option<IconSource>,
    /// Icon rendered when password text is masked (click to show).
    pub password_show: Option<IconSource>,
    /// Icon rendered when password text is revealed (click to hide).
    pub password_hide: Option<IconSource>,
    /// Icon rendered inside the bottom-right [`super::TextArea`] resize handle.
    pub resize_handle: Option<IconSource>,
    /// Icon rendered inside a checked [`super::Checkbox`].
    pub check: Option<IconSource>,
    /// Icon rendered inside an indeterminate (`Mixed`) [`super::Checkbox`].
    pub indeterminate: Option<IconSource>,
    /// Icon rendered on a closed [`super::Select`] trigger.
    pub chevron_down: Option<IconSource>,
    /// Icon rendered on an open [`super::Select`] trigger.
    pub chevron_up: Option<IconSource>,
    /// Icon rendered on previous-page triggers in [`super::Pagination`].
    pub chevron_left: Option<IconSource>,
    /// Icon rendered on a submenu row in [`super::DropdownMenu`] and [`super::ContextMenu`].
    pub chevron_right: Option<IconSource>,
    /// Icon rendered on the minimize caption button in [`super::TitleBar`].
    pub window_minimize: Option<IconSource>,
    /// Icon rendered on the maximize caption button in [`super::TitleBar`].
    pub window_maximize: Option<IconSource>,
    /// Icon rendered on the restore caption button in [`super::TitleBar`] when maximized.
    pub window_restore: Option<IconSource>,
    /// Icon rendered on the close caption button in [`super::TitleBar`].
    pub window_close: Option<IconSource>,
    /// Icon rendered on add triggers such as [`super::TabStrip`] new-tab button.
    pub plus: Option<IconSource>,
    /// Icon rendered on informational notifications such as [`super::Toast`].
    pub info: Option<IconSource>,
    /// Icon rendered on success notifications such as [`super::Toast`].
    pub circle_check: Option<IconSource>,
    /// Icon rendered on warning notifications such as [`super::Toast`].
    pub circle_alert: Option<IconSource>,
    /// Icon rendered on error notifications such as [`super::Toast`].
    pub circle_x: Option<IconSource>,
    /// Icon rendered on loading notifications such as [`super::Toast`].
    pub loader: Option<IconSource>,
    /// Icon rendered on [`super::DatePicker`] triggers.
    pub calendar: Option<IconSource>,
}

impl WidgetIcons {
    /// Overrides the search glyph.
    pub fn search(mut self, icon: impl Into<IconSource>) -> Self {
        self.search = Some(icon.into());
        self
    }

    /// Overrides the clear button glyph.
    pub fn clear(mut self, icon: impl Into<IconSource>) -> Self {
        self.clear = Some(icon.into());
        self
    }

    /// Overrides the reveal-password ("show") glyph.
    pub fn password_show(mut self, icon: impl Into<IconSource>) -> Self {
        self.password_show = Some(icon.into());
        self
    }

    /// Overrides the mask-password ("hide") glyph.
    pub fn password_hide(mut self, icon: impl Into<IconSource>) -> Self {
        self.password_hide = Some(icon.into());
        self
    }

    /// Overrides the resizable text area grip glyph.
    pub fn resize_handle(mut self, icon: impl Into<IconSource>) -> Self {
        self.resize_handle = Some(icon.into());
        self
    }

    /// Overrides the checked [`super::Checkbox`] checkmark glyph.
    pub fn check(mut self, icon: impl Into<IconSource>) -> Self {
        self.check = Some(icon.into());
        self
    }

    /// Overrides the indeterminate [`super::Checkbox`] bar glyph.
    pub fn indeterminate(mut self, icon: impl Into<IconSource>) -> Self {
        self.indeterminate = Some(icon.into());
        self
    }

    /// Overrides the downward chevron glyph on closed dropdowns.
    pub fn chevron_down(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_down = Some(icon.into());
        self
    }

    /// Overrides the upward chevron glyph on open dropdowns.
    pub fn chevron_up(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_up = Some(icon.into());
        self
    }

    /// Overrides the leftward chevron glyph on previous-page triggers.
    pub fn chevron_left(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_left = Some(icon.into());
        self
    }

    /// Overrides the rightward chevron glyph on submenu rows.
    pub fn chevron_right(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_right = Some(icon.into());
        self
    }

    /// Overrides the minimize caption button glyph on [`super::TitleBar`].
    pub fn window_minimize(mut self, icon: impl Into<IconSource>) -> Self {
        self.window_minimize = Some(icon.into());
        self
    }

    /// Overrides the maximize caption button glyph on [`super::TitleBar`].
    pub fn window_maximize(mut self, icon: impl Into<IconSource>) -> Self {
        self.window_maximize = Some(icon.into());
        self
    }

    /// Overrides the restore caption button glyph on [`super::TitleBar`] when maximized.
    pub fn window_restore(mut self, icon: impl Into<IconSource>) -> Self {
        self.window_restore = Some(icon.into());
        self
    }

    /// Overrides the close caption button glyph on [`super::TitleBar`].
    pub fn window_close(mut self, icon: impl Into<IconSource>) -> Self {
        self.window_close = Some(icon.into());
        self
    }

    /// Overrides the add (`+`) glyph used on triggers such as [`super::TabStrip`].
    pub fn plus(mut self, icon: impl Into<IconSource>) -> Self {
        self.plus = Some(icon.into());
        self
    }

    /// Overrides the informational (`i`) glyph used on [`super::Toast`].
    pub fn info(mut self, icon: impl Into<IconSource>) -> Self {
        self.info = Some(icon.into());
        self
    }

    /// Overrides the circle checkmark glyph used on [`super::Toast`].
    pub fn circle_check(mut self, icon: impl Into<IconSource>) -> Self {
        self.circle_check = Some(icon.into());
        self
    }

    /// Overrides the circle alert (`!`) glyph used on [`super::Toast`].
    pub fn circle_alert(mut self, icon: impl Into<IconSource>) -> Self {
        self.circle_alert = Some(icon.into());
        self
    }

    /// Overrides the circle cross (`×`) glyph used on [`super::Toast`].
    pub fn circle_x(mut self, icon: impl Into<IconSource>) -> Self {
        self.circle_x = Some(icon.into());
        self
    }

    /// Overrides the circular spinner glyph used on loading [`super::Toast`] entries.
    pub fn loader(mut self, icon: impl Into<IconSource>) -> Self {
        self.loader = Some(icon.into());
        self
    }

    /// Overrides the calendar glyph used on [`super::DatePicker`] triggers.
    pub fn calendar(mut self, icon: impl Into<IconSource>) -> Self {
        self.calendar = Some(icon.into());
        self
    }

    /// Returns a copy of `self` with every `Some(...)` slot in `overrides` applied on top.
    pub fn merge(&self, overrides: &Self) -> Self {
        Self {
            search: overrides.search.clone().or_else(|| self.search.clone()),
            clear: overrides.clear.clone().or_else(|| self.clear.clone()),
            password_show: overrides
                .password_show
                .clone()
                .or_else(|| self.password_show.clone()),
            password_hide: overrides
                .password_hide
                .clone()
                .or_else(|| self.password_hide.clone()),
            resize_handle: overrides
                .resize_handle
                .clone()
                .or_else(|| self.resize_handle.clone()),
            check: overrides.check.clone().or_else(|| self.check.clone()),
            indeterminate: overrides
                .indeterminate
                .clone()
                .or_else(|| self.indeterminate.clone()),
            chevron_down: overrides
                .chevron_down
                .clone()
                .or_else(|| self.chevron_down.clone()),
            chevron_up: overrides
                .chevron_up
                .clone()
                .or_else(|| self.chevron_up.clone()),
            chevron_left: overrides
                .chevron_left
                .clone()
                .or_else(|| self.chevron_left.clone()),
            chevron_right: overrides
                .chevron_right
                .clone()
                .or_else(|| self.chevron_right.clone()),
            window_minimize: overrides
                .window_minimize
                .clone()
                .or_else(|| self.window_minimize.clone()),
            window_maximize: overrides
                .window_maximize
                .clone()
                .or_else(|| self.window_maximize.clone()),
            window_restore: overrides
                .window_restore
                .clone()
                .or_else(|| self.window_restore.clone()),
            window_close: overrides
                .window_close
                .clone()
                .or_else(|| self.window_close.clone()),
            plus: overrides.plus.clone().or_else(|| self.plus.clone()),
            info: overrides.info.clone().or_else(|| self.info.clone()),
            circle_check: overrides
                .circle_check
                .clone()
                .or_else(|| self.circle_check.clone()),
            circle_alert: overrides
                .circle_alert
                .clone()
                .or_else(|| self.circle_alert.clone()),
            circle_x: overrides.circle_x.clone().or_else(|| self.circle_x.clone()),
            loader: overrides.loader.clone().or_else(|| self.loader.clone()),
            calendar: overrides.calendar.clone().or_else(|| self.calendar.clone()),
        }
    }

    /// Resolves `slot` to its configured [`IconSource`], or [`IconSource::Builtin`] by default.
    pub fn resolve(&self, slot: BuiltinIcon) -> IconSource {
        let configured = match slot {
            BuiltinIcon::Search => &self.search,
            BuiltinIcon::Clear => &self.clear,
            BuiltinIcon::Eye => &self.password_show,
            BuiltinIcon::EyeOff => &self.password_hide,
            BuiltinIcon::ResizeGrip => &self.resize_handle,
            BuiltinIcon::Check => &self.check,
            BuiltinIcon::Minus => &self.indeterminate,
            BuiltinIcon::ChevronDown => &self.chevron_down,
            BuiltinIcon::ChevronUp => &self.chevron_up,
            BuiltinIcon::ChevronLeft => &self.chevron_left,
            BuiltinIcon::ChevronRight => &self.chevron_right,
            BuiltinIcon::WindowMinimize => &self.window_minimize,
            BuiltinIcon::WindowMaximize => &self.window_maximize,
            BuiltinIcon::WindowRestore => &self.window_restore,
            BuiltinIcon::WindowClose => &self.window_close,
            BuiltinIcon::Plus => &self.plus,
            BuiltinIcon::Info => &self.info,
            BuiltinIcon::CircleCheck => &self.circle_check,
            BuiltinIcon::CircleAlert => &self.circle_alert,
            BuiltinIcon::CircleX => &self.circle_x,
            BuiltinIcon::Loader => &self.loader,
            BuiltinIcon::Calendar => &self.calendar,
        };
        configured
            .clone()
            .unwrap_or_else(|| IconSource::Builtin(slot))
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
            let circle = circle_points(ox + 0.43 * s, oy + 0.43 * s, 0.25 * s, 14);
            cx.stroke_polygon(circle, stroke, color)?;
            cx.stroke_polyline([pt(0.61, 0.61), pt(0.84, 0.84)], stroke, color)?;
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
