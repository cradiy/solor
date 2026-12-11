//! Data-driven inline month/year [`Calendar`] and popover [`DatePicker`] widgets.
pub mod date;
pub mod picker;
pub mod state;
pub mod year;

use std::rc::Rc;

use anyhow::Result;
pub use date::{CalendarDate, CalendarLocale, DateRange, Weekday, YearMonth};
pub use picker::{DatePicker, DatePickerPart};
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, ListItems, Pixels, ReadContext,
    Render, Rgba, SharedString, Signal, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Property},
    text,
};
use state::SelectionModeSource;
pub use state::{
    CalendarDayLabel, CalendarPanelView, CalendarSelection, CalendarSelectionMode, CalendarState,
    IntoSelectionMode, year_page_start,
};
pub use year::{YearCalendar, YearCalendarPart};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_with_layers, resolved_background, resolved_border_fill,
    resolved_color, resolved_px, resolved_shadows, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{Part, StylePatch, WidgetStyled},
    theme::{
        ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
    },
};

pub(crate) type DatePredicate = Rc<dyn Fn(CalendarDate) -> bool>;
type DayLabelProvider = Rc<dyn Fn(CalendarDate) -> Option<CalendarDayLabel>>;
type CalendarChangeCallback = Rc<dyn Fn(CalendarSelection, &mut Context<'_>) -> Result<()>>;

const CALENDAR_PARTS: &[&str] = &[
    "root",
    "header",
    "nav_button",
    "weekday_header",
    "day_cell",
    "day_label",
    "footer",
];

/// Sub-part selectors exposed by [`Calendar`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalendarPart {
    /// Outer bordered calendar container.
    Root,
    /// Top navigation header containing prev/next buttons and month/year switches.
    Header,
    /// Previous/next and month/year drill-down navigation buttons.
    NavButton,
    /// Row of weekday column headers (`Mo`..`Su`).
    WeekdayHeader,
    /// Individual day, month, or year grid button.
    DayCell,
    /// Optional sub-label rendered below the day number.
    DayLabel,
    /// Bottom action bar containing Today / Clear buttons.
    Footer,
}

impl Part for CalendarPart {
    fn name(&self) -> &str {
        match self {
            Self::Root => "root",
            Self::Header => "header",
            Self::NavButton => "nav_button",
            Self::WeekdayHeader => "weekday_header",
            Self::DayCell => "day_cell",
            Self::DayLabel => "day_label",
            Self::Footer => "footer",
        }
    }
}

#[derive(Clone)]
struct CalendarConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
}

#[derive(Clone, PartialEq)]
struct CalendarChromeVisual {
    root_width: Pixels,
    root_bg: Fill,
    root_border_width: Pixels,
    root_border_style: BorderStyle,
    root_border_fill: Fill,
    root_radius: Pixels,
    root_padding: Pixels,
    root_gap: Pixels,
    root_shadows: Rc<[BoxShadow]>,
    header_fg: Rgba,
    header_gap: Pixels,
    nav_size: Pixels,
    nav_radius: Pixels,
    nav_bg: Fill,
    nav_hover_bg: Fill,
    nav_pressed_bg: Fill,
    nav_fg: Rgba,
    nav_hover_fg: Rgba,
    weekday_fg: Rgba,
    cell_height: Pixels,
    cell_radius: Pixels,
    cell_bg: Fill,
    cell_fg: Rgba,
    cell_hover_bg: Fill,
    cell_selected_bg: Fill,
    cell_selected_fg: Rgba,
    cell_range_bg: Fill,
    cell_range_fg: Rgba,
    cell_today_ring: Rgba,
    cell_disabled_fg: Rgba,
    cell_disabled_opacity: f32,
    label_fg: Rgba,
    footer_border: Rgba,
    footer_gap: Pixels,
    focus_outline: (
        BorderStyle,
        solor::AbsoluteLength,
        solor::AbsoluteLength,
        Rgba,
    ),
}

impl CalendarChromeVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            root_width: px(322.0),
            root_bg: Fill::from(rgb(0xffffff)),
            root_border_width: px(1.0),
            root_border_style: BorderStyle::Solid,
            root_border_fill: Fill::from(rgb(0xd9d9d9)),
            root_radius: px(12.0),
            root_padding: px(12.0),
            root_gap: px(8.0),
            root_shadows: Rc::from([]),
            header_fg: rgb(0x1f2937),
            header_gap: px(4.0),
            nav_size: px(28.0),
            nav_radius: px(8.0),
            nav_bg: Fill::from(transparent),
            nav_hover_bg: Fill::from(rgb(0xf3f4f6)),
            nav_pressed_bg: Fill::from(rgb(0xe5e7eb)),
            nav_fg: rgb(0x6b7280),
            nav_hover_fg: rgb(0x1f2937),
            weekday_fg: rgb(0x6b7280),
            cell_height: px(34.0),
            cell_radius: px(8.0),
            cell_bg: Fill::from(transparent),
            cell_fg: rgb(0x1f2937),
            cell_hover_bg: Fill::from(rgb(0xf3f4f6)),
            cell_selected_bg: Fill::from(rgb(0x2563eb)),
            cell_selected_fg: rgb(0xffffff),
            cell_range_bg: Fill::from(solor::rgba(0x2563eb24)),
            cell_range_fg: rgb(0x1f2937),
            cell_today_ring: rgb(0x2563eb),
            cell_disabled_fg: rgb(0x9ca3af),
            cell_disabled_opacity: 0.45,
            label_fg: rgb(0x6b7280),
            footer_border: rgb(0xe5e7eb),
            footer_gap: px(8.0),
            focus_outline: (
                BorderStyle::None,
                px(0.0).into(),
                px(0.0).into(),
                transparent,
            ),
        }
    }
}

