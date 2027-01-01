//! Async pill action button with a separable trailing droplet that merges on activation.
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, Fill, FocusHandle, IntoElement, Length, Render, Rgba, SharedString, Signal, Stroke,
    StyleRefinement, Styled, div,
    layout::{Origin, Size},
    px,
    semantics::Role,
    style::{BoxShadow, Corners, Display, Overflow, PointerEvents, Property, Transform},
    text,
};

use super::shared::{
    FrameClock, SPRING_BUTTON_PRESS_IN, SPRING_BUTTON_PRESS_OUT, SPRING_HOVER_X, SPRING_HOVER_Y,
    SpringState, arc_points, scale_fill_alpha, smoothstep,
};
use crate::{
    appearance::{
        ActionButtonPhase, ActionButtonSpec, ActionButtonState, ActionButtonStyle, FocusRingStyle,
        WidgetThemeRuntime, color_with_alpha, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource},
    interaction::{Interactive, Pressable},
    style::ControlSize,
};

fn scale_shadows(shadows: &[BoxShadow], factor: f32) -> Rc<[BoxShadow]> {
    let f = factor.clamp(0.0, 1.0);
    if f <= 0.01 || shadows.is_empty() {
        return Rc::from([]);
    }
    if f >= 0.99 {
        return Rc::from(shadows);
    }
    shadows
        .iter()
        .map(|s| BoxShadow {
            color: color_with_alpha(s.color, f),
            ..*s
        })
        .collect()
}

type ActionCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

#[derive(Default)]
struct ActionSpringState {
    grow_x: SpringState,
    grow_y: SpringState,
    press: SpringState,
    merge: SpringState,
    pulse: SpringState,
    label_w: SpringState,
    label_w_initialized: bool,
    measured_label_w: Rc<Cell<f32>>,
    spin_angle: f32,
    success_elapsed: Duration,
    last_state: ActionButtonPhase,
    last_frame: ActionAnimFrame,
    clock: FrameClock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ActionAnimFrame {
    sx: f32,
    sy: f32,
    merge: f32,
    pulse: f32,
    label_w: f32,
    spin_angle: f32,
}

impl Default for ActionAnimFrame {
    fn default() -> Self {
        Self {
            sx: 1.0,
            sy: 1.0,
            merge: 0.0,
            pulse: 0.0,
            label_w: 0.0,
            spin_angle: 0.0,
        }
    }
}

fn paint_scaled_capsule(
    cx: &mut solor::PaintContext<'_>,
    sx: f32,
    sy: f32,
    fill: &Fill,
    border_width: f32,
    border_color: Rgba,
    fade: f32,
) -> Result<()> {
    let fade = fade.clamp(0.0, 1.0);
    if fade <= 0.01 {
        return Ok(());
    }
    let w = cx.size.width.get();
    let h = cx.size.height.get();
    if w <= 0.0 || h <= 0.0 {
        return Ok(());
    }
    let sx = sx.clamp(0.5, 2.0);
    let sy = sy.clamp(0.5, 2.0);
    let dx = w * (sx - 1.0) * 0.5;
    let dy = h * (sy - 1.0) * 0.5;
    let origin = Origin {
        x: px(-dx),
        y: px(-dy),
    };
    let size = Size {
        width: px(w * sx),
        height: px(h * sy),
    };
    let radii = Corners::all(px(h * sy * 0.5));
    if border_width > 0.01 && border_color.alpha > 0 {
        let bw = border_width.min(h * sy * 0.25);
        let border_fill = scale_fill_alpha(Fill::Solid(border_color), fade);
        cx.fill_rounded_rect(origin, size, radii, border_fill)?;
        let inner_origin = Origin {
            x: px(origin.x.get() + bw),
            y: px(origin.y.get() + bw),
        };
        let inner_size = Size {
            width: px((size.width.get() - bw * 2.0).max(0.0)),
            height: px((size.height.get() - bw * 2.0).max(0.0)),
        };
        let inner_radii = Corners::all(px((radii.top_left.get() - bw).max(0.0)));
        return cx.fill_rounded_rect(
            inner_origin,
            inner_size,
            inner_radii,
            scale_fill_alpha(fill.clone(), fade),
        );
    }
    cx.fill_rounded_rect(origin, size, radii, scale_fill_alpha(fill.clone(), fade))
}

/// Asynchronous action pill button with a trailing circular droplet that merges smoothly into the
/// button capsule during `Pending` and `Success` phases.
///
/// Styled via [`crate::WidgetTheme::action_button_style`] so neutral themes render solid/bordered
/// pills while optical themes (such as Liquid Glass) supply translucent backdrop effects.
pub struct ActionButton {
    label: Property<SharedString>,
    pending_label: Option<Property<SharedString>>,
    success_label: Option<Property<SharedString>>,
    phase: Signal<ActionButtonPhase>,
    variant: Option<SharedString>,
    size: ControlSize,
    disabled: Property<bool>,
    reset_after: Duration,
    icon: Option<IconSource>,
    on_action: Option<ActionCallback>,
    focus_handle: Option<FocusHandle>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
}

impl ActionButton {
    /// Creates a new [`ActionButton`] with idle `label` driven by `phase`.
    pub fn new(label: impl Into<Property<SharedString>>, phase: Signal<ActionButtonPhase>) -> Self {
        Self {
            label: label.into(),
            pending_label: None,
            success_label: None,
            phase,
            variant: None,
            size: ControlSize::Md,
            disabled: false.into(),
            reset_after: Duration::ZERO,
            icon: None,
            on_action: None,
            focus_handle: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Sets the label shown while [`ActionButtonPhase::Pending`] is active.
    pub fn pending_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.pending_label = Some(label.into());
        self
    }

    /// Sets the label shown while [`ActionButtonPhase::Success`] is active.
    pub fn success_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.success_label = Some(label.into());
        self
    }

