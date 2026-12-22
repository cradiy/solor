//! Accessible, roving-focus [`RadioGroup`] and [`RadioOption`] form selection widgets.
use std::{rc::Rc, time::Duration};

use crate::{Interactive, Pressable, RovingFocus, RovingItem, RovingOrientation};
use anyhow::Result;
use solor::{
    Context, Div, FocusHandle, IntoElement, ReadContext, Render, SharedString, Signal, Styled,
    Transition, TransitionProperty, div,
    layout::Size,
    px,
    semantics::{Checked, Orientation, Role},
    style::{Background, BorderStyle, Property, StyleRefinement},
    text,
};

use super::{interaction::LazyFeedback, shared::attach_glass_cap};
use crate::{
    appearance::{RadioSpec, RadioState, RadioStyle, WidgetThemeRuntime, resolve_widget_theme},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type RadioStyleFn = Rc<dyn Fn(&mut RadioStyle, RadioState)>;
type RadioStyleCxFn = Rc<dyn Fn(&mut RadioStyle, RadioState, &ReadContext<'_>) -> Result<()>>;
type RadioDecoratorFn = Box<dyn FnOnce(Div, &mut Context<'_>) -> Div>;

/// Option entry displayed within a [`RadioGroup`].
#[derive(Clone, Debug, PartialEq)]
pub struct RadioOption {
    /// Value emitted by `on_change` and matched against the active selection.
    pub value: SharedString,
    /// Visible and accessible label for this choice.
    pub label: Property<SharedString>,
    /// Disables interaction and navigation for this individual option.
    pub disabled: bool,
}

impl RadioOption {
    /// Creates an enabled radio option with `value` and display `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Marks this individual option as disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone)]
enum SelectionSource {
    Fixed(Option<SharedString>),
    Signal(Signal<Option<SharedString>>),
    Property(Property<Option<SharedString>>),
    ValueSignal(Signal<SharedString>),
    ValueProperty(Property<SharedString>),
}

/// Reactive optional radio selection passed to [`RadioGroup::new`].
#[derive(Clone)]
pub struct RadioSelection(SelectionSource);

impl RadioSelection {
    fn read(&self, r: &ReadContext<'_>) -> Result<Option<SharedString>> {
        match &self.0 {
            SelectionSource::Fixed(value) => Ok(value.clone()),
            SelectionSource::Signal(sig) => Ok(r.read(*sig)?.clone()),
            SelectionSource::Property(prop) => Ok(r.read_prop(prop)?),
            SelectionSource::ValueSignal(sig) => Ok(Some(r.read(*sig)?.clone())),
            SelectionSource::ValueProperty(prop) => Ok(Some(r.read_prop(prop)?)),
        }
    }

    fn write(&self, value: SharedString, cx: &mut Context<'_>) {
        match &self.0 {
            SelectionSource::Signal(sig) => {
                let _ = cx.set(*sig, Some(value));
            }
            SelectionSource::ValueSignal(sig) => {
                let _ = cx.set(*sig, value);
            }
            SelectionSource::Fixed(_)
            | SelectionSource::Property(_)
            | SelectionSource::ValueProperty(_) => {}
        }
    }
}

/// Conversions into a reactive [`RadioSelection`] accepted by [`RadioGroup::new`].
pub trait IntoRadioSelection {
    /// Converts `self` into a reactive optional selection value.
    fn into_radio_selection(self) -> RadioSelection;
}

impl IntoRadioSelection for RadioSelection {
    fn into_radio_selection(self) -> RadioSelection {
        self
    }
}

impl IntoRadioSelection for Option<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self))
    }
}

impl IntoRadioSelection for Option<&'static str> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoRadioSelection for Option<String> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(self.map(SharedString::from)))
    }
}

impl IntoRadioSelection for Signal<Option<SharedString>> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Signal(self))
    }
}

impl IntoRadioSelection for Property<Option<SharedString>> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Property(self))
    }
}

impl IntoRadioSelection for SharedString {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(self)))
    }
}

impl IntoRadioSelection for &str {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(SharedString::from(
            self.to_owned(),
        ))))
    }
}