impl CalendarConfig {
    fn compute_visual(&self, r: &ReadContext<'_>) -> Result<CalendarChromeVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let styles = &state.styles;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<CalendarChromeVisual, StyleError> {
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let recipe = styles.recipe("calendar")?;
            let empty_patch = StylePatch::default();
            validate_component_style(
                &context,
                styles,
                "calendar",
                CALENDAR_PARTS,
                &self.instance_scopes,
                &empty_patch,
                self.variant.as_deref(),
            )?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                CALENDAR_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, CALENDAR_PARTS)?;
            }

            let resolve = |part: Option<&str>,
                           hovered: bool,
                           pressed: bool,
                           selected: bool,
                           indeterminate: bool,
                           disabled: bool,
                           focus_visible: bool| {
                let states = build_state_selector(
                    disabled,
                    hovered,
                    pressed,
                    focus_visible,
                    selected,
                    indeterminate,
                );
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    None,
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let transparent = Rgba::new(0, 0, 0, 0);
            let root = resolve(Some("root"), false, false, false, false, false, false)?;
            let header = resolve(Some("header"), false, false, false, false, false, false)?;
            let nav_rest = resolve(Some("nav_button"), false, false, false, false, false, false)?;
            let nav_hover = resolve(Some("nav_button"), true, false, false, false, false, false)?;
            let nav_press = resolve(Some("nav_button"), false, true, false, false, false, false)?;
            let weekday = resolve(
                Some("weekday_header"),
                false,
                false,
                false,
                false,
                false,
                false,
            )?;
            let cell_rest = resolve(Some("day_cell"), false, false, false, false, false, false)?;
            let cell_hover = resolve(Some("day_cell"), true, false, false, false, false, false)?;
            let cell_sel = resolve(Some("day_cell"), false, false, true, false, false, false)?;
            let cell_rng = resolve(Some("day_cell"), false, false, false, true, false, false)?;
            let cell_dis = resolve(Some("day_cell"), false, false, false, false, true, false)?;
            let day_label = resolve(Some("day_label"), false, false, false, false, false, false)?;
            let footer = resolve(Some("footer"), false, false, false, false, false, false)?;
            let focus_outline = focus_ring(true, false, &cell_rest.focus_ring_color);

            Ok(CalendarChromeVisual {
                root_width: resolved_px(&root.width, 322.0),
                root_bg: resolved_background(&root, rgb(0xffffff)),
                root_border_width: resolved_px(&root.border_width, 1.0),
                root_border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                root_border_fill: resolved_border_fill(&root, rgb(0xd9d9d9)),
                root_radius: resolved_px(&root.radius, 12.0),
                root_padding: resolved_px(&root.padding_left, 12.0),
                root_gap: resolved_px(&root.gap, 8.0),
                root_shadows: resolved_shadows(&root.shadows),
                header_fg: resolved_color(&header.foreground, rgb(0x1f2937)),
                header_gap: resolved_px(&header.gap, 4.0),
                nav_size: resolved_px(&nav_rest.height, 28.0),
                nav_radius: resolved_px(&nav_rest.radius, 8.0),
                nav_bg: resolved_background(&nav_rest, transparent),
                nav_hover_bg: resolved_background(&nav_hover, rgb(0xf3f4f6)),
                nav_pressed_bg: resolved_background(&nav_press, rgb(0xe5e7eb)),
                nav_fg: resolved_color(&nav_rest.foreground, rgb(0x6b7280)),
                nav_hover_fg: resolved_color(&nav_hover.foreground, rgb(0x1f2937)),
                weekday_fg: resolved_color(&weekday.foreground, rgb(0x6b7280)),
                cell_height: resolved_px(&cell_rest.height, 34.0),
                cell_radius: resolved_px(&cell_rest.radius, 8.0),
                cell_bg: resolved_background(&cell_rest, transparent),
                cell_fg: resolved_color(&cell_rest.foreground, rgb(0x1f2937)),
                cell_hover_bg: resolved_background(&cell_hover, rgb(0xf3f4f6)),
                cell_selected_bg: resolved_background(&cell_sel, rgb(0x2563eb)),
                cell_selected_fg: resolved_color(&cell_sel.foreground, rgb(0xffffff)),
                cell_range_bg: resolved_background(&cell_rng, solor::rgba(0x2563eb24)),
                cell_range_fg: resolved_color(&cell_rng.foreground, rgb(0x1f2937)),
                cell_today_ring: resolved_color(&cell_rest.border_color, rgb(0x2563eb)),
                cell_disabled_fg: resolved_color(&cell_dis.foreground, rgb(0x9ca3af)),
                cell_disabled_opacity: super::shared::resolved_opacity(&cell_dis.opacity, 0.45),
                label_fg: resolved_color(&day_label.foreground, rgb(0x6b7280)),
                footer_border: resolved_color(&footer.border_color, rgb(0xe5e7eb)),
                footer_gap: resolved_px(&footer.gap, 8.0),
                focus_outline,
            })
        };

        Ok(build().unwrap_or_else(|_| CalendarChromeVisual::error_fallback()))
    }
}

#[derive(Clone)]
pub(crate) struct CalendarConstraints {
    pub(crate) today: CalendarDate,
    pub(crate) min_date: Option<CalendarDate>,
    pub(crate) max_date: Option<CalendarDate>,
    pub(crate) date_enabled: Option<DatePredicate>,
}

impl CalendarConstraints {
    pub(crate) fn is_enabled(&self, date: CalendarDate) -> bool {
        self.min_date.is_none_or(|min_d| date >= min_d)
            && self.max_date.is_none_or(|max_d| date <= max_d)
            && self.date_enabled.as_ref().is_none_or(|f| f(date))
    }
}

#[derive(Clone, PartialEq)]
struct DayCellRenderData {
    date: CalendarDate,
    day_text: SharedString,
    visible: bool,
    disabled: bool,
    selected: bool,
    in_range: bool,
    is_today: bool,
    is_outside: bool,
    is_focused: bool,
    label: Option<CalendarDayLabel>,
    aria_label: SharedString,
}

