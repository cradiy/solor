use std::{cell::RefCell, rc::Rc, time::Duration};

use solor::{
    Context, Div, PaintContext, Signal, Styled, div,
    layout::Origin,
    platform::SurfaceRect,
    pointer::PointerId,
    px,
    style::{PointerEvents, Property, Transform},
};

use super::motion::{
    FIRST_FRAME_LEAD, FrameClock, SPRING_PRESS, SpringState, rubber_band, smoothstep,
};

pub(crate) const PILL_TRACK_SWELL_X: f32 = 0.014;
pub(crate) const PILL_TRACK_SWELL_Y: f32 = 0.042;
pub(crate) const PILL_LENS_SWELL_X: f32 = 0.14;
pub(crate) const PILL_LENS_OVERHANG_Y: f32 = 0.195;
pub(crate) const PILL_LENS_OVERHANG_X: f32 = PILL_LENS_OVERHANG_Y * 0.5;
pub(crate) const SPRING_PILL_DRAG: (f32, f32) = (26.0, 0.90);
pub(crate) const SPRING_PILL_SLIDE: (f32, f32) = (17.0, 0.78);
pub(crate) const SPRING_PILL_OPEN: (f32, f32) = (16.0, 0.65);
pub(crate) const SPRING_PILL_CLOSE: (f32, f32) = (13.5, 0.96);

/// Returns `(rest_fade, lens_fade)` in `0.0..=1.0` for smoothly crossfading between the
/// resting translucent glass pill and the active clear optical lens with an overlapping
/// transition window (no binary pop on press or settle).
#[inline]
pub(crate) fn pill_lens_crossfade(travel: f32) -> (f32, f32) {
    let t = travel.clamp(0.0, 1.0);
    let lens_fade = smoothstep(0.0, 0.64, t);
    let rest_fade = 1.0 - smoothstep(0.02, 0.88, t);
    (rest_fade, lens_fade)
}

/// Computes the travelling `(scale_x, scale_y)` for a pill glass lens so that at both
/// top/bottom edges and first/last end-caps it overhangs cleanly past the swelled outer track.
pub(crate) fn pill_lens_scale(
    outer_w: f32,
    outer_h: f32,
    inner_h: f32,
    slot_w: f32,
    pad_x: f32,
    travel: f32,
) -> (f32, f32) {
    let t = travel.clamp(0.0, 1.25);
    let track_expand_x = outer_w * PILL_TRACK_SWELL_X * 0.5;
    let overhang_x = outer_h * PILL_LENS_OVERHANG_X;
    let needed_grow_x = 2.0 * (pad_x + track_expand_x + overhang_x);
    let max_sx = ((slot_w + needed_grow_x) / slot_w.max(1.0)).clamp(1.0 + PILL_LENS_SWELL_X, 1.48);
    let sx = (1.0 + (max_sx - 1.0) * t).clamp(1.0, 1.60);

    let target_h = outer_h * (1.0 + PILL_TRACK_SWELL_Y + PILL_LENS_OVERHANG_Y);
    let max_sy = (target_h / inner_h.max(1.0)).max(1.24);
    let sy = (1.0 + (max_sy - 1.0) * t).clamp(1.0, 2.0);
    (sx, sy)
}

/// Computes the travelling `(scale_x, scale_y)` for an inner glass thumb lens inside a
/// static outer glass track (such as [`crate::Segmented`] or [`crate::Tabs`]): the outer
/// track stays fixed while only the inner glass pill swells slightly past top/bottom edges.
pub(crate) fn pill_thumb_lens_scale(
    outer_h: f32,
    inner_h: f32,
    slot_w: f32,
    pad_x: f32,
    travel: f32,
) -> (f32, f32) {
    let t = travel.clamp(0.0, 1.25);
    let needed_grow_x = 2.0 * (pad_x + outer_h * 0.08);
    let max_sx = ((slot_w + needed_grow_x) / slot_w.max(1.0)).clamp(1.12, 1.34);
    let sx = (1.0 + (max_sx - 1.0) * t).clamp(1.0, 1.42);

    let target_h = outer_h * 1.24;
    let max_sy = (target_h / inner_h.max(1.0)).max(1.34);
    let sy = (1.0 + (max_sy - 1.0) * t).clamp(1.0, 1.65);
    (sx, sy)
}

