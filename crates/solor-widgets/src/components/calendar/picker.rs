//! Popover-anchored [`DatePicker`] trigger composing [`super::Calendar`].
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, ListItems, OverlayAlignment,
    OverlayPlacement, Pixels, ReadContext, Render, Rgba, SharedString, Signal, Styled, div,
    keyboard::{Key, KeyState, NamedKey},
    px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property},
    text,
};

use super::{
    Calendar, CalendarChangeCallback, CalendarDate, CalendarDayLabel, CalendarLocale,
    CalendarSelection, CalendarSelectionMode, CalendarState, DatePredicate, DayLabelProvider,
    IntoSelectionMode, Weekday,
    state::{SelectionModeInput, SelectionModeSource},
};
use crate::{
    components::{
        Popover, PopoverTrigger,
        shared::{
            PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
            read_dynamic_style, resolve_with_layers, resolved_background, resolved_border_fill,
            resolved_color, resolved_opacity, resolved_px, resolved_shadows,
            validate_component_style,
        },
    },
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{ControlSize, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime, resolve_scope_stack,
    },
};

type FormatSelectionFn = Rc<dyn Fn(&CalendarSelection) -> Option<SharedString>>;
type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;

const DATE_PICKER_PARTS: &[&str] = &[
    "trigger",
    "value",
    "placeholder",
    "icon",
    "clear_button",
    "popup",
];

/// Sub-part selectors exposed by [`DatePicker`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DatePickerPart {
    /// Interactive trigger field displaying the icon, value/placeholder, and chevron.
    Trigger,
    /// Formatted date/range text when a selection exists.
    Value,
    /// Muted placeholder text when no selection exists.
    Placeholder,
    /// Calendar and chevron icons inside [`Self::Trigger`].
    Icon,
    /// Inline clear (`×`) button shown when a selection is present and `clearable` is enabled.
    ClearButton,
    /// Floating popover card hosting the nested [`Calendar`].
    Popup,
}

impl Part for DatePickerPart {
    fn name(&self) -> &str {
        match self {
            Self::Trigger => "trigger",
            Self::Value => "value",
            Self::Placeholder => "placeholder",
            Self::Icon => "icon",
            Self::ClearButton => "clear_button",
            Self::Popup => "popup",
        }
    }
}

#[derive(Clone)]
struct DatePickerConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
}

#[derive(Clone, PartialEq)]
struct DatePickerVisual {
    min_width: Pixels,
    height: Pixels,
    px_pad: Pixels,
    gap: Pixels,
    radius: Pixels,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    bg: Fill,
    value_font_size: Pixels,
    value_fg: Rgba,
    placeholder_fg: Rgba,
    icon_fg: Rgba,
    clear_radius: Pixels,
    clear_fg: Rgba,
    clear_hover_bg: Fill,
    clear_hover_fg: Rgba,
    opacity: f32,
    outline: (
        BorderStyle,
        solor::AbsoluteLength,
        solor::AbsoluteLength,
        Rgba,
    ),
    popup_padding: Pixels,
    popup_bg: Rgba,
    popup_border_width: Pixels,
    popup_border_style: BorderStyle,
    popup_border_color: Rgba,
    popup_radius: Pixels,
    popup_shadows: Rc<[BoxShadow]>,
}

impl DatePickerVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            min_width: px(210.0),
            height: px(34.0),
            px_pad: px(10.0),
            gap: px(8.0),
            radius: px(8.0),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::from(rgb(0xd9d9d9)),
            bg: Fill::from(rgb(0xffffff)),
            value_font_size: px(13.0),
            value_fg: rgb(0x1f2937),
            placeholder_fg: rgb(0x9ca3af),
            icon_fg: rgb(0x6b7280),
            clear_radius: px(4.0),
            clear_fg: rgb(0x6b7280),
            clear_hover_bg: Fill::from(rgb(0xf3f4f6)),
            clear_hover_fg: rgb(0x1f2937),
            opacity: 1.0,
            outline: (
                BorderStyle::None,
                px(0.0).into(),
                px(0.0).into(),
                transparent,
            ),
            popup_padding: px(10.0),
            popup_bg: rgb(0xffffff),
            popup_border_width: px(1.0),
            popup_border_style: BorderStyle::Solid,
            popup_border_color: rgb(0xe5e7eb),
            popup_radius: px(12.0),
            popup_shadows: Rc::from([]),
        }
    }
}