/// Interactive inline month/year calendar supporting single-date and range selection,
/// date bounds/predicates, custom day annotations, drill-down Month/Year grids, and keyboard navigation.
pub struct Calendar {
    state: CalendarState,
    selection_mode: SelectionModeSource,
    today: CalendarDate,
    locale: CalendarLocale,
    first_weekday: Option<Weekday>,
    min_date: Option<CalendarDate>,
    max_date: Option<CalendarDate>,
    date_enabled: Option<DatePredicate>,
    show_outside_days: bool,
    day_label: Option<DayLabelProvider>,
    show_today_button: bool,
    show_clear_button: bool,
    on_change: Option<CalendarChangeCallback>,
    accessible_label: Property<SharedString>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
}

impl Calendar {
    /// Creates an inline [`Calendar`] driven by retained [`CalendarState`].
    pub fn new(state: CalendarState) -> Self {
        Self {
            state,
            selection_mode: SelectionModeSource::Fixed(CalendarSelectionMode::Single),
            today: CalendarDate::today(),
            locale: CalendarLocale::default(),
            first_weekday: None,
            min_date: None,
            max_date: None,
            date_enabled: None,
            show_outside_days: true,
            day_label: None,
            show_today_button: false,
            show_clear_button: false,
            on_change: None,
            accessible_label: Property::from(SharedString::from("Calendar")),
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
        }
    }

    /// Configures whether selecting dates produces a single date or an ordered `[start, end]` range.
    pub fn selection_mode(mut self, mode: impl IntoSelectionMode) -> Self {
        self.selection_mode = mode.into_selection_mode().0;
        self
    }

    /// Sets the civil date highlighted as today (defaults to local [`CalendarDate::today()`]).
    pub fn today(mut self, today: impl Into<CalendarDate>) -> Self {
        self.today = today.into();
        self
    }

    /// Sets localization labels and default week start.
    pub fn locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Overrides the starting weekday column (`Weekday::Mon`, `Weekday::Sun`, etc.).
    pub fn first_weekday(mut self, weekday: Weekday) -> Self {
        self.first_weekday = Some(weekday);
        self
    }

    /// Sets the earliest selectable civil date (inclusive).
    pub fn min_date(mut self, date: impl Into<CalendarDate>) -> Self {
        self.min_date = Some(date.into());
        self
    }

    /// Sets the latest selectable civil date (inclusive).
    pub fn max_date(mut self, date: impl Into<CalendarDate>) -> Self {
        self.max_date = Some(date.into());
        self
    }

    /// Adds a custom predicate controlling which dates can be clicked or activated.
    pub fn date_enabled(mut self, predicate: impl Fn(CalendarDate) -> bool + 'static) -> Self {
        self.date_enabled = Some(Rc::new(predicate));
        self
    }

    /// Controls whether leading/trailing days from neighboring months are shown (`true` by default).
    pub fn show_outside_days(mut self, show: bool) -> Self {
        self.show_outside_days = show;
        self
    }

    /// Attaches an optional short annotation below each day cell (for example `"Holiday"`).
    pub fn day_label(
        mut self,
        provider: impl Fn(CalendarDate) -> Option<CalendarDayLabel> + 'static,
    ) -> Self {
        self.day_label = Some(Rc::new(provider));
        self
    }

    /// Shows a footer button that jumps back to `today` (and selects it in `Single` mode).
    pub fn show_today_button(mut self, show: bool) -> Self {
        self.show_today_button = show;
        self
    }

    /// Shows a footer button that clears the current selection.
    pub fn show_clear_button(mut self, show: bool) -> Self {
        self.show_clear_button = show;
        self
    }

