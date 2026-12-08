//! High-density 12-month [`YearCalendar`] widget matching GPUI's year projection
//! with Solor's fine-grained reactive DOM and full single/range selection support.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Pixels, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};

use super::{
    CalendarConstraints, CalendarDate, CalendarLocale, CalendarSelection, CalendarSelectionMode,
    CalendarState, DatePredicate, DateRange, IntoSelectionMode, Weekday, YearMonth, date,
    state::SelectionModeSource,
};
use crate::{
    components::shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
        resolved_border_fill, resolved_color, resolved_opacity, resolved_px,
        validate_component_style,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

/// Callback returning an optional event indicator dot color for a given date in [`YearCalendar`].
pub type DayDotProvider = Rc<dyn Fn(CalendarDate) -> Option<Rgba>>;

/// Callback invoked when the user clicks a month card header inside [`YearCalendar`].
pub type MonthClickCallback = Rc<dyn Fn(YearMonth, &mut Context<'_>) -> Result<()>>;

/// Callback invoked when a date selection changes inside [`YearCalendar`].
pub type YearChangeCallback = Rc<dyn Fn(CalendarSelection, &mut Context<'_>) -> Result<()>>;

const YEAR_CALENDAR_PARTS: &[&str] = &[
    "root",
    "header",
    "nav_button",
    "month_card",
    "month_header",
    "weekday_header",
    "day_cell",
    "event_dot",
];

/// Sub-part selectors exposed by [`YearCalendar`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum YearCalendarPart {
    /// Outer container holding the year header and 12 month cards.
    Root,
    /// Top toolbar displaying previous/next year buttons, year title, and Today action.
    Header,
    /// Previous/next year and Today action buttons.
    NavButton,
    /// Individual month card container.
    MonthCard,
    /// Month title button at the top of each month card.
    MonthHeader,
    /// Single-letter weekday header row (`M T W T F S S`).
    WeekdayHeader,
    /// Individual day button cell inside each month's 6×7 grid.
    DayCell,
    /// Event indicator dots rendered on month cards and day cells.
    EventDot,
}

impl Part for YearCalendarPart {
    fn name(&self) -> &str {
        match self {
            Self::Root => "root",
            Self::Header => "header",
            Self::NavButton => "nav_button",
            Self::MonthCard => "month_card",
            Self::MonthHeader => "month_header",
            Self::WeekdayHeader => "weekday_header",
            Self::DayCell => "day_cell",
            Self::EventDot => "event_dot",
        }
    }
}

#[derive(Clone)]
struct YearCalendarConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

#[derive(Clone, PartialEq)]
struct YearCalendarVisual {
    root_bg: Fill,
    root_border_width: Pixels,
    root_border_style: BorderStyle,
    root_border_fill: Fill,
    root_radius: Pixels,
    root_padding: Pixels,
    root_gap: Pixels,
    header_fg: Rgba,
    header_gap: Pixels,
    nav_radius: Pixels,
    nav_bg: Fill,
    nav_hover_bg: Fill,
    nav_pressed_bg: Fill,
    nav_fg: Rgba,
    nav_hover_fg: Rgba,
    card_radius: Pixels,
    card_border_width: Pixels,
    card_border_color: Rgba,
    card_hover_border_color: Rgba,
    card_bg: Fill,
    card_hover_bg: Fill,
    card_padding: Pixels,
    month_header_fg: Rgba,
    month_header_hover_fg: Rgba,
    weekday_fg: Rgba,
    cell_radius: Pixels,
    cell_bg: Rgba,
    cell_hover_bg: Rgba,
    cell_selected_bg: Rgba,
    cell_range_bg: Rgba,
    cell_fg: Rgba,
    cell_selected_fg: Rgba,
    cell_range_fg: Rgba,
    cell_disabled_fg: Rgba,
    cell_disabled_opacity: f32,
    cell_today_ring: Rgba,
    dot_color: Rgba,
    focus_outline: (
        BorderStyle,
        solor::AbsoluteLength,
        solor::AbsoluteLength,
        Rgba,
    ),
}

impl YearCalendarVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            root_bg: Fill::from(rgb(0xffffff)),
            root_border_width: px(1.0),
            root_border_style: BorderStyle::Solid,
            root_border_fill: Fill::from(rgb(0xd9d9d9)),
            root_radius: px(12.0),
            root_padding: px(16.0),
            root_gap: px(12.0),
            header_fg: rgb(0x1f2937),
            header_gap: px(8.0),
            nav_radius: px(8.0),
            nav_bg: Fill::from(transparent),
            nav_hover_bg: Fill::from(rgb(0xf3f4f6)),
            nav_pressed_bg: Fill::from(rgb(0xe5e7eb)),
            nav_fg: rgb(0x6b7280),
            nav_hover_fg: rgb(0x1f2937),
            card_radius: px(12.0),
            card_border_width: px(1.0),
            card_border_color: rgb(0xe5e7eb),
            card_hover_border_color: rgb(0xcbd5e1),
            card_bg: Fill::from(rgb(0xffffff)),
            card_hover_bg: Fill::from(rgb(0xf8fafc)),
            card_padding: px(12.0),
            month_header_fg: rgb(0x1f2937),
            month_header_hover_fg: rgb(0x2563eb),
            weekday_fg: rgb(0x6b7280),
            cell_radius: px(6.0),
            cell_bg: transparent,
            cell_hover_bg: rgb(0xf3f4f6),
            cell_selected_bg: rgb(0x2563eb),
            cell_range_bg: solor::rgba(0x2563eb24),
            cell_fg: rgb(0x1f2937),
            cell_selected_fg: rgb(0xffffff),
            cell_range_fg: rgb(0x1f2937),
            cell_disabled_fg: rgb(0x9ca3af),
            cell_disabled_opacity: 0.45,
            cell_today_ring: rgb(0x2563eb),
            dot_color: rgb(0x2563eb),
            focus_outline: (
                BorderStyle::None,
                px(0.0).into(),
                px(0.0).into(),
                transparent,
            ),
        }
    }
}

