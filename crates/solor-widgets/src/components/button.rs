//! Highly customizable [`Button`] widget built on Solor primitives and [`crate::WidgetTheme`].
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, FocusHandle, IntoElement, Length, Pixels,
    ReadContext, Render, Rgba, SharedString, Signal, StyleRefinement, Styled, Transition,
    TransitionProperty, div,
    layout::{Origin, Size},
    px,
    semantics::Role,
    style::{Overflow, PointerEvents, Property, Transform},
    text,
};

use super::{
    interaction::LazyFeedback,
    shared::{
        ButtonPullState, FrameClock, SPRING_BUTTON_PRESS_IN, SPRING_BUTTON_PRESS_OUT,
        SPRING_HOVER_X, SPRING_HOVER_Y, SpringState, cubic_bezier_1d,
    },
};
use crate::{
    Interactive, Pressable,
    appearance::{
        ButtonSpec, ButtonState, ButtonStyle, DEFAULT_TRANSITION_DURATION, WidgetThemeRuntime,
        color_mix, resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type PressCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;
type KeyDownCallback =
    Rc<dyn Fn(&solor::keyboard::KeyEvent, &mut solor::keyboard::KeyDownContext<'_>) -> Result<()>>;
type StyleCustomizer = Rc<dyn Fn(&mut ButtonStyle, ButtonState, &ReadContext<'_>) -> Result<()>>;
type ButtonDecorator = Box<dyn FnOnce(Div, Signal<ButtonState>, &mut Context<'_>) -> Div>;

struct ButtonJellyState {
    grow_x: SpringState,
    grow_y: SpringState,
    press: SpringState,
    pull: ButtonPullState,
    clock: FrameClock,
}

impl Default for ButtonJellyState {
    fn default() -> Self {
        Self {
            grow_x: SpringState::settled(0.0),
            grow_y: SpringState::settled(0.0),
            press: SpringState::settled(0.0),
            pull: ButtonPullState::default(),
            clock: FrameClock::default(),
        }
    }
}

const REVEAL_DURATION_SECS: f32 = 0.32;

fn length_px(len: Length, fallback: Pixels) -> f32 {
    match len {
        Length::Absolute(AbsoluteLength::Pixels(p)) => p.get(),
        _ => fallback.get(),
    }
}

fn circle_pad_px(v: &ButtonStyle, has_prefix_icon: bool) -> f32 {
    let h = length_px(v.height, px(36.0));
    let icon_sz = if has_prefix_icon {
        v.icon_size.get()
    } else {
        0.0
    };
    let border_w = if v.border_style == solor::style::BorderStyle::None {
        0.0
    } else {
        v.border_width.get()
    };
    ((h - icon_sz - 2.0 * border_w) * 0.5).max(0.0)
}

struct ButtonRevealState {
    linear: f32,
    last_eased: f32,
    clock: FrameClock,
}

struct RevealHandles {
    target_prop: Property<bool>,
    reveal_t: Signal<f32>,
    reveal_active: Signal<bool>,
    reveal_settled_for: Signal<bool>,
    reveal_needs_tick: Signal<bool>,
    measured_w: Rc<Cell<f32>>,
    state: Rc<RefCell<ButtonRevealState>>,
}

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
    popup_handoff: Option<Signal<(f32, f32, f32)>>,
    label_revealed: Option<Property<bool>>,
    reveal_keep_icon: bool,
    reveal_on_hover: bool,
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
            popup_handoff: None,
            label_revealed: None,
            reveal_keep_icon: true,
            reveal_on_hover: false,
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

    /// Drives `Draw::Group`-free trigger handoff `(visibility 0..=1, offset_x, offset_y)` for
    /// anchored morph/grow/stretch popups.
    pub(crate) fn popup_handoff(mut self, handoff: Signal<(f32, f32, f32)>) -> Self {
        self.popup_handoff = Some(handoff);
        self
    }

    /// Animates the button between a circular icon-only state and a pill with its label revealed.
    ///
    /// By default (`reveal_keep_icon(true)`), the leading icon stays anchored while the label and
    /// pill width smoothly expand or collapse. Pair with [`reveal_keep_icon(false)`](Self::reveal_keep_icon) to
    /// crossfade between the centered icon and the revealed text label.
    pub fn label_revealed(mut self, revealed: impl Into<Property<bool>>) -> Self {
        self.label_revealed = Some(revealed.into());
        self
    }

    /// Controls whether the leading icon remains visible when [`Self::label_revealed`] or
    /// [`Self::reveal_label_on_hover`] is active.
    pub fn reveal_keep_icon(mut self, keep: bool) -> Self {
        self.reveal_keep_icon = keep;
        self
    }

    /// Expands the button from a circular icon-only state to reveal its label while hovered,
    /// pressed, or keyboard-focused.
    ///
    /// Pair with [`Self::reveal_keep_icon`] to choose whether the leading icon remains visible
    /// alongside the label (`true`, default) or crossfades out (`false`). If
    /// [`Self::label_revealed`] is also set, the label is shown whenever either source is active.
    pub fn reveal_label_on_hover(mut self, enabled: bool) -> Self {
        self.reveal_on_hover = enabled;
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
        let has_prefix_icon = self.icon.is_some();
        let reveal_keep_icon = self.reveal_keep_icon;
        let disabled_prop = self.disabled;
        let interaction = cx.signal(ButtonState {
            disabled: initial_disabled,
            selected: initial_selected,
            ..ButtonState::default()
        });

        let reveal_target = match (self.reveal_on_hover, self.label_revealed) {
            (true, None) => {
                let disabled_prop = disabled_prop.clone();
                let sig = cx
                    .derived(move |r| {
                        let disabled = r.read_prop(&disabled_prop)?;
                        let raw = *r.read(interaction)?;
                        Ok(!disabled && (raw.hovered || raw.pressed || raw.focused))
                    })
                    .expect("button hover reveal target");
                Some(Property::from(sig))
            }
            (true, Some(ext)) => {
                let disabled_prop = disabled_prop.clone();
                let sig = cx
                    .derived(move |r| {
                        if r.read_prop(&ext)? {
                            return Ok(true);
                        }
                        let disabled = r.read_prop(&disabled_prop)?;
                        let raw = *r.read(interaction)?;
                        Ok(!disabled && (raw.hovered || raw.pressed || raw.focused))
                    })
                    .expect("button combined reveal target");
                Some(Property::from(sig))
            }
            (false, some_ext) => some_ext,
        };

        let reveal_handles = reveal_target.map(|target_prop| {
            let initial_revealed = target_prop.read_in(cx).unwrap_or(true);
            let initial_val = if initial_revealed { 1.0_f32 } else { 0.0_f32 };
            let reveal_t = cx.signal(initial_val);
            let reveal_active = cx.signal(false);
            let reveal_settled_for = cx.signal(initial_revealed);
            let measured_w = Rc::new(Cell::new(0.0_f32));
            let state = Rc::new(RefCell::new(ButtonRevealState {
                linear: initial_val,
                last_eased: initial_val,
                clock: FrameClock::default(),
            }));
            let reveal_needs_tick = cx
                .derived({
                    let target_prop = target_prop.clone();
                    move |r| {
                        let target = r.read_prop(&target_prop)?;
                        Ok(*r.read(reveal_active)? || target != *r.read(reveal_settled_for)?)
                    }
                })
                .expect("button reveal tick signal");
            RevealHandles {
                target_prop,
                reveal_t,
                reveal_active,
                reveal_settled_for,
                reveal_needs_tick,
                measured_w,
                state,
            }
        });
        let has_reveal = reveal_handles.is_some();

        let variant = self.variant;
        let size = self.size;
        let full_width = self.full_width;
        let default_action = self.default_action;
        let selected_prop = self.selected;
        let style_customizer = self.style_customizer;

        let cell = cx.text_cell_size();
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
                    if let Some(cell) = cell {
                        super::shared::fit_control_to_row(
                            cell,
                            &mut style.height,
                            &mut style.min_height,
                            &mut style.padding,
                        );
                    }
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
        let on_press_up = Rc::clone(&on_press);
        let press_behavior =
            Pressable::new(move |cx| on_press(cx)).on_pressed_change(move |is_pressed, cx| {
                let mut next = *cx.read(interaction)?;
                next.pressed = is_pressed;
                cx.set(interaction, next)
            });

        let jelly_pose = cx.signal((0.0_f32, 0.0_f32, 1.0_f32, 1.0_f32));
        let jelly_light = cx.signal((0.5_f32, 0.5_f32, 0.0_f32));
        let jelly_press_t = cx.signal(0.0_f32);
        let jelly_stack_z = cx.signal(0_i32);
        let jelly_active = cx.signal(false);
        let jelly_settled_for = cx.signal((false, false));
        let jelly_state = Rc::new(RefCell::new(ButtonJellyState::default()));

        let motion_fg = cx
            .derived({
                let variant = variant.clone();
                let label_prop = label_prop.clone();
                let disabled_prop = disabled_prop.clone();
                let selected_prop = selected_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let v = r.read(visual)?;
                    if v.backdrop.as_ref().and_then(|b| b.motion).is_none() {
                        return Ok((v.label_color, v.icon_color));
                    }
                    let press_t = r.read(jelly_press_t)?.clamp(0.0, 1.0);
                    let disabled = r.read_prop(&disabled_prop)?;
                    let selected = r.read_prop(&selected_prop)?;
                    let has_label = !r.read_prop(&label_prop)?.is_empty();
                    let raw = *r.read(interaction)?;
                    let spec = ButtonSpec {
                        variant: variant.as_deref(),
                        size,
                        full_width,
                        default_action,
                        has_label,
                        has_icon,
                    };
                    let resolve_pair = |pressed: bool| -> Result<(Rgba, Rgba)> {
                        let st = ButtonState {
                            hovered: !disabled && raw.hovered,
                            pressed: !disabled && pressed,
                            focused: !disabled && raw.focused,
                            selected,
                            disabled,
                        };
                        let mut s = if let Some(rt) = theme_runtime {
                            r.read(rt.state_signal())?.theme.button_style(spec, st)
                        } else {
                            ButtonStyle::unstyled(spec, st)
                        };
                        if let Some(custom) = &style_customizer {
                            custom(&mut s, st, r)?;
                        }
                        Ok((s.label_color, s.icon_color))
                    };
                    if press_t <= 0.001 {
                        resolve_pair(false)
                    } else if press_t >= 0.999 {
                        resolve_pair(true)
                    } else {
                        let (idle_lbl, idle_ico) = resolve_pair(false)?;
                        let (prs_lbl, prs_ico) = resolve_pair(true)?;
                        Ok((
                            color_mix(idle_lbl, prs_lbl, press_t),
                            color_mix(idle_ico, prs_ico, press_t),
                        ))
                    }
                }
            })
            .expect("button spring-coupled foreground colors");

        let has_backdrop = cx
            .derived(move |r| Ok(r.read(visual)?.backdrop.is_some()))
            .expect("button backdrop visibility");
        let jelly_needs_tick = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    if timing_duration.is_zero() || r.read_prop(&disabled_prop)? {
                        return Ok(false);
                    }
                    if r.read(visual)?
                        .backdrop
                        .as_ref()
                        .and_then(|b| b.motion)
                        .is_none()
                    {
                        return Ok(false);
                    }
                    let raw = *r.read(interaction)?;
                    let target = (raw.hovered || raw.pressed, raw.pressed);
                    Ok(*r.read(jelly_active)? || target != *r.read(jelly_settled_for)?)
                }
            })
            .expect("button jelly tick signal");

        let popup_handoff = self.popup_handoff;
        let fg_transform = cx
            .derived(move |r| {
                let (ox, oy) = match popup_handoff {
                    Some(sig) => {
                        let (_, x, y) = *r.read(sig)?;
                        (x, y)
                    }
                    None => (0.0, 0.0),
                };
                let v = r.read(visual)?;
                if let Some(bd) = &v.backdrop
                    && bd.motion.is_some()
                {
                    let (tx, ty, sx, sy) = *r.read(jelly_pose)?;
                    let total_x = tx + ox;
                    let total_y = ty + oy;
                    let has_tx = total_x.abs() >= 0.05 || total_y.abs() >= 0.05;
                    let has_sc = (sx - 1.0).abs() >= 1e-4 || (sy - 1.0).abs() >= 1e-4;
                    if has_tx || has_sc {
                        let fx = 1.0 + (sx - 1.0) * 0.85;
                        let fy = 1.0 + (sy - 1.0) * 0.85;
                        return Ok(Rc::from([
                            Transform::Translate(px(total_x).into(), px(total_y).into()),
                            Transform::Scale(fx, fy),
                        ]));
                    }
                    return Ok(Rc::from([]));
                }
                let base = v.foreground_transform();
                if ox.abs() >= 0.05 || oy.abs() >= 0.05 {
                    let mut combined = Vec::with_capacity(base.len() + 1);
                    combined.push(Transform::Translate(px(ox).into(), px(oy).into()));
                    combined.extend(base.iter().cloned());
                    return Ok(Rc::from(combined));
                }
                Ok(base)
            })
            .expect("button foreground transform");

        let a11y_label = self.accessible_label.unwrap_or_else(|| label_prop.clone());
        let stack_z_sig = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| {
                    if r.read_prop(&disabled_prop)? || !*r.read(has_backdrop)? {
                        return Ok(0);
                    }
                    let raw = *r.read(interaction)?;
                    let dyn_z = *r.read(jelly_stack_z)?;
                    if raw.pressed || dyn_z >= 20 {
                        Ok(20)
                    } else if *r.read(jelly_active)? || raw.hovered || dyn_z >= 10 {
                        Ok(10)
                    } else {
                        Ok(0)
                    }
                }
            })
            .expect("button active stacking z_index");

        let mut node = div()
            .relative()
            .z_index(Property::from_signal(stack_z_sig, |&z| z))
            .bind_base_style(visual, true, move |v, s| {
                let mut s = v.apply_root(s, full_width);
                if has_reveal {
                    s = s.min_w(Length::Auto).gap(px(0.0));
                }
                s
            })
            .role(Role::Button)
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.clone().map(|d| !d));

        if let Some(ref rh) = reveal_handles {
            let reveal_t = rh.reveal_t;
            let pad_l_sig = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let t = *r.read(reveal_t)?;
                    let circle_pad = circle_pad_px(v, has_prefix_icon);
                    let target_pl = v.padding.left.get();
                    Ok(AbsoluteLength::from(px(
                        circle_pad + (target_pl - circle_pad) * t
                    )))
                })
                .expect("button reveal pad_l");
            let pad_r_sig = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    let t = *r.read(reveal_t)?;
                    let circle_pad = circle_pad_px(v, has_prefix_icon);
                    let target_pr = v.padding.right.get();
                    Ok(AbsoluteLength::from(px(
                        circle_pad + (target_pr - circle_pad) * t
                    )))
                })
                .expect("button reveal pad_r");
            node = node
                .pl(Property::from_signal(pad_l_sig, Clone::clone))
                .pr(Property::from_signal(pad_r_sig, Clone::clone));

            let target_prop = rh.target_prop.clone();
            let reveal_active = rh.reveal_active;
            let reveal_settled_for = rh.reveal_settled_for;
            let state = Rc::clone(&rh.state);
            node = node.child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .on_frame_when(rh.reveal_needs_tick, move |now, cx| {
                        let target_bool = target_prop.read_in(cx)?;
                        let target = if target_bool { 1.0_f32 } else { 0.0_f32 };
                        let reduced = match theme_runtime {
                            Some(rt) => cx.read(rt.state_signal())?.reduced_motion,
                            None => initial_reduced_motion,
                        };
                        let mut st = state.borrow_mut();
                        let dt = st.clock.dt(now);
                        let moving = if reduced {
                            st.linear = target;
                            false
                        } else {
                            let step = dt / REVEAL_DURATION_SECS;
                            if (target - st.linear).abs() <= step {
                                st.linear = target;
                                false
                            } else if target > st.linear {
                                st.linear += step;
                                true
                            } else {
                                st.linear -= step;
                                true
                            }
                        };
                        let eased = if st.linear <= 0.0 {
                            0.0
                        } else if st.linear >= 1.0 {
                            1.0
                        } else {
                            cubic_bezier_1d(0.4, 0.0, 0.6, 1.0, st.linear).clamp(0.0, 1.0)
                        };
                        let changed = (eased - st.last_eased).abs() > 1e-4
                            || (eased == 0.0 && st.last_eased != 0.0)
                            || (eased == 1.0 && st.last_eased != 1.0);
                        if changed {
                            st.last_eased = eased;
                        }
                        if !moving {
                            st.clock.reset();
                        }
                        drop(st);
                        if changed {
                            cx.set(reveal_t, eased)?;
                        }
                        if !moving {
                            cx.set(reveal_settled_for, target_bool)?;
                        }
                        cx.set(reveal_active, moving)
                    }),
            );
        }

        if let Some(handoff_sig) = popup_handoff {
            let handoff_shadows = cx
                .derived(move |r| {
                    let (vis, _, _) = *r.read(handoff_sig)?;
                    let shadows = Rc::clone(&r.read(visual)?.shadows);
                    if vis >= 0.999 {
                        Ok(shadows)
                    } else if vis <= 0.05 {
                        Ok(Rc::from([]))
                    } else {
                        Ok(shadows
                            .iter()
                            .map(|&s| {
                                let mut next = s;
                                next.color.alpha = (f32::from(s.color.alpha) * vis).round() as u8;
                                next
                            })
                            .collect())
                    }
                })
                .expect("button popup handoff shadows");
            node = node.shadow(Property::from_signal(handoff_shadows, Clone::clone));
        }

        let user_style = self.user_style;
        if let Some(ref user_style) = user_style {
            node.style().refine(user_style);
        }

        node = node
            .child_when(has_backdrop, move || {
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let (vis, ox, oy) = match popup_handoff {
                            Some(sig) => *paint_cx.read(sig)?,
                            None => (1.0, 0.0, 0.0),
                        };
                        let v = paint_cx.read(visual)?;
                        if let Some(backdrop) = &v.backdrop {
                            if backdrop.motion.is_some() {
                                let (tx, ty, sx, sy) = *paint_cx.read(jelly_pose)?;
                                let (lx, ly, glow) = *paint_cx.read(jelly_light)?;
                                backdrop.paint_in_transformed(
                                    paint_cx,
                                    Origin {
                                        x: px(tx + ox),
                                        y: px(ty + oy),
                                    },
                                    paint_cx.size,
                                    backdrop.scale * sx,
                                    backdrop.scale_y.unwrap_or(backdrop.scale) * sy,
                                    (glow > 0.004).then_some((lx, ly, glow)),
                                    vis,
                                )?;
                            } else if popup_handoff.is_some() {
                                backdrop.paint_in_transformed(
                                    paint_cx,
                                    Origin {
                                        x: px(ox),
                                        y: px(oy),
                                    },
                                    paint_cx.size,
                                    backdrop.scale,
                                    backdrop.scale_y.unwrap_or(backdrop.scale),
                                    None,
                                    vis,
                                )?;
                            } else {
                                backdrop.paint(paint_cx)?;
                            }
                        }
                        Ok(())
                    })
            })
            .on_pointer_down({
                let jelly_state = Rc::clone(&jelly_state);
                let disabled_prop = disabled_prop.clone();
                move |event, cx| {
                    if !event.is_primary_action()
                        || timing_duration.is_zero()
                        || disabled_prop.read_in(cx)?
                    {
                        return Ok(());
                    }
                    if cx
                        .read(visual)?
                        .backdrop
                        .as_ref()
                        .and_then(|b| b.motion)
                        .is_some()
                    {
                        jelly_state.borrow_mut().pull.begin(
                            event.pointer_id(),
                            event.sample.position,
                            event.bounds(),
                            event.local_position(),
                        );
                        cx.set(jelly_active, true)?;
                        cx.capture_pointer();
                    }
                    Ok(())
                }
            })
            .on_pointer_move({
                let jelly_state = Rc::clone(&jelly_state);
                move |event, cx| {
                    if jelly_state
                        .borrow_mut()
                        .pull
                        .update_move(event.pointer_id(), event.sample.position)
                    {
                        cx.set(jelly_active, true)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let jelly_state = Rc::clone(&jelly_state);
                let disabled_prop = disabled_prop.clone();
                let on_press_up = Rc::clone(&on_press_up);
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    if jelly_state.borrow_mut().pull.end(event.pointer_id()) {
                        let local = event.local_position();
                        let bsize = event.bounds().size;
                        let inside = local.x.get() >= 0.0
                            && local.x.get() <= bsize.width.get()
                            && local.y.get() >= 0.0
                            && local.y.get() <= bsize.height.get();
                        cx.set(jelly_active, true)?;
                        if inside && !disabled_prop.read_in(cx)? {
                            on_press_up(cx)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let jelly_state = Rc::clone(&jelly_state);
                move |pointer_id, cx| {
                    if jelly_state.borrow_mut().pull.end(pointer_id) {
                        cx.set(jelly_active, true)?;
                    }
                    Ok(())
                }
            })
            .on_frame_when(jelly_needs_tick, {
                let jelly_state = Rc::clone(&jelly_state);
                let disabled_prop = disabled_prop.clone();
                move |now, cx| {
                    let Some(motion) = cx.read(visual)?.backdrop.as_ref().and_then(|b| b.motion)
                    else {
                        jelly_state.borrow_mut().clock.reset();
                        cx.set(jelly_pose, (0.0, 0.0, 1.0, 1.0))?;
                        cx.set(jelly_light, (0.5, 0.5, 0.0))?;
                        cx.set(jelly_press_t, 0.0)?;
                        cx.set(jelly_stack_z, 0)?;
                        cx.set(jelly_active, false)?;
                        return Ok(());
                    };
                    let dis = disabled_prop.read_in(cx)?;
                    let raw = *cx.read(interaction)?;
                    let raw_prs = !dis && raw.pressed;

                    let mut st = jelly_state.borrow_mut();
                    let dt = st.clock.dt(now);
                    let (tx, ty, pull_sx, pull_sy, lx, ly, glow, active_prs, apull) =
                        st.pull.step(dt, raw_prs);
                    let prs = !dis && active_prs;
                    let hov = !dis && raw.hovered && !prs;
                    let target_hov = if hov { 1.0 } else { 0.0 };
                    let target_prs = if prs { 1.0 } else { 0.0 };
                    if prs {
                        st.grow_x.snap(0.0);
                        st.grow_y.snap(0.0);
                    }
                    let ax = st
                        .grow_x
                        .step(target_hov, SPRING_HOVER_X.0, SPRING_HOVER_X.1, dt);
                    let ay = st
                        .grow_y
                        .step(target_hov, SPRING_HOVER_Y.0, SPRING_HOVER_Y.1, dt);
                    let press_spring = if prs {
                        SPRING_BUTTON_PRESS_IN
                    } else {
                        SPRING_BUTTON_PRESS_OUT
                    };
                    let ap = st
                        .press
                        .step(target_prs, press_spring.0, press_spring.1, dt);
                    let moving = ax || ay || ap || apull;
                    let eff_press_scale = motion.press_scale + st.pull.compact_press_boost();
                    let press_val = st.press.value;
                    let hover_gate = (1.0 - press_val.clamp(0.0, 1.0)).max(0.0);
                    let base_sx = 1.0
                        + (motion.hover_scale_x - 1.0) * st.grow_x.value * hover_gate
                        + (eff_press_scale - 1.0).max(0.0) * press_val;
                    let base_sy = 1.0
                        + (motion.hover_scale_y - 1.0) * st.grow_y.value * hover_gate
                        + (eff_press_scale - 1.0).max(0.0) * press_val;
                    let sx = (base_sx * pull_sx).clamp(0.82, 1.52);
                    let sy = (base_sy * pull_sy).clamp(0.82, 1.52);
                    let press_t = (glow / 0.88).max(press_val * 0.35).clamp(0.0, 1.0);
                    let z_level = if prs {
                        20
                    } else if moving || hov {
                        10
                    } else {
                        0
                    };
                    if !moving {
                        st.clock.reset();
                    }
                    drop(st);
                    cx.set(jelly_pose, (tx, ty, sx, sy))?;
                    cx.set(jelly_light, (lx, ly, glow))?;
                    cx.set(jelly_press_t, press_t)?;
                    cx.set(jelly_stack_z, z_level)?;
                    if !moving {
                        cx.set(
                            jelly_settled_for,
                            (!dis && (raw.hovered || raw.pressed), raw_prs),
                        )?;
                    }
                    cx.set(jelly_active, moving)
                }
            });

        if !timing_duration.is_zero() {
            let timing = Transition::new(timing_duration).ease_out();
            let shape_timing = initial_style.shape_transition.unwrap_or(timing);
            if popup_handoff.is_some() {
                node = node.transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::Opacity,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                );
            } else {
                node = node.transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::BorderColor,
                        TransitionProperty::BoxShadow,
                        TransitionProperty::Opacity,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                );
            }
            node = node.transition(TransitionProperty::BorderRadius, shape_timing);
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
                .derived(move |r| Ok(r.read(motion_fg)?.1))
                .expect("button icon color");
            IconContext {
                size: Property::from_signal(visual, |v| v.icon_size.into()),
                color: icon_fg,
            }
        });

        if let (Some(icon), Some(icon_cx)) = (self.icon, icon_cx.as_ref()) {
            let mut icon_el = div()
                .flex()
                .items_center()
                .justify_center()
                .transform(Property::from_signal(fg_transform, Clone::clone))
                .child(icon.render(icon_cx, cx));
            if let Some(ref rh) = reveal_handles
                && !reveal_keep_icon
            {
                let reveal_t = rh.reveal_t;
                let icon_w_sig = cx
                    .derived(move |r| {
                        let v = r.read(visual)?;
                        let t = *r.read(reveal_t)?;
                        let w = if t >= 0.999 {
                            0.0
                        } else {
                            v.icon_size.get() * (1.0 - t)
                        };
                        Ok(Length::from(px(w.max(0.0))))
                    })
                    .expect("button reveal icon width");
                let icon_op_sig = cx
                    .derived(move |r| {
                        let t = *r.read(reveal_t)?;
                        let base_op = (1.0 - t / 0.45).clamp(0.0, 1.0);
                        let handoff = match popup_handoff {
                            Some(sig) => r.read(sig)?.0.clamp(0.0, 1.0),
                            None => 1.0,
                        };
                        Ok(base_op * handoff)
                    })
                    .expect("button reveal icon opacity");
                icon_el = icon_el
                    .overflow(Overflow::Hidden)
                    .w(Property::from_signal(icon_w_sig, Clone::clone))
                    .opacity(Property::from_signal(icon_op_sig, Clone::clone));
            } else if let Some(handoff_sig) = popup_handoff {
                icon_el = icon_el.opacity(Property::from_signal(handoff_sig, |&(vis, _, _)| {
                    vis.clamp(0.0, 1.0)
                }));
            }
            node = node.child(icon_el);
        }

        if let Some(ref rh) = reveal_handles {
            let mut sizer_text = text(label_prop.clone())
                .whitespace_nowrap()
                .bind_base_style(visual, true, |v, s| v.apply_label(s));
            if let Some(ref user_style) = user_style {
                sizer_text.style().refine_text(user_style);
            }
            let measured_paint = Rc::clone(&rh.measured_w);
            node = node.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .opacity(0.0)
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        measured_paint.set(paint_cx.size.width.get());
                        Ok(())
                    })
                    .child(sizer_text),
            );

            let mut label_node = text(label_prop)
                .whitespace_nowrap()
                .bind_base_style(visual, true, |v, s| v.apply_label(s))
                .text_color(Property::from_signal(motion_fg, |&(lbl, _)| lbl))
                .transform(Property::from_signal(fg_transform, Clone::clone));
            if let Some(handoff_sig) = popup_handoff {
                label_node = label_node
                    .opacity(Property::from_signal(handoff_sig, |&(vis, _, _)| {
                        vis.clamp(0.0, 1.0)
                    }));
            }
            if let Some(ref user_style) = user_style {
                label_node.style().refine_text(user_style);
            }

            let reveal_t = rh.reveal_t;
            let label_w_sig = cx
                .derived({
                    let measured = Rc::clone(&rh.measured_w);
                    move |r| {
                        let t = *r.read(reveal_t)?;
                        Ok(if t <= 0.001 {
                            Length::from(px(0.0))
                        } else if t >= 0.999 {
                            Length::Auto
                        } else {
                            let mw = measured.get();
                            if mw > 0.0 {
                                Length::from(px(mw * t))
                            } else {
                                Length::Auto
                            }
                        })
                    }
                })
                .expect("button reveal label width");
            let label_ml_sig = cx
                .derived(move |r| {
                    let t = *r.read(reveal_t)?;
                    let ml = if reveal_keep_icon && has_prefix_icon {
                        r.read(visual)?.gap.get() * t
                    } else {
                        0.0
                    };
                    Ok(AbsoluteLength::from(px(ml)))
                })
                .expect("button reveal label gap");
            let label_op_sig = cx
                .derived(move |r| {
                    let t = *r.read(reveal_t)?;
                    Ok(if reveal_keep_icon {
                        ((t - 0.12) / 0.88).clamp(0.0, 1.0)
                    } else {
                        ((t - 0.30) / 0.70).clamp(0.0, 1.0)
                    })
                })
                .expect("button reveal label opacity");

            node = node.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .overflow(Overflow::Hidden)
                    .w(Property::from_signal(label_w_sig, Clone::clone))
                    .ml(Property::from_signal(label_ml_sig, Clone::clone))
                    .opacity(Property::from_signal(label_op_sig, Clone::clone))
                    .child(label_node),
            );
        } else if has_icon && label_is_dynamic {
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
                    .bind_base_style(visual, true, |v, s| v.apply_label(s))
                    .text_color(Property::from_signal(motion_fg, |&(lbl, _)| lbl))
                    .transform(Property::from_signal(fg_transform, Clone::clone));
                if let Some(handoff_sig) = popup_handoff {
                    label_node = label_node
                        .opacity(Property::from_signal(handoff_sig, |&(vis, _, _)| {
                            vis.clamp(0.0, 1.0)
                        }));
                }
                if let Some(ref user_style) = label_user_style {
                    label_node.style().refine_text(user_style);
                }
                label_node
            });
        } else if initial_has_label || label_is_dynamic || !has_icon {
            let mut label_node = text(label_prop)
                .whitespace_nowrap()
                .bind_base_style(visual, true, |v, s| v.apply_label(s))
                .text_color(Property::from_signal(motion_fg, |&(lbl, _)| lbl))
                .transform(Property::from_signal(fg_transform, Clone::clone));
            if let Some(handoff_sig) = popup_handoff {
                label_node = label_node
                    .opacity(Property::from_signal(handoff_sig, |&(vis, _, _)| {
                        vis.clamp(0.0, 1.0)
                    }));
            }
            if let Some(ref user_style) = user_style {
                label_node.style().refine_text(user_style);
            }
            node = node.child(label_node);
        }

        if let (Some(suffix), Some(icon_cx)) = (self.suffix_icon, icon_cx.as_ref()) {
            let mut suffix_el = div()
                .flex()
                .items_center()
                .justify_center()
                .transform(Property::from_signal(fg_transform, Clone::clone))
                .child(suffix.render(icon_cx, cx));
            if let Some(handoff_sig) = popup_handoff {
                suffix_el = suffix_el
                    .opacity(Property::from_signal(handoff_sig, |&(vis, _, _)| {
                        vis.clamp(0.0, 1.0)
                    }));
            }
            node = node.child(suffix_el);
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