impl DatePickerConfig {
    fn compute(
        &self,
        r: &ReadContext<'_>,
        hovered: bool,
        open: bool,
        disabled: bool,
        focus_visible: bool,
    ) -> Result<DatePickerVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let styles = &state.styles;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<DatePickerVisual, StyleError> {
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let recipe = styles.recipe("date_picker")?;
            let empty_patch = StylePatch::default();
            validate_component_style(
                &context,
                styles,
                "date_picker",
                DATE_PICKER_PARTS,
                &self.instance_scopes,
                &empty_patch,
                self.variant.as_deref(),
            )?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                DATE_PICKER_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, DATE_PICKER_PARTS)?;
            }

            let size_layer = recipe.size(self.size);
            let resolve = |part: Option<&str>, h: bool, sel: bool| {
                let states = build_state_selector(disabled, h, false, focus_visible, sel, false);
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    size_layer,
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let trig = resolve(Some("trigger"), hovered, open)?;
            let val = resolve(Some("value"), hovered, open)?;
            let ph = resolve(Some("placeholder"), hovered, open)?;
            let icon = resolve(Some("icon"), hovered, open)?;
            let clear_rest = resolve(Some("clear_button"), false, false)?;
            let clear_hov = resolve(Some("clear_button"), true, false)?;
            let popup = resolve(Some("popup"), false, false)?;
            let outline = focus_ring(focus_visible, disabled, &trig.focus_ring_color);

            Ok(DatePickerVisual {
                min_width: resolved_px(&trig.min_width, 210.0),
                height: resolved_px(&trig.height, 34.0),
                px_pad: resolved_px(&trig.padding_left, 10.0),
                gap: resolved_px(&trig.gap, 8.0),
                radius: resolved_px(&trig.radius, 8.0),
                border_width: resolved_px(&trig.border_width, 1.0),
                border_style: trig.border_style.unwrap_or(BorderStyle::Solid),
                border_fill: resolved_border_fill(&trig, rgb(0xd9d9d9)),
                bg: resolved_background(&trig, rgb(0xffffff)),
                value_font_size: resolved_px(&val.font_size, 13.0),
                value_fg: resolved_color(&val.foreground, rgb(0x1f2937)),
                placeholder_fg: resolved_color(&ph.foreground, rgb(0x9ca3af)),
                icon_fg: resolved_color(&icon.foreground, rgb(0x6b7280)),
                clear_radius: resolved_px(&clear_rest.radius, 4.0),
                clear_fg: resolved_color(&clear_rest.foreground, rgb(0x6b7280)),
                clear_hover_bg: resolved_background(&clear_hov, rgb(0xf3f4f6)),
                clear_hover_fg: resolved_color(&clear_hov.foreground, rgb(0x1f2937)),
                opacity: resolved_opacity(&trig.opacity, 1.0),
                outline,
                popup_padding: resolved_px(&popup.padding_left, 10.0),
                popup_bg: resolved_color(&popup.background, rgb(0xffffff)),
                popup_border_width: resolved_px(&popup.border_width, 1.0),
                popup_border_style: popup.border_style.unwrap_or(BorderStyle::Solid),
                popup_border_color: resolved_color(&popup.border_color, rgb(0xe5e7eb)),
                popup_radius: resolved_px(&popup.radius, 12.0),
                popup_shadows: resolved_shadows(&popup.shadows),
            })
        };

        Ok(build().unwrap_or_else(|_| DatePickerVisual::error_fallback()))
    }
}

