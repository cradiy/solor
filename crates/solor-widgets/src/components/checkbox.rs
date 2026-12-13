//! Accessible, highly customizable [`Checkbox`] widget supporting checked, unchecked, and
//! indeterminate (`Mixed`) states.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    Context, Div, FocusHandle, IntoElement, ReadContext, Render, SharedString, Signal,
    StyleRefinement, Styled, Transition, TransitionProperty, div,
    layout::Size,
    px,
    semantics::{Checked, Role},
    style::Property,
    text,
};

use super::{interaction::LazyFeedback, shared::attach_glass_cap};
use crate::{
    Interactive, Pressable,
    appearance::{
        CheckboxSpec, CheckboxState, CheckboxStyle, DEFAULT_TRANSITION_DURATION,
        WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type StyleCustomizer =
    Rc<dyn Fn(&mut CheckboxStyle, CheckboxState, &ReadContext<'_>) -> Result<()>>;
type CheckboxDecorator =
    Box<dyn FnOnce(Div, Div, Signal<CheckboxState>, &mut Context<'_>) -> (Div, Div)>;

#[derive(Clone, Copy)]
enum CheckedWriter {
    Bool(Signal<bool>),
    Checked(Signal<Checked>),
}

impl CheckedWriter {
    fn write(self, next: bool, cx: &mut Context<'_>) {
        match self {
            Self::Bool(sig) => {
                let _ = cx.set(sig, next);
            }
            Self::Checked(sig) => {
                let _ = cx.set(sig, Checked::from(next));
            }
        }
    }
}

/// Checked state binding supporting automatic two-way updates when constructed from
/// [`Signal<bool>`] or [`Signal<Checked>`].
#[derive(Clone)]
pub struct CheckedBinding {
    prop: Property<Checked>,
    writer: Option<CheckedWriter>,
}

/// Conversions into a [`CheckedBinding`] accepted by [`Checkbox::new`].
pub trait IntoCheckedProperty {
    /// Converts `self` into a checked binding.
    fn into_checked_property(self) -> CheckedBinding;
}

impl IntoCheckedProperty for CheckedBinding {
    fn into_checked_property(self) -> CheckedBinding {
        self
    }
}

impl IntoCheckedProperty for Checked {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(self),
            writer: None,
        }
    }
}

impl IntoCheckedProperty for bool {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(Checked::from(self)),
            writer: None,
        }
    }
}

impl IntoCheckedProperty for Signal<Checked> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from(self),
            writer: Some(CheckedWriter::Checked(self)),
        }
    }
}

impl IntoCheckedProperty for Signal<bool> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: Property::from_signal(self, |value| Checked::from(*value)),
            writer: Some(CheckedWriter::Bool(self)),
        }
    }
}

impl IntoCheckedProperty for Property<Checked> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: self,
            writer: None,
        }
    }
}

impl IntoCheckedProperty for Property<bool> {
    fn into_checked_property(self) -> CheckedBinding {
        CheckedBinding {
            prop: self.map(Checked::from),
            writer: None,
        }
    }
}

/// Interactive checkbox supporting checked, unchecked, and indeterminate (`Mixed`) states,
/// direct [`solor::Styled`] overrides, [`.style_with`](Self::style_with) per-state/part
/// customization, [`.decorate`](Self::decorate) hooks, and pluggable [`crate::WidgetTheme`] packs.
pub struct Checkbox {
    checked: CheckedBinding,
    indeterminate: Property<bool>,
    invalid: Property<bool>,
    label: Option<Property<SharedString>>,
    label_visible: bool,
    accessible_label: Option<Property<SharedString>>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    variant: Option<SharedString>,
    size: ControlSize,
    icons: WidgetIcons,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<CheckboxDecorator>,
}

impl Checkbox {
    /// Creates a checkbox bound to `checked` (`bool`, `Checked`, or reactive signals/properties).
    pub fn new(checked: impl IntoCheckedProperty) -> Self {
        Self {
            checked: checked.into_checked_property(),
            indeterminate: false.into(),
            invalid: false.into(),
            label: None,
            label_visible: true,
            accessible_label: None,
            on_change: None,
            disabled: false.into(),
            variant: None,
            size: ControlSize::Md,
            icons: WidgetIcons::default(),
            focus_handle: None,
            transition_duration: DEFAULT_TRANSITION_DURATION,
            theme: None,
            user_style: None,
            style_customizer: None,
            decorator: None,
        }
    }