/// Applies incompressible 2D liquid droplet stretch & squash (`deform`) on top of
/// [`pill_lens_scale`], returning `(scale_x, scale_y, cap_stretch)`.
///
/// Positive `deform` (high-speed horizontal flight or end-cap rubber-band tension) elongates the
/// droplet horizontally, squashes its height inward toward/inside the outer bar, and tapers its
/// end-caps into elliptical water-drop noses (`cap_stretch > 1.0`); negative `deform` during
/// arrival recoil compresses width slightly while bulging height taller.
pub(crate) fn pill_lens_deformed_scale(
    outer_w: f32,
    outer_h: f32,
    inner_h: f32,
    slot_w: f32,
    pad_x: f32,
    travel: f32,
    deform: f32,
) -> (f32, f32, f32) {
    let (base_sx, base_sy) = pill_lens_scale(outer_w, outer_h, inner_h, slot_w, pad_x, travel);
    let base_cap = 1.0 + 0.18 * travel.clamp(0.0, 1.0);
    let d = deform.clamp(-0.16, 0.38);
    if d.abs() <= 1e-4 {
        return (base_sx, base_sy, base_cap);
    }
    let stretch_x = 1.0 + d;
    let squash_y = 1.0 / (1.0 + d * 0.96).max(0.72);
    let sx = (base_sx * stretch_x).clamp(1.0, 1.98);
    let sy = (base_sy * squash_y).clamp(0.86, 2.15);
    let cap_stretch = if d > 0.0 {
        (base_cap * stretch_x / squash_y).clamp(1.0, 1.98)
    } else {
        (base_cap * (1.0 + d * 0.45)).clamp(1.0, base_cap)
    };
    (sx, sy, cap_stretch)
}

/// Applies velocity-coupled liquid stretch & squash on top of [`pill_thumb_lens_scale`] for
/// sliding capsule thumbs (`Segmented`, `Tabs`).
pub(crate) fn pill_thumb_lens_deformed_scale(
    outer_h: f32,
    inner_h: f32,
    slot_w: f32,
    pad_x: f32,
    travel: f32,
    deform: f32,
) -> (f32, f32) {
    let (base_sx, base_sy) = pill_thumb_lens_scale(outer_h, inner_h, slot_w, pad_x, travel);
    let d = (deform * 0.60).clamp(-0.10, 0.24);
    if d.abs() <= 1e-4 {
        return (base_sx, base_sy);
    }
    let stretch_x = 1.0 + d;
    let squash_y = 1.0 / (1.0 + d * 0.82).max(0.78);
    (
        (base_sx * stretch_x).clamp(1.0, 1.75),
        (base_sy * squash_y).clamp(0.86, 1.85),
    )
}

/// Analytical damped harmonic oscillator for spring-driven widget transitions.
const MIN_PRESS_PULSE_SECS: f32 = 0.110;

/// Rubber-band pull displacement, equal-area gel stretch, and localized press light (`PULL` + `LIGHT`).
#[derive(Clone, Debug)]
pub(crate) struct ButtonPullState {
    held: bool,
    was_raw_pressed: bool,
    pulse_remaining: f32,
    pointer_id: Option<PointerId>,
    down_x: f32,
    down_y: f32,
    bounds_x: f32,
    bounds_y: f32,
    bounds_w: f32,
    bounds_h: f32,
    target_x: f32,
    target_y: f32,
    pull_x: SpringState,
    pull_y: SpringState,
    glow: SpringState,
    light_xy: (f32, f32),
}

