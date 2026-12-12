//! Popover-anchored [`DatePicker`] trigger composing [`super::Calendar`].
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, Fill, FocusHandle, IntoElement, Length, ListItems,
    OverlayAlignment, OverlayPlacement, ReadContext, Render, SharedString, Signal, StyleRefinement,
    Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    px,
    semantics::Role,
    style::{Background, Cursor, Display, Property},
    text,
};

use super::{
    Calendar, CalendarChangeCallback, CalendarDate, CalendarDayLabel, CalendarLocale,
    CalendarSelection, CalendarSelectionMode, CalendarState, DatePredicate, DayLabelProvider,
    IntoSelectionMode, Weekday, apply_focus_outline,
    state::{SelectionModeInput, SelectionModeSource},
};
use crate::{
    appearance::{
        DatePickerSpec, DatePickerState, DatePickerStyle, UnstyledTheme, WidgetTheme,
        WidgetThemeRuntime, resolve_widget_theme,
    },
    components::{Popover, PopoverTrigger},
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type FormatSelectionFn = Rc<dyn Fn(&CalendarSelection) -> Option<SharedString>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type DatePickerStyleHook =
    Rc<dyn Fn(&mut DatePickerStyle, DatePickerState, &ReadContext<'_>) -> Result<()>>;
type DatePickerDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

#[derive(Clone, PartialEq)]
struct TriggerVisual {
    style: DatePickerStyle,
    focused: bool,
}

#[derive(Clone, PartialEq)]
struct ClearBtnVisual {
    radius: solor::Pixels,
    bg: Fill,
}

fn default_format_selection(selection: &CalendarSelection) -> Option<SharedString> {
    match *selection {
        CalendarSelection::None => None,
        CalendarSelection::Single(d) => Some(SharedString::from(d.format_iso())),
        CalendarSelection::Range { start, end } => match end {
            Some(end) => {
                let ordered = super::DateRange::ordered(start, end);
                Some(SharedString::from(format!(
                    "{} – {}",
                    ordered.start.format_iso(),
                    ordered.end.format_iso()
                )))
            }
            None => Some(SharedString::from(format!("{} – …", start.format_iso()))),
        },
    }
}

/// Interactive popover-anchored date picker trigger hosting a [`Calendar`] panel.
pub struct DatePicker {
    state: CalendarState,
    selection_mode: SelectionModeSource,
    placeholder: Property<SharedString>,
    clearable: bool,
    close_on_select: bool,
    disabled: Property<bool>,
    invalid: Property<bool>,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    on_change: Option<CalendarChangeCallback>,
    format: Option<FormatSelectionFn>,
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
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
    accessible_label: Option<Property<SharedString>>,
    size: ControlSize,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<DatePickerStyleHook>,
    decorator: Option<DatePickerDecorator>,
}

impl DatePicker {
    /// Creates a [`DatePicker`] backed by retained [`CalendarState`].
    pub fn new(state: CalendarState) -> Self {
        Self {
            state,
            selection_mode: SelectionModeSource::Fixed(CalendarSelectionMode::Single),
            placeholder: Property::from(SharedString::from("Select date")),
            clearable: true,
            close_on_select: true,
            disabled: Property::from(false),
            invalid: Property::from(false),
            open: None,
            on_open_change: None,
            on_change: None,
            format: None,
            today: CalendarDate::today(),
            locale: CalendarLocale::default(),
            first_weekday: None,
            min_date: None,
            max_date: None,
            date_enabled: None,
            show_outside_days: true,
            day_label: None,
            show_today_button: true,
            show_clear_button: false,
            placement: OverlayPlacement::Below,
            alignment: OverlayAlignment::Start,
            accessible_label: None,
            size: ControlSize::Md,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            decorator: None,
        }
    }

    /// Configures single-date or date-range picking.
    pub fn selection_mode(mut self, mode: impl IntoSelectionMode) -> Self {
        self.selection_mode = mode.into_selection_mode().0;
        self
    }

    /// Sets the muted placeholder text displayed when no date is selected.
    pub fn placeholder(mut self, placeholder: impl Into<Property<SharedString>>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Controls whether an inline clear (`×`) button appears when a date is selected (`true` by default).
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// Controls whether completing a selection automatically closes the popup (`true` by default).
    pub fn close_on_select(mut self, close: bool) -> Self {
        self.close_on_select = close;
        self
    }

    /// Disables the trigger button and clear action when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Marks the picker trigger as invalid when `true`.
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Binds an external boolean signal controlling whether the popup is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked when the popup opens or closes.
    pub fn on_open_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }

    /// Registers a callback invoked when selection changes inside the popup or via clear.
    pub fn on_change(
        mut self,
        callback: impl Fn(CalendarSelection, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Supplies a custom formatter converting [`CalendarSelection`] to trigger display text.
    pub fn format(
        mut self,
        formatter: impl Fn(&CalendarSelection) -> Option<SharedString> + 'static,
    ) -> Self {
        self.format = Some(Rc::new(formatter));
        self
    }

    /// Sets the civil date highlighted as today inside the popup calendar.
    pub fn today(mut self, today: impl Into<CalendarDate>) -> Self {
        self.today = today.into();
        self
    }

    /// Sets localization labels and default week start.
    pub fn locale(mut self, locale: CalendarLocale) -> Self {
        self.locale = locale;
        self
    }

    /// Overrides the starting weekday column.
    pub fn first_weekday(mut self, weekday: Weekday) -> Self {
        self.first_weekday = Some(weekday);
        self
    }

    /// Sets the earliest selectable date (inclusive).
    pub fn min_date(mut self, date: impl Into<CalendarDate>) -> Self {
        self.min_date = Some(date.into());
        self
    }

    /// Sets the latest selectable date (inclusive).
    pub fn max_date(mut self, date: impl Into<CalendarDate>) -> Self {
        self.max_date = Some(date.into());
        self
    }

    /// Adds a custom predicate controlling date availability.
    pub fn date_enabled(mut self, predicate: impl Fn(CalendarDate) -> bool + 'static) -> Self {
        self.date_enabled = Some(Rc::new(predicate));
        self
    }

    /// Controls whether neighboring-month days appear in the popup calendar.
    pub fn show_outside_days(mut self, show: bool) -> Self {
        self.show_outside_days = show;
        self
    }

    /// Supplies optional short annotations below day numbers inside the popup calendar.
    pub fn day_label(
        mut self,
        provider: impl Fn(CalendarDate) -> Option<CalendarDayLabel> + 'static,
    ) -> Self {
        self.day_label = Some(Rc::new(provider));
        self
    }

    /// Shows the Today footer button inside the popup calendar (`true` by default).
    pub fn show_today_button(mut self, show: bool) -> Self {
        self.show_today_button = show;
        self
    }

    /// Shows the Clear footer button inside the popup calendar (`false` by default).
    pub fn show_clear_button(mut self, show: bool) -> Self {
        self.show_clear_button = show;
        self
    }

    /// Sets preferred popover placement side (`OverlayPlacement::Below` by default).
    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Sets preferred cross-axis alignment (`OverlayAlignment::Start` by default).
    pub fn alignment(mut self, alignment: OverlayAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Overrides the accessibility label on the trigger button.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Applies a [`ControlSize`] density tier (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"`, `"outlined"`, `"filled"`, `"subtle"`, `"ghost"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides [`WidgetThemeRuntime`] instead of inheriting ancestor `provide_widget_theme`.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`DatePickerStyle`] for this picker instance (Layer 3).
    pub fn style_with(
        mut self,
        f: impl Fn(&mut DatePickerStyle, DatePickerState) + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`DatePickerStyle`] with access to reactive signals (Layer 3).
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DatePickerStyle, DatePickerState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Wraps or transforms the picker root element after styling (Layer 4).
    pub fn decorate(
        mut self,
        decorator: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorator));
        self
    }
}

impl Styled for DatePicker {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for DatePicker {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_rt = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let open_sig = self.open.unwrap_or_else(|| cx.signal(false));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let clear_hovered = cx.signal(false);
        let trigger_focus = FocusHandle::new();
        let focus_visible = cx.signal(false);

        let disabled_prop = self.disabled;
        let disabled_sig = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("date picker disabled");
        let invalid_prop = self.invalid;
        let invalid_sig = cx
            .derived(move |r| Ok(r.read_prop(&invalid_prop)?))
            .expect("date picker invalid");
        let placeholder_prop = self.placeholder;
        let placeholder_sig = cx
            .derived(move |r| Ok(r.read_prop(&placeholder_prop)?.clone()))
            .expect("date picker placeholder");

        let variant = self.variant;
        let size = self.size;
        let style_hook = self.style_hook;
        let style_sig = cx
            .derived(move |r| {
                let spec = DatePickerSpec {
                    variant: variant.as_deref(),
                    size,
                };
                let state = DatePickerState {
                    open: *r.read(open_sig)?,
                    hovered: *r.read(hovered)?,
                    pressed: *r.read(pressed)?,
                    focused: *r.read(focus_visible)?,
                    disabled: *r.read(disabled_sig)?,
                    invalid: *r.read(invalid_sig)?,
                };
                let (mut st, reduced_motion) = match theme_rt {
                    Some(rt) => {
                        let snap = r.read(rt.state_signal())?;
                        (
                            snap.theme.date_picker_style(spec, state),
                            snap.reduced_motion,
                        )
                    }
                    None => (UnstyledTheme.date_picker_style(spec, state), false),
                };
                if reduced_motion {
                    st.transition_duration = Duration::ZERO;
                }
                if let Some(hook) = &style_hook {
                    hook(&mut st, state, r)?;
                }
                Ok(st)
            })
            .expect("date picker style");

        let trigger_vis = cx
            .derived(move |r| {
                Ok(TriggerVisual {
                    style: r.read(style_sig)?.clone(),
                    focused: *r.read(focus_visible)?,
                })
            })
            .expect("date picker trigger visual");

        let state = self.state;
        let sel_sig = state.selection_signal();
        let formatter = self.format;

        let formatted_value = cx
            .derived({
                let formatter = formatter.clone();
                move |r| {
                    let sel = *r.read(sel_sig)?;
                    Ok(match &formatter {
                        Some(f) => f(&sel),
                        None => default_format_selection(&sel),
                    })
                }
            })
            .expect("date picker formatted");

        let has_value = cx
            .derived(move |r| Ok(r.read(formatted_value)?.is_some()))
            .expect("date picker has_value");

        let display_text = cx
            .derived(move |r| {
                if let Some(v) = r.read(formatted_value)?.clone() {
                    Ok(v)
                } else {
                    Ok(r.read(placeholder_sig)?.clone())
                }
            })
            .expect("date picker text");

        let trigger_label = match self.accessible_label {
            Some(prop) => prop,
            None => Property::from_signal(display_text, Clone::clone),
        };

        let text_color = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(if *r.read(has_value)? {
                    st.value_color
                } else {
                    st.placeholder_color
                })
            })
            .expect("date picker text color");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(style_sig)?.icon_color))
            .expect("date picker icon fg");

        let clear_fg = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(if *r.read(clear_hovered)? {
                    st.clear_hover_fg
                } else {
                    st.clear_fg
                })
            })
            .expect("date picker clear fg");

        let clear_vis = cx
            .derived(move |r| {
                let st = r.read(style_sig)?;
                Ok(ClearBtnVisual {
                    radius: st.clear_radius,
                    bg: if *r.read(clear_hovered)? {
                        st.clear_hover_bg.clone()
                    } else {
                        st.clear_bg.clone()
                    },
                })
            })
            .expect("date picker clear visual");

        let clear_visible_keys = cx
            .derived({
                let clearable = self.clearable;
                move |r| {
                    if clearable && *r.read(has_value)? && !*r.read(disabled_sig)? {
                        Ok(vec![SharedString::from("clear")])
                    } else {
                        Ok(Vec::new())
                    }
                }
            })
            .expect("date picker clear keys");

        let on_open_change = self.on_open_change;
        let on_change = self.on_change;
        let user_style = self.user_style;
        let selection_mode_src = self.selection_mode;
        let today = self.today;
        let locale = self.locale;
        let first_weekday = self.first_weekday;
        let min_date = self.min_date;
        let max_date = self.max_date;
        let date_enabled = self.date_enabled;
        let show_outside_days = self.show_outside_days;
        let day_label = self.day_label;
        let show_today_button = self.show_today_button;
        let show_clear_button = self.show_clear_button;
        let close_on_select = self.close_on_select;
        let explicit_theme = self.theme;
        let initial_duration = cx
            .read(style_sig)
            .map(|st| st.transition_duration)
            .unwrap_or(Duration::ZERO);

        let mut popover = Popover::custom(
            {
                let state = state.clone();
                let on_change = on_change.clone();
                let icons = icons.clone();
                let trigger_label = trigger_label.clone();
                move |pop: PopoverTrigger| {
                    solor::component(move |cx| {
                        let clear_btn_slot = div().flex().items_center().keyed_children(
                            ListItems::from(clear_visible_keys),
                            {
                                let state = state.clone();
                                let on_change = on_change.clone();
                                let icons = icons.clone();
                                move |_: SharedString| {
                                    let state = state.clone();
                                    let on_change = on_change.clone();
                                    let icons = icons.clone();
                                    solor::component(move |cx| {
                                        div()
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor(Cursor::Pointer)
                                            .role(Role::Button)
                                            .label("Clear date")
                                            .on_hover(move |entered, cx| {
                                                cx.set(clear_hovered, entered)
                                            })
                                            .on_click(move |cx| {
                                                if *cx.read(disabled_sig)? {
                                                    return Ok(());
                                                }
                                                state.clear(cx)?;
                                                if let Some(cb) = &on_change {
                                                    cb(CalendarSelection::None, cx)?;
                                                }
                                                Ok(())
                                            })
                                            .bind_base_style(clear_vis, false, |v, s| {
                                                s.rounded(v.radius)
                                                    .bg(Background::Fixed(v.bg.clone()))
                                            })
                                            .child(icons.resolve(BuiltinIcon::Clear).render(
                                                &IconContext {
                                                    size: Property::from(px(12.0)),
                                                    color: clear_fg,
                                                },
                                                cx,
                                            ))
                                    })
                                    .into_element()
                                }
                            },
                        );

                        let icon_size_prop =
                            Property::from_signal(style_sig, |st| Length::from(st.icon_size));

                        let mut trigger_btn = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .role(Role::Button)
                            .label(trigger_label.clone())
                            .tab_stop(Property::from_signal(disabled_sig, |&d| !d))
                            .track_focus(trigger_focus)
                            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
                            .on_hover(move |entered, cx| {
                                cx.set(hovered, entered)?;
                                if !entered {
                                    cx.set(pressed, false)?;
                                }
                                Ok(())
                            })
                            .on_pointer_down(move |_, cx| {
                                if !*cx.read(disabled_sig)? {
                                    cx.set(pressed, true)?;
                                }
                                Ok(())
                            })
                            .on_pointer_up(move |_, cx| cx.set(pressed, false))
                            .on_pointer_cancel(move |_, cx| cx.set(pressed, false))
                            .on_click({
                                let pop = pop.clone();
                                move |cx| {
                                    if *cx.read(disabled_sig)? {
                                        return Ok(());
                                    }
                                    pop.toggle(cx)
                                }
                            })
                            .on_key_down({
                                let pop = pop.clone();
                                move |event, cx| {
                                    if event.state != KeyState::Down || *cx.read(disabled_sig)? {
                                        return Ok(());
                                    }
                                    match event.key {
                                        Key::Named(NamedKey::Enter)
                                        | Key::Character(' ')
                                        | Key::Named(NamedKey::ArrowDown) => {
                                            if !*cx.read(open_sig)? {
                                                pop.toggle(cx)?;
                                                cx.prevent_default();
                                            }
                                        }
                                        Key::Named(NamedKey::Escape) if *cx.read(open_sig)? => {
                                            pop.close(cx)?;
                                            cx.prevent_default();
                                        }
                                        _ => {}
                                    }
                                    Ok(())
                                }
                            })
                            .bind_base_style(trigger_vis, true, |v, s| {
                                let st = &v.style;
                                let s = s
                                    .min_w(st.min_width)
                                    .h(st.height)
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
                                    .opacity(st.opacity)
                                    .cursor(st.cursor);
                                apply_focus_outline(s, st.focus_ring, v.focused)
                            })
                            .child(icons.resolve(BuiltinIcon::Calendar).render(
                                &IconContext {
                                    size: icon_size_prop,
                                    color: icon_fg,
                                },
                                cx,
                            ))
                            .child(
                                div().flex_1().min_w(px(0.0)).child(
                                    text(display_text)
                                        .text_size(Property::from_signal(style_sig, |st| {
                                            AbsoluteLength::from(st.value_font_size)
                                        }))
                                        .font_weight(Property::from_signal(style_sig, |st| {
                                            st.value_font_weight
                                        }))
                                        .text_color(Property::from_signal(text_color, |&c| c)),
                                ),
                            )
                            .child(icons.resolve(BuiltinIcon::ChevronDown).render(
                                &IconContext {
                                    size: Property::from(px(12.0)),
                                    color: icon_fg,
                                },
                                cx,
                            ));

                        trigger_btn.style().refine(&user_style);

                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(trigger_btn)
                            .child(clear_btn_slot)
                    })
                }
            },
            {
                let state = state.clone();
                let on_change = on_change.clone();
                move |pop: PopoverTrigger| {
                    let mut cal = Calendar::new(state.clone())
                        .variant("plain")
                        .selection_mode(SelectionModeInput(selection_mode_src))
                        .today(today)
                        .locale(locale.clone())
                        .show_outside_days(show_outside_days)
                        .show_today_button(show_today_button)
                        .show_clear_button(show_clear_button);

                    if let Some(rt) = explicit_theme {
                        cal = cal.theme(rt);
                    }
                    if let Some(wd) = first_weekday {
                        cal = cal.first_weekday(wd);
                    }
                    if let Some(min) = min_date {
                        cal = cal.min_date(min);
                    }
                    if let Some(max) = max_date {
                        cal = cal.max_date(max);
                    }
                    if let Some(pred) = &date_enabled {
                        let pred = pred.clone();
                        cal = cal.date_enabled(move |d| pred(d));
                    }
                    if let Some(provider) = &day_label {
                        let provider = provider.clone();
                        cal = cal.day_label(move |d| provider(d));
                    }

                    let on_change = on_change.clone();
                    cal = cal.on_change(move |sel, cx| {
                        if let Some(cb) = &on_change {
                            cb(sel, cx)?;
                        }
                        if close_on_select && sel.is_complete() {
                            pop.close(cx)?;
                        }
                        Ok(())
                    });

                    cal.into_element()
                }
            },
        )
        .open(open_sig)
        .placement(self.placement)
        .alignment(self.alignment)
        .max_width(px(360.0))
        .max_height(px(460.0))
        .close_on_escape(true)
        .close_on_outside_click(true)
        .transition_duration(initial_duration)
        .on_open_change(move |is_open, cx| {
            if !is_open
                && state.cancel_incomplete_selection(cx)?
                && let Some(cb) = &on_change
            {
                cb(CalendarSelection::None, cx)?;
            }
            if let Some(cb) = &on_open_change {
                cb(is_open, cx)?;
            }
            Ok(())
        })
        .style_with_cx(move |pop, r| {
            let st = r.read(style_sig)?;
            pop.padding = st.popup_padding;
            pop.radius = st.popup_radius;
            pop.bg = st.popup_bg.clone();
            pop.border_width = st.popup_border_width;
            pop.border_style = st.popup_border_style;
            pop.border_color = st.popup_border_color;
            pop.shadows = st.popup_shadows.clone();
            Ok(())
        });

        if let Some(rt) = explicit_theme {
            popover = popover.theme(rt);
        }

        let root = div().display(Display::Flex).child(popover);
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
