//! Drag-to-confirm slider pill with a collapsing track, bare-track mode, and optical lens thumb.
use std::{
    cell::{Cell, RefCell},
    f32::consts::TAU,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, FocusHandle, IntoElement, Pixels, Render, SharedString, Signal,
    Stroke, StyleRefinement, Styled, div,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::PointerId,
    px,
    semantics::Role,
    style::{BorderPaint, Corners, Cursor, PointerEvents, Property, Transform},
    text,
};

use super::shared::{FrameClock, SpringState, arc_points, lerp_f32, scale_fill_alpha, smoothstep};
use crate::{
    appearance::{
        SlideToConfirmPhase, SlideToConfirmSpec, SlideToConfirmState, SlideToConfirmStyle,
        WidgetThemeRuntime, color_mix, color_with_alpha, resolve_widget_theme,
    },
    icon::{IconContext, IconSource},
    style::ControlSize,
};

type ConfirmCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

const SPRING_DRAG: (f32, f32) = (40.0, 0.999);
const SPRING_SLIDE: (f32, f32) = (14.0, 0.75);
const SPRING_HOME: (f32, f32) = (22.0, 0.75);
const SPRING_TAIL: (f32, f32) = (17.0, 0.80);
const SPRING_LENS: (f32, f32) = (16.0, 0.60);
const SPRING_DRAW: (f32, f32) = (13.4, 1.0);
const SPRING_POP_X: (f32, f32) = (17.0, 0.42);
const SPRING_POP_Y: (f32, f32) = (12.0, 0.34);

const FLICK_SPEED_PX_MS: f32 = 0.60;
const FLICK_MIN_WAY: f32 = 0.50;
const OVERFLOW_PX: f32 = 16.0;
const WALL_GIVE: f32 = 0.75;
const RUBBER_TRACK: f32 = 0.78;
const FILL_SHOWN_PX: f32 = 6.0;
const DRAWN_THRESHOLD: f32 = 0.99;
const SPIN_AT: f32 = 0.60;
const REFORM_AT: f32 = 0.75;
const REOPEN_AT: f32 = 0.09;
const HINT_INTERVAL: Duration = Duration::from_millis(4200);

const CHEVRON_PTS: [(f32, f32); 3] = [(9.5, 5.5), (16.0, 12.0), (9.5, 18.5)];
const CHECK_PTS: [(f32, f32); 3] = [(4.5, 12.75), (10.5, 18.75), (19.5, 5.25)];

fn mark_polyline(
    box_w: f32,
    box_h: f32,
    glyph_side: f32,
    morph: f32,
    scale: f32,
) -> (Vec<Origin>, f32) {
    let u = (glyph_side / 24.0) * scale;
    let cx = box_w * 0.5;
    let cy = box_h * 0.5;
    let pts = (0..3)
        .map(|i| {
            let x = lerp_f32(CHEVRON_PTS[i].0, CHECK_PTS[i].0, morph) - 12.0;
            let y = lerp_f32(CHEVRON_PTS[i].1, CHECK_PTS[i].1, morph) - 12.0;
            Origin {
                x: px(cx + x * u),
                y: px(cy + y * u),
            }
        })
        .collect();
    (pts, (2.25 * u).max(1.5))
}

#[derive(Default)]
struct SlideSimState {
    pos: SpringState,
    tail: SpringState,
    lens: SpringState,
    collapse: SpringState,
    spin: SpringState,
    dissolve: SpringState,
    morph: SpringState,
    swap: SpringState,
    pop_x: SpringState,
    pop_y: SpringState,
    dragging: bool,
    locked: bool,
    arrived: bool,
    reopening: bool,
    homing: bool,
    greeted: bool,
    nudged: bool,
    pointer_id: Option<PointerId>,
    down_x: f32,
    start_pos_px: f32,
    drag_goal_px: f32,
    last_x: f32,
    last_t: Option<Instant>,
    velocity_px_ms: f32,
    speed_norm: f32,
    track_width: f32,
    hint_elapsed: Duration,
    shimmer_phase: f32,
    spin_angle: f32,
    success_elapsed: Duration,
    last_state: SlideToConfirmPhase,
    last_frame: SlideAnimFrame,
    clock: FrameClock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SlideAnimFrame {
    pos_px: f32,
    shown_px: f32,
    tail_px: f32,
    travel_px: f32,
    progress: f32,
    lens: f32,
    collapse: f32,
    spin: f32,
    dissolve: f32,
    morph: f32,
    swap: f32,
    stretch_x: f32,
    stretch_y: f32,
    pop_x: f32,
    pop_y: f32,
    spin_angle: f32,
    shimmer_phase: f32,
    traveling: bool,
}

impl Default for SlideAnimFrame {
    fn default() -> Self {
        Self {
            pos_px: 0.0,
            shown_px: 0.0,
            tail_px: 0.0,
            travel_px: 200.0,
            progress: 0.0,
            lens: 0.0,
            collapse: 0.0,
            spin: 0.0,
            dissolve: 0.0,
            morph: 0.0,
            swap: 0.0,
            stretch_x: 1.0,
            stretch_y: 1.0,
            pop_x: 0.0,
            pop_y: 0.0,
            spin_angle: 0.0,
            shimmer_phase: 0.0,
            traveling: false,
        }
    }
}

/// Interactive slide-to-confirm control with track collapse, optional bare-track mode,
/// velocity-flick detection, rubber-band snapback, and keyboard activation.
///
/// Styled via [`crate::WidgetTheme::slide_to_confirm_style`].
pub struct SlideToConfirm {
    label: Property<SharedString>,
    pending_label: Option<Property<SharedString>>,
    success_label: Option<Property<SharedString>>,
    phase: Signal<SlideToConfirmPhase>,
    variant: Option<SharedString>,
    size: ControlSize,
    track_height: Option<Pixels>,
    disabled: Property<bool>,
    threshold: f32,
    reset_after: Duration,
    shimmer: bool,
    fill: bool,
    hint: bool,
    icon: Option<IconSource>,
    on_confirm: Option<ConfirmCallback>,
    focus_handle: Option<FocusHandle>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
}

impl SlideToConfirm {
    /// Creates a [`SlideToConfirm`] slider bound to lifecycle `phase`.
    pub fn new(
        label: impl Into<Property<SharedString>>,
        phase: Signal<SlideToConfirmPhase>,
    ) -> Self {
        Self {
            label: label.into(),
            pending_label: None,
            success_label: None,
            phase,
            variant: None,
            size: ControlSize::Md,
            track_height: None,
            disabled: false.into(),
            threshold: 0.90,
            reset_after: Duration::ZERO,
            shimmer: true,
            fill: true,
            hint: false,
            icon: None,
            on_confirm: None,
            focus_handle: None,
            theme: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Sets the label displayed beside the collapsed ring during [`SlideToConfirmPhase::Pending`].
    pub fn pending_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.pending_label = Some(label.into());
        self
    }

    /// Sets the label displayed beside the collapsed ring during [`SlideToConfirmPhase::Success`].
    pub fn success_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.success_label = Some(label.into());
        self
    }