impl Default for ButtonPullState {
    fn default() -> Self {
        Self {
            held: false,
            was_raw_pressed: false,
            pulse_remaining: 0.0,
            pointer_id: None,
            down_x: 0.0,
            down_y: 0.0,
            bounds_x: 0.0,
            bounds_y: 0.0,
            bounds_w: 1.0,
            bounds_h: 1.0,
            target_x: 0.0,
            target_y: 0.0,
            pull_x: SpringState::settled(0.0),
            pull_y: SpringState::settled(0.0),
            glow: SpringState::settled(0.0),
            light_xy: (0.5, 0.5),
        }
    }
}

impl ButtonPullState {
    pub(crate) fn begin(
        &mut self,
        pointer_id: PointerId,
        window_pos: Origin,
        bounds: SurfaceRect,
        local_pos: Origin,
    ) {
        let w = bounds.size.width.get().max(1.0);
        let h = bounds.size.height.get().max(1.0);
        self.held = true;
        self.pulse_remaining = MIN_PRESS_PULSE_SECS;
        self.pointer_id = Some(pointer_id);
        self.down_x = window_pos.x.get();
        self.down_y = window_pos.y.get();
        self.bounds_x = bounds.origin.x.get();
        self.bounds_y = bounds.origin.y.get();
        self.bounds_w = w;
        self.bounds_h = h;
        let nx = (local_pos.x.get() / w).clamp(0.0, 1.0);
        let ny = (local_pos.y.get() / h).clamp(0.0, 1.0);
        self.target_x = (nx - 0.5) * 2.2;
        self.target_y = (ny - 0.5) * 1.4;
        self.light_xy = (nx, ny);
    }

    pub(crate) fn update_move(&mut self, pointer_id: PointerId, window_pos: Origin) -> bool {
        if !self.held || self.pointer_id != Some(pointer_id) {
            return false;
        }
        let px = window_pos.x.get();
        let py = window_pos.y.get();
        self.light_xy = (
            ((px - self.bounds_x) / self.bounds_w.max(1.0)).clamp(0.0, 1.0),
            ((py - self.bounds_y) / self.bounds_h.max(1.0)).clamp(0.0, 1.0),
        );
        let longer = self.bounds_w.max(self.bounds_h);
        let (raw_x, raw_y, limit_x, limit_y) = if longer <= 72.0 {
            let lim = 5.0 + 0.16 * longer;
            (px - self.down_x, py - self.down_y, lim, lim)
        } else {
            let right = self.bounds_x + self.bounds_w;
            let bottom = self.bounds_y + self.bounds_h;
            let in_dx = (px.clamp(self.bounds_x, right) - self.down_x) * 0.28;
            let in_dy = (py.clamp(self.bounds_y, bottom) - self.down_y) * 0.14;
            let out_x = if px < self.bounds_x {
                px - self.bounds_x
            } else if px > right {
                px - right
            } else {
                0.0
            };
            let out_y = if py < self.bounds_y {
                py - self.bounds_y
            } else if py > bottom {
                py - bottom
            } else {
                0.0
            };
            let lean_x =
                ((self.down_x - (self.bounds_x + self.bounds_w * 0.5)) / self.bounds_w) * 2.2;
            let lean_y =
                ((self.down_y - (self.bounds_y + self.bounds_h * 0.5)) / self.bounds_h) * 1.0;
            (
                lean_x + in_dx + out_x,
                lean_y + in_dy + out_y,
                (4.5 + 0.072 * self.bounds_w).min(13.5),
                (2.2 + 0.055 * self.bounds_h).min(5.2),
            )
        };
        self.target_x = rubber_band(raw_x, limit_x, 0.55);
        self.target_y = rubber_band(raw_y, limit_y, 0.55);
        true
    }

    pub(crate) fn end(&mut self, pointer_id: PointerId) -> bool {
        if self.pointer_id != Some(pointer_id) {
            return false;
        }
        self.held = false;
        self.pointer_id = None;
        self.target_x = 0.0;
        self.target_y = 0.0;
        true
    }