    /// Sets the named visual variant (for example `"primary"`, `"tinted"`, or `"clear"`).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a control size tier (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Disables user activation when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Automatically resets [`ActionButtonPhase::Success`] back to [`ActionButtonPhase::Idle`] after `duration`.
    pub fn reset_after(mut self, duration: Duration) -> Self {
        self.reset_after = duration;
        self
    }

    /// Sets the custom idle icon inside the trailing droplet (defaults to `ChevronRight`).
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Registers the callback invoked when the user activates the button from [`ActionButtonPhase::Idle`].
    pub fn on_action(
        mut self,
        callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Attaches an explicit [`FocusHandle`].
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Binds an explicit [`WidgetThemeRuntime`] instead of reading context.
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }
}

impl Styled for ActionButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for ActionButton {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let initial_phase = *cx.read(self.phase).unwrap_or(&ActionButtonPhase::Idle);
        let initial_merged = matches!(
            initial_phase,
            ActionButtonPhase::Pending | ActionButtonPhase::Success
        );

        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focused = cx.signal(false);

        let phase_sig = self.phase;
        let disabled_prop = self.disabled;
        let variant = self.variant;
        let size = self.size;
        let reset_after = self.reset_after;

        let theme_sig = runtime.map(|rt| rt.state_signal());
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("action button disabled");