    /// Sets the named visual variant (for example `"neutral"` for monochrome confirmation styling).
    pub fn variant(mut self, variant: impl Into<SharedString>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a size tier (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Overrides the track pill height while proportionally scaling thumb inset, font, and glyph.
    pub fn track_height(mut self, height: Pixels) -> Self {
        self.track_height = Some(height);
        self
    }

    /// Disables dragging and keyboard activation when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Sets the normalized completion threshold (`0.5..=0.99`, default `0.90`).
    pub fn threshold(mut self, threshold: f32) -> Self {
        self.threshold = threshold.clamp(0.50, 0.99);
        self
    }

    /// Automatically resets [`SlideToConfirmPhase::Success`] back to [`SlideToConfirmPhase::Idle`].
    pub fn reset_after(mut self, duration: Duration) -> Self {
        self.reset_after = duration;
        self
    }

    /// Toggles the resting label shimmer animation (`true` by default).
    pub fn shimmer(mut self, enabled: bool) -> Self {
        self.shimmer = enabled;
        self
    }

    /// Toggles whether dragging pulls a colored progress fill behind the thumb (`true` by default).
    pub fn fill(mut self, enabled: bool) -> Self {
        self.fill = enabled;
        self
    }

    /// Toggles subtle periodic idle nudges on the thumb until touched (`false` by default).
    pub fn hint(mut self, enabled: bool) -> Self {
        self.hint = enabled;
        self
    }

    /// Overrides the resting thumb icon; transitions cleanly into the checkmark when confirmed.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Registers the callback invoked when the user confirms via drag, flick, or keyboard.
    pub fn on_confirm(
        mut self,
        callback: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_confirm = Some(Rc::new(callback));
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

impl Styled for SlideToConfirm {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for SlideToConfirm {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_widget_theme(cx, self.theme);
        let initial_phase = *cx.read(self.phase).unwrap_or(&SlideToConfirmPhase::Idle);
        let initial_locked = initial_phase != SlideToConfirmPhase::Idle;

        let hovered = cx.signal(false);
        let focused = cx.signal(false);
        let dragging_sig = cx.signal(false);
        let phase_sig = self.phase;
        let disabled_prop = self.disabled;
        let variant = self.variant;
        let size = self.size;
        let threshold = self.threshold;
        let reset_after = self.reset_after;
        let shimmer_enabled = self.shimmer;
        let fill_enabled = self.fill;
        let hint_enabled = self.hint;
        let custom_icon = self.icon;
        let has_custom_icon = custom_icon.is_some();

        let theme_sig = runtime.map(|rt| rt.state_signal());
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("slide confirm disabled");

        let resolved = cx
            .derived({
                let variant = variant.clone();
                move |r| {
                    let phase = *r.read(phase_sig)?;
                    let dis = *r.read(is_disabled)?;
                    let drag = !dis && *r.read(dragging_sig)?;
                    let hov = !dis && *r.read(hovered)?;
                    let foc = !dis && *r.read(focused)?;
                    let spec = SlideToConfirmSpec {
                        variant: variant.as_deref(),
                        size,
                    };
                    let state = SlideToConfirmState {
                        phase,
                        dragging: drag,
                        hovered: hov,
                        focused: foc,
                        disabled: dis,
                    };
                    let (style, reduced) = if let Some(sig) = theme_sig {
                        let ts = r.read(sig)?;
                        (
                            ts.theme.slide_to_confirm_style(spec, state),
                            ts.reduced_motion,
                        )
                    } else {
                        (SlideToConfirmStyle::unstyled(spec, state), false)
                    };
                    Ok((style, reduced))
                }
            })
            .expect("slide confirm style");

        let initial_style = &cx.read(resolved).expect("initial slide style").0;
        let base_height = initial_style.height.get();
        let height = self
            .track_height
            .map(|h| h.get().max(1.0))
            .unwrap_or(base_height);
        let h_scale = height / base_height.max(1.0);
        let pad = if self.track_height.is_some() {
            (initial_style.pad.get() * h_scale.sqrt()).clamp(0.0, height * 0.5)
        } else {
            initial_style.pad.get().clamp(0.0, height * 0.5)
        };
        let thumb_d = (height - 2.0 * pad).max(0.0);
        let font_size = if self.track_height.is_some() {
            px((initial_style.font_size.get() * h_scale.sqrt()).max(1.0))
        } else {
            initial_style.font_size
        };
        let icon_size = if self.track_height.is_some() {
            px((initial_style.icon_size.get() * h_scale.powf(0.85)).max(1.0))
        } else {
            initial_style.icon_size
        };
        let min_width = initial_style.min_width;

        let travel_for = move |track_w: f32| (track_w - height).max(1.0);
        let initial_w = min_width.get().max(height);
        let initial_travel = travel_for(initial_w);
        let initial_pos_px = if initial_locked { initial_travel } else { 0.0 };
        let initial_collapse = if initial_locked { 1.0 } else { 0.0 };
        let initial_confirmed = initial_phase == SlideToConfirmPhase::Success;

        let initial_frame = SlideAnimFrame {
            pos_px: initial_pos_px,
            shown_px: initial_pos_px,
            tail_px: initial_pos_px,
            travel_px: initial_travel,
            progress: if initial_locked { 1.0 } else { 0.0 },
            collapse: initial_collapse,
            spin: if initial_phase == SlideToConfirmPhase::Pending {
                1.0
            } else {
                0.0
            },
            dissolve: if initial_confirmed { 1.0 } else { 0.0 },
            morph: if initial_confirmed { 1.0 } else { 0.0 },
            swap: if initial_confirmed { 1.0 } else { 0.0 },
            ..SlideAnimFrame::default()
        };

        let sim = Rc::new(RefCell::new(SlideSimState {
            pos: SpringState::settled(initial_pos_px),
            tail: SpringState::settled(initial_pos_px),
            lens: SpringState::settled(0.0),
            collapse: SpringState::settled(initial_collapse),
            spin: SpringState::settled(initial_frame.spin),
            dissolve: SpringState::settled(initial_frame.dissolve),
            morph: SpringState::settled(initial_frame.morph),
            swap: SpringState::settled(initial_frame.swap),
            pop_x: SpringState::settled(0.0),
            pop_y: SpringState::settled(0.0),
            locked: initial_locked,
            arrived: initial_locked,
            greeted: initial_confirmed,
            track_width: initial_w,
            last_state: initial_phase,
            last_frame: initial_frame,
            ..SlideSimState::default()
        }));
        let measured_width = Rc::new(Cell::new(initial_w));
        let anim_sig = cx.signal(initial_frame);
        let sim_active = cx.signal(false);
        let settled_for = cx.signal((initial_phase, false));

        let idle_label = self.label;
        let pending_label = self.pending_label;
        let success_label = self.success_label;

        let initial_status_text = match initial_phase {
            SlideToConfirmPhase::Idle => SharedString::from(""),
            SlideToConfirmPhase::Pending => pending_label
                .as_ref()
                .and_then(|p| p.read_in(cx).ok())
                .unwrap_or_default(),
            SlideToConfirmPhase::Success => success_label
                .as_ref()
                .and_then(|p| p.read_in(cx).ok())
                .unwrap_or_default(),
        };
        let last_status_sig = cx.signal(initial_status_text);

        let needs_tick = cx
            .derived(move |r| {
                let st = *r.read(phase_sig)?;
                let dis = *r.read(is_disabled)?;
                let drag = *r.read(dragging_sig)?;
                let reduced = r.read(resolved)?.1;
                if reduced {
                    return Ok(st != SlideToConfirmPhase::Idle || *r.read(sim_active)?);
                }
                if st == SlideToConfirmPhase::Pending {
                    return Ok(true);
                }
                if st == SlideToConfirmPhase::Idle && !dis && (shimmer_enabled || hint_enabled) {
                    return Ok(true);
                }
                if st == SlideToConfirmPhase::Success && !reset_after.is_zero() {
                    return Ok(true);
                }
                Ok(*r.read(sim_active)? || (st, drag) != *r.read(settled_for)?)
            })
            .expect("slide confirm tick");

        let a11y_label = cx
            .derived({
                let idle_label = idle_label.clone();
                let pending_label = pending_label.clone();
                let success_label = success_label.clone();
                move |r| match *r.read(phase_sig)? {
                    SlideToConfirmPhase::Idle => Ok(r.read_prop(&idle_label)?),
                    SlideToConfirmPhase::Pending => match &pending_label {
                        Some(lbl) => Ok(r.read_prop(lbl)?),
                        None => Ok(r.read_prop(&idle_label)?),
                    },
                    SlideToConfirmPhase::Success => match &success_label {
                        Some(lbl) => Ok(r.read_prop(lbl)?),
                        None => Ok(r.read_prop(&idle_label)?),
                    },
                }
            })
            .expect("slide confirm a11y label");

        let on_confirm = self.on_confirm;
        let trigger_confirm: ConfirmCallback = {
            let sim = Rc::clone(&sim);
            Rc::new(move |cx| {
                if let Some(cb) = &on_confirm {
                    cb(cx)?;
                }
                let next_phase = *cx.read(phase_sig)?;
                let mut s = sim.borrow_mut();
                s.last_state = next_phase;
                if next_phase == SlideToConfirmPhase::Idle {
                    s.locked = false;
                    s.arrived = false;
                } else {
                    s.locked = true;
                    s.arrived = true;
                }
                Ok(())
            })
        };

        let icon_fg = cx
            .derived(move |r| {
                let a = *r.read(anim_sig)?;
                let st = &r.read(resolved)?.0;
                if a.dissolve > 0.5 {
                    Ok(st.thumb_success_fg)
                } else if a.traveling {
                    Ok(if fill_enabled {
                        st.label_active_color
                    } else {
                        st.thumb_traveling_fg
                    })
                } else {
                    Ok(st.thumb_fg)
                }
            })
            .expect("slide icon fg");

        let icon_ctx = IconContext {
            size: Property::from(solor::Length::from(icon_size)),
            color: icon_fg,
        };

        let mut root = div()
            .relative()
            .w(min_width)
            .h(px(height))
            .role(Role::Slider)
            .label(Property::from_signal(a11y_label, Clone::clone))
            .disabled(disabled_prop.clone())
            .tab_stop(disabled_prop.map(|d| !d))
            .opacity(Property::from_signal(is_disabled, |&d| {
                if d { 0.45 } else { 1.0 }
            }))
            .cursor(Property::from_signal(is_disabled, |&d| {
                if d { Cursor::NotAllowed } else { Cursor::Grab }
            }))
            .bind_base_style(resolved, true, |(st, _), s| {
                s.rounded(st.radius)
                    .outline_style(st.focus_ring.style)
                    .outline_width(st.focus_ring.width)
                    .outline_offset(st.focus_ring.offset)
                    .outline_color(st.focus_ring.color)
            })
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |vis, cx| cx.set(focused, vis))
            .on_blur(move |cx| cx.set(focused, false))
            .on_pointer_down({
                let sim = Rc::clone(&sim);
                let measured_width = Rc::clone(&measured_width);
                move |event, cx| {
                    if !event.is_primary_action()
                        || *cx.read(is_disabled)?
                        || *cx.read(phase_sig)? != SlideToConfirmPhase::Idle
                    {
                        return Ok(());
                    }
                    let track_w = event.bounds().size.width.get().max(measured_width.get());
                    measured_width.set(track_w);
                    let travel = travel_for(track_w);
                    let local_x = event.local_position().x.get();
                    {
                        let mut s = sim.borrow_mut();
                        if s.last_state != SlideToConfirmPhase::Idle {
                            s.locked = false;
                            s.reopening = false;
                            s.arrived = false;
                            s.pos.snap(0.0);
                            s.collapse.snap(0.0);
                            s.last_state = SlideToConfirmPhase::Idle;
                        }
                        if (s.locked && !s.reopening) || s.dragging {
                            return Ok(());
                        }
                        s.reopening = false;
                        s.locked = false;
                        let cur_pos = s.pos.value.clamp(0.0, travel);
                        let thumb_left = pad + cur_pos;
                        if local_x < thumb_left - 10.0 || local_x > thumb_left + thumb_d + 10.0 {
                            return Ok(());
                        }
                    }
                    {
                        let mut s = sim.borrow_mut();
                        let cur_pos = s.pos.value.clamp(0.0, travel);
                        s.track_width = track_w;
                        s.nudged = true;
                        s.homing = false;
                        s.dragging = true;
                        s.pointer_id = Some(event.pointer_id());
                        s.down_x = event.sample.position.x.get();
                        s.start_pos_px = cur_pos;
                        s.drag_goal_px = cur_pos;
                        s.last_x = s.down_x;
                        s.last_t = Some(Instant::now());
                        s.velocity_px_ms = 0.0;
                    }
                    cx.set(dragging_sig, true)?;
                    cx.set(sim_active, true)?;
                    cx.capture_pointer();
                    Ok(())
                }
            })
            .on_pointer_move({
                let sim = Rc::clone(&sim);
                let trigger_confirm = Rc::clone(&trigger_confirm);
                move |event, cx| {
                    let mut confirm_now = false;
                    let updated = {
                        let mut s = sim.borrow_mut();
                        if !s.dragging || s.pointer_id != Some(event.pointer_id()) {
                            None
                        } else if *cx.read(phase_sig)? != SlideToConfirmPhase::Idle {
                            s.dragging = false;
                            s.pointer_id = None;
                            None
                        } else {
                            let x = event.sample.position.x.get();
                            let now = Instant::now();
                            if let Some(prev_t) = s.last_t {
                                let dt_ms =
                                    now.saturating_duration_since(prev_t).as_secs_f32() * 1000.0;
                                if dt_ms > 1.0 {
                                    let inst = (x - s.last_x) / dt_ms;
                                    s.velocity_px_ms = s.velocity_px_ms * 0.5 + inst * 0.5;
                                }
                            }
                            s.last_x = x;
                            s.last_t = Some(now);
                            let travel = travel_for(s.track_width);
                            let raw_px = s.start_pos_px + (x - s.down_x);
                            s.drag_goal_px = raw_px;
                            let clamped_px = if raw_px < 0.0 {
                                (pad * raw_px) / (thumb_d * 0.5 - raw_px)
                            } else {
                                raw_px.min(travel)
                            };
                            s.pos.snap(clamped_px);
                            s.speed_norm = (s.velocity_px_ms.abs() / 1.8).clamp(0.0, 1.0);
                            if raw_px >= travel {
                                s.dragging = false;
                                s.pointer_id = None;
                                s.locked = true;
                                s.arrived = true;
                                s.pos.snap(travel);
                                confirm_now = true;
                            }
                            let mut frame = s.last_frame;
                            frame.pos_px = s.pos.value;
                            frame.shown_px = s.pos.value.max(-pad);
                            frame.travel_px = travel;
                            frame.progress = (s.pos.value / travel).clamp(0.0, 1.0);
                            frame.stretch_x = 1.0 + 0.20 * s.speed_norm;
                            frame.stretch_y = 1.0 - 0.12 * s.speed_norm;
                            s.last_frame = frame;
                            Some(frame)
                        }
                    };
                    if let Some(frame) = updated {
                        cx.set(anim_sig, frame)?;
                        cx.set(sim_active, true)?;
                    }
                    if confirm_now {
                        cx.set(dragging_sig, false)?;
                        trigger_confirm(cx)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_up({
                let sim = Rc::clone(&sim);
                let trigger_confirm = Rc::clone(&trigger_confirm);
                move |event, cx| {
                    if !event.is_primary_action() {
                        return Ok(());
                    }
                    let should_confirm = {
                        let mut s = sim.borrow_mut();
                        if !s.dragging || s.pointer_id != Some(event.pointer_id()) {
                            return Ok(());
                        }
                        s.dragging = false;
                        s.pointer_id = None;
                        s.speed_norm = 0.0;
                        let travel = travel_for(s.track_width);
                        let way = (s.drag_goal_px.clamp(0.0, travel)) / travel;
                        let flick = s.velocity_px_ms >= FLICK_SPEED_PX_MS && way >= FLICK_MIN_WAY;
                        let confirm = *cx.read(phase_sig)? == SlideToConfirmPhase::Idle
                            && (way >= threshold || flick);
                        if confirm {
                            s.locked = true;
                            s.arrived = true;
                        }
                        confirm
                    };
                    cx.set(dragging_sig, false)?;
                    cx.set(sim_active, true)?;
                    if should_confirm {
                        trigger_confirm(cx)?;
                    }
                    Ok(())
                }
            })
            .on_pointer_cancel({
                let sim = Rc::clone(&sim);
                move |pointer_id, cx| {
                    let mut s = sim.borrow_mut();
                    if s.pointer_id == Some(pointer_id) {
                        s.dragging = false;
                        s.pointer_id = None;
                        s.speed_norm = 0.0;
                        drop(s);
                        cx.set(dragging_sig, false)?;
                        cx.set(sim_active, true)?;
                    }
                    Ok(())
                }
            })
            .on_key_down({
                let sim = Rc::clone(&sim);
                let trigger_confirm = Rc::clone(&trigger_confirm);
                move |event, cx| {
                    if *cx.read(is_disabled)? || *cx.read(phase_sig)? != SlideToConfirmPhase::Idle {
                        return Ok(());
                    }
                    let travel = {
                        let mut s = sim.borrow_mut();
                        if s.last_state != SlideToConfirmPhase::Idle {
                            s.locked = false;
                            s.reopening = false;
                            s.arrived = false;
                            s.pos.snap(0.0);
                            s.collapse.snap(0.0);
                            s.last_state = SlideToConfirmPhase::Idle;
                        }
                        if s.locked && !s.reopening {
                            return Ok(());
                        }
                        s.reopening = false;
                        s.locked = false;
                        travel_for(s.track_width)
                    };
                    match event.key {
                        Key::ArrowRight => {
                            let next_way =
                                ((sim.borrow().pos.value / travel) + 0.10).clamp(0.0, 1.0);
                            let mut s = sim.borrow_mut();
                            s.nudged = true;
                            s.pos.snap(next_way * travel);
                            let commit = next_way >= 0.99;
                            if commit {
                                s.locked = true;
                                s.arrived = true;
                            }
                            drop(s);
                            cx.set(sim_active, true)?;
                            if commit {
                                trigger_confirm(cx)?;
                            }
                            cx.prevent_default();
                        }
                        Key::ArrowLeft => {
                            let next_way =
                                ((sim.borrow().pos.value / travel) - 0.10).clamp(0.0, 1.0);
                            let mut s = sim.borrow_mut();
                            s.nudged = true;
                            s.pos.snap(next_way * travel);
                            drop(s);
                            cx.set(sim_active, true)?;
                            cx.prevent_default();
                        }
                        Key::Home => {
                            let mut s = sim.borrow_mut();
                            s.nudged = true;
                            s.pos.snap(0.0);
                            drop(s);
                            cx.set(sim_active, true)?;
                            cx.prevent_default();
                        }
                        Key::End | Key::Enter | Key::Space => {
                            let mut s = sim.borrow_mut();
                            s.nudged = true;
                            s.locked = true;
                            s.arrived = true;
                            s.pos.snap(travel);
                            drop(s);
                            cx.set(sim_active, true)?;
                            trigger_confirm(cx)?;
                            cx.prevent_default();
                        }
                        _ => {}
                    }
                    Ok(())
                }
            })
            .on_frame_when(needs_tick, {
                let sim = Rc::clone(&sim);
                move |now, cx| {
                    let mut st = *cx.read(phase_sig)?;
                    let dis = *cx.read(is_disabled)?;
                    let drag = *cx.read(dragging_sig)?;
                    let reduced = cx.read(resolved)?.1;

                    let status_now = match st {
                        SlideToConfirmPhase::Pending => pending_label
                            .as_ref()
                            .and_then(|p| p.read_in(cx).ok())
                            .unwrap_or_default(),
                        SlideToConfirmPhase::Success => success_label
                            .as_ref()
                            .and_then(|p| p.read_in(cx).ok())
                            .unwrap_or_default(),
                        SlideToConfirmPhase::Idle => SharedString::from(""),
                    };
                    if !status_now.is_empty() && *cx.read(last_status_sig)? != status_now {
                        cx.set(last_status_sig, status_now)?;
                    }

                    let mut s = sim.borrow_mut();
                    let dt = s.clock.dt(now);
                    let travel = travel_for(s.track_width);

                    if st != SlideToConfirmPhase::Idle && !s.locked {
                        s.locked = true;
                        s.arrived = true;
                        s.reopening = false;
                        s.homing = false;
                        s.pos.snap(travel);
                    } else if st == SlideToConfirmPhase::Idle && s.last_state != st {
                        if s.locked && !s.reopening {
                            s.arrived = false;
                            s.reopening = true;
                            s.nudged = true;
                        }
                        s.success_elapsed = Duration::ZERO;
                    }
                    if st != s.last_state {
                        s.success_elapsed = Duration::ZERO;
                        s.last_state = st;
                    }

                    let confirmed_before_reset = st == SlideToConfirmPhase::Success
                        && !drag
                        && s.collapse.value > DRAWN_THRESHOLD;
                    if confirmed_before_reset && !reset_after.is_zero() {
                        s.success_elapsed += Duration::from_secs_f32(dt);
                        if s.success_elapsed >= reset_after {
                            st = SlideToConfirmPhase::Idle;
                            s.last_state = SlideToConfirmPhase::Idle;
                            s.success_elapsed = Duration::ZERO;
                            s.arrived = false;
                            s.reopening = true;
                            s.locked = true;
                            drop(s);
                            cx.set(phase_sig, SlideToConfirmPhase::Idle)?;
                            s = sim.borrow_mut();
                        }
                    }

                    if hint_enabled
                        && !s.nudged
                        && st == SlideToConfirmPhase::Idle
                        && !s.locked
                        && !drag
                        && !dis
                        && !reduced
                    {
                        s.hint_elapsed += Duration::from_secs_f32(dt);
                        if s.hint_elapsed >= HINT_INTERVAL {
                            s.hint_elapsed = Duration::ZERO;
                            s.pos.velocity += 8.0 * thumb_d;
                        }
                    } else {
                        s.hint_elapsed = Duration::ZERO;
                    }

                    let goal_px = if drag {
                        if s.drag_goal_px < 0.0 {
                            (pad * s.drag_goal_px) / (thumb_d * 0.5 - s.drag_goal_px)
                        } else {
                            s.drag_goal_px.min(travel)
                        }
                    } else if s.locked {
                        travel
                    } else {
                        0.0
                    };

                    if reduced {
                        s.pos.snap(goal_px);
                        s.tail.snap(goal_px);
                        if st == SlideToConfirmPhase::Idle {
                            s.reopening = false;
                            s.locked = false;
                            s.arrived = false;
                        }
                        let target_col = if s.arrived { 1.0 } else { 0.0 };
                        s.collapse.snap(target_col);
                        let confirmed = st == SlideToConfirmPhase::Success
                            && !drag
                            && s.collapse.value > DRAWN_THRESHOLD;
                        s.greeted = confirmed;
                        let spin_goal =
                            if st == SlideToConfirmPhase::Pending && s.collapse.value > SPIN_AT {
                                1.0
                            } else {
                                0.0
                            };
                        let dis_goal = if confirmed { 1.0 } else { 0.0 };
                        s.lens.snap(if drag { 1.0 } else { 0.0 });
                        s.spin.snap(spin_goal);
                        s.dissolve.snap(dis_goal);
                        s.morph.snap(if confirmed { 1.0 } else { 0.0 });
                        s.swap.snap(dis_goal);
                        s.pop_x.snap(0.0);
                        s.pop_y.snap(0.0);
                        s.clock.reset();
                        let shown_px = s.pos.value.max(-pad);
                        let frame = SlideAnimFrame {
                            pos_px: s.pos.value,
                            shown_px,
                            tail_px: s.tail.value.clamp(0.0, travel),
                            travel_px: travel,
                            progress: (s.pos.value / travel).clamp(0.0, 1.0),
                            lens: s.lens.value,
                            collapse: s.collapse.value,
                            spin: s.spin.value,
                            dissolve: s.dissolve.value,
                            morph: s.morph.value,
                            swap: s.swap.value,
                            stretch_x: 1.0,
                            stretch_y: 1.0,
                            pop_x: 0.0,
                            pop_y: 0.0,
                            spin_angle: 0.0,
                            shimmer_phase: 0.0,
                            traveling: drag,
                        };
                        let changed = frame != s.last_frame;
                        if changed {
                            s.last_frame = frame;
                        }
                        let keep_reset =
                            st == SlideToConfirmPhase::Success && !reset_after.is_zero();
                        drop(s);
                        if changed {
                            cx.set(anim_sig, frame)?;
                        }
                        cx.set(settled_for, (st, drag))?;
                        return cx.set(sim_active, keep_reset);
                    }

                    let ap = if drag {
                        s.pos.step(goal_px, SPRING_DRAG.0, SPRING_DRAG.1, dt)
                    } else {
                        let sp = if s.homing { SPRING_HOME } else { SPRING_SLIDE };
                        let a = s.pos.step(goal_px, sp.0, sp.1, dt);
                        if !a {
                            s.homing = false;
                        }
                        a
                    };

                    if s.locked
                        && !s.arrived
                        && !s.reopening
                        && (s.pos.value - travel).abs() <= thumb_d * 0.06
                    {
                        s.arrived = true;
                        s.nudged = true;
                    }

                    let col_target = if s.arrived { 1.0 } else { 0.0 };
                    let acol = s
                        .collapse
                        .step(col_target, SPRING_DRAW.0, SPRING_DRAW.1, dt);

                    let mut freed = false;
                    if s.reopening && s.collapse.value <= REOPEN_AT {
                        s.reopening = false;
                        s.locked = false;
                        s.homing = true;
                        freed = true;
                    }

                    let open_lens = drag || (s.pos.value - goal_px).abs() > thumb_d * 0.06;
                    let al = s.lens.step(
                        if open_lens { 1.0 } else { 0.0 },
                        SPRING_LENS.0,
                        SPRING_LENS.1,
                        dt,
                    );
                    let tail_target = s.pos.value.max(0.0);
                    let at = s.tail.step(tail_target, SPRING_TAIL.0, SPRING_TAIL.1, dt);

                    let confirmed = st == SlideToConfirmPhase::Success
                        && !drag
                        && s.collapse.value > DRAWN_THRESHOLD;
                    if confirmed && !s.greeted {
                        s.pop_x.velocity += 29.0;
                        s.pop_y.velocity += 18.7;
                    }
                    s.greeted = confirmed;

                    let spin_goal =
                        if st == SlideToConfirmPhase::Pending && s.collapse.value > SPIN_AT {
                            1.0
                        } else {
                            0.0
                        };
                    let dis_goal = if confirmed
                        || (st != SlideToConfirmPhase::Success
                            && s.dissolve.value > 0.5
                            && s.collapse.value > REFORM_AT)
                    {
                        1.0
                    } else {
                        0.0
                    };
                    let morph_goal = if confirmed { 1.0 } else { 0.0 };

                    let aspin = s.spin.step(
                        spin_goal,
                        if spin_goal > 0.5 { 18.0 } else { 40.0 },
                        1.0,
                        dt,
                    );
                    let adis = s.dissolve.step(dis_goal, 40.0, 1.0, dt);
                    let amorph = s.morph.step(morph_goal, 20.0, 1.0, dt);
                    let aswap =
                        s.swap
                            .step(dis_goal, if has_custom_icon { 30.0 } else { 40.0 }, 1.0, dt);
                    let apopx = s.pop_x.step(0.0, SPRING_POP_X.0, SPRING_POP_X.1, dt);
                    let apopy = s.pop_y.step(0.0, SPRING_POP_Y.0, SPRING_POP_Y.1, dt);

                    if st == SlideToConfirmPhase::Pending && s.spin.value > 0.01 {
                        s.spin_angle = (s.spin_angle + dt * TAU * 1.35) % TAU;
                    }
                    if st == SlideToConfirmPhase::Idle && !dis && shimmer_enabled {
                        s.shimmer_phase = (s.shimmer_phase + dt * 0.50) % 1.0;
                    }
                    if !drag {
                        s.speed_norm *= (-dt * 12.0).exp();
                    }

                    let push = if drag { 0.0 } else { (-s.pos.value).max(0.0) };
                    let squash = ((1.15 * push) / thumb_d).min(0.20);
                    let shown_px = s.pos.value.max(-(pad + thumb_d * 0.5 * squash));
                    let vel_speed = (s.pos.velocity.abs() / (22.0 * thumb_d)).clamp(0.0, 1.0);
                    let speed_ratio = vel_speed.max(s.speed_norm * 0.65);
                    let stretch_x =
                        (1.0 + 0.20 * speed_ratio) * (1.0 - squash) * (1.0 + 0.12 * s.pop_x.value);
                    let stretch_y = (1.0 - 0.12 * speed_ratio)
                        * (1.0 + 0.60 * squash)
                        * (1.0 + 0.12 * s.pop_y.value);

                    let active_motion = ap
                        || acol
                        || al
                        || at
                        || freed
                        || aspin
                        || adis
                        || amorph
                        || aswap
                        || apopx
                        || apopy
                        || drag;
                    let keep_loop = active_motion
                        || st == SlideToConfirmPhase::Pending
                        || (st == SlideToConfirmPhase::Idle
                            && !dis
                            && (shimmer_enabled || hint_enabled))
                        || (st == SlideToConfirmPhase::Success && !reset_after.is_zero());
                    if !keep_loop {
                        s.clock.reset();
                    }

                    let landing = s.locked && !drag && !fill_enabled && s.lens.value > 0.5;
                    let traveling = open_lens || landing;

                    let frame = SlideAnimFrame {
                        pos_px: s.pos.value,
                        shown_px,
                        tail_px: s.tail.value.clamp(0.0, travel),
                        travel_px: travel,
                        progress: (s.pos.value / travel).clamp(0.0, 1.0),
                        lens: s.lens.value.clamp(0.0, 1.0),
                        collapse: s.collapse.value.clamp(0.0, 1.0),
                        spin: s.spin.value.clamp(0.0, 1.0),
                        dissolve: s.dissolve.value.clamp(0.0, 1.0),
                        morph: s.morph.value.clamp(0.0, 1.0),
                        swap: s.swap.value.clamp(0.0, 1.0),
                        stretch_x: stretch_x.clamp(0.75, 1.35),
                        stretch_y: stretch_y.clamp(0.75, 1.35),
                        pop_x: s.pop_x.value,
                        pop_y: s.pop_y.value,
                        spin_angle: s.spin_angle,
                        shimmer_phase: s.shimmer_phase,
                        traveling,
                    };
                    let changed = frame != s.last_frame;
                    if changed {
                        s.last_frame = frame;
                    }
                    drop(s);
                    if changed {
                        cx.set(anim_sig, frame)?;
                    }
                    if !active_motion {
                        cx.set(settled_for, (st, drag))?;
                    }
                    cx.set(sim_active, active_motion)
                }
            });

        if let Some(handle) = self.focus_handle {
            root = root.track_focus(handle);
        }

        // Retreating track bed & optional trailing progress fill.
        let track_and_fill_layer = div()
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None)
            .paint({
                let measured_width = Rc::clone(&measured_width);
                let sim = Rc::clone(&sim);
                move |paint_cx| {
                    let w = paint_cx.size.width.get().max(height);
                    let travel = travel_for(w);
                    if (measured_width.get() - w).abs() > 0.5 {
                        measured_width.set(w);
                        let mut s = sim.borrow_mut();
                        s.track_width = w;
                        if s.arrived && !s.dragging {
                            s.pos.snap(travel);
                            s.tail.snap(travel);
                        }
                    }
                    let a = *paint_cx.read(anim_sig)?;
                    let st = &paint_cx.read(resolved)?.0;

                    let off = a.collapse * travel;
                    let lead = (WALL_GIVE * pad.min((-a.shown_px).max(0.0))).min(OVERFLOW_PX);
                    let stretch = (RUBBER_TRACK * (a.shown_px - travel).max(0.0)).min(OVERFLOW_PX);
                    let track_left = off - lead;
                    let track_w = (w - off + lead + stretch).max(height);
                    let track_fade = 1.0 - a.dissolve;

                    if track_fade > 0.01 {
                        if let Some(bd) = &st.track_backdrop {
                            bd.paint_in_transformed(
                                paint_cx,
                                Origin {
                                    x: px(track_left),
                                    y: px(0.0),
                                },
                                Size {
                                    width: px(track_w),
                                    height: px(height),
                                },
                                1.0,
                                1.0,
                                None,
                                track_fade,
                            )?;
                        } else {
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(track_left),
                                    y: px(0.0),
                                },
                                Size {
                                    width: px(track_w),
                                    height: px(height),
                                },
                                px(height * 0.5),
                                scale_fill_alpha(st.track_bg.clone(), track_fade),
                            )?;
                        }
                        if st.track_border_width.get() > 0.0 {
                            let track_size = Size {
                                width: px(track_w),
                                height: px(height),
                            };
                            let mut border = BorderPaint::solid(
                                st.track_border_width,
                                color_with_alpha(st.track_border_color, track_fade),
                            );
                            border.radii = Corners::all(px(height * 0.5)).fit_to(track_size);
                            paint_cx.stroke_rect(
                                Origin {
                                    x: px(track_left),
                                    y: px(0.0),
                                },
                                track_size,
                                border,
                            )?;
                        }
                    }

                    if fill_enabled && track_fade > 0.01 {
                        let back = 0.0_f32.min(a.shown_px + thumb_d * 0.45);
                        let tail_at = (a.tail_px - off - back).max(0.0);
                        let head_at = (a.shown_px - off - back).max(0.0);
                        let reach = tail_at.max(head_at);
                        let out = (reach - 0.5).max(0.0);
                        let show = {
                            let t = (out / FILL_SHOWN_PX).clamp(0.0, 1.0);
                            a.lens + (1.0 - a.lens) * t
                        };
                        let fill_alpha = if show <= 0.01 {
                            0.0
                        } else {
                            show.clamp(0.0, 1.0) * track_fade
                        };
                        if fill_alpha > 0.01 {
                            let fill_w = (reach + thumb_d).min(track_w - 2.0 * pad);
                            paint_cx.fill_rounded_rect(
                                Origin {
                                    x: px(off + pad + back),
                                    y: px(pad),
                                },
                                Size {
                                    width: px(fill_w.max(thumb_d)),
                                    height: px(thumb_d),
                                },
                                px(thumb_d * 0.5),
                                color_with_alpha(st.fill_color, fill_alpha),
                            )?;
                        }
                    }
                    Ok(())
                }
            });

        // Resting instruction label centered over [height .. W], fading as track collapses.
        let label_layer = div()
            .absolute()
            .inset(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .pl(px(height))
            .pr(px(pad * 2.5))
            .pointer_events(PointerEvents::None)
            .transform(Property::from_signal(anim_sig, |a| {
                Rc::from([Transform::Translate(
                    px(12.0 * a.progress).into(),
                    px(0.0).into(),
                )])
            }))
            .opacity(Property::from_signal(anim_sig, |a| {
                (1.0 - 0.7 * a.progress) * (1.0 - smoothstep(0.0, 1.0 / 3.0, a.collapse))
            }))
            .child(
                text(idle_label)
                    .whitespace_nowrap()
                    .text_size(font_size)
                    .font_weight(500)
                    .bind_base_style(
                        cx.derived(move |r| {
                            let f = *r.read(anim_sig)?;
                            let st = &r.read(resolved)?.0;
                            let color = if fill_enabled && f.progress > 0.45 {
                                st.label_active_color
                            } else if shimmer_enabled {
                                let wave = ((f.shimmer_phase * TAU).cos() * 0.5 + 0.5).powi(2);
                                color_mix(st.label_color, st.status_color, wave * 0.55)
                            } else {
                                st.label_color
                            };
                            Ok(color)
                        })
                        .expect("slide label color"),
                        true,
                        |&c, s| s.text_color(c),
                    ),
            );

        // External status text positioned beside the retreating left edge of the track.
        let status_layer = div()
            .absolute()
            .top(px(0.0))
            .h(px(height))
            .w(Property::from_signal(anim_sig, |a| {
                solor::Length::from(px(a.travel_px))
            }))
            .left(Property::from_signal(anim_sig, |a| {
                let off = a.collapse * a.travel_px;
                AbsoluteLength::from(px(off - a.travel_px))
            }))
            .flex()
            .items_center()
            .justify_end()
            .pr(px(12.0))
            .pointer_events(PointerEvents::None)
            .opacity(Property::from_signal(anim_sig, |a| {
                smoothstep(0.50, 1.0, a.collapse)
            }))
            .child(
                text(last_status_sig)
                    .whitespace_nowrap()
                    .text_size(font_size)
                    .font_weight(500)
                    .bind_base_style(resolved, true, |(st, _), s| s.text_color(st.status_color)),
            );

        // Sliding thumb (frosted resting glass -> clear lens -> dissolved success circle).
        let mut thumb_layer = div()
            .absolute()
            .top(px(pad))
            .w(px(thumb_d))
            .h(px(thumb_d))
            .left(Property::from_signal(anim_sig, move |a| {
                AbsoluteLength::from(px(pad + a.shown_px))
            }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(999.0))
            .pointer_events(PointerEvents::None)
            .bind_base_style(resolved, true, |(st, _), s| {
                s.shadow(Rc::clone(&st.thumb_shadows))
            })
            .child(
                div()
                    .absolute()
                    .inset(px(0.0))
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let st = &paint_cx.read(resolved)?.0;
                        let draw_solid_thumb =
                            |paint_cx: &mut solor::PaintContext<'_>,
                             sx: f32,
                             sy: f32,
                             fill: Fill,
                             fade: f32| {
                                let w = paint_cx.size.width.get();
                                let h = paint_cx.size.height.get();
                                let sx = sx.clamp(0.5, 2.0);
                                let sy = sy.clamp(0.5, 2.0);
                                let dx = w * (sx - 1.0) * 0.5;
                                let dy = h * (sy - 1.0) * 0.5;
                                paint_cx.fill_rounded_rect(
                                    Origin {
                                        x: px(-dx),
                                        y: px(-dy),
                                    },
                                    Size {
                                        width: px(w * sx),
                                        height: px(h * sy),
                                    },
                                    Corners::all(px(h * sy * 0.5)),
                                    scale_fill_alpha(fill, fade),
                                )
                            };

                        let base_fade = 1.0 - a.dissolve;
                        if base_fade > 0.01 {
                            let lens_fade = smoothstep(0.0, 0.55, a.lens) * base_fade;
                            let rest_fade = (1.0 - smoothstep(0.08, 0.72, a.lens)) * base_fade;
                            if rest_fade > 0.01 {
                                if let Some(bd) = &st.thumb_resting_backdrop {
                                    bd.paint_in_transformed(
                                        paint_cx,
                                        Origin::default(),
                                        paint_cx.size,
                                        a.stretch_x,
                                        a.stretch_y,
                                        None,
                                        rest_fade,
                                    )?;
                                } else {
                                    draw_solid_thumb(
                                        paint_cx,
                                        a.stretch_x,
                                        a.stretch_y,
                                        st.thumb_bg.clone(),
                                        rest_fade,
                                    )?;
                                }
                            }
                            if lens_fade > 0.01 {
                                let swell = 1.0 + 0.12 * a.lens;
                                if let Some(bd) = &st.thumb_lens_backdrop {
                                    bd.paint_in_transformed(
                                        paint_cx,
                                        Origin::default(),
                                        paint_cx.size,
                                        swell * a.stretch_x,
                                        swell * a.stretch_y,
                                        None,
                                        lens_fade,
                                    )?;
                                } else {
                                    draw_solid_thumb(
                                        paint_cx,
                                        swell * a.stretch_x,
                                        swell * a.stretch_y,
                                        st.thumb_bg.clone(),
                                        lens_fade,
                                    )?;
                                }
                            }
                        }

                        let done_fade = a.dissolve.sqrt();
                        if done_fade > 0.01 {
                            if let Some(bd) = &st.thumb_success_backdrop {
                                bd.paint_in_transformed(
                                    paint_cx,
                                    Origin::default(),
                                    paint_cx.size,
                                    a.stretch_x,
                                    a.stretch_y,
                                    None,
                                    done_fade,
                                )?;
                            } else {
                                draw_solid_thumb(
                                    paint_cx,
                                    a.stretch_x,
                                    a.stretch_y,
                                    st.thumb_success_bg.clone(),
                                    done_fade,
                                )?;
                            }
                        }
                        Ok(())
                    }),
            );

        if let Some(icon) = custom_icon {
            let icon_el = icon.render(&icon_ctx, cx);
            let custom_op = cx
                .derived(move |r| {
                    let a = *r.read(anim_sig)?;
                    Ok((1.0 - a.spin) * (1.0 - a.swap))
                })
                .expect("slide custom icon op");
            let custom_scale = cx
                .derived(move |r| {
                    let a = *r.read(anim_sig)?;
                    let s = 1.0 - 0.75 * a.swap;
                    Ok(Rc::from([Transform::Scale(s, s)]))
                })
                .expect("slide custom icon scale");
            thumb_layer = thumb_layer
                .child(
                    div()
                        .pointer_events(PointerEvents::None)
                        .opacity(Property::from_signal(custom_op, Clone::clone))
                        .transform(Property::from_signal(custom_scale, Clone::clone))
                        .child(icon_el),
                )
                .child(
                    div()
                        .absolute()
                        .inset(px(0.0))
                        .pointer_events(PointerEvents::None)
                        .paint(move |paint_cx| {
                            let a = *paint_cx.read(anim_sig)?;
                            let alpha = (1.0 - a.spin) * a.swap;
                            if alpha <= 0.01 {
                                return Ok(());
                            }
                            let fg = paint_cx.read(resolved)?.0.thumb_success_fg;
                            let (pts, sw) = mark_polyline(
                                paint_cx.size.width.get(),
                                paint_cx.size.height.get(),
                                icon_size.get(),
                                1.0,
                                0.25 + 0.75 * a.swap,
                            );
                            paint_cx.stroke_polyline(
                                pts,
                                Stroke::from(px(sw)),
                                color_with_alpha(fg, alpha),
                            )
                        }),
                );
        } else {
            thumb_layer = thumb_layer.child(
                div()
                    .w(icon_size)
                    .h(icon_size)
                    .pointer_events(PointerEvents::None)
                    .paint(move |paint_cx| {
                        let a = *paint_cx.read(anim_sig)?;
                        let alpha = 1.0 - a.spin;
                        if alpha <= 0.01 {
                            return Ok(());
                        }
                        let fg = *paint_cx.read(icon_fg)?;
                        let (pts, sw) = mark_polyline(
                            paint_cx.size.width.get(),
                            paint_cx.size.height.get(),
                            icon_size.get(),
                            a.morph,
                            1.0,
                        );
                        paint_cx.stroke_polyline(
                            pts,
                            Stroke::from(px(sw)),
                            color_with_alpha(fg, alpha),
                        )
                    }),
            );
        }

        thumb_layer = thumb_layer.child(
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx| {
                    let a = *paint_cx.read(anim_sig)?;
                    if a.spin <= 0.01 {
                        return Ok(());
                    }
                    let fg = *paint_cx.read(icon_fg)?;
                    let cx_pt = paint_cx.size.width.get() * 0.5;
                    let cy_pt = paint_cx.size.height.get() * 0.5;
                    let r = (icon_size.get() * 0.5 - 1.5).max(3.0);
                    let pts = arc_points(cx_pt, cy_pt, r, a.spin_angle, TAU * 0.72, 18);
                    paint_cx.stroke_polyline(
                        pts,
                        Stroke::from(px(2.2)),
                        color_with_alpha(fg, a.spin),
                    )
                }),
        );

        root = root
            .child(track_and_fill_layer)
            .child(status_layer)
            .child(label_layer)
            .child(thumb_layer);
        root.style().refine(&self.user_style);
        root
    }
}