fn default_format_selection(selection: &CalendarSelection) -> Option<SharedString> {
    match selection {
        CalendarSelection::None => None,
        CalendarSelection::Single(d) => Some(SharedString::from(d.format_iso())),
        CalendarSelection::Range { start, end: None } => {
            Some(SharedString::from(format!("{} – …", start.format_iso())))
        }
        CalendarSelection::Range {
            start,
            end: Some(end),
        } => {
            let ordered = super::DateRange::ordered(*start, *end);
            Some(SharedString::from(format!(
                "{} – {}",
                ordered.start.format_iso(),
                ordered.end.format_iso()
            )))
        }
    }
}

/// Compact popover trigger + [`Calendar`] picker for single dates or date ranges.
pub struct DatePicker {
    state: CalendarState,
    selection_mode: SelectionModeSource,
    placeholder: Property<SharedString>,
    clearable: bool,
    close_on_select: bool,
    disabled: Property<bool>,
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
    size: Option<ControlSize>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
}

impl DatePicker {
    /// Creates a [`DatePicker`] bound to retained [`CalendarState`].
    pub fn new(state: CalendarState) -> Self {
        Self {
            state,
            selection_mode: SelectionModeSource::Fixed(CalendarSelectionMode::Single),
            placeholder: Property::from(SharedString::from("Select date")),
            clearable: true,
            close_on_select: true,
            disabled: Property::from(false),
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
            size: None,
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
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

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"date_picker"` recipe variant (`"default"`, `"outlined"`, `"ghost"`, `"subtle"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Overrides [`ThemeRuntime`] instead of inheriting ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Pushes an instance [`ThemeScope`].
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Attaches a live reactive [`StylePatch`] override signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates style overrides against `"date_picker"`.
    pub fn validate(
        &self,
        ctx: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            ctx,
            styles,
            "date_picker",
            DATE_PICKER_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for DatePicker {
    type Part = DatePickerPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for DatePicker {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &WidgetIcons::default());

        let cfg = DatePickerConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: self.variant.clone(),
            size: self.size,
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
        };

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("date_picker disabled");
        let placeholder_prop = self.placeholder;
        let placeholder_sig = cx
            .derived(move |r| Ok(r.read_prop(&placeholder_prop)?.clone()))
            .expect("date_picker placeholder");
        let aria_label_prop = self.accessible_label;
        let state = self.state;
        let sel_sig = state.selection_signal();
        let format_fn = self.format;
        let formatted_sig = cx
            .derived(move |r| {
                let sel = *r.read(sel_sig)?;
                let text_opt = match &format_fn {
                    Some(f) => f(&sel),
                    None => default_format_selection(&sel),
                };
                Ok(text_opt)
            })
            .expect("date_picker formatted value");

        let display_text_sig = cx
            .derived(move |r| {
                if let Some(txt) = r.read(formatted_sig)? {
                    Ok(txt.clone())
                } else {
                    Ok(r.read(placeholder_sig)?.clone())
                }
            })
            .expect("date_picker display text");
        let has_value_sig = cx
            .derived(move |r| Ok(r.read(formatted_sig)?.is_some()))
            .expect("date_picker has value");

        let base_visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute(r, false, false, *r.read(is_disabled)?, false)
            })
            .expect("date_picker base visual");

        let clearable = self.clearable;
        let close_on_select = self.close_on_select;
        let on_change = self.on_change;
        let selection_mode = self.selection_mode;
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

        let popup_dynamic_style = cx
            .derived(move |r| {
                let v = r.read(base_visual)?;
                let shadows: Vec<BoxShadow> = v.popup_shadows.iter().cloned().collect();
                Ok(
                    StylePatch::default().part(PartName("popup".into()), move |s| {
                        let styled = s
                            .p(v.popup_padding)
                            .rounded(v.popup_radius)
                            .border(v.popup_border_width)
                            .border_style(v.popup_border_style)
                            .border_color(v.popup_border_color)
                            .bg(v.popup_bg);
                        if shadows.is_empty() {
                            styled.clear_shadow()
                        } else {
                            styled.shadow(shadows)
                        }
                    }),
                )
            })
            .expect("date_picker popup dynamic style");
        let state_for_close = state.clone();
        let on_change_for_close = on_change.clone();

        let mut popover = Popover::custom(
            {
                let cfg = cfg.clone();
                let icons = icons.clone();
                let state = state.clone();
                let on_change = on_change.clone();
                move |pop: PopoverTrigger| {
                    let open_sig = pop.open();
                    let pop_for_btn = pop.clone();
                    let pop_for_chev = pop.clone();
                    let pop_for_key = pop;

                    solor::component(move |cx| {
                        let hovered = cx.signal(false);
                        let focus = FocusHandle::new();
                        let focus_visible = cx.signal(false);
                        let trigger_visual = cx
                            .derived({
                                let cfg = cfg.clone();
                                move |r| {
                                    cfg.compute(
                                        r,
                                        *r.read(hovered)?,
                                        *r.read(open_sig)?,
                                        *r.read(is_disabled)?,
                                        *r.read(focus_visible)?,
                                    )
                                }
                            })
                            .expect("date_picker trigger visual");

                        let icon_color = cx
                            .derived(move |r| Ok(r.read(trigger_visual)?.icon_fg))
                            .expect("date_picker icon fg");
                        let text_color = cx
                            .derived(move |r| {
                                let v = r.read(trigger_visual)?;
                                Ok(if *r.read(has_value_sig)? {
                                    v.value_fg
                                } else {
                                    v.placeholder_fg
                                })
                            })
                            .expect("date_picker text fg");
                        let cal_icon = icons.resolve(BuiltinIcon::Calendar).render(
                            &IconContext {
                                size: Property::from(px(15.0)),
                                color: icon_color,
                            },
                            cx,
                        );

                        let chevron_el = {
                            let icons_dn = icons.resolve(BuiltinIcon::ChevronDown).render(
                                &IconContext {
                                    size: Property::from(px(14.0)),
                                    color: icon_color,
                                },
                                cx,
                            );
                            let icons_up = icons.resolve(BuiltinIcon::ChevronUp).render(
                                &IconContext {
                                    size: Property::from(px(14.0)),
                                    color: icon_color,
                                },
                                cx,
                            );
                            div()
                                .h_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_shrink(0.0)
                                .cursor(Property::from_signal(is_disabled, |&d| {
                                    if d { Cursor::Default } else { Cursor::Pointer }
                                }))
                                .on_click(move |cx| {
                                    if !*cx.read(is_disabled)? {
                                        pop_for_chev.toggle(cx)?;
                                    }
                                    Ok(())
                                })
                                .child(
                                    div()
                                        .display(Property::from_signal(open_sig, |&open| {
                                            if open { Display::None } else { Display::Flex }
                                        }))
                                        .child(icons_dn),
                                )
                                .child(
                                    div()
                                        .display(Property::from_signal(open_sig, |&open| {
                                            if open { Display::Flex } else { Display::None }
                                        }))
                                        .child(icons_up),
                                )
                        };

                        let aria_sig = cx
                            .derived({
                                let aria_label_prop = aria_label_prop.clone();
                                move |r| {
                                    if let Some(prop) = &aria_label_prop {
                                        Ok(r.read_prop(prop)?.clone())
                                    } else {
                                        Ok(r.read(display_text_sig)?.clone())
                                    }
                                }
                            })
                            .expect("date_picker aria");

                        let main_area = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.gap)
                            }))
                            .cursor(Property::from_signal(is_disabled, |&d| {
                                if d { Cursor::Default } else { Cursor::Pointer }
                            }))
                            .role(Role::Button)
                            .label(Property::from_signal(aria_sig, Clone::clone))
                            .tab_stop(Property::from_signal(is_disabled, |&d| !d))
                            .track_focus(focus)
                            .on_focus_visible(move |vis, cx| cx.set(focus_visible, vis))
                            .on_key_down(move |ev, cx| {
                                if ev.state != KeyState::Down || *cx.read(is_disabled)? {
                                    return Ok(());
                                }
                                match ev.key {
                                    Key::Named(NamedKey::Enter) | Key::Character(' ') => {
                                        pop_for_key.toggle(cx)?;
                                        cx.prevent_default();
                                    }
                                    Key::Named(NamedKey::ArrowDown) if !*cx.read(open_sig)? => {
                                        pop_for_key.open_popover(cx)?;
                                        cx.prevent_default();
                                    }
                                    _ => {}
                                }
                                Ok(())
                            })
                            .on_click(move |cx| {
                                if !*cx.read(is_disabled)? {
                                    pop_for_btn.toggle(cx)?;
                                }
                                Ok(())
                            })
                            .child(cal_icon)
                            .child(
                                div().flex_1().min_w(px(0.0)).overflow_hidden().child(
                                    text(display_text_sig)
                                        .text_size(Property::from_signal(trigger_visual, |v| {
                                            AbsoluteLength::from(v.value_font_size)
                                        }))
                                        .font_weight(400_u16)
                                        .text_color(Property::from_signal(text_color, |&c| c)),
                                ),
                            );

                        let clear_keys = cx
                            .derived(move |r| {
                                if clearable && *r.read(has_value_sig)? && !*r.read(is_disabled)? {
                                    Ok(vec![SharedString::from("clear")])
                                } else {
                                    Ok(Vec::new())
                                }
                            })
                            .expect("clear keys");

                        let mut trigger = div()
                            .w_full()
                            .min_w(Property::from_signal(trigger_visual, |v| {
                                solor::Length::from(v.min_width)
                            }))
                            .h(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.height)
                            }))
                            .px(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.px_pad)
                            }))
                            .gap(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.gap)
                            }))
                            .flex()
                            .flex_row()
                            .items_center()
                            .rounded(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.radius)
                            }))
                            .border(Property::from_signal(trigger_visual, |v| {
                                AbsoluteLength::from(v.border_width)
                            }))
                            .border_style(Property::from_signal(trigger_visual, |v| v.border_style))
                            .border_fill(Property::from_signal(trigger_visual, |v| {
                                v.border_fill.clone()
                            }))
                            .bg(Property::from_signal(trigger_visual, |v| {
                                Background::Fixed(v.bg.clone())
                            }))
                            .opacity(Property::from_signal(trigger_visual, |v| v.opacity))
                            .outline_style(Property::from_signal(trigger_visual, |v| v.outline.0))
                            .outline_width(Property::from_signal(trigger_visual, |v| v.outline.1))
                            .outline_offset(Property::from_signal(trigger_visual, |v| v.outline.2))
                            .outline_color(Property::from_signal(trigger_visual, |v| v.outline.3))
                            .on_hover(move |entered, cx| cx.set(hovered, entered))
                            .child(main_area);

                        trigger = trigger
                            .keyed_children(ListItems::from(clear_keys), {
                                let state = state.clone();
                                let on_change = on_change.clone();
                                let icons = icons.clone();
                                move |_: SharedString| {
                                    let state = state.clone();
                                    let on_change = on_change.clone();
                                    let icons = icons.clone();
                                    solor::component(move |cx| {
                                        let clear_hov = cx.signal(false);
                                        let clear_focus = FocusHandle::new();
                                        let clear_focus_vis = cx.signal(false);
                                        let bg = cx
                                            .derived(move |r| {
                                                let v = r.read(trigger_visual)?;
                                                Ok(if *r.read(clear_hov)? {
                                                    v.clear_hover_bg.clone()
                                                } else {
                                                    Fill::from(Rgba::new(0, 0, 0, 0))
                                                })
                                            })
                                            .expect("clear bg");
                                        let fg = cx
                                            .derived(move |r| {
                                                let v = r.read(trigger_visual)?;
                                                Ok(if *r.read(clear_hov)? {
                                                    v.clear_hover_fg
                                                } else {
                                                    v.clear_fg
                                                })
                                            })
                                            .expect("clear fg");
                                        let ring = cx
                                            .derived(move |r| {
                                                let v = r.read(trigger_visual)?;
                                                Ok(if *r.read(clear_focus_vis)? {
                                                    focus_ring(
                                                        true,
                                                        false,
                                                        &crate::style::Resolved::Value(
                                                            v.clear_hover_fg,
                                                        ),
                                                    )
                                                } else {
                                                    (
                                                        BorderStyle::None,
                                                        px(0.0).into(),
                                                        px(0.0).into(),
                                                        Rgba::new(0, 0, 0, 0),
                                                    )
                                                })
                                            })
                                            .expect("clear ring");

                                        div()
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(Property::from_signal(trigger_visual, |v| {
                                                AbsoluteLength::from(v.clear_radius)
                                            }))
                                            .bg(Property::from_signal(bg, |f| {
                                                Background::Fixed(f.clone())
                                            }))
                                            .outline_style(Property::from_signal(ring, |o| o.0))
                                            .outline_width(Property::from_signal(ring, |o| o.1))
                                            .outline_offset(Property::from_signal(ring, |o| o.2))
                                            .outline_color(Property::from_signal(ring, |o| o.3))
                                            .cursor(Cursor::Pointer)
                                            .role(Role::Button)
                                            .label(SharedString::from("Clear date"))
                                            .tab_stop(true)
                                            .track_focus(clear_focus)
                                            .on_focus_visible(move |vis, cx| {
                                                cx.set(clear_focus_vis, vis)
                                            })
                                            .on_hover(move |entered, cx| cx.set(clear_hov, entered))
                                            .on_click(move |cx| {
                                                state.clear(cx)?;
                                                if let Some(cb) = &on_change {
                                                    cb(CalendarSelection::None, cx)?;
                                                }
                                                Ok(())
                                            })
                                            .child(icons.resolve(BuiltinIcon::Clear).render(
                                                &IconContext {
                                                    size: Property::from(px(12.0)),
                                                    color: fg,
                                                },
                                                cx,
                                            ))
                                    })
                                    .into_element()
                                }
                            })
                            .child(chevron_el);

                        trigger
                    })
                }
            },
            move |pop: PopoverTrigger| {
                let mut cal = Calendar::new(state.clone())
                    .variant("plain")
                    .selection_mode(SelectionModeInput(selection_mode))
                    .today(today)
                    .locale(locale.clone())
                    .show_outside_days(show_outside_days)
                    .show_today_button(show_today_button)
                    .show_clear_button(show_clear_button)
                    .on_change({
                        let on_change = on_change.clone();
                        let pop = pop.clone();
                        move |sel, cx| {
                            if let Some(cb) = &on_change {
                                cb(sel, cx)?;
                            }
                            if close_on_select && sel.is_complete() {
                                pop.close(cx)?;
                            }
                            Ok(())
                        }
                    });
                if let Some(fw) = first_weekday {
                    cal = cal.first_weekday(fw);
                }
                if let Some(min_d) = min_date {
                    cal = cal.min_date(min_d);
                }
                if let Some(max_d) = max_date {
                    cal = cal.max_date(max_d);
                }
                if let Some(pred) = &date_enabled {
                    let pred = Rc::clone(pred);
                    cal = cal.date_enabled(move |d| pred(d));
                }
                if let Some(lbl) = &day_label {
                    let lbl = Rc::clone(lbl);
                    cal = cal.day_label(move |d| lbl(d));
                }
                cal
            },
        )
        .placement(self.placement)
        .alignment(self.alignment)
        .max_width(px(360.0))
        .max_height(px(460.0))
        .close_on_escape(true)
        .close_on_outside_click(true)
        .dynamic_style(popup_dynamic_style);

        if let Some(open_sig) = self.open {
            popover = popover.open(open_sig);
        }
        let user_open_change = self.on_open_change;
        popover = popover.on_open_change(move |is_open, cx| {
            if !is_open
                && state_for_close.cancel_incomplete_selection(cx)?
                && let Some(cb) = &on_change_for_close
            {
                cb(CalendarSelection::None, cx)?;
            }
            if let Some(cb) = &user_open_change {
                cb(is_open, cx)?;
            }
            Ok(())
        });

        popover
    }
}
