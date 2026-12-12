//! Highly customizable [`Button`] widget built on Solor primitives and [`WidgetTheme`].
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AnyElement, Context, Div, FocusHandle, IntoElement, ReadContext, Render, SharedString, Signal,
    StyleRefinement, Styled, Transition, TransitionProperty, div, layout::Size, px,
    semantics::Role, style::Property, text,
};

use super::interaction::LazyFeedback;
use crate::{
    Interactive, Pressable,
    appearance::{
        ButtonSpec, ButtonState, ButtonStyle, DEFAULT_TRANSITION_DURATION, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type KeyDownCallback =
    Rc<dyn Fn(&solor::keyboard::KeyEvent, &mut solor::keyboard::KeyDownContext<'_>) -> Result<()>>;
type StyleCustomizer = Rc<dyn Fn(&mut ButtonStyle, ButtonState, &ReadContext<'_>) -> Result<()>>;
type ButtonDecorator = Box<dyn FnOnce(Div, Signal<ButtonState>, &mut Context<'_>) -> Div>;

/// Interactive button widget supporting zero-theme unstyled rendering, direct [`solor::Styled`]
/// overrides, state-aware [`.style_with`](Self::style_with) / [`.style_with_cx`](Self::style_with_cx)
/// customization, [`.decorate`](Self::decorate) chrome hooks, and pluggable [`crate::WidgetTheme`] packs.
pub struct Button {
    label: Property<SharedString>,
    accessible_label: Option<Property<SharedString>>,
    on_press: Option<PressCallback>,
    on_key_down: Option<KeyDownCallback>,
    expanded: Option<Property<bool>>,
    variant: Option<SharedString>,
    size: ControlSize,
    disabled: Property<bool>,
    selected: Property<bool>,
    full_width: bool,
    auto_focus: bool,
    default_action: bool,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<ButtonDecorator>,
    icon: Option<IconSource>,
    suffix_icon: Option<IconSource>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
}

impl Button {
    /// Creates a new button displaying `label`.
    pub fn new(label: impl Into<Property<SharedString>>) -> Self {
        Self {
            label: label.into(),
            accessible_label: None,
            on_press: None,
            on_key_down: None,
            expanded: None,
            variant: None,
            size: ControlSize::Md,
            disabled: false.into(),
            selected: false.into(),
            full_width: false,
            auto_focus: false,
            default_action: false,
            focus_handle: None,
            transition_duration: DEFAULT_TRANSITION_DURATION,
            theme: None,
            user_style: None,
            style_customizer: None,
            decorator: None,
            icon: None,
            suffix_icon: None,
            leading: None,
            trailing: None,
        }
    }

    /// Sets the activation handler invoked on pointer click, Enter/Space key press, or semantic click.
    pub fn on_press(mut self, callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_press = Some(Rc::new(callback));
        self
    }

    /// Selects a named variant interpreted by the active [`crate::WidgetTheme`]
    /// (for example `"primary"`, `"secondary"`, `"dashed"`, `"text"`, `"link"`, `"destructive"`,
    /// or Material 3 variants like `"filled"`, `"tonal"`, `"elevated"`, `"outlined"`, `"fab"`, `"icon"`).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Convenience shorthand for `.variant("primary")`.
    pub fn primary(self) -> Self {
        self.variant("primary")
    }

    /// Convenience shorthand for `.variant("secondary")`.
    pub fn secondary(self) -> Self {
        self.variant("secondary")
    }

    /// Convenience shorthand for `.variant("destructive")`.
    pub fn destructive(self) -> Self {
        self.variant("destructive")
    }

    /// Convenience shorthand for `.variant("text")`.
    pub fn ghost(self) -> Self {
        self.variant("text")
    }

    /// Selects a preset control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Binds an explicit accessible label (recommended for icon-only buttons).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Controls whether the button ignores pointer, keyboard, and semantic activation.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Drives the selected/toggled state for toggleable or segmented buttons.
    pub fn selected(mut self, selected: impl Into<Property<bool>>) -> Self {
        self.selected = selected.into();
        self
    }

    /// Expands the button width to fill its parent container (`100%`).
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Marks this button as the explicit default confirm action inside a [`super::Dialog`] or [`super::Drawer`].
    pub fn default_action(mut self, is_default: bool) -> Self {
        self.default_action = is_default;
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the property transition duration (`Duration::ZERO` disables transitions).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`ButtonStyle`] per interaction state in pure Rust.
    ///
    /// Runs after the active theme resolves its defaults (or unstyled defaults when no theme is
    /// provided), allowing arbitrary per-state and per-part (`label_*`, `icon_*`, `feedback`,
    /// `radius`, `bg`, `border_*`, `shadows`, etc.) edits.
    pub fn style_with(
        mut self,
        customize: impl Fn(&mut ButtonStyle, ButtonState) + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(move |style, state, _| {
            customize(style, state);
            Ok(())
        }));
        self
    }

    /// Reactive variant of [`Self::style_with`] that can also read external [`Signal`]s via [`ReadContext`].
    pub fn style_with_cx(
        mut self,
        customize: impl Fn(&mut ButtonStyle, ButtonState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the button's root `Div`.
    ///
    /// Useful for custom shaders, backdrop glass effects, bespoke overlays, or canvas painting.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Signal<ButtonState>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }

    /// Places a configurable icon before the label.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Places a configurable prefix icon before the label (alias for [`Self::icon`]).
    pub fn prefix_icon(self, icon: impl Into<IconSource>) -> Self {
        self.icon(icon)
    }

    /// Places a configurable suffix icon after the label.
    pub fn suffix_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.suffix_icon = Some(icon.into());
        self
    }

    /// Places custom element content before the icon and label.
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_element());
        self
    }

    /// Places custom element content after the label.
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_element());
        self
    }

    pub(crate) fn expanded(mut self, expanded: impl Into<Property<bool>>) -> Self {
        self.expanded = Some(expanded.into());
        self
    }

    pub(crate) fn on_key_down(
        mut self,
        handler: impl Fn(
            &solor::keyboard::KeyEvent,
            &mut solor::keyboard::KeyDownContext<'_>,
        ) -> Result<()>
        + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(handler));
        self
    }

    /// Requests focus for this button when its enclosing view or modal overlay mounts.
    pub fn auto_focus(mut self, enabled: bool) -> Self {
        self.auto_focus = enabled;
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

impl Render for Button {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        if let Some(registry) = cx.use_context::<super::dialog::DialogDefaultActionRegistry>()
            && let Some(on_press) = &self.on_press
        {
            let priority = if self.default_action {
                4
            } else {
                match self.variant.as_deref() {
                    Some("primary" | "filled") => 3,
                    Some("destructive") => 2,
                    _ => 1,
                }
            };
            registry.register(priority, self.disabled.clone(), Rc::clone(on_press));
        }

        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let initial_disabled = self.disabled.read_in(cx).unwrap_or(false);
        let initial_selected = self.selected.read_in(cx).unwrap_or(false);
        let label_prop = self.label;
        let label_is_dynamic = label_prop.is_signal();
        let initial_has_label = !label_prop
            .read_in(cx)
            .map(|s| s.is_empty())
            .unwrap_or(false);
        let has_icon = self.icon.is_some() || self.suffix_icon.is_some();

        let interaction = cx.signal(ButtonState {
            disabled: initial_disabled,
            selected: initial_selected,
            ..ButtonState::default()
        });

        let variant = self.variant;
        let size = self.size;
        let full_width = self.full_width;
        let default_action = self.default_action;
        let disabled_prop = self.disabled;
        let selected_prop = self.selected;
        let style_customizer = self.style_customizer;

        let visual = cx
            .derived({
                let variant = variant.clone();
                let label_prop = label_prop.clone();
                let disabled_prop = disabled_prop.clone();
                let selected_prop = selected_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let disabled = r.read_prop(&disabled_prop)?;
                    let selected = r.read_prop(&selected_prop)?;
                    let has_label = !r.read_prop(&label_prop)?.is_empty();
                    let raw = *r.read(interaction)?;
                    let state = ButtonState {
                        hovered: !disabled && raw.hovered,
                        pressed: !disabled && raw.pressed,
                        focused: !disabled && raw.focused,
                        selected,
                        disabled,
                    };
                    let spec = ButtonSpec {
                        variant: variant.as_deref(),
                        size,
                        full_width,
                        default_action,
                        has_label,
                        has_icon,
                    };
                    let mut style = if let Some(rt) = theme_runtime {
                        let theme_state = r.read(rt.state_signal())?;
                        let mut s = theme_state.theme.button_style(spec, state);
                        if theme_state.reduced_motion || disabled {
                            s.feedback.animations_enabled = false;
                        }
                        s
                    } else {
                        ButtonStyle::unstyled(spec, state)
                    };
                    if let Some(custom) = &style_customizer {
                        custom(&mut style, state, r)?;
                    }
                    Ok(style)
                }
            })
            .expect("button visual signal");

        let (initial_reduced_motion, initial_touch, initial_theme) = match theme_runtime {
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
        let initial_style = cx.read(visual).expect("button initial style").clone();
        let timing_duration = if initial_reduced_motion {
            Duration::ZERO
        } else {
            self.transition_duration
        };

        let needs_feedback = theme_runtime.is_some()
            || style_customizer.is_some()
            || initial_style.feedback.ripple.is_some()
            || initial_style.feedback.has_state_layer();
        let feedback = needs_feedback.then(|| LazyFeedback::new(cx));

        let on_press = self.on_press.unwrap_or_else(|| Rc::new(|_| Ok(())));
        let press_behavior =
            Pressable::new(move |cx| on_press(cx)).on_pressed_change(move |is_pressed, cx| {
                let mut next = *cx.read(interaction)?;
                next.pressed = is_pressed;
                cx.set(interaction, next)
            });

        let a11y_label = self.accessible_label.unwrap_or_else(|| label_prop.clone());

        let mut node = div()
            .bind_base_style(visual, true, move |v, s| v.apply_root(s, full_width))
            .role(Role::Button)
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d));

        let user_style = self.user_style;
        if let Some(ref user_style) = user_style {
            node.style().refine(user_style);
        }

        if !timing_duration.is_zero() {
            let timing = Transition::new(timing_duration).ease_out();
            let shape_timing = initial_style.shape_transition.unwrap_or(timing);
            node = node
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::BoxShadow,
                        TransitionProperty::Opacity,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                )
                .transition(TransitionProperty::BorderRadius, shape_timing);
        }

        if let Some(expanded) = self.expanded {
            node = node.expanded(expanded);
        }

        if let Some(fb) = &feedback {
            let fb_down = fb.clone();
            node = node.on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    let spec = cx.read(visual)?.feedback;
                    fb_down.begin(spec, Some(event.local_position()), cx)?;
                }
                Ok(())
            });
            node = fb.attach(
                node,
                visual,
                |s| s.feedback,
                move |cx| Ok(cx.read(interaction)?.pressed),
                cx,
            );
        }

        if self.on_key_down.is_some() || feedback.is_some() {
            let on_key_down = self.on_key_down;
            let fb_key = feedback.clone();
            node = node.on_key_down(move |event, cx| {
                if let Some(handler) = &on_key_down {
                    handler(event, cx)?;
                }
                if let Some(fb) = &fb_key
                    && !event.repeat
                    && !event.modifiers.alt
                    && !event.modifiers.control
                    && !event.modifiers.meta
                    && matches!(
                        event.key,
                        solor::keyboard::Key::Space | solor::keyboard::Key::Enter
                    )
                {
                    let spec = cx.read(visual)?.feedback;
                    fb.begin(spec, None, cx)?;
                }
                Ok(())
            });
        }

        node = node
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

        if let Some(leading) = self.leading {
            node = node.child(leading);
        }

        let icon_cx = has_icon.then(|| {
            let icon_fg = cx
                .derived(move |r| Ok(r.read(visual)?.icon_color))
                .expect("button icon color");
            IconContext {
                size: Property::from_signal(visual, |v| v.icon_size.into()),
                color: icon_fg,
            }
        });

        if let (Some(icon), Some(icon_cx)) = (self.icon, icon_cx.as_ref()) {
            node = node.child(icon.render(icon_cx, cx));
        }

        if has_icon && label_is_dynamic {
            let show_label = cx
                .derived({
                    let label_prop = label_prop.clone();
                    move |r| Ok(!r.read_prop(&label_prop)?.is_empty())
                })
                .expect("button reactive label visibility");
            let label_user_style = user_style.clone();
            node = node.child_when(show_label, move || {
                let mut label_node = text(label_prop.clone())
                    .whitespace_nowrap()
                    .bind_base_style(visual, true, |v, s| v.apply_label(s));
                if let Some(ref user_style) = label_user_style {
                    label_node.style().refine_text(user_style);
                }
                label_node
            });
        } else if initial_has_label || label_is_dynamic || !has_icon {
            let mut label_node =
                text(label_prop)
                    .whitespace_nowrap()
                    .bind_base_style(visual, true, |v, s| v.apply_label(s));
            if let Some(ref user_style) = user_style {
                label_node.style().refine_text(user_style);
            }
            node = node.child(label_node);
        }

        if let (Some(suffix), Some(icon_cx)) = (self.suffix_icon, icon_cx.as_ref()) {
            node = node.child(suffix.render(icon_cx, cx));
        }

        if let Some(trailing) = self.trailing {
            node = node.child(trailing);
        }

        if let Some(handle) = self.focus_handle {
            node = node.track_focus(handle);
        }
        if self.auto_focus {
            node = node.auto_focus();
        }

        if let Some(theme) = initial_theme {
            let spec = ButtonSpec {
                variant: variant.as_deref(),
                size,
                full_width,
                default_action,
                has_label: initial_has_label,
                has_icon,
            };
            node = theme.decorate_button(node, spec, interaction, visual, cx);
        }
        if let Some(decorate) = self.decorator {
            node = decorate(node, interaction, cx);
        }

        node
    }
}