        let resolved = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let phase = *r.read(phase_sig)?;
                    let dis = *r.read(is_disabled)?;
                    let hov = !dis && *r.read(hovered)?;
                    let prs = !dis && *r.read(pressed)?;
                    let foc = !dis && *r.read(focused)?;
                    let spec = ActionButtonSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let state = ActionButtonState {
                        phase,
                        hovered: hov,
                        pressed: prs,
                        focused: foc,
                        disabled: dis,
                    };
                    let (style, reduced) = if let Some(sig) = theme_sig {
                        let ts = r.read(sig)?;
                        (ts.theme.action_button_style(spec, state), ts.reduced_motion)
                    } else {
                        (ActionButtonStyle::unstyled(spec, state), false)
                    };
                    Ok((style, reduced))
                }
            })
            .expect("action button style");

        let initial_style = &cx.read(resolved).expect("initial style").0;
        let height = initial_style.height;
        let pad_l = initial_style.padding_left;
        let pad_r_idle = initial_style.padding_right_idle;
        let pad_r_merged = initial_style.padding_right_merged;
        let gap_idle = initial_style.droplet_gap;
        let font_size = initial_style.font_size;
        let icon_size = initial_style.icon_size;

        let initial_frame = ActionAnimFrame {
            merge: if initial_merged { 1.0 } else { 0.0 },
            ..ActionAnimFrame::default()
        };
        let anim_sig = cx.signal(initial_frame);
        let anim_active = cx.signal(false);
        let settled_for = cx.signal((false, false, initial_phase));
        let measured_label_w = Rc::new(Cell::new(0.0f32));
        let spring_state = Rc::new(RefCell::new(ActionSpringState {
            grow_x: SpringState::settled(0.0),
            grow_y: SpringState::settled(0.0),
            press: SpringState::settled(0.0),
            merge: SpringState::settled(if initial_merged { 1.0 } else { 0.0 }),
            pulse: SpringState::settled(0.0),
            label_w: SpringState::settled(0.0),
            label_w_initialized: false,
            measured_label_w: Rc::clone(&measured_label_w),
            spin_angle: 0.0,
            success_elapsed: Duration::ZERO,
            last_state: initial_phase,
            last_frame: initial_frame,
            clock: FrameClock::default(),
        }));

        let needs_tick = cx
            .derived(move |r| {
                let st = *r.read(phase_sig)?;
                let dis = *r.read(is_disabled)?;
                let reduced = r.read(resolved)?.1;
                if reduced {
                    return Ok(st == ActionButtonPhase::Success && !reset_after.is_zero());
                }
                if st == ActionButtonPhase::Pending {
                    return Ok(true);
                }
                if st == ActionButtonPhase::Success && !reset_after.is_zero() {
                    return Ok(true);
                }
                let hov = !dis && *r.read(hovered)?;
                let prs = !dis && *r.read(pressed)?;
                Ok(*r.read(anim_active)? || (hov || prs, prs, st) != *r.read(settled_for)?)
            })
            .expect("action button anim tick");

        let idle_label = self.label;
        let pending_label = self.pending_label;
        let success_label = self.success_label;
        let active_label = cx
            .derived(move |r| match *r.read(phase_sig)? {
                ActionButtonPhase::Idle => Ok(r.read_prop(&idle_label)?),
                ActionButtonPhase::Pending => match &pending_label {
                    Some(lbl) => Ok(r.read_prop(lbl)?),
                    None => Ok(r.read_prop(&idle_label)?),
                },
                ActionButtonPhase::Success => match &success_label {
                    Some(lbl) => Ok(r.read_prop(lbl)?),
                    None => Ok(r.read_prop(&idle_label)?),
                },
            })
            .expect("action button active label");

        let on_action = self.on_action;
        let activate: ActionCallback = Rc::new(move |cx| {
            if *cx.read(is_disabled)? || *cx.read(phase_sig)? != ActionButtonPhase::Idle {
                return Ok(());
            }
            if let Some(cb) = &on_action {
                cb(cx)?;
            }
            Ok(())
        });

        let press_behavior = Pressable::new({
            let activate = Rc::clone(&activate);
            move |cx| activate(cx)
        })
        .pressed_signal(pressed);

        let is_idle_sig = cx
            .derived(move |r| Ok(*r.read(phase_sig)? == ActionButtonPhase::Idle))
            .expect("action button is idle");
        let is_pending_sig = cx
            .derived(move |r| Ok(*r.read(phase_sig)? == ActionButtonPhase::Pending))
            .expect("action button is pending");
        let is_success_sig = cx
            .derived(move |r| Ok(*r.read(phase_sig)? == ActionButtonPhase::Success))
            .expect("action button is success");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(resolved)?.0.fg))
            .expect("action button fg");
        let idle_icon = self
            .icon
            .unwrap_or_else(|| IconSource::builtin(BuiltinIcon::ChevronRight));
        let check_icon = IconSource::builtin(BuiltinIcon::Check);
        let icon_ctx = IconContext {
            size: Property::from(solor::Length::from(icon_size)),
            color: icon_fg,
        };

        let split_shadows = cx
            .derived(move |r| {
                let merge = r.read(anim_sig)?.merge;
                let factor = 1.0 - smoothstep(0.15, 0.45, merge);
                Ok(scale_shadows(&r.read(resolved)?.0.shadows, factor))
            })
            .expect("action split shadows");
        let merged_shadows = cx
            .derived(move |r| {
                let merge = r.read(anim_sig)?.merge;
                let factor = smoothstep(0.25, 0.65, merge);
                Ok(scale_shadows(&r.read(resolved)?.0.shadows, factor))
            })
            .expect("action merged shadows");

        let mut root = div()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .h(height)
            .role(Role::Button)
            .label(Property::from_signal(active_label, Clone::clone))
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .opacity(Property::from_signal(is_disabled, |&d| {
                if d { 0.45 } else { 1.0 }
            }))
            .cursor(Property::from_signal(is_disabled, |&d| {
                if d {
                    solor::style::Cursor::NotAllowed
                } else {
                    solor::style::Cursor::Pointer
                }
            }))
            .transform(Property::from_signal(anim_sig, |a| {
                let s_pulse = 1.0 + 0.065 * a.pulse;
                let fx = (1.0 + (a.sx - 1.0) * 0.45) * s_pulse;
                let fy = (1.0 + (a.sy - 1.0) * 0.45) * s_pulse;
                if (fx - 1.0).abs() > 1e-4 || (fy - 1.0).abs() > 1e-4 {
                    Rc::from([Transform::Scale(fx, fy)])
                } else {
                    Rc::from([])
                }
            }))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |vis, cx| cx.set(focused, vis))
            .on_blur(move |cx| cx.set(focused, false))
            .pressable(press_behavior)
            .on_frame_when(needs_tick, {
                let spring_state = Rc::clone(&spring_state);
                move |now, cx| {
                    let mut st_val = *cx.read(phase_sig)?;
                    let dis = *cx.read(is_disabled)?;
                    let reduced = cx.read(resolved)?.1;
                    let hov = !dis && *cx.read(hovered)?;
                    let prs = !dis && *cx.read(pressed)?;

                    let mut s = spring_state.borrow_mut();
                    let dt = s.clock.dt(now);
                    if st_val != s.last_state {
                        if st_val == ActionButtonPhase::Success && !reduced {
                            s.pulse.snap(1.0);
                        }
                        s.success_elapsed = Duration::ZERO;
                        s.last_state = st_val;
                    }

                    if st_val == ActionButtonPhase::Success && !reset_after.is_zero() {
                        s.success_elapsed += Duration::from_secs_f32(dt);
                        if s.success_elapsed >= reset_after {
                            st_val = ActionButtonPhase::Idle;
                            s.last_state = ActionButtonPhase::Idle;
                            s.success_elapsed = Duration::ZERO;
                            drop(s);
                            cx.set(phase_sig, ActionButtonPhase::Idle)?;
                            s = spring_state.borrow_mut();
                        }
                    }

                    let target_merged = if matches!(
                        st_val,
                        ActionButtonPhase::Pending | ActionButtonPhase::Success
                    ) {
                        1.0
                    } else {
                        0.0
                    };

                    let measured_w = s.measured_label_w.get();
                    if measured_w > 0.0 && !s.label_w_initialized {
                        s.label_w.snap(measured_w);
                        s.label_w_initialized = true;
                    }

                    if reduced {
                        s.merge.snap(target_merged);
                        s.grow_x.snap(0.0);
                        s.grow_y.snap(0.0);
                        s.press.snap(0.0);
                        s.pulse.snap(0.0);
                        if measured_w > 0.0 {
                            s.label_w.snap(measured_w);
                            s.label_w_initialized = true;
                        }
                        s.spin_angle = 0.0;
                        s.clock.reset();
                        let reset_waiting =
                            st_val == ActionButtonPhase::Success && !reset_after.is_zero();
                        let frame = ActionAnimFrame {
                            sx: 1.0,
                            sy: 1.0,
                            merge: target_merged,
                            pulse: 0.0,
                            label_w: if s.label_w_initialized {
                                s.label_w.value
                            } else {
                                0.0
                            },
                            spin_angle: 0.0,
                        };
                        let changed = frame != s.last_frame;
                        if changed {
                            s.last_frame = frame;
                        }
                        drop(s);
                        if changed {
                            cx.set(anim_sig, frame)?;
                        }
                        cx.set(settled_for, (hov || prs, prs, st_val))?;
                        return cx.set(anim_active, reset_waiting);
                    }

                    if prs {
                        s.grow_x.snap(0.0);
                        s.grow_y.snap(0.0);
                    }
                    let target_hov = if hov && !prs { 1.0 } else { 0.0 };
                    let ax = s
                        .grow_x
                        .step(target_hov, SPRING_HOVER_X.0, SPRING_HOVER_X.1, dt);
                    let ay = s
                        .grow_y
                        .step(target_hov, SPRING_HOVER_Y.0, SPRING_HOVER_Y.1, dt);
                    let press_spring = if prs {
                        SPRING_BUTTON_PRESS_IN
                    } else {
                        SPRING_BUTTON_PRESS_OUT
                    };
                    let ap = s.press.step(
                        if prs { 1.0 } else { 0.0 },
                        press_spring.0,
                        press_spring.1,
                        dt,
                    );
                    // Critically damped merge and label width prevent bounce before separation.
                    let am = s.merge.step(target_merged, 15.0, 1.0, dt);
                    let apu = s.pulse.step(0.0, 16.0, 0.85, dt);
                    let alw = if s.label_w_initialized && measured_w > 0.0 {
                        s.label_w.step(measured_w, 16.0, 1.0, dt)
                    } else {
                        false
                    };
                    if st_val == ActionButtonPhase::Pending {
                        s.spin_angle = (s.spin_angle + dt * TAU * 1.35) % TAU;
                    }

                    let hover_gate = (1.0 - s.press.value.clamp(0.0, 1.0)).max(0.0);
                    let sx = (1.0 + 0.028 * s.grow_x.value * hover_gate + 0.058 * s.press.value)
                        .clamp(0.92, 1.15);
                    let sy = (1.0 + 0.040 * s.grow_y.value * hover_gate + 0.058 * s.press.value)
                        .clamp(0.92, 1.15);
                    let moving = ax
                        || ay
                        || ap
                        || am
                        || apu
                        || alw
                        || st_val == ActionButtonPhase::Pending
                        || (st_val == ActionButtonPhase::Success && !reset_after.is_zero());
                    if !moving {
                        s.clock.reset();
                    }
                    let frame = ActionAnimFrame {
                        sx,
                        sy,
                        merge: s.merge.value.clamp(0.0, 1.0),
                        pulse: s.pulse.value.clamp(0.0, 1.2),
                        label_w: if s.label_w_initialized {
                            s.label_w.value.max(0.0)
                        } else {
                            0.0
                        },
                        spin_angle: s.spin_angle,
                    };
                    let changed = frame != s.last_frame;
                    if changed {
                        s.last_frame = frame;
                    }
                    drop(s);
                    if changed {
                        cx.set(anim_sig, frame)?;
                    }
                    if !moving {
                        cx.set(settled_for, (hov || prs, prs, st_val))?;
                    }
                    cx.set(anim_active, moving)
                }
            })
            // Unified container background painted once droplet merges into the pill body.
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let merge_fade = smoothstep(0.22, 0.78, a.merge);
                        if merge_fade <= 0.01 {
                            return Ok(());
                        }
                        let st = &paint_cx.read(resolved)?.0;
                        let pulse_scale = 1.0 + 0.075 * a.pulse;
                        if let Some(bd) = &st.merged_backdrop {
                            bd.paint_in_transformed(
                                paint_cx,
                                Origin::default(),
                                paint_cx.size,
                                a.sx * pulse_scale,
                                a.sy * pulse_scale,
                                None,
                                merge_fade,
                            )
                        } else {
                            paint_scaled_capsule(
                                paint_cx,
                                a.sx * pulse_scale,
                                a.sy * pulse_scale,
                                &st.merged_bg,
                                st.border_width.get(),
                                st.border_color,
                                merge_fade,
                            )
                        }
                    }),
            )
            .bind_base_style(resolved, true, |(st, _), s| {
                let ring: FocusRingStyle = st.focus_ring;
                s.rounded(st.radius)
                    .outline_style(ring.style)
                    .outline_width(ring.width)
                    .outline_offset(ring.offset)
                    .outline_color(ring.color)
            })
            .shadow(Property::from_signal(merged_shadows, Clone::clone));

        if let Some(handle) = self.focus_handle {
            root = root.track_focus(handle);
        }

        let label_w_sig = cx
            .derived(move |r| {
                let reduced = r.read(resolved)?.1;
                let lw = r.read(anim_sig)?.label_w;
                Ok(if reduced || lw <= 0.0 {
                    Length::Auto
                } else {
                    Length::from(px(lw))
                })
            })
            .expect("action button label width");
        let label_w_prop = Property::from_signal(label_w_sig, Clone::clone);
        let measured_for_paint = Rc::clone(&measured_label_w);

        let main_pill = div()
            .relative()
            .h(height)
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(999.0))
            .pl(pad_l)
            .pr(Property::from_signal(anim_sig, move |a| {
                solor::AbsoluteLength::from(px(
                    pad_r_idle.get() * (1.0 - a.merge) + pad_r_merged.get() * a.merge
                ))
            }))
            .pointer_events(PointerEvents::None)
            .shadow(Property::from_signal(split_shadows, Clone::clone))
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let split_fade = 1.0 - smoothstep(0.32, 0.86, a.merge);
                        if split_fade <= 0.01 {
                            return Ok(());
                        }
                        let st = &paint_cx.read(resolved)?.0;
                        if let Some(bd) = &st.pill_backdrop {
                            bd.paint_in_transformed(
                                paint_cx,
                                Origin::default(),
                                paint_cx.size,
                                a.sx,
                                a.sy,
                                None,
                                split_fade,
                            )
                        } else {
                            paint_scaled_capsule(
                                paint_cx,
                                a.sx,
                                a.sy,
                                &st.bg,
                                st.border_width.get(),
                                st.border_color,
                                split_fade,
                            )
                        }
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .opacity(0.0)
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        measured_for_paint.set(paint_cx.size.width.get());
                        Ok(())
                    })
                    .child(
                        text(active_label)
                            .whitespace_nowrap()
                            .text_size(font_size)
                            .font_weight(600),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .overflow(Overflow::Hidden)
                    .w(label_w_prop)
                    .child(
                        text(active_label)
                            .whitespace_nowrap()
                            .text_size(font_size)
                            .font_weight(600)
                            .bind_base_style(resolved, true, |(st, _), s| s.text_color(st.fg)),
                    ),
            );

        let droplet = div()
            .relative()
            .w(height)
            .h(height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(999.0))
            .ml(Property::from_signal(anim_sig, move |a| {
                solor::AbsoluteLength::from(px(gap_idle.get() * (1.0 - a.merge)))
            }))
            .pointer_events(PointerEvents::None)
            .shadow(Property::from_signal(split_shadows, Clone::clone))
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let drop_fade = 1.0 - smoothstep(0.28, 0.80, a.merge);
                        if drop_fade <= 0.01 {
                            return Ok(());
                        }
                        let st = &paint_cx.read(resolved)?.0;
                        if let Some(bd) = &st.droplet_backdrop {
                            bd.paint_in_transformed(
                                paint_cx,
                                Origin::default(),
                                paint_cx.size,
                                a.sx,
                                a.sy,
                                None,
                                drop_fade,
                            )
                        } else {
                            paint_scaled_capsule(
                                paint_cx,
                                a.sx,
                                a.sy,
                                &st.droplet_bg,
                                st.border_width.get(),
                                st.border_color,
                                drop_fade,
                            )
                        }
                    }),
            )
            .child({
                let idle_el = idle_icon.render(&icon_ctx, cx);
                div()
                    .pointer_events(PointerEvents::None)
                    .display(Property::from_signal(is_idle_sig, |&v| {
                        if v { Display::Flex } else { Display::None }
                    }))
                    .child(idle_el)
            })
            .child_when(is_pending_sig, move || {
                div()
                    .w(icon_size)
                    .h(icon_size)
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let fg = paint_cx.read(resolved)?.0.fg;
                        let cx_pt = paint_cx.size.width.get() * 0.5;
                        let cy_pt = paint_cx.size.height.get() * 0.5;
                        let r = (cx_pt.min(cy_pt) - 1.5).max(3.0);
                        let pts = arc_points(cx_pt, cy_pt, r, a.spin_angle, TAU * 0.72, 18);
                        paint_cx.stroke_polyline(pts, Stroke::from(px(2.2)), fg)
                    })
            })
            .child({
                let check_el = check_icon.render(&icon_ctx, cx);
                div()
                    .pointer_events(PointerEvents::None)
                    .display(Property::from_signal(is_success_sig, |&v| {
                        if v { Display::Flex } else { Display::None }
                    }))
                    .child(check_el)
            });

        root = root.child(main_pill).child(droplet);
        root.style().refine(&self.user_style);
        root
    }
}