impl YearCalendarConfig {
    fn compute_visual(&self, r: &ReadContext<'_>) -> Result<YearCalendarVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let styles = &state.styles;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<YearCalendarVisual, StyleError> {
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let recipe = styles.recipe("year_calendar")?;
            let empty_patch = StylePatch::default();
            validate_component_style(
                &context,
                styles,
                "year_calendar",
                YEAR_CALENDAR_PARTS,
                &self.instance_scopes,
                &empty_patch,
                self.variant.as_deref(),
            )?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                YEAR_CALENDAR_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, YEAR_CALENDAR_PARTS)?;
            }

            let resolve = |part: Option<&str>,
                           hovered: bool,
                           pressed: bool,
                           selected: bool,
                           indeterminate: bool,
                           disabled: bool| {
                let states = build_state_selector(
                    disabled,
                    hovered,
                    pressed,
                    false,
                    selected,
                    indeterminate,
                );
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    material_mode,
                    None,
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let transparent = Rgba::new(0, 0, 0, 0);
            let root = resolve(Some("root"), false, false, false, false, false)?;
            let header = resolve(Some("header"), false, false, false, false, false)?;
            let nav_rest = resolve(Some("nav_button"), false, false, false, false, false)?;
            let nav_hov = resolve(Some("nav_button"), true, false, false, false, false)?;
            let nav_prs = resolve(Some("nav_button"), false, true, false, false, false)?;
            let card_rest = resolve(Some("month_card"), false, false, false, false, false)?;
            let card_hov = resolve(Some("month_card"), true, false, false, false, false)?;
            let mhdr_rest = resolve(Some("month_header"), false, false, false, false, false)?;
            let mhdr_hov = resolve(Some("month_header"), true, false, false, false, false)?;
            let weekday = resolve(Some("weekday_header"), false, false, false, false, false)?;
            let cell_rest = resolve(Some("day_cell"), false, false, false, false, false)?;
            let cell_hov = resolve(Some("day_cell"), true, false, false, false, false)?;
            let cell_sel = resolve(Some("day_cell"), false, false, true, false, false)?;
            let cell_rng = resolve(Some("day_cell"), false, false, false, true, false)?;
            let cell_dis = resolve(Some("day_cell"), false, false, false, false, true)?;
            let dot = resolve(Some("event_dot"), false, false, false, false, false)?;
            let focus_outline = focus_ring(true, false, &nav_rest.focus_ring_color);

            Ok(YearCalendarVisual {
                root_bg: resolved_background(&root, rgb(0xffffff)),
                root_border_width: resolved_px(&root.border_width, 1.0),
                root_border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                root_border_fill: resolved_border_fill(&root, rgb(0xd9d9d9)),
                root_radius: resolved_px(&root.radius, 12.0),
                root_padding: resolved_px(&root.padding_left, 16.0),
                root_gap: resolved_px(&root.gap, 12.0),
                header_fg: resolved_color(&header.foreground, rgb(0x1f2937)),
                header_gap: resolved_px(&header.gap, 8.0),
                nav_radius: resolved_px(&nav_rest.radius, 8.0),
                nav_bg: resolved_background(&nav_rest, transparent),
                nav_hover_bg: resolved_background(&nav_hov, rgb(0xf3f4f6)),
                nav_pressed_bg: resolved_background(&nav_prs, rgb(0xe5e7eb)),
                nav_fg: resolved_color(&nav_rest.foreground, rgb(0x6b7280)),
                nav_hover_fg: resolved_color(&nav_hov.foreground, rgb(0x1f2937)),
                card_radius: resolved_px(&card_rest.radius, 12.0),
                card_border_width: resolved_px(&card_rest.border_width, 1.0),
                card_border_color: resolved_color(&card_rest.border_color, rgb(0xe5e7eb)),
                card_hover_border_color: resolved_color(&card_hov.border_color, rgb(0xcbd5e1)),
                card_bg: resolved_background(&card_rest, rgb(0xffffff)),
                card_hover_bg: resolved_background(&card_hov, rgb(0xf8fafc)),
                card_padding: resolved_px(&card_rest.padding_left, 12.0),
                month_header_fg: resolved_color(&mhdr_rest.foreground, rgb(0x1f2937)),
                month_header_hover_fg: resolved_color(&mhdr_hov.foreground, rgb(0x2563eb)),
                weekday_fg: resolved_color(&weekday.foreground, rgb(0x6b7280)),
                cell_radius: resolved_px(&cell_rest.radius, 6.0),
                cell_bg: resolved_color(&cell_rest.background, transparent),
                cell_hover_bg: resolved_color(&cell_hov.background, rgb(0xf3f4f6)),
                cell_selected_bg: resolved_color(&cell_sel.background, rgb(0x2563eb)),
                cell_range_bg: resolved_color(&cell_rng.background, solor::rgba(0x2563eb24)),
                cell_fg: resolved_color(&cell_rest.foreground, rgb(0x1f2937)),
                cell_selected_fg: resolved_color(&cell_sel.foreground, rgb(0xffffff)),
                cell_range_fg: resolved_color(&cell_rng.foreground, rgb(0x1f2937)),
                cell_disabled_fg: resolved_color(&cell_dis.foreground, rgb(0x9ca3af)),
                cell_disabled_opacity: resolved_opacity(&cell_dis.opacity, 0.45),
                cell_today_ring: resolved_color(&cell_rest.border_color, rgb(0x2563eb)),
                dot_color: resolved_color(&dot.background, rgb(0x2563eb)),
                focus_outline,
            })
        };

        Ok(build().unwrap_or_else(|_| YearCalendarVisual::error_fallback()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MiniDayCellState {
    date: CalendarDate,
    in_month: bool,
    disabled: bool,
    selected: bool,
    in_range: bool,
    is_today: bool,
    dot: Option<Rgba>,
}

#[derive(Clone, Copy, PartialEq)]
struct MiniDayCellPaint {
    bg: Rgba,
    fg: Rgba,
    border_width: Pixels,
    border_color: Rgba,
    opacity: f32,
    cursor: Cursor,
    dot_bg: Rgba,
}

/// Twelve-month overview calendar component displaying all months of the active year.
///
/// Matches GPUI's `YearCalendar` layout (4×3 or 3×4 cards with optional summary event dots,
/// 1-letter weekday headers, compact 6×7 day grids, Today/year navigation, and click-month drill-down)
/// while retaining Solor's fine-grained per-cell signal updates and full single/range selection.
#[derive(Clone)]
pub struct YearCalendar {
    state: CalendarState,
    columns: usize,
    show_header: bool,
    show_today_button: bool,
    selection_mode: SelectionModeSource,
    today: CalendarDate,
    locale: CalendarLocale,
    first_weekday: Option<Weekday>,
    min_date: Option<CalendarDate>,
    max_date: Option<CalendarDate>,
    date_enabled: Option<DatePredicate>,
    day_dot: Option<DayDotProvider>,
    on_change: Option<YearChangeCallback>,
    on_month_click: Option<MonthClickCallback>,
    accessible_label: Property<SharedString>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl YearCalendar {
    /// Creates a 12-month [`YearCalendar`] driven by retained [`CalendarState`].
    pub fn new(state: CalendarState) -> Self {
        Self {
            state,
            columns: 3,
            show_header: true,
            show_today_button: true,
            selection_mode: SelectionModeSource::Fixed(CalendarSelectionMode::Single),
            today: CalendarDate::today(),
            locale: CalendarLocale::default(),
            first_weekday: None,
            min_date: None,
            max_date: None,
            date_enabled: None,
            day_dot: None,
            on_change: None,
            on_month_click: None,
            accessible_label: Property::from(SharedString::from("Year calendar")),
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Sets the number of month columns per row (clamped to `1..=4`, default `3`).
    pub fn columns(mut self, columns: usize) -> Self {
        self.columns = columns.clamp(1, 4);
        self
    }

    /// Controls visibility of the top year-navigation bar (default `true`).
    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    /// Shows a `"Today"` jump button in the year header (default `true`).
    pub fn show_today_button(mut self, show: bool) -> Self {
        self.show_today_button = show;
        self
    }

    /// Configures static or reactive [`CalendarSelectionMode`] (`Single` or `Range`).
    pub fn selection_mode(mut self, mode: impl IntoSelectionMode) -> Self {
        self.selection_mode = mode.into_selection_mode().0;
        self
    }

    /// Overrides the date highlighted as "today" (defaults to local [`CalendarDate::today()`]).
    pub fn today(mut self, today: impl Into<CalendarDate>) -> Self {
        self.today = today.into();
        self
    }

    /// Customizes localized month names, weekday headers, and action labels.
    pub fn locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Overrides the starting weekday for each mini-month grid.
    pub fn first_weekday(mut self, first_weekday: Weekday) -> Self {
        self.first_weekday = Some(first_weekday);
        self
    }

    /// Disables all dates strictly before `min_date`.
    pub fn min_date(mut self, min_date: impl Into<CalendarDate>) -> Self {
        self.min_date = Some(min_date.into());
        self
    }

    /// Disables all dates strictly after `max_date`.
    pub fn max_date(mut self, max_date: impl Into<CalendarDate>) -> Self {
        self.max_date = Some(max_date.into());
        self
    }

    /// Provides a custom enablement predicate applied on top of `min_date`/`max_date`.
    pub fn date_enabled(mut self, predicate: impl Fn(CalendarDate) -> bool + 'static) -> Self {
        self.date_enabled = Some(Rc::new(predicate));
        self
    }

    /// Attaches an optional colored indicator dot to matching dates and up to 3 summary dots per month card.
    pub fn day_dot(mut self, provider: impl Fn(CalendarDate) -> Option<Rgba> + 'static) -> Self {
        self.day_dot = Some(Rc::new(provider));
        self
    }

    /// Registers a callback fired whenever user interaction updates the selection.
    pub fn on_change(
        mut self,
        callback: impl Fn(CalendarSelection, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback fired when the user clicks any month title button.
    pub fn on_month_click(
        mut self,
        callback: impl Fn(YearMonth, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_month_click = Some(Rc::new(callback));
        self
    }

    /// Sets the accessible label on the year calendar region.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Selects a named `"year_calendar"` recipe variant (`"default"`, `"plain"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Pushes a [`ThemeScope`] override onto this year calendar.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Pins surface material mode.
    pub fn material(mut self, material: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(material);
        self
    }

    /// Binds a dynamic [`StylePatch`] override signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates style overrides against the resolved theme and `"year_calendar"` recipe.
    pub fn validate(
        &self,
        ctx: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            ctx,
            styles,
            "year_calendar",
            YEAR_CALENDAR_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for YearCalendar {
    type Part = YearCalendarPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for YearCalendar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = YearCalendarConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };
        let visual = cx
            .derived(move |r| cfg.compute_visual(r))
            .expect("year_calendar visual");

        let icons = resolve_icons(cx, &WidgetIcons::default());
        let first_weekday = self.first_weekday.unwrap_or(self.locale.first_weekday);
        let selection_mode_sig = match self.selection_mode {
            SelectionModeSource::Fixed(fixed) => cx.signal(fixed),
            SelectionModeSource::Signal(sig) => sig,
        };
        let constraints = CalendarConstraints {
            today: self.today,
            min_date: self.min_date,
            max_date: self.max_date,
            date_enabled: self.date_enabled.clone(),
        };

        let hovered_date: Signal<Option<CalendarDate>> = cx.signal(None);
        let month_sig = self.state.displayed_month_signal();
        let year_sig = cx
            .derived(move |r| Ok(r.read(month_sig)?.year))
            .expect("year_calendar year");
        let year_label = cx
            .derived(move |r| Ok(SharedString::from(r.read(year_sig)?.to_string())))
            .expect("year_calendar label");

        let weekday_letters: [SharedString; 7] = std::array::from_fn(|col| {
            let wd = Weekday::from_days_from_monday(
                (first_weekday.num_days_from_monday() as usize + col) as u8,
            );
            let full = &self.locale.weekday_short_names[wd.num_days_from_monday() as usize];
            let first_ch = full.as_str().chars().next().unwrap_or(' ');
            let mut buf = [0_u8; 4];
            SharedString::from(first_ch.encode_utf8(&mut buf) as &str)
        });

        let mut root = div()
            .w_full()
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
            .role(Role::Group)
            .label(self.accessible_label.clone())
            .focusable()
            .tab_stop(false)
            .on_focus_within({
                let state = self.state.clone();
                let on_change = self.on_change.clone();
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
            });

        if self.show_header {
            let mut right_actions = div().flex().flex_row().items_center().gap(px(4.0));
            if self.show_today_button {
                let state = self.state.clone();
                let today_date = self.today;
                right_actions = right_actions.child(year_today_button(
                    self.locale.today_label.clone(),
                    visual,
                    move |cx| state.go_to_today(cx, today_date),
                ));
            }
            right_actions = right_actions.child(year_nav_button(
                BuiltinIcon::ChevronRight,
                SharedString::from("Next year"),
                icons.clone(),
                visual,
                {
                    let state = self.state.clone();
                    move |cx| {
                        let cur = state.displayed_month(cx)?;
                        state.set_month(cx, cur.add_months(12))
                    }
                },
            ));

            let header = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.header_gap)
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(year_nav_button(
                            BuiltinIcon::ChevronLeft,
                            SharedString::from("Previous year"),
                            icons.clone(),
                            visual,
                            {
                                let state = self.state.clone();
                                move |cx| {
                                    let cur = state.displayed_month(cx)?;
                                    state.set_month(cx, cur.add_months(-12))
                                }
                            },
                        ))
                        .child(
                            text(year_label)
                                .whitespace_nowrap()
                                .text_size(px(18.0))
                                .font_weight(700_u16)
                                .text_color(Property::from_signal(visual, |v| v.header_fg)),
                        ),
                )
                .child(right_actions);
            root = root.child(header);
        }

        let cols = self.columns.clamp(1, 4);
        let row_count = 12_usize.div_ceil(cols);
        let mut cards_grid =
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .on_hover(move |entered, cx| {
                    if !entered {
                        cx.set(hovered_date, None)?;
                    }
                    Ok(())
                });

        for row_idx in 0..row_count {
            let mut row = div().w_full().flex().flex_row().gap(px(12.0));
            for col_idx in 0..cols {
                let month_idx = row_idx * cols + col_idx;
                if month_idx < 12 {
                    let month_num = (month_idx + 1) as u8;
                    let card = build_month_card(
                        month_num,
                        self.locale.month_names[month_idx].clone(),
                        &weekday_letters,
                        self.state.clone(),
                        year_sig,
                        first_weekday,
                        selection_mode_sig,
                        hovered_date,
                        constraints.clone(),
                        self.day_dot.clone(),
                        self.on_change.clone(),
                        self.on_month_click.clone(),
                        visual,
                    );
                    row = row.child(card);
                } else {
                    row = row.child(div().flex_1().min_w(px(0.0)));
                }
            }
            cards_grid = cards_grid.child(row);
        }

        root.child(cards_grid)
    }
}

fn year_nav_button(
    icon: BuiltinIcon,
    label: SharedString,
    icons: WidgetIcons,
    visual: Signal<YearCalendarVisual>,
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
            .expect("year nav bg");
        let fg_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hovered)? || *r.read(pressed)? {
                    v.nav_hover_fg
                } else {
                    v.nav_fg
                })
            })
            .expect("year nav fg");
        let outline_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(focus_visible)? {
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
            .expect("year nav outline");

        let icon_el = icons.resolve(icon).render(
            &IconContext {
                size: Property::from(px(14.0)),
                color: fg_sig,
            },
            cx,
        );

        div()
            .w(px(28.0))
            .h(px(28.0))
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
            .on_hover(move |entered, cx| {
                cx.set(hovered, entered)?;
                if !entered {
                    cx.set(pressed, false)?;
                }
                Ok(())
            })
            .on_pointer_down(move |_, cx| cx.set(pressed, true))
            .on_pointer_up(move |_, cx| cx.set(pressed, false))
            .on_click(move |cx| on_press(cx))
            .child(icon_el)
            .into_element()
    })
    .into_element()
}

fn year_today_button(
    label: SharedString,
    visual: Signal<YearCalendarVisual>,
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
                    v.nav_bg.clone()
                })
            })
            .expect("year today bg");
        let outline_sig = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(focus_visible)? {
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
            .expect("year today outline");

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
                    .whitespace_nowrap()
                    .text_size(px(12.0))
                    .font_weight(500_u16)
                    .text_color(Property::from_signal(visual, |v| v.cell_today_ring)),
            )
            .into_element()
    })
    .into_element()
}