    /// Extra press swell boost (`0.0..=0.215`) applied to compact circular/square icon buttons
    /// (`40x40` droplets swell `~1.40x` like native iOS circular glass controls, while wide
    /// labeled capsule pills keep `BackdropMotion::press_scale`).
    pub(crate) fn compact_press_boost(&self) -> f32 {
        if self.bounds_w <= 4.0 {
            return 0.0;
        }
        let aspect = self.bounds_w / self.bounds_h.max(1.0);
        0.215
            * (1.0 - smoothstep(1.15, 1.85, aspect))
            * (1.0 - smoothstep(48.0, 76.0, self.bounds_w))
    }

    pub(crate) fn step(
        &mut self,
        dt: f32,
        pressed_for_light: bool,
    ) -> (f32, f32, f32, f32, f32, f32, f32, bool, bool) {
        if pressed_for_light && !self.was_raw_pressed && !self.held && self.pulse_remaining <= 0.0 {
            self.pulse_remaining = MIN_PRESS_PULSE_SECS;
            self.light_xy = (0.5, 0.5);
        }
        self.was_raw_pressed = pressed_for_light;
        if self.pulse_remaining > 0.0 {
            self.pulse_remaining = (self.pulse_remaining - dt).max(0.0);
        }
        let active_press = self.held || pressed_for_light || self.pulse_remaining > 0.0;

        let longer = self.bounds_w.max(self.bounds_h);
        let (omega, zeta) = if self.held {
            let follow_s = 0.16 + 4e-4 * longer;
            ((std::f32::consts::TAU / follow_s).clamp(22.0, 38.0), 1.0)
        } else {
            (22.0, 0.64)
        };
        let mx = self.pull_x.step(self.target_x, omega, zeta, dt);
        let my = self.pull_y.step(self.target_y, omega, zeta, dt);

        let (glow_target, glow_omega, glow_zeta) = if active_press {
            (0.88, 32.0, 1.0)
        } else {
            (0.0, 17.5, 1.0)
        };
        let mg = self.glow.step(glow_target, glow_omega, glow_zeta, dt);
        if !self.held && self.glow.value > 0.005 {
            let recenter = 1.0 - (-14.0 * dt).exp();
            self.light_xy.0 += (0.5 - self.light_xy.0) * recenter;
            self.light_xy.1 += (0.5 - self.light_xy.1) * recenter;
        }

        let max_s = if longer <= 72.0 { 0.20 } else { 0.12 };
        let ax = (0.5 * self.pull_x.value.abs() / self.bounds_w.max(1.0)
            + 7e-5 * self.pull_x.velocity.abs())
        .min(max_s);
        let ay = (0.5 * self.pull_y.value.abs() / self.bounds_h.max(1.0)
            + 7e-5 * self.pull_y.velocity.abs())
        .min(max_s);
        let sx = (1.0 + ax) / (1.0 + ay).sqrt();
        let sy = (1.0 + ay) / (1.0 + ax).sqrt();
        // Once press/pull/glow springs and the initial tap pulse settle, stop requesting
        // frames while held stationary; pointer move, release, and cancel wake the loop.
        let moving = mx || my || mg || self.pulse_remaining > 0.0;
        (
            self.pull_x.value,
            self.pull_y.value,
            sx,
            sy,
            self.light_xy.0,
            self.light_xy.1,
            self.glow.value.clamp(0.0, 1.0),
            active_press,
            moving,
        )
    }
}

/// Shared spring state machine for clear sliding pill lenses (`Segmented` and `NavigationBar`),
/// including immediate bloom on selected item, 100 ms hold-to-bloom on unselected items, and
/// `GLOW_BRIEF` settle luminance pulse upon arrival.
pub(crate) struct PillLensSpring {
    pos: SpringState,
    travel: SpringState,
    deform: SpringState,
    glow: SpringState,
    moved_across: bool,
    hold_target: Option<(usize, PointerId, f32, bool)>,
    clock: FrameClock,
}

impl PillLensSpring {
    pub(crate) fn new(initial_index: f32) -> Self {
        Self {
            pos: SpringState::settled(initial_index),
            travel: SpringState::settled(0.0),
            deform: SpringState::settled(0.0),
            glow: SpringState::settled(0.0),
            moved_across: false,
            hold_target: None,
            clock: FrameClock::default(),
        }
    }