impl IntoRadioSelection for String {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::Fixed(Some(SharedString::from(self))))
    }
}

impl IntoRadioSelection for Signal<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::ValueSignal(self))
    }
}

impl IntoRadioSelection for Property<SharedString> {
    fn into_radio_selection(self) -> RadioSelection {
        RadioSelection(SelectionSource::ValueProperty(self))
    }
}

/// Accessible mutually-exclusive selection group using single-Tab-stop roving keyboard focus.
pub struct RadioGroup {
    options: Vec<RadioOption>,
    selected: RadioSelection,
    accessible_label: Option<Property<SharedString>>,
    horizontal: bool,
    disabled: Property<bool>,
    invalid: Property<bool>,
    on_change: Option<ChangeCallback>,
    variant: Option<String>,
    size: ControlSize,
    focus_handles: Vec<Option<FocusHandle>>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<RadioStyleFn>,
    style_cx_override: Option<RadioStyleCxFn>,
    decorator: Option<RadioDecoratorFn>,
}

impl RadioGroup {
    /// Creates a radio group presenting `options` bound to `selected`.
    pub fn new(
        options: impl IntoIterator<Item = RadioOption>,
        selected: impl IntoRadioSelection,
    ) -> Self {
        let options: Vec<RadioOption> = options.into_iter().collect();
        let focus_handles = vec![None; options.len()];
        Self {
            options,
            selected: selected.into_radio_selection(),
            accessible_label: None,
            horizontal: false,
            disabled: false.into(),
            invalid: false.into(),
            on_change: None,
            variant: None,
            size: ControlSize::Md,
            focus_handles,
            transition_duration: Duration::from_millis(140),
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
        }
    }