#[allow(clippy::too_many_arguments)]
fn build_month_card(
    month_num: u8,
    month_name: SharedString,
    weekday_letters: &[SharedString; 7],
    state: CalendarState,
    year_sig: Signal<i32>,
    first_weekday: Weekday,
    selection_mode_sig: Signal<CalendarSelectionMode>,
    hovered_date: Signal<Option<CalendarDate>>,
    constraints: CalendarConstraints,
    day_dot: Option<DayDotProvider>,
    on_change: Option<YearChangeCallback>,
    on_month_click: Option<MonthClickCallback>,
    visual: Signal<YearCalendarVisual>,
) -> solor::AnyElement {
    let weekday_letters = weekday_letters.clone();
    solor::component(move |cx| {
        let card_hovered = cx.signal(false);
        let hdr_hovered = cx.signal(false);
        let hdr_focus = FocusHandle::new();
        let hdr_focus_visible = cx.signal(false);

        let ym_sig = cx
            .derived(move |r| {
                Ok(YearMonth::new(*r.read(year_sig)?, month_num)
                    .expect("valid calendar year/month"))
            })
            .expect("month ym");
        let grid_start_sig = cx
            .derived(move |r| Ok(r.read(ym_sig)?.month_grid_start(first_weekday)))
            .expect("month grid start");

        let card_bg = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(card_hovered)? {
                    v.card_hover_bg.clone()
                } else {
                    v.card_bg.clone()
                })
            })
            .expect("month card bg");
        let card_border = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(card_hovered)? {
                    v.card_hover_border_color
                } else {
                    v.card_border_color
                })
            })
            .expect("month card border");
        let hdr_fg = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hdr_hovered)? {
                    v.month_header_hover_fg
                } else {
                    v.month_header_fg
                })
            })
            .expect("month header fg");
        let hdr_outline = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(if *r.read(hdr_focus_visible)? {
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
            .expect("month header outline");

        let mut month_header_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .mb(px(6.0))
            .child(
                div()
                    .flex_shrink(0.0)
                    .whitespace_nowrap()
                    .px(px(4.0))
                    .py(px(2.0))
                    .rounded(px(6.0))
                    .outline_style(Property::from_signal(hdr_outline, |o| o.0))
                    .outline_width(Property::from_signal(hdr_outline, |o| o.1))
                    .outline_offset(Property::from_signal(hdr_outline, |o| o.2))
                    .outline_color(Property::from_signal(hdr_outline, |o| o.3))
                    .cursor(Cursor::Pointer)
                    .role(Role::Button)
                    .label(month_name.clone())
                    .tab_stop(true)
                    .track_focus(hdr_focus)
                    .on_focus_visible(move |vis, cx| cx.set(hdr_focus_visible, vis))
                    .on_hover(move |entered, cx| cx.set(hdr_hovered, entered))
                    .on_click({
                        let state = state.clone();
                        let on_month_click = on_month_click.clone();
                        move |cx| {
                            let ym = *cx.read(ym_sig)?;
                            state.set_month(cx, ym)?;
                            if let Some(cb) = &on_month_click {
                                cb(ym, cx)?;
                            }
                            Ok(())
                        }
                    })
                    .child(
                        text(month_name.clone())
                            .whitespace_nowrap()
                            .text_size(px(13.0))
                            .font_weight(600_u16)
                            .text_color(Property::from_signal(hdr_fg, |&c| c)),
                    ),
            );

        if let Some(provider) = &day_dot {
            let summary_dots = cx
                .derived({
                    let provider = provider.clone();
                    move |r| {
                        let ym = *r.read(ym_sig)?;
                        let mut out: [Option<Rgba>; 3] = [None; 3];
                        let mut len = 0_usize;
                        for day in 1..=ym.days_in_month() {
                            if let Some(date) = CalendarDate::from_ymd(ym.year, ym.month, day)
                                && let Some(color) = provider(date)
                                && !out[..len].contains(&Some(color))
                            {
                                out[len] = Some(color);
                                len += 1;
                                if len == 3 {
                                    break;
                                }
                            }
                        }
                        Ok(out)
                    }
                })
                .expect("month summary dots");

            let mut dots_row = div().flex().flex_row().items_center().gap(px(3.0));
            for slot in 0..3_usize {
                dots_row = dots_row.child(div().w(px(5.0)).h(px(5.0)).rounded(px(99.0)).bg(
                    Property::from_signal(summary_dots, move |dots| {
                        Background::from(dots[slot].unwrap_or_else(|| Rgba::new(0, 0, 0, 0)))
                    }),
                ));
            }
            month_header_row = month_header_row.child(dots_row);
        }

        let mut weekday_row = div().w_full().flex().flex_row().gap(px(1.0)).mb(px(2.0));
        for letter in &weekday_letters {
            weekday_row = weekday_row.child(
                div()
                    .flex_1()
                    .h(px(18.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        text(letter.clone())
                            .text_size(px(10.0))
                            .font_weight(500_u16)
                            .text_color(Property::from_signal(visual, |v| v.weekday_fg)),
                    ),
            );
        }

        let sel_sig = state.selection_signal();
        let has_dots = day_dot.is_some();
        let cell_h = if has_dots { px(26.0) } else { px(22.0) };

        let mut weeks_col = div().w_full().flex().flex_col().gap(px(1.0));
        for week in 0..6_usize {
            let mut week_row = div().w_full().flex().flex_row().gap(px(1.0));
            for col in 0..7_usize {
                let slot = week * 7 + col;
                let state = state.clone();
                let constraints = constraints.clone();
                let day_dot = day_dot.clone();
                let on_change = on_change.clone();

                let cell_el = solor::component(move |cx| {
                    let cell_hovered = cx.signal(false);
                    let cell_state = cx
                        .derived({
                            let constraints = constraints.clone();
                            let day_dot = day_dot.clone();
                            move |r| {
                                let date = r.read(grid_start_sig)?.add_days(slot as i64);
                                let in_month = date.month() == month_num;
                                if !in_month {
                                    return Ok(MiniDayCellState {
                                        date,
                                        in_month: false,
                                        disabled: true,
                                        selected: false,
                                        in_range: false,
                                        is_today: false,
                                        dot: None,
                                    });
                                }

                                let disabled = !constraints.is_enabled(date);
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

                                let dot = day_dot.as_ref().and_then(|f| f(date));
                                Ok(MiniDayCellState {
                                    date,
                                    in_month: true,
                                    disabled,
                                    selected,
                                    in_range,
                                    is_today: date == constraints.today,
                                    dot,
                                })
                            }
                        })
                        .expect("mini day state");

                    let cell_paint = cx
                        .derived(move |r| {
                            let s = *r.read(cell_state)?;
                            let v = r.read(visual)?;
                            let hov = *r.read(cell_hovered)?;
                            let transparent = Rgba::new(0, 0, 0, 0);
                            if !s.in_month {
                                return Ok(MiniDayCellPaint {
                                    bg: transparent,
                                    fg: transparent,
                                    border_width: px(0.0),
                                    border_color: transparent,
                                    opacity: 0.0,
                                    cursor: Cursor::Default,
                                    dot_bg: transparent,
                                });
                            }

                            let bg = if s.selected {
                                v.cell_selected_bg
                            } else if s.in_range {
                                v.cell_range_bg
                            } else if hov && !s.disabled {
                                v.cell_hover_bg
                            } else {
                                v.cell_bg
                            };
                            let fg = if s.selected {
                                v.cell_selected_fg
                            } else if s.disabled {
                                v.cell_disabled_fg
                            } else if s.in_range {
                                v.cell_range_fg
                            } else {
                                v.cell_fg
                            };
                            let (border_width, border_color) = if s.is_today && !s.selected {
                                (px(1.25), v.cell_today_ring)
                            } else {
                                (px(0.0), transparent)
                            };
                            let dot_bg = match s.dot {
                                Some(custom) => {
                                    if s.selected {
                                        v.cell_selected_fg
                                    } else {
                                        custom
                                    }
                                }
                                None => transparent,
                            };
                            Ok(MiniDayCellPaint {
                                bg,
                                fg,
                                border_width,
                                border_color,
                                opacity: if s.disabled {
                                    v.cell_disabled_opacity
                                } else {
                                    1.0
                                },
                                cursor: if s.disabled {
                                    Cursor::Default
                                } else {
                                    Cursor::Pointer
                                },
                                dot_bg,
                            })
                        })
                        .expect("mini day paint");

                    let mut cell = div()
                        .flex_1()
                        .h(cell_h)
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(1.0))
                        .rounded(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.cell_radius)
                        }))
                        .bg(Property::from_signal(cell_paint, |p| {
                            Background::from(p.bg)
                        }))
                        .border(Property::from_signal(cell_paint, |p| {
                            AbsoluteLength::from(p.border_width)
                        }))
                        .border_style(BorderStyle::Solid)
                        .border_color(Property::from_signal(cell_paint, |p| p.border_color))
                        .opacity(Property::from_signal(cell_paint, |p| p.opacity))
                        .cursor(Property::from_signal(cell_paint, |p| p.cursor))
                        .role(Role::Button)
                        .label(Property::from_signal(cell_state, |s| {
                            if s.in_month {
                                SharedString::from(s.date.format_iso())
                            } else {
                                SharedString::from_static("")
                            }
                        }))
                        .on_hover(move |entered, cx| {
                            cx.set(cell_hovered, entered)?;
                            if entered {
                                let s = *cx.read(cell_state)?;
                                if s.in_month
                                    && !s.disabled
                                    && *cx.read(hovered_date)? != Some(s.date)
                                {
                                    cx.set(hovered_date, Some(s.date))?;
                                }
                            }
                            Ok(())
                        })
                        .on_click({
                            let state = state.clone();
                            let on_change = on_change.clone();
                            move |cx| {
                                let s = *cx.read(cell_state)?;
                                if !s.in_month || s.disabled {
                                    return Ok(());
                                }
                                let mode = *cx.read(selection_mode_sig)?;
                                let next = state.select_date(cx, s.date, mode)?;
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
                            text(Property::from_signal(cell_state, |s| {
                                if s.in_month {
                                    date::day_number_str(s.date.day())
                                } else {
                                    SharedString::from_static("")
                                }
                            }))
                            .text_size(px(11.0))
                            .font_weight(500_u16)
                            .text_color(Property::from_signal(cell_paint, |p| p.fg)),
                        );

                    if has_dots {
                        cell = cell.child(div().w(px(3.5)).h(px(3.5)).rounded(px(99.0)).bg(
                            Property::from_signal(cell_paint, |p| Background::from(p.dot_bg)),
                        ));
                    }

                    cell
                });
                week_row = week_row.child(cell_el);
            }
            weeks_col = weeks_col.child(week_row);
        }

        div()
            .flex_1()
            .min_w(px(0.0))
            .p(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.card_padding)
            }))
            .rounded(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.card_radius)
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.card_border_width)
            }))
            .border_style(BorderStyle::Solid)
            .border_color(Property::from_signal(card_border, |&c| c))
            .bg(Property::from_signal(card_bg, |f| {
                Background::Fixed(f.clone())
            }))
            .flex()
            .flex_col()
            .on_hover(move |entered, cx| cx.set(card_hovered, entered))
            .child(month_header_row)
            .child(weekday_row)
            .child(weeks_col)
            .into_element()
    })
    .into_element()
}