    pub(crate) fn start_hold(&mut self, index: usize, pointer_id: PointerId) {
        self.hold_target = Some((index, pointer_id, 0.0, false));
    }

    pub(crate) fn clear_hold(&mut self, pointer_id: PointerId) -> bool {
        if self
            .hold_target
            .is_some_and(|(_, id, _, _)| id == pointer_id)
        {
            self.hold_target = None;
            true
        } else {
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        now: Duration,
        target_idx: usize,
        max_slot: f32,
        cur_pos: f32,
        was_active: bool,
        drag: Option<f32>,
        pressed_selected: bool,
    ) -> (f32, f32, f32, f32, Option<f32>, bool, bool) {
        if !was_active && drag.is_none() {
            self.pos.snap(cur_pos);
        }
        let dt = self.clock.dt(now);

        let mut promoted_drag = None;
        if let Some((idx, _, elapsed, promoted)) = &mut self.hold_target
            && !*promoted
        {
            *elapsed += dt;
            if *elapsed >= 0.10 {
                *promoted = true;
                promoted_drag = Some(*idx as f32);
            }
        }

        let effective_drag = drag.or(promoted_drag);
        let target = effective_drag.unwrap_or(target_idx as f32);
        let moving_pos = if effective_drag.is_some() {
            self.pos
                .step(target, SPRING_PILL_DRAG.0, SPRING_PILL_DRAG.1, dt)
        } else {
            self.pos
                .step(target, SPRING_PILL_SLIDE.0, SPRING_PILL_SLIDE.1, dt)
        };

        if (self.pos.value - (target_idx as f32)).abs() > 0.15 {
            self.moved_across = true;
        }

        let travelling = effective_drag.is_some()
            || pressed_selected
            || (self.pos.value - target).abs() > 0.05
            || self.pos.velocity.abs() > 0.4;
        let target_travel = if travelling { 1.0_f32 } else { 0.0_f32 };
        let travel_spring = if travelling {
            SPRING_PILL_OPEN
        } else {
            SPRING_PILL_CLOSE
        };
        let mut moving_travel =
            self.travel
                .step(target_travel, travel_spring.0, travel_spring.1, dt);
        if !travelling && self.travel.value <= 0.004 && self.travel.velocity <= 0.0 {
            self.travel.snap(0.0);
            moving_travel = false;
        }

        let speed = self.pos.velocity.abs();
        let vel_stretch = (0.34 * ((speed - 0.8).max(0.0) / 13.5)).clamp(0.0, 0.34);
        let upper = max_slot.max(0.0);
        let overpull = if self.pos.value < 0.0 {
            -self.pos.value
        } else if self.pos.value > upper {
            self.pos.value - upper
        } else {
            0.0
        };
        let pull_stretch = (overpull * 0.95).clamp(0.0, 0.22);
        let active_bloom = self.travel.value.clamp(0.0, 1.0);
        let target_deform = (vel_stretch + pull_stretch).clamp(0.0, 0.36) * active_bloom;
        let (deform_omega, deform_zeta) = if target_deform > self.deform.value {
            (32.0, 0.82)
        } else {
            (24.0, 0.44)
        };
        let mut moving_deform = self
            .deform
            .step(target_deform, deform_omega, deform_zeta, dt);
        if target_deform <= 1e-4
            && self.deform.value.abs() <= 0.002
            && self.deform.velocity.abs() <= 0.02
        {
            self.deform.snap(0.0);
            moving_deform = false;
        }

        if self.moved_across
            && effective_drag.is_none()
            && !pressed_selected
            && (self.pos.value - (target_idx as f32)).abs() < 0.08
        {
            self.moved_across = false;
        }
        let mut moving_glow = self.glow.step(0.0, 14.0, 1.0, dt);
        if self.glow.value <= 0.005 {
            self.glow.snap(0.0);
            moving_glow = false;
        }

        let hold_pending = self.hold_target.is_some_and(|h| !h.3);
        let moving = moving_pos || moving_travel || moving_deform || moving_glow || hold_pending;
        if !moving {
            self.clock.reset();
        }
        (
            self.pos.value,
            self.travel.value,
            self.deform.value,
            self.glow.value,
            promoted_drag,
            hold_pending,
            moving,
        )
    }
}

/// Bidirectional, interruptible spring driver for glass overlays that handles both entrance
/// expansion and keep-alive exit retraction without `Draw::Group` isolation.
struct ActiveIndicatorState {
    from_scale: f32,
    from_alpha: f32,
    target: bool,
    start_frame: Option<Duration>,
}

/// Single-axis horizontal center unfold/fold motion for Material 3 active indicators
/// (`NavigationRail`, `NavigationBar`, `Tabs`).
///
/// Mirrors Material 3's `ActiveIndicatorTransform`:
/// - Entering (`false -> true`): unfolds horizontally from center (`scaleX: 0 -> 1`) via a fast
///   expressive spatial spring while fading in rapidly so the center flip/unfold reads clearly.
/// - Exiting (`true -> false`): folds horizontally back to center (`scaleX: 1 -> 0`) via a clean
///   ease-out while keeping its fill visible until near the center axis.
/// - Uses paint-only `Transform::Scale(scale_x, 1.0)` + `opacity` (zero per-frame layout work,
///   zero idle frames once settled).
#[derive(Clone)]
pub(crate) struct ActiveIndicatorMotion {
    active_sig: Signal<bool>,
    animate_sig: Signal<bool>,
    settled_target: Signal<bool>,
    animating: Signal<bool>,
    live_state: Signal<(f32, f32)>,
    render_state: Signal<(f32, f32)>,
    needs_frame: Signal<bool>,
    inner: Rc<RefCell<ActiveIndicatorState>>,
}

impl ActiveIndicatorMotion {
    pub(crate) fn new(
        cx: &mut Context<'_>,
        active_sig: Signal<bool>,
        animate_sig: Signal<bool>,
    ) -> Self {
        let initial_active = cx.read(active_sig).copied().unwrap_or(false);
        let initial_pair = if initial_active {
            (1.0_f32, 1.0_f32)
        } else {
            (0.001_f32, 0.0_f32)
        };
        let settled_target = cx.signal(initial_active);
        let animating = cx.signal(false);
        let live_state = cx.signal(initial_pair);
        let render_state = cx
            .derived(move |r| {
                let active = *r.read(active_sig)?;
                if !*r.read(animate_sig)? {
                    return Ok(if active { (1.0, 1.0) } else { (0.001, 0.0) });
                }
                Ok(*r.read(live_state)?)
            })
            .expect("active indicator render state");
        let needs_frame = cx
            .derived(move |r| {
                if !*r.read(animate_sig)? {
                    return Ok(false);
                }
                Ok(*r.read(animating)? || *r.read(active_sig)? != *r.read(settled_target)?)
            })
            .expect("active indicator needs_frame");
        Self {
            active_sig,
            animate_sig,
            settled_target,
            animating,
            live_state,
            render_state,
            needs_frame,
            inner: Rc::new(RefCell::new(ActiveIndicatorState {
                from_scale: initial_pair.0,
                from_alpha: initial_pair.1,
                target: initial_active,
                start_frame: None,
            })),
        }
    }