    /// Registers a callback invoked whenever user interaction updates [`CalendarSelection`].
    pub fn on_change(
        mut self,
        callback: impl Fn(CalendarSelection, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Sets the accessibility label on the calendar grid container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Selects a named `"calendar"` recipe variant (`"default"`, `"plain"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Pushes a [`ThemeScope`] override onto this calendar.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Binds a dynamic [`StylePatch`] override signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates style overrides against the resolved theme and `"calendar"` recipe.
    pub fn validate(
        &self,
        ctx: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            ctx,
            styles,
            "calendar",
            CALENDAR_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Calendar {
    type Part = CalendarPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

fn nav_icon_button(
    icon: BuiltinIcon,
    label: SharedString,
    icons: WidgetIcons,
    visual: Signal<CalendarChromeVisual>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> solor::AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let bg_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(pressed)? {
                    v.nav_pressed_bg.clone()
                } else if *r.read(hovered)? {
                    v.nav_hover_bg.clone()
                } else {
                    v.nav_bg.clone()
                })
            })
            .expect("nav button bg");
        let fg_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hovered)? || *r.read(pressed)? {
                    v.nav_hover_fg
                } else {
                    v.nav_fg
                })
            })
            .expect("nav button fg");
        let outline_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                let vis = *r.read(focus_visible)?;
                Ok(if vis {
                    v.focus_outline
                } else {
                    (
                        BorderStyle::None,
                        px(0.0).into(),
                        px(0.0).into(),
                        Rgba::new(0, 0, 0, 0),
                    )
                })
            })
            .expect("nav outline");

        let glyph = icons.resolve(icon).render(
            &IconContext {
                size: Property::from(px(14.0)),
                color: fg_sig,
            },
            cx,
        );

        div()
            .w(Property::from_signal(visual, |v| {
                solor::Length::from(v.nav_size)
            }))
            .h(Property::from_signal(visual, |v| {
                solor::Length::from(v.nav_size)
            }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.nav_radius)
            }))
            .bg(Property::from_signal(bg_sig, |f| {
                Background::Fixed(f.clone())
            }))
            .outline_style(Property::from_signal(outline_sig, |o| o.0))
            .outline_width(Property::from_signal(outline_sig, |o| o.1))
            .outline_offset(Property::from_signal(outline_sig, |o| o.2))
            .outline_color(Property::from_signal(outline_sig, |o| o.3))
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(label)
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |ev, cx| {
                if ev.is_primary_action() {
                    cx.set(pressed, true)?;
                }
                Ok(())
            })
            .on_pointer_up(move |_, cx| cx.set(pressed, false))
            .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
            .on_click(move |cx| on_press(cx))
            .child(glyph)
            .into_element()
    })
    .into_element()
}

fn header_pill_button(
    label: Signal<SharedString>,
    aria_label: SharedString,
    trailing_chevron: Option<(WidgetIcons, Signal<CalendarChromeVisual>)>,
    visual: Signal<CalendarChromeVisual>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> solor::AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let bg_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hovered)? {
                    v.nav_hover_bg.clone()
                } else {
                    Fill::from(Rgba::new(0, 0, 0, 0))
                })
            })
            .expect("header pill bg");
        let outline_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                let vis = *r.read(focus_visible)?;
                Ok(if vis {
                    v.focus_outline
                } else {
                    (
                        BorderStyle::None,
                        px(0.0).into(),
                        px(0.0).into(),
                        Rgba::new(0, 0, 0, 0),
                    )
                })
            })
            .expect("header pill outline");

        let mut row = div()
            .h(px(28.0))
            .px(px(8.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.nav_radius)
            }))
            .bg(Property::from_signal(bg_sig, |f| {
                Background::Fixed(f.clone())
            }))
            .outline_style(Property::from_signal(outline_sig, |o| o.0))
            .outline_width(Property::from_signal(outline_sig, |o| o.1))
            .outline_offset(Property::from_signal(outline_sig, |o| o.2))
            .outline_color(Property::from_signal(outline_sig, |o| o.3))
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(aria_label)
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_click(move |cx| on_press(cx))
            .child(
                text(label)
                    .text_size(px(14.0))
                    .font_weight(600_u16)
                    .text_color(Property::from_signal(visual, |v| v.header_fg)),
            );

        if let Some((icons, v_sig)) = trailing_chevron {
            let fg_sig = cx
                .derived(move |r| Ok(r.read(v_sig)?.nav_fg))
                .expect("chevron fg");
            row = row.child(icons.resolve(BuiltinIcon::ChevronDown).render(
                &IconContext {
                    size: Property::from(px(12.0)),
                    color: fg_sig,
                },
                cx,
            ));
        }

        row.into_element()
    })
    .into_element()
}

fn footer_action_button(
    label: SharedString,
    visual: Signal<CalendarChromeVisual>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> solor::AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let bg_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hovered)? {
                    v.nav_hover_bg.clone()
                } else {
                    Fill::from(Rgba::new(0, 0, 0, 0))
                })
            })
            .expect("footer action bg");
        let outline_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                let vis = *r.read(focus_visible)?;
                Ok(if vis {
                    v.focus_outline
                } else {
                    (
                        BorderStyle::None,
                        px(0.0).into(),
                        px(0.0).into(),
                        Rgba::new(0, 0, 0, 0),
                    )
                })
            })
            .expect("footer outline");

        div()
            .h(px(28.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.nav_radius)
            }))
            .bg(Property::from_signal(bg_sig, |f| {
                Background::Fixed(f.clone())
            }))
            .outline_style(Property::from_signal(outline_sig, |o| o.0))
            .outline_width(Property::from_signal(outline_sig, |o| o.1))
            .outline_offset(Property::from_signal(outline_sig, |o| o.2))
            .outline_color(Property::from_signal(outline_sig, |o| o.3))
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(label.clone())
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_click(move |cx| on_press(cx))
            .child(
                text(label)
                    .text_size(px(12.0))
                    .font_weight(500_u16)
                    .text_color(Property::from_signal(visual, |v| v.cell_today_ring)),
            )
            .into_element()
    })
    .into_element()
}

impl Render for Calendar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let cfg = CalendarConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
        };
        let visual = cx
            .derived(move |r| cfg.compute_visual(r))
            .expect("calendar visual");

        let state = self.state;
        let locale = self.locale;
        let first_weekday = self.first_weekday.unwrap_or(locale.first_weekday);
        let selection_mode_src = self.selection_mode;
        let selection_mode_sig = cx
            .derived(move |r| {
                Ok(match selection_mode_src {
                    SelectionModeSource::Fixed(m) => m,
                    SelectionModeSource::Signal(s) => *r.read(s)?,
                })
            })
            .expect("calendar selection mode");

        let constraints = CalendarConstraints {
            today: self.today,
            min_date: self.min_date,
            max_date: self.max_date,
            date_enabled: self.date_enabled,
        };
        let day_label_provider = self.day_label;
        let show_outside_days = self.show_outside_days;
        let on_change = self.on_change;
        let hovered_date: Signal<Option<CalendarDate>> = cx.signal(None);
        let grid_focus = FocusHandle::new();
        let grid_focus_visible = cx.signal(false);

        let month_sig = state.displayed_month_signal();
        let focus_date_sig = state.focused_date_signal();
        let panel_sig = state.panel_view_signal();

        let month_label = cx
            .derived({
                let names = locale.month_names.clone();
                move |r| {
                    let ym = *r.read(month_sig)?;
                    Ok(names[ym.month as usize - 1].clone())
                }
            })
            .expect("month label");
        let year_label = cx
            .derived(move |r| Ok(SharedString::from(r.read(month_sig)?.year.to_string())))
            .expect("year label");
        let year_range_label = cx
            .derived(move |r| {
                let start = year_page_start(r.read(month_sig)?.year);
                Ok(SharedString::from(format!("{start} – {}", start + 15)))
            })
            .expect("year range label");

        let header_mode_keys = cx
            .derived(move |r| {
                let k = match *r.read(panel_sig)? {
                    CalendarPanelView::Days => "hdr-days",
                    CalendarPanelView::Months => "hdr-months",
                    CalendarPanelView::Years => "hdr-years",
                };
                Ok(vec![SharedString::from(k)])
            })
            .expect("header keys");

        let header_center = div().flex().flex_row().items_center().keyed_children(
            ListItems::from(header_mode_keys),
            {
                let state = state.clone();
                let icons = icons.clone();
                move |key: SharedString| match key.as_str() {
                    "hdr-days" => {
                        let st_m = state.clone();
                        let st_y = state.clone();
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(Property::from_signal(visual, |v| {
                                AbsoluteLength::from(v.header_gap)
                            }))
                            .child(header_pill_button(
                                month_label,
                                SharedString::from("Choose month"),
                                Some((icons.clone(), visual)),
                                visual,
                                move |cx| st_m.set_panel_view(cx, CalendarPanelView::Months),
                            ))
                            .child(header_pill_button(
                                year_label,
                                SharedString::from("Choose year"),
                                Some((icons.clone(), visual)),
                                visual,
                                move |cx| st_y.set_panel_view(cx, CalendarPanelView::Years),
                            ))
                            .into_element()
                    }
                    "hdr-months" => {
                        let st_y = state.clone();
                        header_pill_button(
                            year_label,
                            SharedString::from("Choose year"),
                            Some((icons.clone(), visual)),
                            visual,
                            move |cx| st_y.set_panel_view(cx, CalendarPanelView::Years),
                        )
                    }
                    _ => div()
                        .h(px(28.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .child(
                            text(year_range_label)
                                .text_size(px(14.0))
                                .font_weight(600_u16)
                                .text_color(Property::from_signal(visual, |v| v.header_fg)),
                        )
                        .into_element(),
                }
            },
        );

        let close_subview_keys = cx
            .derived(move |r| {
                if *r.read(panel_sig)? == CalendarPanelView::Days {
                    Ok(Vec::new())
                } else {
                    Ok(vec![SharedString::from("close-subview")])
                }
            })
            .expect("close subview keys");

        let right_controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .child(nav_icon_button(
                BuiltinIcon::ChevronRight,
                locale.next_label.clone(),
                icons.clone(),
                visual,
                {
                    let state = state.clone();
                    move |cx| state.next_page(cx)
                },
            ))
            .keyed_children(ListItems::from(close_subview_keys), {
                let state = state.clone();
                let icons = icons.clone();
                move |_: SharedString| {
                    let state = state.clone();
                    nav_icon_button(
                        BuiltinIcon::Clear,
                        SharedString::from("Back to days"),
                        icons.clone(),
                        visual,
                        move |cx| state.set_panel_view(cx, CalendarPanelView::Days),
                    )
                }
            });

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(nav_icon_button(
                BuiltinIcon::ChevronLeft,
                locale.prev_label.clone(),
                icons.clone(),
                visual,
                {
                    let state = state.clone();
                    move |cx| state.prev_page(cx)
                },
            ))
            .child(header_center)
            .child(right_controls);

        let panel_keys = cx
            .derived(move |r| {
                let key = match *r.read(panel_sig)? {
                    CalendarPanelView::Days => "days",
                    CalendarPanelView::Months => "months",
                    CalendarPanelView::Years => "years",
                };
                Ok(vec![SharedString::from(key)])
            })
            .expect("calendar panel key");

        let body_grid = div()
            .w_full()
            .role(Role::Group)
            .label(self.accessible_label)
            .tab_stop(true)
            .track_focus(grid_focus)
            .on_focus_visible(move |vis, cx| cx.set(grid_focus_visible, vis))
            .on_key_down({
                let state = state.clone();
                let constraints = constraints.clone();
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state != KeyState::Down {
                        return Ok(());
                    }
                    let view = *cx.read(panel_sig)?;
                    if event.key == Key::Named(NamedKey::Escape) {
                        if view != CalendarPanelView::Days {
                            state.set_panel_view(cx, CalendarPanelView::Days)?;
                            cx.prevent_default();
                        }
                        return Ok(());
                    }
                    if view != CalendarPanelView::Days {
                        return Ok(());
                    }
                    let mut handled = true;
                    match &event.key {
                        Key::Named(NamedKey::ArrowLeft) => {
                            state.move_focus(cx, -1)?;
                        }
                        Key::Named(NamedKey::ArrowRight) => {
                            state.move_focus(cx, 1)?;
                        }
                        Key::Named(NamedKey::ArrowUp) => {
                            state.move_focus(cx, -7)?;
                        }
                        Key::Named(NamedKey::ArrowDown) => {
                            state.move_focus(cx, 7)?;
                        }
                        Key::Named(NamedKey::PageUp) => {
                            let next = cx.read(focus_date_sig)?.add_months(-1);
                            state.set_focused_date(cx, next)?;
                        }
                        Key::Named(NamedKey::PageDown) => {
                            let next = cx.read(focus_date_sig)?.add_months(1);
                            state.set_focused_date(cx, next)?;
                        }
                        Key::Named(NamedKey::Home) => {
                            let cur = *cx.read(focus_date_sig)?;
                            let lead = (cur.weekday().num_days_from_monday() as i64
                                - first_weekday.num_days_from_monday() as i64)
                                .rem_euclid(7);
                            state.move_focus(cx, -lead)?;
                        }
                        Key::Named(NamedKey::End) => {
                            let cur = *cx.read(focus_date_sig)?;
                            let lead = (cur.weekday().num_days_from_monday() as i64
                                - first_weekday.num_days_from_monday() as i64)
                                .rem_euclid(7);
                            state.move_focus(cx, 6 - lead)?;
                        }
                        Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                            let cur = *cx.read(focus_date_sig)?;
                            if constraints.is_enabled(cur) {
                                let mode = *cx.read(selection_mode_sig)?;
                                let next = state.select_date(cx, cur, mode)?;
                                if let Some(cb) = &on_change {
                                    cb(next, cx)?;
                                }
                            }
                        }
                        _ => {
                            handled = false;
                        }
                    }
                    if handled {
                        cx.prevent_default();
                    }
                    Ok(())
                }
            })
            .keyed_children(ListItems::from(panel_keys), {
                let state = state.clone();
                let locale = locale.clone();
                let constraints = constraints.clone();
                let day_label_provider = day_label_provider.clone();
                let on_change = on_change.clone();
                move |key: SharedString| match key.as_str() {
                    "months" => {
                        build_months_grid(state.clone(), locale.month_short_names.clone(), visual)
                    }
                    "years" => build_years_grid(state.clone(), visual),
                    _ => build_days_grid(
                        state.clone(),
                        locale.clone(),
                        first_weekday,
                        constraints.clone(),
                        day_label_provider.clone(),
                        show_outside_days,
                        hovered_date,
                        grid_focus_visible,
                        selection_mode_sig,
                        visual,
                        on_change.clone(),
                    ),
                }
            });

        let mut root = div()
            .w(Property::from_signal(visual, |v| {
                solor::Length::from(v.root_width)
            }))
            .flex()
            .flex_col()
            .p(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.root_padding)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.root_gap)
            }))
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.root_radius)
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.root_border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.root_border_style))
            .border_fill(Property::from_signal(visual, |v| {
                v.root_border_fill.clone()
            }))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.root_bg.clone())
            }))
            .shadow(Property::from_signal(visual, |v| v.root_shadows.clone()))
            .focusable()
            .tab_stop(false)
            .on_focus_within({
                let state = state.clone();
                let on_change = on_change.clone();
                move |inside, cx| {
                    if !inside {
                        cx.set(hovered_date, None)?;
                        if state.cancel_incomplete_selection(cx)?
                            && let Some(cb) = &on_change
                        {
                            cb(CalendarSelection::None, cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .child(header)
            .child(body_grid);

        if self.show_today_button || self.show_clear_button {
            let mut footer = div()
                .w_full()
                .pt(px(8.0))
                .border_t(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(visual, |v| v.footer_border))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.footer_gap)
                }));

            if self.show_today_button {
                let state = state.clone();
                let on_change = on_change.clone();
                let constraints = constraints.clone();
                let today_date = self.today;
                footer = footer.child(footer_action_button(
                    locale.today_label.clone(),
                    visual,
                    move |cx| {
                        state.go_to_today(cx, today_date)?;
                        if *cx.read(selection_mode_sig)? == CalendarSelectionMode::Single
                            && constraints.is_enabled(today_date)
                        {
                            let next =
                                state.select_date(cx, today_date, CalendarSelectionMode::Single)?;
                            if let Some(cb) = &on_change {
                                cb(next, cx)?;
                            }
                        }
                        Ok(())
                    },
                ));
            } else {
                footer = footer.child(div());
            }

            if self.show_clear_button {
                let state = state.clone();
                let on_change = on_change.clone();
                footer = footer.child(footer_action_button(
                    locale.clear_label.clone(),
                    visual,
                    move |cx| {
                        state.clear(cx)?;
                        if let Some(cb) = &on_change {
                            cb(CalendarSelection::None, cx)?;
                        }
                        Ok(())
                    },
                ));
            }

            root = root.child(footer);
        }

        root
    }
}

#[allow(clippy::too_many_arguments)]
fn build_days_grid(
    state: CalendarState,
    locale: CalendarLocale,
    first_weekday: Weekday,
    constraints: CalendarConstraints,
    day_label_provider: Option<DayLabelProvider>,
    show_outside_days: bool,
    hovered_date: Signal<Option<CalendarDate>>,
    grid_focus_visible: Signal<bool>,
    selection_mode_sig: Signal<CalendarSelectionMode>,
    visual: Signal<CalendarChromeVisual>,
    on_change: Option<CalendarChangeCallback>,
) -> solor::AnyElement {
    let month_sig = state.displayed_month_signal();
    let sel_sig = state.selection_signal();
    let focus_date_sig = state.focused_date_signal();

    let mut weekday_row = div().w_full().flex().flex_row().gap(px(2.0));
    for col in 0..7_u8 {
        let wd = Weekday::from_days_from_monday(first_weekday.num_days_from_monday() + col);
        let wd_name = locale.weekday_short_names[wd.num_days_from_monday() as usize].clone();
        weekday_row = weekday_row.child(
            div()
                .flex_1()
                .h(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    text(wd_name)
                        .text_size(px(11.0))
                        .font_weight(500_u16)
                        .text_color(Property::from_signal(visual, |v| v.weekday_fg)),
                ),
        );
    }

    let has_labels = day_label_provider.is_some();

    let mut grid = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_hover(move |entered, cx| {
            if !entered {
                cx.set(hovered_date, None)?;
            }
            Ok(())
        })
        .child(weekday_row);

    for week in 0..6_usize {
        let mut row = div().w_full().flex().flex_row().gap(px(2.0));
        for col in 0..7_usize {
            let slot = week * 7 + col;
            let state = state.clone();
            let constraints = constraints.clone();
            let day_label_provider = day_label_provider.clone();
            let on_change = on_change.clone();

            let cell_el = solor::component(move |cx| {
                let cell_hovered = cx.signal(false);
                let cell_data = cx
                    .derived({
                        let constraints = constraints.clone();
                        let day_label_provider = day_label_provider.clone();
                        move |r| {
                            let month = *r.read(month_sig)?;
                            let date = month.month_grid_start(first_weekday).add_days(slot as i64);
                            let is_outside = YearMonth::from_date(date) != month;
                            let visible = show_outside_days || !is_outside;
                            let disabled = !visible || !constraints.is_enabled(date);
                            let sel = *r.read(sel_sig)?;

                            let (selected, in_range) = match sel {
                                CalendarSelection::None => (false, false),
                                CalendarSelection::Single(d) => (d == date, false),
                                CalendarSelection::Range {
                                    start,
                                    end: Some(end),
                                } => {
                                    let ordered = DateRange::ordered(start, end);
                                    let endpoint = date == ordered.start || date == ordered.end;
                                    (endpoint, !endpoint && ordered.contains(date))
                                }
                                CalendarSelection::Range { start, end: None } => {
                                    if date == start {
                                        (true, false)
                                    } else if *r.read(selection_mode_sig)?
                                        == CalendarSelectionMode::Range
                                        && let Some(preview_end) = *r.read(hovered_date)?
                                    {
                                        let ordered = DateRange::ordered(start, preview_end);
                                        (false, date != start && ordered.contains(date))
                                    } else {
                                        (false, false)
                                    }
                                }
                            };

                            let is_today = date == constraints.today;
                            let is_focused =
                                *r.read(grid_focus_visible)? && *r.read(focus_date_sig)? == date;
                            let label = if visible {
                                day_label_provider.as_ref().and_then(|f| f(date))
                            } else {
                                None
                            };
                            Ok(DayCellRenderData {
                                date,
                                day_text: date::day_number_str(date.day()),
                                visible,
                                disabled,
                                selected,
                                in_range,
                                is_today,
                                is_outside,
                                is_focused,
                                label,
                                aria_label: SharedString::from(date.format_iso()),
                            })
                        }
                    })
                    .expect("day cell data");

                let bg_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let v = r.read(visual)?;
                        let hov = *r.read(cell_hovered)?;
                        Ok(if !d.visible {
                            Fill::from(Rgba::new(0, 0, 0, 0))
                        } else if d.selected {
                            v.cell_selected_bg.clone()
                        } else if d.in_range {
                            v.cell_range_bg.clone()
                        } else if hov && !d.disabled {
                            v.cell_hover_bg.clone()
                        } else {
                            v.cell_bg.clone()
                        })
                    })
                    .expect("day cell bg");

                let fg_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let v = r.read(visual)?;
                        Ok(if !d.visible {
                            Rgba::new(0, 0, 0, 0)
                        } else if d.selected {
                            v.cell_selected_fg
                        } else if d.disabled {
                            v.cell_disabled_fg
                        } else if d.in_range {
                            v.cell_range_fg
                        } else if d.is_outside {
                            v.weekday_fg
                        } else {
                            v.cell_fg
                        })
                    })
                    .expect("day cell fg");

                let opacity_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let v = r.read(visual)?;
                        Ok(if !d.visible {
                            0.0
                        } else if d.disabled {
                            v.cell_disabled_opacity
                        } else if d.is_outside {
                            0.62
                        } else {
                            1.0
                        })
                    })
                    .expect("day cell opacity");

                let border_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let v = r.read(visual)?;
                        Ok(if d.is_focused {
                            (
                                AbsoluteLength::from(px(2.0)),
                                BorderStyle::Solid,
                                v.focus_outline.3,
                            )
                        } else if d.visible && d.is_today && !d.selected {
                            (
                                AbsoluteLength::from(px(1.5)),
                                BorderStyle::Solid,
                                v.cell_today_ring,
                            )
                        } else {
                            (
                                AbsoluteLength::from(px(0.0)),
                                BorderStyle::None,
                                Rgba::new(0, 0, 0, 0),
                            )
                        })
                    })
                    .expect("day cell border");

                let cursor_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        Ok(if d.visible && !d.disabled {
                            Cursor::Pointer
                        } else {
                            Cursor::Default
                        })
                    })
                    .expect("day cell cursor");

                let day_text_sig = cx
                    .derived(move |r| Ok(r.read(cell_data)?.day_text.clone()))
                    .expect("day text");

                let mut cell = div()
                    .flex_1()
                    .h(Property::from_signal(visual, move |v| {
                        let h = if has_labels {
                            v.cell_height.max(px(44.0))
                        } else {
                            v.cell_height
                        };
                        solor::Length::from(h)
                    }))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(1.0))
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.cell_radius)
                    }))
                    .bg(Property::from_signal(bg_sig, |f| {
                        Background::Fixed(f.clone())
                    }))
                    .border(Property::from_signal(border_sig, |b| b.0))
                    .border_style(Property::from_signal(border_sig, |b| b.1))
                    .border_color(Property::from_signal(border_sig, |b| b.2))
                    .opacity(Property::from_signal(opacity_sig, |&o| o))
                    .cursor(Property::from_signal(cursor_sig, |&c| c))
                    .role(Role::Button)
                    .label(Property::from_signal(cell_data, |d| d.aria_label.clone()))
                    .on_hover(move |entered, cx| {
                        cx.set(cell_hovered, entered)?;
                        if entered {
                            let d = cx.read(cell_data)?;
                            if d.visible && !d.disabled && *cx.read(hovered_date)? != Some(d.date) {
                                cx.set(hovered_date, Some(d.date))?;
                            }
                        }
                        Ok(())
                    })
                    .on_click({
                        let state = state.clone();
                        let on_change = on_change.clone();
                        move |cx| {
                            let d = cx.read(cell_data)?;
                            if !d.visible || d.disabled {
                                return Ok(());
                            }
                            let mode = *cx.read(selection_mode_sig)?;
                            let next = state.select_date(cx, d.date, mode)?;
                            if next.is_complete() {
                                cx.set(hovered_date, None)?;
                            }
                            if let Some(cb) = &on_change {
                                cb(next, cx)?;
                            }
                            Ok(())
                        }
                    })
                    .child(
                        text(day_text_sig)
                            .text_size(px(13.0))
                            .font_weight(500_u16)
                            .text_color(Property::from_signal(fg_sig, |&c| c)),
                    );

                if has_labels {
                    let sub_text = cx
                        .derived(move |r| {
                            Ok(r.read(cell_data)?
                                .label
                                .as_ref()
                                .map(|l| l.text.clone())
                                .unwrap_or_default())
                        })
                        .expect("day sub text");
                    let sub_fg = cx
                        .derived(move |r| {
                            let d = r.read(cell_data)?;
                            let v = r.read(visual)?;
                            Ok(if !d.visible || d.label.is_none() {
                                Rgba::new(0, 0, 0, 0)
                            } else if d.selected {
                                v.cell_selected_fg
                            } else if d.disabled {
                                v.cell_disabled_fg
                            } else if let Some(lbl) = &d.label
                                && let Some(custom) = lbl.color
                            {
                                custom
                            } else {
                                v.label_fg
                            })
                        })
                        .expect("day sub color");
                    cell = cell.child(
                        text(sub_text)
                            .text_size(px(9.0))
                            .text_color(Property::from_signal(sub_fg, |&c| c)),
                    );
                }

                cell
            });
            row = row.child(cell_el);
        }
        grid = grid.child(row);
    }

    grid.into_element()
}

fn build_months_grid(
    state: CalendarState,
    month_short_names: [SharedString; 12],
    visual: Signal<CalendarChromeVisual>,
) -> solor::AnyElement {
    let month_sig = state.displayed_month_signal();
    let mut grid = div().w_full().flex().flex_col().gap(px(6.0));
    for row_idx in 0..4_usize {
        let mut row = div().w_full().flex().flex_row().gap(px(6.0));
        for col_idx in 0..3_usize {
            let month_num = (row_idx * 3 + col_idx + 1) as u8;
            let name = month_short_names[month_num as usize - 1].clone();
            let state = state.clone();
            let cell = solor::component(move |cx| {
                let hovered = cx.signal(false);
                let selected = cx
                    .derived(move |r| Ok(r.read(month_sig)?.month == month_num))
                    .expect("month cell selected");
                let bg_sig = cx
                    .derived(move |r| {
                        let v = r.read(visual)?;
                        Ok(if *r.read(selected)? {
                            v.cell_selected_bg.clone()
                        } else if *r.read(hovered)? {
                            v.cell_hover_bg.clone()
                        } else {
                            v.cell_bg.clone()
                        })
                    })
                    .expect("month cell bg");
                let fg_sig = cx
                    .derived(move |r| {
                        let v = r.read(visual)?;
                        Ok(if *r.read(selected)? {
                            v.cell_selected_fg
                        } else {
                            v.cell_fg
                        })
                    })
                    .expect("month cell fg");

                div()
                    .flex_1()
                    .h(px(42.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.cell_radius)
                    }))
                    .bg(Property::from_signal(bg_sig, |f| {
                        Background::Fixed(f.clone())
                    }))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(name.clone())
                    .on_hover(move |entered, cx| cx.set(hovered, entered))
                    .on_click(move |cx| {
                        let year = state.displayed_month(cx)?.year;
                        if let Some(target) = YearMonth::new(year, month_num) {
                            state.set_month(cx, target)?;
                        }
                        state.set_panel_view(cx, CalendarPanelView::Days)
                    })
                    .child(
                        text(name)
                            .text_size(px(13.0))
                            .font_weight(500_u16)
                            .text_color(Property::from_signal(fg_sig, |&c| c)),
                    )
            });
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    grid.into_element()
}

fn build_years_grid(
    state: CalendarState,
    visual: Signal<CalendarChromeVisual>,
) -> solor::AnyElement {
    let month_sig = state.displayed_month_signal();
    let mut grid = div().w_full().flex().flex_col().gap(px(6.0));
    for row_idx in 0..4_usize {
        let mut row = div().w_full().flex().flex_row().gap(px(6.0));
        for col_idx in 0..4_usize {
            let offset = (row_idx * 4 + col_idx) as i32;
            let state = state.clone();
            let cell = solor::component(move |cx| {
                let hovered = cx.signal(false);
                let year_sig = cx
                    .derived(move |r| Ok(year_page_start(r.read(month_sig)?.year) + offset))
                    .expect("year cell year");
                let year_text = cx
                    .derived(move |r| Ok(SharedString::from(r.read(year_sig)?.to_string())))
                    .expect("year cell text");
                let selected = cx
                    .derived(move |r| Ok(r.read(month_sig)?.year == *r.read(year_sig)?))
                    .expect("year cell selected");
                let bg_sig = cx
                    .derived(move |r| {
                        let v = r.read(visual)?;
                        Ok(if *r.read(selected)? {
                            v.cell_selected_bg.clone()
                        } else if *r.read(hovered)? {
                            v.cell_hover_bg.clone()
                        } else {
                            v.cell_bg.clone()
                        })
                    })
                    .expect("year cell bg");
                let fg_sig = cx
                    .derived(move |r| {
                        let v = r.read(visual)?;
                        Ok(if *r.read(selected)? {
                            v.cell_selected_fg
                        } else {
                            v.cell_fg
                        })
                    })
                    .expect("year cell fg");

                div()
                    .flex_1()
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.cell_radius)
                    }))
                    .bg(Property::from_signal(bg_sig, |f| {
                        Background::Fixed(f.clone())
                    }))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(Property::from_signal(year_text, Clone::clone))
                    .on_hover(move |entered, cx| cx.set(hovered, entered))
                    .on_click(move |cx| {
                        let month = state.displayed_month(cx)?.month;
                        let target_year = *cx.read(year_sig)?;
                        if let Some(target) = YearMonth::new(target_year, month) {
                            state.set_month(cx, target)?;
                        }
                        state.set_panel_view(cx, CalendarPanelView::Months)
                    })
                    .child(
                        text(year_text)
                            .text_size(px(13.0))
                            .font_weight(500_u16)
                            .text_color(Property::from_signal(fg_sig, |&c| c)),
                    )
            });
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    grid.into_element()
}
