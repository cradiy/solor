//! Accessible, draggable, highly customizable [`Switch`] toggle widget.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, Div, Fill, FocusHandle, IntoElement, ReadContext, Render, Rgba, SharedString, Signal,
    StyleRefinement, Styled, Transition, TransitionProperty, div,
    keyboard::{Key, KeyState},
    layout::{Origin, Size},
    pointer::PointerId,
    px,
    semantics::{Checked, Role, SemanticAction, SemanticActionKind},
    style::{Background, Corners, Property},
    text,
};

use super::shared::{
    FrameClock, IntoValueBinding, SPRING_DRAG, SPRING_PRESS, SpringState, ValueBinding,
    ValueTransition, scale_fill_alpha, smoothstep,
};
use crate::{
    appearance::{
        DEFAULT_TRANSITION_DURATION, SwitchSpec, SwitchState, SwitchStyle, WidgetThemeRuntime,
        resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource},
    style::ControlSize,
};

type ChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type StyleCustomizer = Rc<dyn Fn(&mut SwitchStyle, SwitchState, &ReadContext<'_>) -> Result<()>>;
type SwitchDecorator =
    Box<dyn FnOnce(Div, Div, Div, Signal<SwitchState>, &mut Context<'_>) -> (Div, Div, Div)>;

/// Optional content centered inside a [`Switch`] thumb for checked or unchecked states.
#[derive(Clone, Debug)]
pub enum SwitchContent {
    /// Short text label rendered inside the thumb (such as `"ON"` or `"OFF"`).
    Text(Property<SharedString>),
    /// Vector or custom icon rendered inside the thumb.
    Icon(IconSource),
}

impl SwitchContent {
    /// Creates text content rendered inside the switch thumb.
    pub fn text(text: impl Into<Property<SharedString>>) -> Self {
        Self::Text(text.into())
    }

    /// Creates icon content rendered inside the switch thumb.
    pub fn icon(icon: impl Into<IconSource>) -> Self {
        Self::Icon(icon.into())
    }
}

impl From<Property<SharedString>> for SwitchContent {
    fn from(value: Property<SharedString>) -> Self {
        Self::Text(value)
    }
}

impl From<Signal<SharedString>> for SwitchContent {
    fn from(value: Signal<SharedString>) -> Self {
        Self::Text(value.into())
    }
}

impl From<SharedString> for SwitchContent {
    fn from(value: SharedString) -> Self {
        Self::Text(value.into())
    }
}

impl From<&'static str> for SwitchContent {
    fn from(value: &'static str) -> Self {
        Self::Text(value.into())
    }
}

impl From<String> for SwitchContent {
    fn from(value: String) -> Self {
        Self::Text(value.into())
    }
}

impl From<IconSource> for SwitchContent {
    fn from(value: IconSource) -> Self {
        Self::Icon(value)
    }
}

impl From<BuiltinIcon> for SwitchContent {
    fn from(value: BuiltinIcon) -> Self {
        Self::Icon(value.into())
    }
}

#[derive(Clone, Copy, Debug)]
struct SwitchDrag {
    pointer_id: PointerId,
    start_x: f32,
    base_pos: f32,
    travel: f32,
    dragged: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct SwitchResolved {
    style: SwitchStyle,
    position: f32,
    travel: f32,
    animations_enabled: bool,
}

/// Interactive, draggable toggle switch supporting direct [`solor::Styled`] overrides,
/// [`.style_with`](Self::style_with) per-state/part customization, [`.decorate`](Self::decorate)
/// hooks, and pluggable [`crate::WidgetTheme`] packs.
pub struct Switch {
    checked: ValueBinding<bool>,
    invalid: Property<bool>,
    label: Option<Property<SharedString>>,
    label_visible: bool,
    accessible_label: Option<Property<SharedString>>,
    unchecked_content: Option<SwitchContent>,
    checked_content: Option<SwitchContent>,
    on_change: Option<ChangeCallback>,
    disabled: Property<bool>,
    variant: Option<SharedString>,
    size: ControlSize,
    focus_handle: Option<FocusHandle>,
    transition_duration: Duration,
    theme: Option<WidgetThemeRuntime>,
    user_style: Option<Box<StyleRefinement>>,
    style_customizer: Option<StyleCustomizer>,
    decorator: Option<SwitchDecorator>,
}

impl Switch {
    /// Creates a switch bound to `checked` (`Signal<bool>` binds two-way automatically).
    pub fn new(checked: impl IntoValueBinding<bool>) -> Self {
        Self {
            checked: checked.into_value_binding(),
            invalid: false.into(),
            label: None,
            label_visible: true,
            accessible_label: None,
            unchecked_content: None,
            checked_content: None,
            on_change: None,
            disabled: false.into(),
            variant: None,
            size: ControlSize::Md,
            focus_handle: None,
            transition_duration: DEFAULT_TRANSITION_DURATION,
            theme: None,
            user_style: None,
            style_customizer: None,
            decorator: None,
        }
    }

    /// Sets the callback invoked when clicking, keyboard-activating, or dragging toggles the value.
    pub fn on_change(
        mut self,
        callback: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Marks the switch invalid reactively.
    pub fn invalid(mut self, invalid: impl Into<Property<bool>>) -> Self {
        self.invalid = invalid.into();
        self
    }

    /// Sets the label displayed alongside the switch track (and its default accessible name).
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

    /// Sets optional text or icon content centered inside the thumb when unchecked.
    pub fn unchecked_content(mut self, content: impl Into<SwitchContent>) -> Self {
        self.unchecked_content = Some(content.into());
        self
    }

    /// Sets optional text or icon content centered inside the thumb when checked.
    pub fn checked_content(mut self, content: impl Into<SwitchContent>) -> Self {
        self.checked_content = Some(content.into());
        self
    }

    /// Controls whether the switch ignores pointer, drag, keyboard, and semantic input.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Selects a named variant (such as `"invalid"` or custom).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Reuses an application-managed [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Sets the thumb slide and track transition duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`SwitchStyle`] (track, thumb, label, focus ring) per state.
    pub fn style_with(
        mut self,
        customize: impl Fn(&mut SwitchStyle, SwitchState) + 'static,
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
        customize: impl Fn(&mut SwitchStyle, SwitchState, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_customizer = Some(Rc::new(customize));
        self
    }

    /// Attaches a structural or custom-paint decorator to the switch's `(row, track, thumb)` nodes.
    pub fn decorate(
        mut self,
        decorate: impl FnOnce(Div, Div, Div, Signal<SwitchState>, &mut Context<'_>) -> (Div, Div, Div)
        + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(decorate));
        self
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        self.user_style.get_or_insert_with(Default::default)
    }
}

fn render_thumb_content(
    content: SwitchContent,
    resolved: Signal<SwitchResolved>,
    thumb_fg: Signal<Rgba>,
    cx: &mut Context<'_>,
) -> solor::AnyElement {
    match content {
        SwitchContent::Text(label) => text(label)
            .bind_base_style(resolved, false, |r, s| {
                s.text_color(r.style.thumb_fg)
                    .text_size(r.style.thumb_font_size)
                    .font_weight(r.style.thumb_font_weight)
            })
            .into_element(),
        SwitchContent::Icon(icon) => {
            let icon_cx = IconContext {
                size: Property::from_signal(resolved, |r| {
                    let (_, _, _, icon_size) = r.style.resolved_thumb_metrics(r.position);
                    icon_size.into()
                }),
                color: thumb_fg,
            };
            icon.render(&icon_cx, cx)
        }
    }
}

impl Render for Switch {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let (checked_prop, checked_writer) = self.checked.into_parts();
        let is_checked = cx
            .derived({
                let checked_prop = checked_prop.clone();
                move |r| Ok(r.read_prop(&checked_prop)?)
            })
            .expect("switch checked signal");

        let initial_checked = cx.read(is_checked).copied().unwrap_or(false);
        let initial_pos = if initial_checked { 1.0_f32 } else { 0.0_f32 };

        let interaction = cx.signal(SwitchState {
            checked: initial_checked,
            position: initial_pos,
            ..SwitchState::default()
        });
        let anim_pos = cx.signal(initial_pos);
        let drag_pos = cx.signal(None::<f32>);
        let press_val = cx.signal(0.0_f32);
        let spring_active = cx.signal(false);

        let variant = self.variant;
        let size = self.size;
        let disabled_prop = self.disabled;
        let invalid_prop = self.invalid;
        let transition_duration = self.transition_duration;
        let style_customizer = self.style_customizer;

        let resolved = cx
            .derived({
                let variant = variant.clone();
                let disabled_prop = disabled_prop.clone();
                let invalid_prop = invalid_prop.clone();
                let style_customizer = style_customizer.clone();
                move |r| {
                    let disabled = r.read_prop(&disabled_prop)?;
                    let checked_logical = *r.read(is_checked)?;
                    let invalid =
                        r.read_prop(&invalid_prop)? || variant.as_deref() == Some("invalid");
                    let drag = *r.read(drag_pos)?;
                    let raw = *r.read(interaction)?;
                    let reduced_motion = match theme_runtime {
                        Some(rt) => r.read(rt.state_signal())?.reduced_motion,
                        None => false,
                    };
                    let animations_enabled =
                        !reduced_motion && !transition_duration.is_zero() && !disabled;
                    let position = match drag {
                        Some(pos) => pos.clamp(0.0, 1.0),
                        None if animations_enabled => r.read(anim_pos)?.clamp(0.0, 1.0),
                        None => {
                            if checked_logical {
                                1.0
                            } else {
                                0.0
                            }
                        }
                    };
                    let effective_checked = match drag {
                        Some(pos) => pos >= 0.5,
                        None => checked_logical,
                    };
                    let state = SwitchState {
                        checked: effective_checked,
                        position,
                        dragging: drag.is_some(),
                        hovered: !disabled && raw.hovered,
                        pressed: !disabled && raw.pressed,
                        focused: !disabled && raw.focused,
                        invalid,
                        disabled,
                    };
                    let spec = SwitchSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let mut style = if let Some(rt) = theme_runtime {
                        r.read(rt.state_signal())?.theme.switch_style(spec, state)
                    } else {
                        SwitchStyle::unstyled(spec, state)
                    };
                    if let Some(custom) = &style_customizer {
                        custom(&mut style, state, r)?;
                    }
                    let (thumb_w, _, _, _) = style.resolved_thumb_metrics(position);
                    let inner_w = (style.track_width.get()
                        - 2.0 * (style.track_border_width.get() + style.track_padding_x.get()))
                    .max(0.0);
                    let travel = (inner_w - thumb_w.get()).max(0.0);
                    Ok(SwitchResolved {
                        style,
                        position,
                        travel,
                        animations_enabled,
                    })
                }
            })
            .expect("switch resolved style");

        let anim_needs_tick = cx
            .derived(move |r| {
                let res = r.read(resolved)?;
                if !res.animations_enabled {
                    return Ok(false);
                }
                if res.style.thumb_lens_backdrop.is_some() {
                    let dragging = r.read(drag_pos)?.is_some();
                    let target_pos = match *r.read(drag_pos)? {
                        Some(pos) => pos.clamp(0.0, 1.0),
                        None => {
                            if *r.read(is_checked)? {
                                1.0
                            } else {
                                0.0
                            }
                        }
                    };
                    let cur_pos = *r.read(anim_pos)?;
                    let cur_press = *r.read(press_val)?;
                    let raw = *r.read(interaction)?;
                    let travelling = !dragging && (cur_pos - target_pos).abs() > 0.08;
                    let press_target = if raw.pressed || dragging || travelling {
                        1.0_f32
                    } else {
                        0.0_f32
                    };
                    return Ok(*r.read(spring_active)?
                        || (cur_pos - target_pos).abs() > 1e-3
                        || (cur_press - press_target).abs() > 1e-3);
                }
                if r.read(drag_pos)?.is_some() {
                    return Ok(false);
                }
                let target = if *r.read(is_checked)? { 1.0 } else { 0.0 };
                Ok((*r.read(anim_pos)? - target).abs() > 1e-3)
            })
            .expect("switch anim tick");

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
        let initial_resolved = cx.read(resolved).expect("switch initial resolved").clone();
        let timing_duration = if reduced_motion {
            Duration::ZERO
        } else {
            transition_duration
        };

        let mut thumb = div()
            .bind_base_style(resolved, true, |r, s| {
                let styled = r.style.apply_thumb(s, r.position);
                if r.style.thumb_lens_backdrop.is_some() {
                    styled
                        .bg(Background::Fixed(Fill::Solid(Rgba::new(0, 0, 0, 0))))
                        .shadow(Rc::from([]))
                } else {
                    styled
                }
            })
            .paint(move |paint_cx| {
                let r = paint_cx.read(resolved)?;
                let Some(lens) = &r.style.thumb_lens_backdrop else {
                    return Ok(());
                };
                let raw = *paint_cx.read(interaction)?;
                let dragging = paint_cx.read(drag_pos)?.is_some();
                let p = if r.animations_enabled {
                    *paint_cx.read(press_val)?
                } else if raw.pressed || dragging {
                    1.0
                } else {
                    0.0
                };
                let p_clamped = p.clamp(-0.12, 1.18);
                let p_unit = p_clamped.clamp(0.0, 1.0);
                let shadow_fade = (1.0 - p_unit / 0.35).clamp(0.0, 1.0);
                let radii = Corners::all(px(999.0));
                if shadow_fade > 0.01 {
                    for shadow in r.style.thumb_shadows.iter().filter(|s| !s.inset) {
                        let mut faded = *shadow;
                        faded.color.alpha =
                            (f32::from(faded.color.alpha) * shadow_fade).round() as u8;
                        if faded.color.alpha > 0 {
                            paint_cx.paint_shadow(
                                Origin::default(),
                                paint_cx.size,
                                radii,
                                faded,
                            )?;
                        }
                    }
                }
                let lens_fade = smoothstep(0.0, 0.50, p_unit);
                if lens_fade > 0.005 {
                    let target_sx = lens.scale;
                    let target_sy = lens.scale_y.unwrap_or(lens.scale);
                    let sx = (1.0 + (target_sx - 1.0) * p_clamped).clamp(0.85, 1.95);
                    let sy = (1.0 + (target_sy - 1.0) * p_clamped).clamp(0.85, 1.95);
                    lens.paint_in_transformed(
                        paint_cx,
                        Origin::default(),
                        paint_cx.size,
                        sx,
                        sy,
                        None,
                        lens_fade,
                    )?;
                    let drop_fade = lens_fade * 0.75;
                    if drop_fade > 0.01 {
                        let w = paint_cx.size.width.get();
                        let h = paint_cx.size.height.get();
                        let drop_origin = Origin {
                            x: px(-w * (sx - 1.0) * 0.5),
                            y: px(-h * (sy - 1.0) * 0.5),
                        };
                        let drop_size = Size {
                            width: px(w * sx),
                            height: px(h * sy),
                        };
                        for shadow in r.style.thumb_shadows.iter().filter(|s| !s.inset) {
                            let mut faded = *shadow;
                            faded.color.alpha =
                                (f32::from(faded.color.alpha) * drop_fade).round() as u8;
                            if faded.color.alpha > 0 {
                                paint_cx.paint_shadow(drop_origin, drop_size, radii, faded)?;
                            }
                        }
                    }
                }
                let white_alpha = 1.0 - smoothstep(0.04, 0.72, p_unit);
                if white_alpha > 0.005 {
                    paint_cx.fill_rounded_rect(
                        Origin::default(),
                        paint_cx.size,
                        radii,
                        scale_fill_alpha(r.style.thumb_bg.clone(), white_alpha),
                    )?;
                }
                Ok(())
            });
        thumb = crate::appearance::attach_surface_backdrop(
            thumb,
            resolved,
            |r| r.style.thumb_backdrop.as_ref(),
            cx,
        );
        if !timing_duration.is_zero() {
            let thumb_timing = initial_resolved
                .style
                .thumb_transition
                .unwrap_or_else(|| Transition::new(timing_duration).ease_out());
            thumb = thumb.transition(
                [
                    TransitionProperty::Width,
                    TransitionProperty::Height,
                    TransitionProperty::BackgroundColor,
                ],
                thumb_timing,
            );
        }

        if self.checked_content.is_some() || self.unchecked_content.is_some() {
            let thumb_fg = cx
                .derived(move |r| Ok(r.read(resolved)?.style.thumb_fg))
                .expect("switch thumb_fg");
            if let Some(checked_content) = self.checked_content {
                thumb = thumb.child_when(is_checked, move || {
                    let checked_content = checked_content.clone();
                    solor::component(move |cx| {
                        render_thumb_content(checked_content, resolved, thumb_fg, cx)
                    })
                });
            }
            if let Some(unchecked_content) = self.unchecked_content {
                let is_unchecked = cx
                    .derived(move |r| Ok(!*r.read(is_checked)?))
                    .expect("switch unchecked");
                thumb = thumb.child_when(is_unchecked, move || {
                    let unchecked_content = unchecked_content.clone();
                    solor::component(move |cx| {
                        render_thumb_content(unchecked_content, resolved, thumb_fg, cx)
                    })
                });
            }
        }

        let mut track = div().bind_base_style(resolved, true, |r, s| r.style.apply_track(s));
        track = crate::appearance::attach_surface_backdrop(
            track,
            resolved,
            |r| r.style.track_backdrop.as_ref(),
            cx,
        );
        if !timing_duration.is_zero() {
            let timing = Transition::new(timing_duration).ease_out();
            track = track.transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::BorderColor,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            );
        }

        let on_change = self.on_change;
        let drag_state: Rc<RefCell<Option<SwitchDrag>>> = Rc::new(RefCell::new(None));
        let space_pressed = Rc::new(Cell::new(false));
        let slide_state = Rc::new(RefCell::new(ValueTransition::new(initial_pos)));
        let spring_state = Rc::new(RefCell::new((
            SpringState::settled(initial_pos),
            SpringState::settled(0.0),
            FrameClock::default(),
        )));

        let a11y_label = self
            .accessible_label
            .or_else(|| self.label.clone())
            .unwrap_or_else(|| SharedString::from("").into());

        let dis_down = disabled_prop.clone();
        let dis_up = disabled_prop.clone();
        let dis_key_down = disabled_prop.clone();
        let dis_key_up = disabled_prop.clone();
        let dis_sem = disabled_prop.clone();

        let mut node = div()
            .bind_base_style(resolved, true, |r, s| r.style.apply_root(s))
            .role(Role::Switch)
            .checked(checked_prop.map(Checked::from))
            .label(a11y_label)
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop.clone())
            .focusable()
            .tab_stop(disabled_prop.map(|d| !d))
            .semantic_actions([SemanticActionKind::Click])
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
            .on_pointer_down({
                let drag_state = Rc::clone(&drag_state);
                move |event, cx| {
                    if !event.is_primary_action() || dis_down.read_in(cx)? {
                        return Ok(());
                    }
                    cx.capture_pointer();
                    let mut next = *cx.read(interaction)?;
                    next.pressed = true;
                    cx.set(interaction, next)?;
                    let base_pos = if *cx.read(is_checked)? { 1.0 } else { 0.0 };
                    let travel = cx.read(resolved)?.travel;
                    *drag_state.borrow_mut() = Some(SwitchDrag {
                        pointer_id: event.pointer_id(),
                        start_x: event.sample.position.x.get(),
                        base_pos,
                        travel,
                        dragged: false,
                    });
                    Ok(())
                }
            })
            .on_pointer_move({
                let drag_state = Rc::clone(&drag_state);
                move |event, cx| {
                    let mut guard = drag_state.borrow_mut();
                    let Some(drag) = guard.as_mut() else {
                        return Ok(());
                    };
                    if drag.pointer_id != event.pointer_id() {
                        return Ok(());
                    }
                    let dx = event.sample.position.x.get() - drag.start_x;
                    if !drag.dragged && dx.abs() >= 3.0 {
                        drag.dragged = true;
                    }
                    if drag.dragged {
                        let next_pos = if drag.travel > 0.0 {
                            (drag.base_pos + dx / drag.travel).clamp(0.0, 1.0)
                        } else {
                            drag.base_pos
                        };
                        drop(guard);
                        cx.set(drag_pos, Some(next_pos))?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let drag_state = Rc::clone(&drag_state);
                let on_change = on_change.clone();
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    let maybe_drag = {
                        let mut guard = drag_state.borrow_mut();
                        if guard
                            .as_ref()
                            .is_some_and(|d| d.pointer_id == event.pointer_id())
                        {
                            guard.take()
                        } else {
                            None
                        }
                    };
                    let Some(drag) = maybe_drag else {
                        return Ok(());
                    };
                    let mut next = *cx.read(interaction)?;
                    next.pressed = false;
                    cx.set(interaction, next)?;
                    let current = *cx.read(is_checked)?;
                    if drag.dragged {
                        let dx = event.sample.position.x.get() - drag.start_x;
                        let pos = if drag.travel > 0.0 {
                            (drag.base_pos + dx / drag.travel).clamp(0.0, 1.0)
                        } else {
                            drag.base_pos
                        };
                        cx.set(anim_pos, pos)?;
                        cx.set(drag_pos, None)?;
                        if !dis_up.read_in(cx)? {
                            let target = pos >= 0.5;
                            if target != current {
                                if let Some(sig) = checked_writer {
                                    let _ = cx.set(sig, target);
                                }
                                if let Some(cb) = &on_change {
                                    cb(target, cx)?;
                                }
                            }
                        }
                    } else {
                        cx.set(drag_pos, None)?;
                        if !dis_up.read_in(cx)? {
                            let target = !current;
                            if let Some(sig) = checked_writer {
                                let _ = cx.set(sig, target);
                            }
                            if let Some(cb) = &on_change {
                                cb(target, cx)?;
                            }
                        }
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let drag_state = Rc::clone(&drag_state);
                move |pointer_id, cx| {
                    let matched = {
                        let mut guard = drag_state.borrow_mut();
                        if guard.as_ref().is_some_and(|d| d.pointer_id == pointer_id) {
                            *guard = None;
                            true
                        } else {
                            false
                        }
                    };
                    if matched {
                        let mut next = *cx.read(interaction)?;
                        next.pressed = false;
                        cx.set(interaction, next)?;
                        cx.set(drag_pos, None)?;
                    }
                    Ok(())
                }
            })
            .on_key_down({
                let space_pressed = Rc::clone(&space_pressed);
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state != KeyState::Down
                        || event.modifiers.control
                        || event.modifiers.alt
                        || event.modifiers.meta
                        || event.modifiers.shift
                        || dis_key_down.read_in(cx)?
                    {
                        return Ok(());
                    }
                    if event.key == Key::Enter {
                        cx.prevent_default();
                        if !event.repeat {
                            let target = !*cx.read(is_checked)?;
                            if let Some(sig) = checked_writer {
                                let _ = cx.set(sig, target);
                            }
                            if let Some(cb) = &on_change {
                                cb(target, cx)?;
                            }
                        }
                    } else if event.key == Key::Space {
                        cx.prevent_default();
                        if !event.repeat && !space_pressed.replace(true) {
                            let mut next = *cx.read(interaction)?;
                            next.pressed = true;
                            cx.set(interaction, next)?;
                        }
                    }
                    Ok(())
                }
            })
            .on_key_up({
                let space_pressed = Rc::clone(&space_pressed);
                let on_change = on_change.clone();
                move |event, cx| {
                    if event.state == KeyState::Up
                        && event.key == Key::Space
                        && space_pressed.replace(false)
                    {
                        let mut next = *cx.read(interaction)?;
                        next.pressed = false;
                        cx.set(interaction, next)?;
                        if !dis_key_up.read_in(cx)? {
                            let target = !*cx.read(is_checked)?;
                            if let Some(sig) = checked_writer {
                                let _ = cx.set(sig, target);
                            }
                            if let Some(cb) = &on_change {
                                cb(target, cx)?;
                            }
                        }
                    }
                    Ok(())
                }
            })
            .on_blur({
                let drag_state = Rc::clone(&drag_state);
                let space_pressed = Rc::clone(&space_pressed);
                move |cx| {
                    *drag_state.borrow_mut() = None;
                    space_pressed.set(false);
                    let mut next = *cx.read(interaction)?;
                    next.pressed = false;
                    next.focused = false;
                    cx.set(interaction, next)?;
                    cx.set(drag_pos, None)
                }
            })
            .on_semantic_action({
                let on_change = on_change;
                move |action, cx| {
                    if matches!(action, SemanticAction::Click) && !dis_sem.read_in(cx)? {
                        let target = !*cx.read(is_checked)?;
                        if let Some(sig) = checked_writer {
                            let _ = cx.set(sig, target);
                        }
                        if let Some(cb) = &on_change {
                            cb(target, cx)?;
                        }
                        return Ok(true);
                    }
                    Ok(false)
                }
            })
            .on_frame_when(anim_needs_tick, move |now, cx| {
                let res = cx.read(resolved)?.clone();
                if res.style.thumb_lens_backdrop.is_some() {
                    let drag = *cx.read(drag_pos)?;
                    let dragging = drag.is_some();
                    let target_pos = match drag {
                        Some(pos) => pos.clamp(0.0, 1.0),
                        None => {
                            if *cx.read(is_checked)? {
                                1.0_f32
                            } else {
                                0.0_f32
                            }
                        }
                    };
                    let raw = *cx.read(interaction)?;
                    let was_active = *cx.read(spring_active)?;
                    let current_pos = *cx.read(anim_pos)?;
                    let mut st = spring_state.borrow_mut();
                    if !was_active {
                        st.0.snap(current_pos);
                    }
                    let dt = st.2.dt(now);
                    let moving_pos = if dragging {
                        st.0.step(target_pos, SPRING_DRAG.0, SPRING_DRAG.1, dt)
                    } else {
                        st.0.step(target_pos, 15.0, 0.70, dt)
                    };
                    let travelling = !dragging && (st.0.value - target_pos).abs() > 0.08;
                    let target_press = if raw.pressed || dragging || travelling {
                        1.0_f32
                    } else {
                        0.0_f32
                    };
                    let moving_press = st.1.step(target_press, SPRING_PRESS.0, SPRING_PRESS.1, dt);
                    let moving = moving_pos || moving_press;
                    let next_pos = st.0.value.clamp(0.0, 1.0);
                    let next_press = st.1.value;
                    if !moving {
                        st.2.reset();
                    }
                    drop(st);
                    cx.set(anim_pos, next_pos)?;
                    cx.set(press_val, next_press)?;
                    cx.set(spring_active, moving)
                } else {
                    let target = if *cx.read(is_checked)? {
                        1.0_f32
                    } else {
                        0.0_f32
                    };
                    let current = *cx.read(anim_pos)?;
                    let next = slide_state
                        .borrow_mut()
                        .step(now, current, target, timing_duration);
                    cx.set(anim_pos, next)
                }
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

        if let Some(theme) = initial_theme {
            let style_sig = cx
                .derived(move |r| Ok(r.read(resolved)?.style.clone()))
                .expect("switch theme style");
            let spec = SwitchSpec {
                variant: variant.as_deref(),
                size,
            };
            (node, track, thumb) =
                theme.decorate_switch(node, track, thumb, spec, interaction, style_sig, cx);
        }
        if let Some(decorate) = self.decorator {
            (node, track, thumb) = decorate(node, track, thumb, interaction, cx);
        }

        track = track.child(thumb);
        node = node.child(track);

        if self.label_visible
            && let Some(label_prop) = self.label
        {
            let mut label_node =
                text(label_prop).bind_base_style(resolved, true, |r, s| r.style.apply_label(s));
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