    pub(crate) fn needs_frame(&self) -> Signal<bool> {
        self.needs_frame
    }

    pub(crate) fn transform(&self) -> Property<Rc<[Transform]>> {
        Property::from_signal(self.render_state, |&(sx, alpha)| {
            if alpha <= 1e-4 || (sx - 1.0).abs() <= 1e-3 {
                Rc::from([])
            } else {
                Rc::from([Transform::Scale(sx.max(0.001), 1.0)])
            }
        })
    }

    pub(crate) fn opacity(&self) -> Property<f32> {
        Property::from_signal(self.render_state, |&(_, alpha)| alpha)
    }

    pub(crate) fn step(&self, now: Duration, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let target = *cx.read(self.active_sig)?;
        let animate = *cx.read(self.animate_sig)?;
        if !animate {
            let pair = if target { (1.0, 1.0) } else { (0.001, 0.0) };
            {
                let mut inner = self.inner.borrow_mut();
                inner.from_scale = pair.0;
                inner.from_alpha = pair.1;
                inner.target = target;
                inner.start_frame = None;
            }
            cx.set(self.live_state, pair)?;
            cx.set(self.settled_target, target)?;
            cx.set(self.animating, false)?;
            return Ok(());
        }

        let (cur_scale, cur_alpha) = *cx.read(self.live_state)?;
        let (from_scale, from_alpha, start) = {
            let mut inner = self.inner.borrow_mut();
            if inner.start_frame.is_none() || inner.target != target {
                inner.from_scale = cur_scale;
                inner.from_alpha = cur_alpha;
                inner.target = target;
                inner.start_frame = Some(now);
            }
            (
                inner.from_scale,
                inner.from_alpha,
                inner.start_frame.unwrap_or(now),
            )
        };

        let elapsed = now.saturating_sub(start).saturating_add(FIRST_FRAME_LEAD);
        let (next_scale, next_alpha, done) = if target {
            let (p, done) = solor::Transition::spring(900.0, 0.85).sample(elapsed);
            let sx = (from_scale + (1.0 - from_scale) * p).max(0.001);
            let alpha_t = (p / 0.25).clamp(0.0, 1.0);
            let alpha = (from_alpha + (1.0 - from_alpha) * alpha_t).clamp(0.0, 1.0);
            (sx, alpha, done)
        } else {
            let (p, done) = solor::Transition::new(Duration::from_millis(190))
                .ease_out()
                .sample(elapsed);
            let rem = (1.0 - p).clamp(0.0, 1.0);
            let sx = (from_scale * rem).max(0.001);
            let alpha = (from_alpha * (rem / 0.65).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            (sx, alpha, done)
        };

        if done {
            let pair = if target { (1.0, 1.0) } else { (0.001, 0.0) };
            {
                let mut inner = self.inner.borrow_mut();
                inner.from_scale = pair.0;
                inner.from_alpha = pair.1;
                inner.target = target;
                inner.start_frame = None;
            }
            cx.set(self.live_state, pair)?;
            cx.set(self.settled_target, target)?;
            cx.set(self.animating, false)?;
        } else {
            cx.set(self.live_state, (next_scale, next_alpha))?;
            cx.set(self.animating, true)?;
        }
        Ok(())
    }
}

struct GlassCapSpring {
    press: SpringState,
    clock: FrameClock,
}

/// Overlays a clear, overhanging [`SurfaceBackdrop`] cap above a control indicator (recessed well + mark)
/// that swells elastically under pointer press.
pub(crate) fn attach_glass_cap<S: 'static>(
    mut indicator: Div,
    style_sig: Signal<S>,
    get_cap: fn(&S) -> Option<&crate::appearance::SurfaceBackdrop>,
    pressed: Signal<bool>,
    disabled: Signal<bool>,
    reduced_motion: bool,
    cx: &mut Context<'_>,
) -> Div {
    let has_cap = cx
        .derived(move |r| Ok(get_cap(r.read(style_sig)?).is_some()))
        .expect("glass cap visibility");
    let press_amount = cx.signal(0.0_f32);
    let cap_active = cx.signal(false);
    let settled_for = cx.signal(false);
    let spring_state = Rc::new(RefCell::new(GlassCapSpring {
        press: SpringState::settled(0.0),
        clock: FrameClock::default(),
    }));
    let needs_tick = cx
        .derived(move |r| {
            if reduced_motion || *r.read(disabled)? || !*r.read(has_cap)? {
                return Ok(false);
            }
            let prs = *r.read(pressed)?;
            Ok(*r.read(cap_active)? || prs != *r.read(settled_for)?)
        })
        .expect("glass cap anim tick");

    let indicator = if indicator
        .style()
        .layout
        .as_deref()
        .and_then(|l| l.position)
        .is_none()
    {
        indicator.relative()
    } else {
        indicator
    };

    indicator
        .on_frame_when(needs_tick, {
            let spring_state = Rc::clone(&spring_state);
            move |now, cx| {
                if !*cx.read(has_cap)? || reduced_motion {
                    spring_state.borrow_mut().clock.reset();
                    cx.set(press_amount, 0.0)?;
                    cx.set(cap_active, false)?;
                    return Ok(());
                }
                let dis = *cx.read(disabled)?;
                let prs = !dis && *cx.read(pressed)?;
                let target = if prs { 1.0 } else { 0.0 };
                let mut st = spring_state.borrow_mut();
                let dt = st.clock.dt(now);
                let moving = st.press.step(target, SPRING_PRESS.0, SPRING_PRESS.1, dt);
                let value = st.press.value.clamp(0.0, 1.35);
                if !moving {
                    st.clock.reset();
                }
                drop(st);
                cx.set(press_amount, value)?;
                if !moving {
                    cx.set(settled_for, prs)?;
                }
                cx.set(cap_active, moving)
            }
        })
        .child_when(has_cap, move || {
            div()
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None)
                .paint(move |paint_cx: &mut PaintContext<'_>| {
                    let style = paint_cx.read(style_sig)?;
                    if let Some(cap) = get_cap(style) {
                        let p = if reduced_motion {
                            if *paint_cx.read(pressed)? { 1.0 } else { 0.0 }
                        } else {
                            *paint_cx.read(press_amount)?
                        };
                        let swell = 1.0 + 0.18 * p;
                        let sx = cap.scale * swell;
                        let sy = cap.scale_y.unwrap_or(cap.scale) * swell;
                        cap.paint_in_transformed(
                            paint_cx,
                            Origin::default(),
                            paint_cx.size,
                            sx,
                            sy,
                            None,
                            1.0,
                        )?;
                    }
                    Ok(())
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_lens_scale_overhangs_expanded_track_horizontally_and_vertically() {
        for (outer_w, outer_h, inner_h, slot_w, pad_x) in [
            (440.0_f32, 58.0_f32, 50.0_f32, 104.0_f32, 5.0_f32),
            (148.0_f32, 36.0_f32, 28.0_f32, 70.0_f32, 4.0_f32),
        ] {
            let (sx, sy) = pill_lens_scale(outer_w, outer_h, inner_h, slot_w, pad_x, 1.0);
            let lens_left = pad_x - slot_w * (sx - 1.0) * 0.5;
            let track_left = -(outer_w * PILL_TRACK_SWELL_X * 0.5);
            let lens_h = inner_h * sy;
            let track_h = outer_h * (1.0 + PILL_TRACK_SWELL_Y);
            assert!(
                lens_left < track_left - 2.0,
                "lens_left ({lens_left}) should clear swelled track_left ({track_left}) by >= 2px"
            );
            assert!(
                lens_h > track_h,
                "lens height ({lens_h}) should overhang swelled track height ({track_h})"
            );
            assert!(
                ((track_left - lens_left) - (lens_h - track_h) * 0.5).abs() < 0.1,
                "end-cap horizontal overhang ({}) should match vertical overhang ({})",
                track_left - lens_left,
                (lens_h - track_h) * 0.5
            );
        }
    }

    #[test]
    fn pill_lens_crossfade_overlaps_smoothly_across_endpoints() {
        assert_eq!(pill_lens_crossfade(0.0), (1.0, 0.0));
        assert_eq!(pill_lens_crossfade(1.0), (0.0, 1.0));
        let (mid_rest, mid_lens) = pill_lens_crossfade(0.35);
        assert!(mid_rest > 0.3 && mid_lens > 0.3);
        let mut prev = pill_lens_crossfade(0.0);
        for step in 1..=20 {
            let cur = pill_lens_crossfade(step as f32 / 20.0);
            assert!(cur.0 <= prev.0 + 1e-6 && cur.1 >= prev.1 - 1e-6);
            prev = cur;
        }
    }
}