    /// Drives [`Checked::Mixed`] when `indeterminate` evaluates to `true`.
    pub fn indeterminate(mut self, indeterminate: impl Into<Property<bool>>) -> Self {
        self.indeterminate = indeterminate.into();
        self
    }

    /// Marks the checkbox invalid reactively.
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Sets the label displayed alongside the checkbox (and its default accessible name).
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Controls whether the visual label text is rendered (`true` by default).
    pub fn label_visible(mut self, visible: bool) -> Self {
        self.label_visible = visible;
        self
    }

    /// Sets an explicit accessible name for assistive technologies.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the callback invoked when the user activates the checkbox.
    pub fn on_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Controls whether the checkbox ignores user interaction.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Selects a named variant (such as `"invalid"` or a custom theme variant).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Overrides the [`WidgetIcons`] pack resolved for this checkbox.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the checkmark icon displayed when checked.
    pub fn check_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Check, icon);
        self
    }

    /// Overrides the dash icon displayed when indeterminate (`Mixed`).
    pub fn indeterminate_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icons.set(BuiltinIcon::Minus, icon);
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the visual transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`CheckboxStyle`] (indicator, mark, label, focus ring, feedback)
    /// per interaction state in pure Rust.
    pub fn style_with(
        mut self,
        customize: impl Fn(&mut CheckboxStyle, CheckboxState) + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(move |style, state, _| {
            customize(style, state);
            Ok(())
        }));
        self
    }

    /// Reactive variant of [`Self::style_with`] with access to [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        customize: impl Fn(&mut CheckboxStyle, CheckboxState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the checkbox's `(row, indicator)` nodes.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Div, Signal<CheckboxState>, &mut Context<'_>) -> (Div, Div) + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

impl Render for Checkbox {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let icons = resolve_icons(cx, &self.icons);
        let check_icon = icons.resolve(BuiltinIcon::Check);
        let mixed_icon = icons.resolve(BuiltinIcon::Minus);

        let interaction = cx.signal(CheckboxState::default());

        let CheckedBinding {
            prop: checked_prop,
            writer: checked_writer,
        } = self.checked;
        let indeterminate_prop = self.indeterminate;
        let effective_checked = cx
            .derived(move |r| {
                if r.read_prop(&indeterminate_prop)? {
                    Ok(Checked::Mixed)
                } else {
                    Ok(r.read_prop(&checked_prop)?)
                }
            })
            .expect("checkbox effective checked");

        let is_checked = cx
            .derived(move |r| Ok(*r.read(effective_checked)? == Checked::Checked))
            .expect("checkbox is_checked");
        let is_mixed = cx
            .derived(move |r| Ok(*r.read(effective_checked)? == Checked::Mixed))
            .expect("checkbox is_mixed");

        let variant = self.variant;
        let size = self.size;
        let disabled_prop = self.disabled;
        let invalid_prop = self.invalid;
        let style_customizer = self.style_customizer;