    /// Sets the callback invoked when clicking or arrow-navigating selects an option value.
    pub fn on_change(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Arranges radio options horizontally (`true`) instead of vertically (`false`, the default).
    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    /// Disables all options within the group.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Marks the radio group as invalid (for example after form validation fails).
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Sets an accessible group label on the [`Role::Group`] container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Selects a named variant (such as `"invalid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Attaches an explicit [`FocusHandle`] for a specific option index (useful for tests/focus calls).
    pub fn option_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the visual transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes each option's resolved [`RadioStyle`] based on its live [`RadioState`].
    pub fn style_with(mut self, f: impl Fn(&mut RadioStyle, RadioState) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes each option's resolved [`RadioStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut RadioStyle, RadioState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the radio group's root [`Div`].
    pub fn decorate(mut self, f: impl FnOnce(Div, &mut Context<'_>) -> Div + 'static) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for RadioGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for RadioGroup {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let variant: Option<Rc<str>> = self.variant.map(Rc::from);
        let size = self.size;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let selected_prop = self.selected;
        let selected_writer = selected_prop.clone();
        let selected_sig = cx
            .derived(move |r| selected_prop.read(r))
            .expect("radio selected signal");

        let group_disabled_prop = self.disabled;
        let group_disabled_sig = cx
            .derived({
                let group_disabled_prop = group_disabled_prop.clone();
                move |r| Ok(r.read_prop(&group_disabled_prop)?)
            })
            .expect("radio group disabled signal");

        let invalid_prop = self.invalid;
        let is_invalid = cx
            .derived(move |r| Ok(r.read_prop(&invalid_prop)?))
            .expect("radio invalid signal");

        let group_gap = cx
            .derived({
                let variant = variant.clone();
                let custom_style = custom_style.clone();
                let custom_style_cx = custom_style_cx.clone();
                move |r| {
                    let st = RadioState {
                        disabled: *r.read(group_disabled_sig)?,
                        invalid: *r.read(is_invalid)? || variant.as_deref() == Some("invalid"),
                        ..RadioState::default()
                    };
                    let spec = RadioSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut resolved = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.theme.radio_style(spec, st),
                        None => RadioStyle::unstyled(spec, st),
                    };
                    if let Some(f) = &custom_style {
                        f(&mut resolved, st);
                    }
                    if let Some(f) = &custom_style_cx {
                        f(&mut resolved, st, r)?;
                    }
                    Ok(resolved.group_gap)
                }
            })
            .expect("radio group gap signal");

        let first_enabled = self
            .options
            .iter()
            .position(|opt| !opt.disabled)
            .unwrap_or(0);
        let fallback_active = cx.signal(first_enabled);
        let option_meta: Rc<[(SharedString, bool)]> = self
            .options
            .iter()
            .map(|opt| (opt.value.clone(), opt.disabled))
            .collect();

        let effective_active = cx
            .derived({
                let option_meta = Rc::clone(&option_meta);
                move |r| {
                    let current = r.read(selected_sig)?;
                    if let Some(val) = current.as_ref()
                        && let Some(idx) = option_meta
                            .iter()
                            .position(|(opt_val, opt_disabled)| !*opt_disabled && opt_val == val)
                    {
                        return Ok(idx);
                    }
                    let fb = *r.read(fallback_active)?;
                    if option_meta.get(fb).is_some_and(|(_, dis)| !*dis) {
                        return Ok(fb);
                    }
                    Ok(option_meta.iter().position(|(_, dis)| !*dis).unwrap_or(0))
                }
            })
            .expect("radio effective active index signal");

        let on_change = self.on_change;
        let roving = RovingFocus::new(effective_active, {
            let option_meta = Rc::clone(&option_meta);
            let on_change = on_change.clone();
            let selected_writer = selected_writer.clone();
            move |target_index, cx| {
                cx.set(fallback_active, target_index)?;
                if *cx.read(group_disabled_sig)? {
                    return Ok(());
                }
                let Some((val, opt_disabled)) = option_meta.get(target_index) else {
                    return Ok(());
                };
                if *opt_disabled {
                    return Ok(());
                }
                let already = cx.read(selected_sig)?.as_ref() == Some(val);
                if !already {
                    selected_writer.write(val.clone(), cx);
                    if let Some(cb) = &on_change {
                        cb(val.clone(), cx)?;
                    }
                }
                Ok(())
            }
        })
        .orientation(RovingOrientation::Both)
        .loop_navigation(true)
        .home_end(true);

        let (initial_reduced_motion, initial_touch) = theme_runtime
            .and_then(|rt| {
                cx.read(rt.state_signal())
                    .ok()
                    .map(|s| (s.reduced_motion, s.touch_min_target))
            })
            .unwrap_or((false, px(44.0)));
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };
        let timing = Transition::new(timing_duration).ease_out();

        let mut container = div()
            .flex()
            .when(self.horizontal, |d| d.flex_row().items_center())
            .when(!self.horizontal, |d| d.flex_col().items_start())
            .bind_base_style(group_gap, true, |&g, s| s.gap(g))
            .role(Role::Group)
            .orientation(if self.horizontal {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            });

        if let Some(a11y_label) = self.accessible_label {
            container = container.label(a11y_label);
        }

        for (index, option) in self.options.into_iter().enumerate() {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let opt_value = option.value;
            let opt_disabled = option.disabled;
            let item_disabled_prop: Property<bool> = if opt_disabled {
                true.into()
            } else {
                group_disabled_prop.clone()
            };
            let item_disabled_sig = cx
                .derived({
                    let item_disabled_prop = item_disabled_prop.clone();
                    move |r| Ok(r.read_prop(&item_disabled_prop)?)
                })
                .expect("radio item disabled signal");

            let is_selected = cx
                .derived({
                    let opt_value = opt_value.clone();
                    move |r| Ok(r.read(selected_sig)?.as_ref() == Some(&opt_value))
                })
                .expect("radio item selected signal");

            let visual = cx
                .derived({
                    let variant = variant.clone();
                    let custom_style = custom_style.clone();
                    let custom_style_cx = custom_style_cx.clone();
                    move |r| {
                        let disabled = *r.read(item_disabled_sig)?;
                        let st = RadioState {
                            selected: *r.read(is_selected)?,
                            hovered: !disabled && *r.read(hovered)?,
                            pressed: !disabled && *r.read(pressed)?,
                            focused: !disabled && *r.read(focus_visible)?,
                            invalid: *r.read(is_invalid)? || variant.as_deref() == Some("invalid"),
                            disabled,
                        };
                        let spec = RadioSpec {
                            variant: variant.as_deref(),
                            size,
                        };
                        let (mut resolved, reduced) = match theme_runtime {
                            Some(rt) => {
                                let state = r.read(rt.state_signal())?;
                                (state.theme.radio_style(spec, st), state.reduced_motion)
                            }
                            None => (RadioStyle::unstyled(spec, st), false),
                        };
                        if reduced {
                            resolved.feedback.animations_enabled = false;
                        }
                        if disabled {
                            resolved.feedback.state_opacity = 0.0;
                            resolved.feedback.ripple = None;
                        }
                        if let Some(f) = &custom_style {
                            f(&mut resolved, st);
                        }
                        if let Some(f) = &custom_style_cx {
                            f(&mut resolved, st, r)?;
                        }
                        Ok(resolved)
                    }
                })
                .expect("radio item visual signal");

            let feedback = LazyFeedback::new(cx);

            let indicator = div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink(0.0)
                .bind_base_style(visual, true, |v, s| {
                    s.w(v.indicator_size)
                        .h(v.indicator_size)
                        .rounded(v.indicator_radius)
                        .bg(Background::Fixed(v.indicator_bg.clone()))
                        .border(v.indicator_border_width)
                        .border_style(if v.indicator_border_width.get() > 0.0 {
                            v.indicator_border_style
                        } else {
                            BorderStyle::None
                        })
                        .border_color(v.indicator_border_color)
                        .shadow(v.indicator_shadows.clone())
                        .outline_style(v.focus_ring.style)
                        .outline_width(v.focus_ring.width)
                        .outline_offset(v.focus_ring.offset)
                        .outline_color(v.focus_ring.color)
                })
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                );
            let indicator = feedback
                .attach(
                    indicator,
                    visual,
                    |v| v.feedback,
                    move |cx| Ok(*cx.read(pressed)?),
                    cx,
                )
                .child_when(is_selected, move || {
                    div().bind_base_style(visual, true, |v, s| {
                        s.w(v.dot_size)
                            .h(v.dot_size)
                            .rounded(px(999.0))
                            .bg(Background::Fixed(v.dot_bg.clone()))
                    })
                });
            let indicator = attach_glass_cap(
                indicator,
                visual,
                |v| v.cap_backdrop.as_ref(),
                pressed,
                item_disabled_sig,
                initial_reduced_motion,
                cx,
            );

            let press_behavior = Pressable::new({
                let on_change = on_change.clone();
                let opt_value = opt_value.clone();
                let selected_writer = selected_writer.clone();
                move |cx| {
                    if *cx.read(item_disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(fallback_active, index)?;
                    let already = cx.read(selected_sig)?.as_ref() == Some(&opt_value);
                    if !already {
                        selected_writer.write(opt_value.clone(), cx);
                        if let Some(cb) = &on_change {
                            cb(opt_value.clone(), cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(item_disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let mut label_el = text(option.label.clone()).bind_base_style(visual, true, |v, s| {
                s.text_color(v.label_color)
                    .text_size(v.label_size)
                    .font_weight(v.label_weight)
            });
            label_el.style().refine_text(&self.user_style);

            let item_row = div()
                .flex()
                .flex_row()
                .flex_shrink(0.0)
                .items_center()
                .bind_base_style(visual, true, |v, s| {
                    s.gap(v.item_gap)
                        .py(v.item_padding_y)
                        .opacity(v.opacity)
                        .cursor(v.cursor)
                })
                .transition([TransitionProperty::Opacity], timing)
                .role(Role::Radio)
                .checked(Property::from_signal(is_selected, |s| Checked::from(*s)))
                .label(option.label)
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .pressable(press_behavior)
                .on_pointer_down(move |event, cx| {
                    if event.is_primary_action() {
                        let spec = cx.read(visual)?.feedback;
                        feedback.begin(spec, None, cx)?;
                    }
                    Ok(())
                })
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false))
                .child(indicator)
                .child(label_el);

            container = container.child(item_row);
        }

        if let Some(decorator) = self.decorator {
            container = decorator(container, cx);
        }
        container.style().refine(&self.user_style);
        container
    }
}
