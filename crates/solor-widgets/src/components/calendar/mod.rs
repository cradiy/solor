//! Data-driven inline month/year [`Calendar`], popover [`DatePicker`], and 12-month [`YearCalendar`] widgets.
pub mod date;
pub mod picker;
pub mod state;
pub mod year;

use std::rc::Rc;

use anyhow::Result;
pub use date::{CalendarDate, CalendarLocale, DateRange, Weekday, YearMonth};
pub use picker::DatePicker;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, ListItems,
    ReadContext, Render, Rgba, SharedString, Signal, StyleRefinement, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    px,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};
use state::SelectionModeSource;
pub use state::{
    CalendarDayLabel, CalendarPanelView, CalendarSelection, CalendarSelectionMode, CalendarState,
    IntoSelectionMode, year_page_start,
};
pub use year::YearCalendar;

use crate::{
    appearance::{
        CalendarSpec, CalendarStyle, FocusRingStyle, UnstyledTheme, WidgetTheme,
        WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
};

pub(crate) type DatePredicate = Rc<dyn Fn(CalendarDate) -> bool>;
type DayLabelProvider = Rc<dyn Fn(CalendarDate) -> Option<CalendarDayLabel>>;
type CalendarChangeCallback = Rc<dyn Fn(CalendarSelection, &mut Context<'_>) -> Result<()>>;
type CalendarStyleHook = Rc<dyn Fn(&mut CalendarStyle, &ReadContext<'_>) -> Result<()>>;
type CalendarDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

const TRANSPARENT: Rgba = Rgba::new(0, 0, 0, 0);

#[derive(Clone)]
pub(crate) struct CalendarConstraints {
    pub today: CalendarDate,
    pub min_date: Option<CalendarDate>,
    pub max_date: Option<CalendarDate>,
    pub date_enabled: Option<DatePredicate>,
}

impl CalendarConstraints {
    pub fn is_enabled(&self, date: CalendarDate) -> bool {
        if let Some(min) = self.min_date
            && date < min
        {
            return false;
        }
        if let Some(max) = self.max_date
            && date > max
        {
            return false;
        }
        if let Some(pred) = &self.date_enabled
            && !pred(date)
        {
            return false;
        }
        true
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

#[derive(Clone, PartialEq)]
struct NavButtonVisual {
    size: solor::Pixels,
    radius: solor::Pixels,
    bg: Fill,
    fg: Rgba,
    focus_ring: FocusRingStyle,
    focused: bool,
}

#[derive(Clone, PartialEq)]
struct PillButtonVisual {
    radius: solor::Pixels,
    bg: Fill,
    focus_ring: FocusRingStyle,
    focused: bool,
}

#[derive(Clone, PartialEq)]
struct DayCellBoxVisual {
    height: solor::Pixels,
    radius: solor::Pixels,
    bg: Fill,
    border_width: solor::Pixels,
    border_style: BorderStyle,
    border_color: Rgba,
    opacity: f32,
    cursor: Cursor,
}

#[derive(Clone, PartialEq)]
struct SubgridCellVisual {
    radius: solor::Pixels,
    bg: Fill,
    fg: Rgba,
}

pub(crate) fn apply_focus_outline(
    s: StyleRefinement,
    ring: FocusRingStyle,
    visible: bool,
) -> StyleRefinement {
    if visible {
        s.outline_style(ring.style)
            .outline_width(ring.width)
            .outline_offset(ring.offset)
            .outline_color(ring.color)
    } else {
        s.outline_style(BorderStyle::None)
            .outline_width(px(0.0))
            .outline_offset(px(0.0))
            .outline_color(TRANSPARENT)
    }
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
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<CalendarStyleHook>,
    decorator: Option<CalendarDecorator>,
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
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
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

    /// Sets the latest selectable date (inclusive).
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

    /// Selects a named variant (`"default"`, `"plain"`, `"compact"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading ancestor `provide_widget_theme`.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`CalendarStyle`] for this calendar instance (Layer 3).
    pub fn style_with(mut self, f: impl Fn(&mut CalendarStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`CalendarStyle`] with access to reactive signals (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut CalendarStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the root calendar element after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Styled for Calendar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn nav_icon_button(
    icon: BuiltinIcon,
    label: SharedString,
    icons: WidgetIcons,
    style_sig: Signal<CalendarStyle>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let nav_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                let is_pressed = *r.read(pressed)?;
                let is_hovered = *r.read(hovered)?;
                Ok(NavButtonVisual {
                    size: st.nav_size,
                    radius: st.nav_radius,
                    bg: if is_pressed {
                        st.nav_pressed_bg.clone()
                    } else if is_hovered {
                        st.nav_hover_bg.clone()
                    } else {
                        st.nav_bg.clone()
                    },
                    fg: if is_pressed || is_hovered {
                        st.nav_hover_fg
                    } else {
                        st.nav_fg
                    },
                    focus_ring: st.focus_ring,
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("calendar nav visual");

        let fg_sig = cx
            .derived(move |r| Ok(r.read(nav_vis)?.fg))
            .expect("calendar nav fg");

        div()
            .flex()
            .items_center()
            .justify_center()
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
            .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
            .on_click(move |cx| on_press(cx))
            .bind_base_style(nav_vis, true, |v, s| {
                let s = s
                    .w(v.size)
                    .h(v.size)
                    .rounded(v.radius)
                    .bg(Background::Fixed(v.bg.clone()));
                apply_focus_outline(s, v.focus_ring, v.focused)
            })
            .child(icons.resolve(icon).render(
                &IconContext {
                    size: Property::from(px(14.0)),
                    color: fg_sig,
                },
                cx,
            ))
            .into_element()
    })
    .into_element()
}

fn header_pill_button(
    label: Signal<SharedString>,
    aria_label: SharedString,
    trailing_chevron: Option<(WidgetIcons, Signal<CalendarStyle>)>,
    style_sig: Signal<CalendarStyle>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let pill_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(PillButtonVisual {
                    radius: st.nav_radius,
                    bg: if *r.read(hovered)? {
                        st.nav_hover_bg.clone()
                    } else {
                        Fill::from(TRANSPARENT)
                    },
                    focus_ring: st.focus_ring,
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("header pill visual");

        let mut row = div()
            .h(px(28.0))
            .px(px(8.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(aria_label)
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_click(move |cx| on_press(cx))
            .bind_base_style(pill_vis, false, |v, s| {
                let s = s.rounded(v.radius).bg(Background::Fixed(v.bg.clone()));
                apply_focus_outline(s, v.focus_ring, v.focused)
            })
            .child(
                text(label)
                    .text_size(Property::from_signal(style_sig, |st| {
                        AbsoluteLength::from(st.header_font_size)
                    }))
                    .font_weight(Property::from_signal(style_sig, |st| st.header_font_weight))
                    .text_color(Property::from_signal(style_sig, |st| st.header_fg)),
            );

        if let Some((icons, st_sig)) = trailing_chevron {
            let fg_sig = cx
                .derived(move |r| Ok(r.read(st_sig)?.nav_fg))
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
    style_sig: Signal<CalendarStyle>,
    on_press: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    solor::component(move |cx| {
        let hovered = cx.signal(false);
        let focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let btn_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(PillButtonVisual {
                    radius: st.nav_radius,
                    bg: if *r.read(hovered)? {
                        st.nav_hover_bg.clone()
                    } else {
                        Fill::from(TRANSPARENT)
                    },
                    focus_ring: st.focus_ring,
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("footer btn visual");

        div()
            .h(px(28.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor(Cursor::Pointer)
            .role(Role::Button)
            .label(label.clone())
            .tab_stop(true)
            .track_focus(focus)
            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_click(move |cx| on_press(cx))
            .bind_base_style(btn_vis, false, |v, s| {
                let s = s.rounded(v.radius).bg(Background::Fixed(v.bg.clone()));
                apply_focus_outline(s, v.focus_ring, v.focused)
            })
            .child(
                text(label)
                    .text_size(px(12.0))
                    .font_weight(500_u16)
                    .text_color(Property::from_signal(style_sig, |st| st.footer_action_fg)),
            )
            .into_element()
    })
    .into_element()
}

impl Render for Calendar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let variant = self.variant;
        let style_hook = self.style_hook;
        let style_sig = cx
            .derived(move |r| {
                let spec = CalendarSpec {
                    variant: variant.as_deref(),
                };
                let mut st = match theme_rt {
                    Some(rt) => r.read(rt.state_signal())?.theme.calendar_style(spec),
                    None => UnstyledTheme.calendar_style(spec),
                };
                if let Some(hook) = &style_hook {
                    hook(&mut st, r)?;
                }
                Ok(st)
            })
            .expect("calendar style");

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
                            .gap(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.header_gap)
                            }))
                            .child(header_pill_button(
                                month_label,
                                SharedString::from("Choose month"),
                                Some((icons.clone(), style_sig)),
                                style_sig,
                                move |cx| st_m.set_panel_view(cx, CalendarPanelView::Months),
                            ))
                            .child(header_pill_button(
                                year_label,
                                SharedString::from("Choose year"),
                                Some((icons.clone(), style_sig)),
                                style_sig,
                                move |cx| st_y.set_panel_view(cx, CalendarPanelView::Years),
                            ))
                            .into_element()
                    }
                    "hdr-months" => {
                        let st_y = state.clone();
                        header_pill_button(
                            year_label,
                            SharedString::from("Choose year"),
                            Some((icons.clone(), style_sig)),
                            style_sig,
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
                                .text_size(Property::from_signal(style_sig, |st| {
                                    AbsoluteLength::from(st.header_font_size)
                                }))
                                .font_weight(Property::from_signal(style_sig, |st| {
                                    st.header_font_weight
                                }))
                                .text_color(Property::from_signal(style_sig, |st| st.header_fg)),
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
                style_sig,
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
                        style_sig,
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
                style_sig,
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
                    "months" => build_months_grid(
                        state.clone(),
                        locale.month_short_names.clone(),
                        style_sig,
                    ),
                    "years" => build_years_grid(state.clone(), style_sig),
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
                        style_sig,
                        on_change.clone(),
                    ),
                }
            });

        let mut root = div()
            .flex()
            .flex_col()
            .text_color(Property::from_signal(style_sig, |st| st.cell_fg))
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
            .bind_base_style(style_sig, true, |st, s| {
                s.w(st.width)
                    .pt(st.padding.top)
                    .pr(st.padding.right)
                    .pb(st.padding.bottom)
                    .pl(st.padding.left)
                    .gap(st.gap)
                    .rounded(st.radius)
                    .border(st.border_width)
                    .border_style(st.border_style)
                    .border_color(st.border_color)
                    .bg(Background::Fixed(st.bg.clone()))
                    .shadow(Rc::clone(&st.shadows))
            })
            .child(header)
            .child(body_grid);

        if self.show_today_button || self.show_clear_button {
            let mut footer = div()
                .w_full()
                .pt(px(8.0))
                .border_t(px(1.0))
                .border_style(BorderStyle::Solid)
                .border_color(Property::from_signal(style_sig, |st| st.footer_border))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(Property::from_signal(style_sig, |st| {
                    AbsoluteLength::from(st.footer_gap)
                }));

            if self.show_today_button {
                let state = state.clone();
                let on_change = on_change.clone();
                let constraints = constraints.clone();
                let today_date = self.today;
                footer = footer.child(footer_action_button(
                    locale.today_label.clone(),
                    style_sig,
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
                    style_sig,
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

        root.style().refine(&self.user_style);
        if let Some(decorator) = self.decorator {
            match decorator(root, cx) {
                Ok(el) => el,
                Err(_) => div().into_element(),
            }
        } else {
            root.into_element()
        }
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
    style_sig: Signal<CalendarStyle>,
    on_change: Option<CalendarChangeCallback>,
) -> AnyElement {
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
                        .text_size(Property::from_signal(style_sig, |st| {
                            AbsoluteLength::from(st.weekday_font_size)
                        }))
                        .font_weight(Property::from_signal(style_sig, |st| {
                            st.weekday_font_weight
                        }))
                        .text_color(Property::from_signal(style_sig, |st| st.weekday_fg)),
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

                let box_vis = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let st = r.read(style_sig)?;
                        let hov = *r.read(cell_hovered)?;
                        let height = if has_labels {
                            st.cell_height.max(px(44.0))
                        } else {
                            st.cell_height
                        };
                        let bg = if !d.visible {
                            Fill::from(TRANSPARENT)
                        } else if d.selected {
                            st.cell_selected_bg.clone()
                        } else if d.in_range {
                            st.cell_range_bg.clone()
                        } else if hov && !d.disabled {
                            st.cell_hover_bg.clone()
                        } else {
                            st.cell_bg.clone()
                        };
                        let opacity = if !d.visible {
                            0.0
                        } else if d.disabled {
                            st.cell_disabled_opacity
                        } else if d.is_outside {
                            st.cell_outside_opacity
                        } else {
                            1.0
                        };
                        let (border_width, border_style, border_color) = if d.is_focused {
                            (px(2.0), BorderStyle::Solid, st.focus_ring.color)
                        } else if d.visible && d.is_today && !d.selected {
                            (
                                st.cell_today_border_width,
                                BorderStyle::Solid,
                                st.cell_today_ring,
                            )
                        } else {
                            (px(0.0), BorderStyle::None, TRANSPARENT)
                        };
                        Ok(DayCellBoxVisual {
                            height,
                            radius: st.cell_radius,
                            bg,
                            border_width,
                            border_style,
                            border_color,
                            opacity,
                            cursor: if d.visible && !d.disabled {
                                Cursor::Pointer
                            } else {
                                Cursor::Default
                            },
                        })
                    })
                    .expect("day cell box visual");

                let fg_sig = cx
                    .derived(move |r| {
                        let d = r.read(cell_data)?;
                        let st = r.read(style_sig)?;
                        Ok(if !d.visible {
                            TRANSPARENT
                        } else if d.selected {
                            st.cell_selected_fg
                        } else if d.disabled {
                            st.cell_disabled_fg
                        } else if d.in_range {
                            st.cell_range_fg
                        } else if d.is_outside {
                            st.cell_outside_fg
                        } else {
                            st.cell_fg
                        })
                    })
                    .expect("day cell fg");

                let day_text_sig = cx
                    .derived(move |r| Ok(r.read(cell_data)?.day_text.clone()))
                    .expect("day text");

                let mut cell = div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(1.0))
                    .role(Role::Button)
                    .label(Property::from_signal(cell_data, |d| d.aria_label.clone()))
                    .on_hover(move |entered, cx| {
                        cx.set(cell_hovered, entered)?;
                        if entered {
                            let d = cx.read(cell_data)?;
                            if d.visible && !d.disabled {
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
                    .bind_base_style(box_vis, true, |v, s| {
                        s.h(v.height)
                            .rounded(v.radius)
                            .bg(Background::Fixed(v.bg.clone()))
                            .border(v.border_width)
                            .border_style(v.border_style)
                            .border_color(v.border_color)
                            .opacity(v.opacity)
                            .cursor(v.cursor)
                    })
                    .child(
                        text(day_text_sig)
                            .text_size(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.cell_font_size)
                            }))
                            .font_weight(Property::from_signal(style_sig, |st| st.cell_font_weight))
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
                            let st = r.read(style_sig)?;
                            Ok(if !d.visible || d.label.is_none() {
                                TRANSPARENT
                            } else if d.selected {
                                st.cell_selected_fg
                            } else if d.disabled {
                                st.cell_disabled_fg
                            } else if let Some(lbl) = &d.label
                                && let Some(custom) = lbl.color
                            {
                                custom
                            } else {
                                st.day_label_fg
                            })
                        })
                        .expect("day sub color");
                    cell = cell.child(
                        text(sub_text)
                            .text_size(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.day_label_font_size)
                            }))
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
    style_sig: Signal<CalendarStyle>,
) -> AnyElement {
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
                let cell_vis = cx
                    .derived(move |r| {
                        let st = r.read(style_sig)?;
                        let selected = r.read(month_sig)?.month == month_num;
                        let hov = *r.read(hovered)?;
                        Ok(SubgridCellVisual {
                            radius: st.cell_radius,
                            bg: if selected {
                                st.cell_selected_bg.clone()
                            } else if hov {
                                st.cell_hover_bg.clone()
                            } else {
                                st.cell_bg.clone()
                            },
                            fg: if selected {
                                st.cell_selected_fg
                            } else {
                                st.cell_fg
                            },
                        })
                    })
                    .expect("month cell visual");

                div()
                    .flex_1()
                    .h(px(42.0))
                    .flex()
                    .items_center()
                    .justify_center()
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
                    .bind_base_style(cell_vis, false, |v, s| {
                        s.rounded(v.radius).bg(Background::Fixed(v.bg.clone()))
                    })
                    .child(
                        text(name)
                            .text_size(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.cell_font_size)
                            }))
                            .font_weight(Property::from_signal(style_sig, |st| st.cell_font_weight))
                            .text_color(Property::from_signal(cell_vis, |v| v.fg)),
                    )
            });
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    grid.into_element()
}

fn build_years_grid(state: CalendarState, style_sig: Signal<CalendarStyle>) -> AnyElement {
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
                let cell_vis = cx
                    .derived(move |r| {
                        let st = r.read(style_sig)?;
                        let selected = r.read(month_sig)?.year == *r.read(year_sig)?;
                        let hov = *r.read(hovered)?;
                        Ok(SubgridCellVisual {
                            radius: st.cell_radius,
                            bg: if selected {
                                st.cell_selected_bg.clone()
                            } else if hov {
                                st.cell_hover_bg.clone()
                            } else {
                                st.cell_bg.clone()
                            },
                            fg: if selected {
                                st.cell_selected_fg
                            } else {
                                st.cell_fg
                            },
                        })
                    })
                    .expect("year cell visual");

                div()
                    .flex_1()
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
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
                    .bind_base_style(cell_vis, false, |v, s| {
                        s.rounded(v.radius).bg(Background::Fixed(v.bg.clone()))
                    })
                    .child(
                        text(year_text)
                            .text_size(Property::from_signal(style_sig, |st| {
                                AbsoluteLength::from(st.cell_font_size)
                            }))
                            .font_weight(Property::from_signal(style_sig, |st| st.cell_font_weight))
                            .text_color(Property::from_signal(cell_vis, |v| v.fg)),
                    )
            });
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    grid.into_element()
}