        let visual = cx
            .derived({
                let variant = variant.clone();
                let disabled_prop = disabled_prop.clone();
                let invalid_prop = invalid_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let disabled = r.read_prop(&disabled_prop)?;
                    let checked = *r.read(effective_checked)?;
                    let invalid =
                        r.read_prop(&invalid_prop)? || variant.as_deref() == Some("invalid");
                    let raw = *r.read(interaction)?;
                    let state = CheckboxState {
                        checked,
                        hovered: !disabled && raw.hovered,
                        pressed: !disabled && raw.pressed,
                        focused: !disabled && raw.focused,
                        invalid,
                        disabled,
                    };
                    let spec = CheckboxSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut style = if let Some(rt) = theme_runtime {
                        let ts = r.read(rt.state_signal())?;
                        let mut s = ts.theme.checkbox_style(spec, state);
                        if ts.reduced_motion || disabled {
                            s.feedback.animations_enabled = false;
                        }
                        s
                    } else {
                        CheckboxStyle::unstyled(spec, state)
                    };
                    if let Some(custom) = &style_customizer {
                        custom(&mut style, state, r)?;
                    }
                    Ok(style)
                }
            })
            .expect("checkbox visual");

        let (reduced_motion, initial_touch, initial_theme) = match theme_runtime {
            Some(rt) => cx
                .read(rt.state_signal())
                .map(|s| {
                    (
                        s.reduced_motion,
                        s.touch_min_target,
                        Some(Rc::clone(&s.theme)),
                    )
                })
                .unwrap_or((false, px(44.0), None)),
            None => (false, px(44.0), None),
        };
        let initial_style = cx.read(visual).expect("checkbox initial style").clone();
        let timing_duration = if reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };

        let needs_feedback = theme_runtime.is_some()
            || style_customizer.is_some()
            || initial_style.feedback.ripple.is_some()
            || initial_style.feedback.has_state_layer();
        let feedback = needs_feedback.then(|| LazyFeedback::new(cx));

        let mark_fg = cx
            .derived(move |r| Ok(r.read(visual)?.mark_color))
            .expect("checkbox mark_color");
        let mark_icon_cx = IconContext {
            size: Property::from_signal(visual, |v| v.mark_size.into()),
            color: mark_fg,
        };

        let mut indicator = div().bind_base_style(visual, true, |v, s| v.apply_indicator(s));
        if !timing_duration.is_zero() {
            let timing = Transition::new(timing_duration).ease_out();
            indicator = indicator.transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            );
        }
        if let Some(fb) = &feedback {
            indicator = fb.attach(
                indicator,
                visual,
                |s| s.feedback,
                move |cx| Ok(cx.read(interaction)?.pressed),
                cx,
            );
        }
        indicator = indicator
            .child_when(is_checked, {
                let mark_icon_cx = mark_icon_cx.clone();
                move || {
                    let check_icon = check_icon.clone();
                    let mark_icon_cx = mark_icon_cx.clone();
                    solor::component(move |cx| check_icon.render(&mark_icon_cx, cx))
                }
            })
            .child_when(is_mixed, move || {
                let mixed_icon = mixed_icon.clone();
                let mark_icon_cx = mark_icon_cx.clone();
                solor::component(move |cx| mixed_icon.render(&mark_icon_cx, cx))
            });

        let cap_pressed = cx
            .derived(move |r| Ok(r.read(interaction)?.pressed))
            .expect("checkbox cap pressed");
        let cap_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("checkbox cap disabled");
        indicator = attach_glass_cap(
            indicator,
            visual,
            |v| v.cap_backdrop.as_ref(),
            cap_pressed,
            cap_disabled,
            reduced_motion,
            cx,
        );

        let on_change = self.on_change;
        let dis_press = disabled_prop.clone();
        let press_behavior = Pressable::new(move |cx| {
            if dis_press.read_in(cx)? {
                return Ok(());
            }
            let current = *cx.read(effective_checked)?;
            let next = !matches!(current, Checked::Checked);
            if let Some(writer) = checked_writer {
                writer.write(next, cx);
            }
            if let Some(cb) = &on_change {
                cb(next, cx)?;
            }
            Ok(())
        })
        .on_pressed_change(move |is_pressed, cx| {
            let mut next = *cx.read(interaction)?;
            next.pressed = is_pressed;
            cx.set(interaction, next)
        });

        let a11y_label = self
            .accessible_label
            .or_else(|| self.label.clone())
            .unwrap_or_else(|| SharedString::from("").into());

        let mut node = div()
            .bind_base_style(visual, true, |v, s| v.apply_root(s))
            .role(Role::CheckBox)
            .checked(Property::from_signal(effective_checked, |c| *c))
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .pressable(press_behavior)
            .on_hover(move |entered, cx| {
                let mut next = *cx.read(interaction)?;
                next.hovered = entered;
                cx.set(interaction, next)
            })
            .on_focus_visible(move |visible, cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = visible;
                cx.set(interaction, next)
            })
            .on_blur(move |cx| {
                let mut next = *cx.read(interaction)?;
                next.focused = false;
                cx.set(interaction, next)
            });

        let user_style = self.user_style;
        if let Some(ref user_style) = user_style {
            node.style().refine(user_style);
        }
        if !timing_duration.is_zero() {
            node = node.transition(
                [TransitionProperty::Opacity],
                Transition::new(timing_duration).ease_out(),
            );
        }
        if let Some(fb) = feedback {
            node = node.on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    let spec = cx.read(visual)?.feedback;
                    fb.begin(spec, None, cx)?;
                }
                Ok(())
            });
        }

        if let Some(theme) = initial_theme {
            let spec = CheckboxSpec {
                variant: variant.as_deref(),
                size,
            };
            (node, indicator) =
                theme.decorate_checkbox(node, indicator, spec, interaction, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            (node, indicator) = decorate(node, indicator, interaction, cx);
        }

        node = node.child(indicator);

        if self.label_visible
            && let Some(label_prop) = self.label
        {
            let mut label_node =
                text(label_prop).bind_base_style(visual, true, |v, s| v.apply_label(s));
            if let Some(ref user_style) = user_style {
                label_node.style().refine_text(user_style);
            }
            node = node.child(label_node);
        }

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }

        node
    }
}
