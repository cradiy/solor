use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, Edges, Fill, Instant, OverlayAlignment, OverlayPlacement, PaintContext, Pixels, Rgba,
    Signal,
    layout::{Origin, Size},
    platform::SurfaceRect,
    px,
    style::{BorderPaint, BorderStyle, BoxShadow, CornerCurve, Corners, Transform},
};

use super::motion::{FIRST_FRAME_LEAD, FrameClock, SpringState, eased_progress, smoothstep};

struct SpringOverlayInner {
    scale: SpringState,
    progress: SpringState,
    enabled: bool,
    clock: FrameClock,
}

#[derive(Clone)]
pub(crate) struct SpringOverlayMotion {
    open: Signal<bool>,
    exiting: Signal<bool>,
    settled_open: Signal<bool>,
    scale_xy: Signal<(f32, f32)>,
    progress: Signal<f32>,
    active: Signal<bool>,
    inner: Rc<RefCell<SpringOverlayInner>>,
}

impl SpringOverlayMotion {
    pub(crate) fn dialog(
        cx: &mut Context<'_>,
        open: Signal<bool>,
        exiting: Signal<bool>,
        enabled: bool,
    ) -> Self {
        let _ = cx.set(exiting, enabled);
        let init_s = if enabled { 0.92 } else { 1.0 };
        let init_p = if enabled { 0.0 } else { 1.0 };
        let mut inner = SpringOverlayInner {
            scale: SpringState::settled(init_s),
            progress: SpringState::settled(init_p),
            enabled,
            clock: FrameClock::default(),
        };
        if enabled {
            let lead_dt = 1.0 / 120.0;
            inner.scale.step(1.0, 16.0, 0.60, lead_dt);
            inner.progress.step(1.0, 20.0, 1.0, lead_dt);
        }
        Self {
            open,
            exiting,
            settled_open: cx.signal(!enabled),
            scale_xy: cx.signal((inner.scale.value, inner.scale.value)),
            progress: cx.signal(inner.progress.value.clamp(0.0, 1.0)),
            active: cx.signal(enabled),
            inner: Rc::new(RefCell::new(inner)),
        }
    }

    pub(crate) fn scale_xy(&self) -> Signal<(f32, f32)> {
        self.scale_xy
    }

    pub(crate) fn progress(&self) -> Signal<f32> {
        self.progress
    }

    pub(crate) fn active(&self) -> Signal<bool> {
        self.active
    }

    pub(crate) fn needs_tick(&self, cx: &mut Context<'_>) -> Signal<bool> {
        let active = self.active;
        let open = self.open;
        let settled_open = self.settled_open;
        cx.derived(move |r| Ok(*r.read(active)? || (*r.read(open)? != *r.read(settled_open)?)))
            .expect("spring overlay needs tick")
    }

    pub(crate) fn step(&self, now: Duration, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let want_open = *cx.read(self.open)?;
        let mut st = self.inner.borrow_mut();
        if !st.enabled {
            st.clock.reset();
            let xy = if want_open { (1.0, 1.0) } else { (0.96, 0.96) };
            let prog = if want_open { 1.0 } else { 0.0 };
            drop(st);
            cx.set(self.scale_xy, xy)?;
            cx.set(self.progress, prog)?;
            cx.set(self.settled_open, want_open)?;
            cx.set(self.active, false)?;
            if !want_open {
                cx.set(self.exiting, false)?;
            }
            return Ok(());
        }

        let dt = st.clock.dt(now);
        let (moving, done_close) = if want_open {
            let ma = st.scale.step(1.0, 16.0, 0.60, dt);
            let mp = st.progress.step(1.0, 20.0, 1.0, dt);
            (ma || mp, false)
        } else {
            let ma = st.scale.step(0.965, 26.0, 1.0, dt);
            let mp = st.progress.step(0.0, 28.0, 1.0, dt);
            let done = !mp || st.progress.value <= 0.015;
            if done {
                st.scale.snap(0.965);
                st.progress.snap(0.0);
            }
            ((ma || mp) && !done, done)
        };

        let xy = (st.scale.value, st.scale.value);
        let prog = st.progress.value.clamp(0.0, 1.0);
        if !moving {
            st.clock.reset();
        }
        drop(st);

        cx.set(self.scale_xy, xy)?;
        cx.set(self.progress, prog)?;
        cx.set(self.active, moving)?;
        if !moving {
            cx.set(self.settled_open, want_open)?;
            if done_close {
                cx.set(self.exiting, false)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PopupOpeningMode {
    Grow,
    Stretch,
    Morph,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalBox {
    pub cx: f32,
    pub cy: f32,
    pub hx: f32,
    pub hy: f32,
}

#[inline]
fn period_to_spring(period: f32, bounce: f32) -> (f32, f32) {
    (
        std::f32::consts::TAU / period.max(0.05),
        (1.0 - bounce).max(0.05),
    )
}

#[inline]
fn grow_axis(c0: f32, h0: f32, c1: f32, h1: f32, edge: f32, size: f32) -> (f32, f32) {
    let dh = h1 - h0;
    let dc = c1 - c0;
    let w = (dc.abs() / dh.abs().max(1.0)).clamp(0.0, 1.0);
    let q = edge + (size - edge) * w;
    let half = (h0 + dh * q).max(0.5);
    let mid = c0 + dc * edge + w * dc.signum() * dh * (edge - q);
    (mid, half)
}

/// Converts anchor-trigger and panel viewport bounds into panel-local center/half-extent boxes.
pub(crate) fn relative_trigger_box(
    panel: SurfaceRect,
    trigger: Option<SurfaceRect>,
    placement: OverlayPlacement,
    alignment: OverlayAlignment,
) -> (LocalBox, LocalBox) {
    let pw = panel.size.width.get().max(2.0);
    let ph = panel.size.height.get().max(2.0);
    let panel_box = LocalBox {
        cx: pw * 0.5,
        cy: ph * 0.5,
        hx: pw * 0.5,
        hy: ph * 0.5,
    };
    if let Some(tb) = trigger
        && tb.size.width.get() > 0.5
        && tb.size.height.get() > 0.5
    {
        let tw = tb.size.width.get();
        let th = tb.size.height.get();
        let trig_box = LocalBox {
            cx: tb.origin.x.get() - panel.origin.x.get() + tw * 0.5,
            cy: tb.origin.y.get() - panel.origin.y.get() + th * 0.5,
            hx: (tw * 0.5).max(1.0),
            hy: (th * 0.5).max(1.0),
        };
        return (panel_box, trig_box);
    }

    let fhx = (pw * 0.35).clamp(16.0, 48.0);
    let fhy = 18.0_f32;
    let align_x = match alignment {
        OverlayAlignment::Start => fhx.min(pw * 0.5),
        OverlayAlignment::Center => pw * 0.5,
        OverlayAlignment::End => (pw - fhx).max(pw * 0.5),
    };
    let align_y = match alignment {
        OverlayAlignment::Start => fhy.min(ph * 0.5),
        OverlayAlignment::Center => ph * 0.5,
        OverlayAlignment::End => (ph - fhy).max(ph * 0.5),
    };
    let (cx, cy) = match placement {
        OverlayPlacement::Below => (align_x, -fhy - 4.0),
        OverlayPlacement::Above => (align_x, ph + fhy + 4.0),
        OverlayPlacement::Right => (-fhx - 4.0, align_y),
        OverlayPlacement::Left => (pw + fhx + 4.0, align_y),
    };
    (
        panel_box,
        LocalBox {
            cx,
            cy,
            hx: fhx,
            hy: fhy,
        },
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PopupFrameGeometry {
    pub origin: Origin,
    pub size: Size,
    pub radius: f32,
    pub shader_radius: f32,
    pub glass_fade: f32,
    pub shadow_fade: f32,
    pub content_tx: f32,
    pub content_ty: f32,
    pub content_sx: f32,
    pub content_sy: f32,
    pub content_opacity: f32,
    pub trigger_opacity: f32,
    pub trigger_ox: f32,
    pub trigger_oy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupSpringSample {
    pub mode: PopupOpeningMode,
    pub open_dir: bool,
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub close_fade: f32,
}

impl PopupSpringSample {
    pub(crate) fn settled_open(mode: PopupOpeningMode) -> Self {
        Self {
            mode,
            open_dir: true,
            a: 1.0,
            b: if mode == PopupOpeningMode::Stretch {
                0.0
            } else {
                1.0
            },
            c: 1.0,
            d: if mode == PopupOpeningMode::Morph {
                0.0
            } else {
                1.0
            },
            e: 1.0,
            close_fade: 1.0,
        }
    }

    pub(crate) fn trigger_only(self) -> (f32, f32, f32) {
        match self.mode {
            PopupOpeningMode::Grow => (1.0 - smoothstep(0.01, 0.12, self.a), 0.0, 0.0),
            PopupOpeningMode::Stretch => (1.0, 0.0, 4.5 * self.b.clamp(-0.35, 1.0)),
            PopupOpeningMode::Morph => (1.0 - smoothstep(0.02, 0.18, self.c), 0.0, 0.0),
        }
    }

    pub(crate) fn evaluate(
        self,
        panel: LocalBox,
        trig: LocalBox,
        panel_radius: f32,
    ) -> PopupFrameGeometry {
        const MAX_STRETCH: f32 = 1.06;
        let along_y = (panel.cy - trig.cy).abs() >= (panel.cx - trig.cx).abs();

        let (
            live_cx,
            live_cy,
            live_hx,
            live_hy,
            round_t,
            glass_fade,
            shadow_fade,
            content_opacity,
            trig_op,
            trig_ox,
            trig_oy,
        ) = match self.mode {
            PopupOpeningMode::Grow => {
                let open = self.a;
                let edge_a = self.b;
                let size_a = self.c;
                let edge_x = self.d;
                let size_x = self.e;
                let (lx, hx) = if along_y {
                    grow_axis(trig.cx, trig.hx, panel.cx, panel.hx, edge_x, size_x)
                } else {
                    grow_axis(trig.cx, trig.hx, panel.cx, panel.hx, edge_a, size_a)
                };
                let (ly, hy) = if along_y {
                    grow_axis(trig.cy, trig.hy, panel.cy, panel.hy, edge_a, size_a)
                } else {
                    grow_axis(trig.cy, trig.hy, panel.cy, panel.hy, edge_x, size_x)
                };
                let rt = smoothstep(0.55, 0.85, open);
                let g_fade = smoothstep(0.0, 0.06, open.abs().max(edge_a.abs()).max(size_a.abs()));
                let s_fade = smoothstep(0.10, 0.72, open);
                let base_content = smoothstep(0.30, 0.70, open);
                let c_op = if self.open_dir {
                    base_content
                } else {
                    (base_content * self.close_fade).clamp(0.0, 1.0)
                };
                let t_op = (1.0 - smoothstep(0.01, 0.12, open)).clamp(0.0, 1.0);
                (lx, ly, hx, hy, rt, g_fade, s_fade, c_op, t_op, 0.0, 0.0)
            }
            PopupOpeningMode::Stretch => {
                let open = self.a.max(0.0);
                let sag = self.b.clamp(-0.35, 1.0);
                let far_t = if open <= 1.0 { open.powf(0.75) } else { open };
                let near_t = smoothstep(0.16, 0.88, open);
                let cross_t = smoothstep(0.0, 0.82, open);

                let (lx, ly, hx, hy, dir_x, dir_y) = if along_y {
                    let dir = if panel.cy >= trig.cy { 1.0 } else { -1.0 };
                    let trig_edge = trig.cy + dir * trig.hy;
                    let near0 = trig_edge - dir * 6.0;
                    let far0 = trig_edge;
                    let p_near = panel.cy - dir * panel.hy;
                    let p_far = panel.cy + dir * panel.hy;
                    let live_near = near0 + (p_near - near0) * near_t;
                    let live_far = far0 + (p_far - far0) * far_t;
                    let hy = ((live_far - live_near).abs() * 0.5).max(4.0);
                    let ly = (live_near + live_far) * 0.5;
                    let hx0 = (trig.hx * 0.68).min(panel.hx);
                    let hx = (hx0 + (panel.hx - hx0) * cross_t).max(4.0);
                    let lx = trig.cx + (panel.cx - trig.cx) * cross_t;
                    (lx, ly, hx, hy, 0.0, dir)
                } else {
                    let dir = if panel.cx >= trig.cx { 1.0 } else { -1.0 };
                    let trig_edge = trig.cx + dir * trig.hx;
                    let near0 = trig_edge - dir * 6.0;
                    let far0 = trig_edge;
                    let p_near = panel.cx - dir * panel.hx;
                    let p_far = panel.cx + dir * panel.hx;
                    let live_near = near0 + (p_near - near0) * near_t;
                    let live_far = far0 + (p_far - far0) * far_t;
                    let hx = ((live_far - live_near).abs() * 0.5).max(4.0);
                    let lx = (live_near + live_far) * 0.5;
                    let hy0 = (trig.hy * 0.68).min(panel.hy);
                    let hy = (hy0 + (panel.hy - hy0) * cross_t).max(4.0);
                    let ly = trig.cy + (panel.cy - trig.cy) * cross_t;
                    (lx, ly, hx, hy, dir, 0.0)
                };
                let rt = smoothstep(0.25, 0.88, open);
                let g_fade = smoothstep(0.0, 0.06, open);
                let s_fade = smoothstep(0.14, 0.72, open);
                let c_op = if self.open_dir {
                    smoothstep(0.18, 0.65, open)
                } else {
                    self.close_fade.clamp(0.0, 1.0)
                };
                let sag_px = 4.5 * sag;
                (
                    lx,
                    ly,
                    hx,
                    hy,
                    rt,
                    g_fade,
                    s_fade,
                    c_op,
                    1.0,
                    dir_x * sag_px,
                    dir_y * sag_px,
                )
            }
            PopupOpeningMode::Morph => {
                let lead = self.a;
                let cross = self.b;
                let calm = self.c;
                let drop = self.d;
                let wide = (panel.hx - trig.hx).abs() >= (panel.hy - trig.hy).abs();
                let (px_t, py_t) = if wide { (lead, cross) } else { (cross, lead) };
                let dir_y = if panel.cy >= trig.cy { -1.0 } else { 1.0 };
                let lx = trig.cx + (panel.cx - trig.cx) * px_t;
                let ly = trig.cy + (panel.cy - trig.cy) * py_t + 12.0 * drop * dir_y;
                let hx = (trig.hx + (panel.hx - trig.hx) * px_t).max(2.0);
                let hy = (trig.hy + (panel.hy - trig.hy) * py_t).max(2.0);
                let rt = smoothstep(0.30, 1.0, calm);
                let g_fade = smoothstep(0.0, 0.06, lead.abs().max(cross.abs()).max(calm.abs()));
                let s_fade = smoothstep(0.08, 0.72, calm);
                let base_content = smoothstep(0.18, 0.78, calm);
                let c_op = if self.open_dir {
                    base_content
                } else {
                    (base_content * self.close_fade).clamp(0.0, 1.0)
                };
                let t_op = (1.0 - smoothstep(0.02, 0.18, calm)).clamp(0.0, 1.0);
                (lx, ly, hx, hy, rt, g_fade, s_fade, c_op, t_op, 0.0, 0.0)
            }
        };

        let pill_r = live_hx.min(live_hy);
        let settle_r = panel_radius.min(pill_r);
        let radius = pill_r + (settle_r - pill_r) * round_t;
        let shader_radius = if round_t < 0.01 { 127.0 } else { radius };

        let zx = (live_hx / panel.hx).clamp(0.20, 1.25);
        let zy = (live_hy / panel.hy).clamp(0.20, 1.25);
        let fit_min = zx.min(zy);
        let content_sx = zx.min(fit_min * MAX_STRETCH);
        let content_sy = zy.min(fit_min * MAX_STRETCH);

        PopupFrameGeometry {
            origin: Origin {
                x: px(live_cx - live_hx),
                y: px(live_cy - live_hy),
            },
            size: Size {
                width: px((live_hx * 2.0).max(2.0)),
                height: px((live_hy * 2.0).max(2.0)),
            },
            radius,
            shader_radius,
            glass_fade,
            shadow_fade,
            content_tx: live_cx - panel.cx,
            content_ty: live_cy - panel.cy,
            content_sx,
            content_sy,
            content_opacity,
            trigger_opacity: trig_op,
            trigger_ox: trig_ox,
            trigger_oy: trig_oy,
        }
    }
}

struct PopupMorphInner {
    mode: PopupOpeningMode,
    enabled: bool,
    prev_open: bool,
    a: SpringState,
    b: SpringState,
    c: SpringState,
    d: SpringState,
    e: SpringState,
    close_fade: f32,
    clock: FrameClock,
}

impl PopupMorphInner {
    fn sample(&self, open_dir: bool) -> PopupSpringSample {
        PopupSpringSample {
            mode: self.mode,
            open_dir,
            a: self.a.value,
            b: self.b.value,
            c: self.c.value,
            d: self.d.value,
            e: self.e.value,
            close_fade: self.close_fade,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PopupMorphTarget {
    pub panel: Option<SurfaceRect>,
    pub trigger: Option<SurfaceRect>,
    pub placement: OverlayPlacement,
    pub alignment: OverlayAlignment,
    pub panel_radius: f32,
}

/// Trigger-to-panel bidirectional spring driver implementing `Grow` (Menu),
/// `Stretch` (DropdownMenu), and `Morph` (Popover) opening and interruptible closing physics.
#[derive(Clone)]
pub(crate) struct PopupMorphSpring {
    open: Signal<bool>,
    exiting: Signal<bool>,
    settled_open: Signal<bool>,
    sample: Signal<PopupSpringSample>,
    content_pose: Signal<(f32, f32, f32, f32, f32)>,
    active: Signal<bool>,
    trigger_fx: Option<Signal<(f32, f32, f32)>>,
    inner: Rc<RefCell<PopupMorphInner>>,
}

impl PopupMorphSpring {
    pub(crate) fn new(
        cx: &mut Context<'_>,
        open: Signal<bool>,
        exiting: Signal<bool>,
        trigger_fx: Option<Signal<(f32, f32, f32)>>,
        mode: PopupOpeningMode,
        enabled: bool,
    ) -> Self {
        let _ = cx.set(exiting, enabled);
        let init_d = if mode == PopupOpeningMode::Morph && enabled {
            1.0
        } else {
            0.0
        };
        let mut inner = if enabled {
            PopupMorphInner {
                mode,
                enabled: true,
                prev_open: true,
                a: SpringState::settled(0.0),
                b: SpringState::settled(0.0),
                c: SpringState::settled(0.0),
                d: SpringState::settled(init_d),
                e: SpringState::settled(0.0),
                close_fade: 1.0,
                clock: FrameClock::default(),
            }
        } else {
            let s = PopupSpringSample::settled_open(mode);
            PopupMorphInner {
                mode,
                enabled: false,
                prev_open: true,
                a: SpringState::settled(s.a),
                b: SpringState::settled(s.b),
                c: SpringState::settled(s.c),
                d: SpringState::settled(s.d),
                e: SpringState::settled(s.e),
                close_fade: 1.0,
                clock: FrameClock::default(),
            }
        };

        if enabled {
            let lead_dt = 1.0 / 120.0;
            Self::step_springs(&mut inner, true, lead_dt);
        }
        let initial_sample = inner.sample(true);
        if let Some(fx) = trigger_fx {
            let t = if enabled {
                initial_sample.trigger_only()
            } else {
                (1.0, 0.0, 0.0)
            };
            let _ = cx.set(fx, t);
        }
        let initial_pose = if enabled {
            (0.0, 0.0, 0.92, 0.92, 0.0)
        } else {
            (0.0, 0.0, 1.0, 1.0, 1.0)
        };

        Self {
            open,
            exiting,
            settled_open: cx.signal(!enabled),
            sample: cx.signal(initial_sample),
            content_pose: cx.signal(initial_pose),
            active: cx.signal(enabled),
            trigger_fx,
            inner: Rc::new(RefCell::new(inner)),
        }
    }

    pub(crate) fn open_signal(&self) -> Signal<bool> {
        self.open
    }

    pub(crate) fn sample(&self) -> Signal<PopupSpringSample> {
        self.sample
    }

    pub(crate) fn content_pose(&self) -> Signal<(f32, f32, f32, f32, f32)> {
        self.content_pose
    }

    pub(crate) fn active(&self) -> Signal<bool> {
        self.active
    }

    pub(crate) fn needs_tick(&self, cx: &mut Context<'_>) -> Signal<bool> {
        let active = self.active;
        let open = self.open;
        let settled_open = self.settled_open;
        cx.derived(move |r| Ok(*r.read(active)? || (*r.read(open)? != *r.read(settled_open)?)))
            .expect("popup morph needs tick")
    }

    fn step_springs(st: &mut PopupMorphInner, want_open: bool, dt: f32) -> (bool, bool) {
        match st.mode {
            PopupOpeningMode::Grow => {
                if want_open {
                    let s0 = period_to_spring(0.48, 0.18);
                    let s1 = period_to_spring(0.34, 0.44);
                    let s2 = period_to_spring(0.27, 0.0);
                    let s3 = period_to_spring(0.40, 0.26);
                    let s4 = period_to_spring(0.44, 0.20);
                    let ma = st.a.step(1.0, s0.0, s0.1, dt);
                    let mb = st.b.step(1.0, s1.0, s1.1, dt);
                    let mc = st.c.step(1.0, s2.0, s2.1, dt);
                    let md = st.d.step(1.0, s3.0, s3.1, dt);
                    let me = st.e.step(1.0, s4.0, s4.1, dt);
                    (ma || mb || mc || md || me, false)
                } else {
                    st.close_fade = (st.close_fade - dt / 0.12).max(0.0);
                    let sc = period_to_spring(0.32, 0.08);
                    let ma = st.a.step(0.0, sc.0, sc.1, dt);
                    let mb = st.b.step(0.0, sc.0, sc.1, dt);
                    let mc = st.c.step(0.0, sc.0, sc.1, dt);
                    let md = st.d.step(0.0, sc.0, sc.1, dt);
                    let me = st.e.step(0.0, sc.0, sc.1, dt);
                    let done = st.close_fade <= 0.01
                        && st.a.value.abs() <= 0.02
                        && st.b.value.abs() <= 0.025
                        && st.c.value.abs() <= 0.025
                        && st.d.value.abs() <= 0.025
                        && st.e.value.abs() <= 0.025;
                    if done {
                        st.a.snap(0.0);
                        st.b.snap(0.0);
                        st.c.snap(0.0);
                        st.d.snap(0.0);
                        st.e.snap(0.0);
                    }
                    (
                        (ma || mb || mc || md || me || st.close_fade > 0.0) && !done,
                        done,
                    )
                }
            }
            PopupOpeningMode::Stretch => {
                if want_open {
                    let ma = st.a.step(1.0, 15.0, 0.76, dt);
                    let sag_target = if st.a.value < 0.55 { 1.0 } else { 0.0 };
                    let mb = st.b.step(sag_target, 18.0, 0.65, dt);
                    (ma || mb, false)
                } else {
                    st.close_fade = (st.close_fade - dt / 0.08).max(0.0);
                    let ma = st.a.step(0.0, 20.0, 0.96, dt);
                    let mb = st.b.step(0.0, 18.0, 0.70, dt);
                    let done = st.close_fade <= 0.01 && st.a.value <= 0.025;
                    if done {
                        st.a.snap(0.0);
                        st.b.snap(0.0);
                    }
                    ((ma || mb || st.close_fade > 0.0) && !done, done)
                }
            }
            PopupOpeningMode::Morph => {
                if want_open {
                    let ma = st.a.step(1.0, 22.0, 1.0, dt);
                    let mb = st.b.step(1.0, 16.0, 0.58, dt);
                    let mc = st.c.step(1.0, 12.0, 1.0, dt);
                    let md = st.d.step(0.0, 10.0, 1.0, dt);
                    (ma || mb || mc || md, false)
                } else {
                    st.close_fade = (st.close_fade - dt / 0.12).max(0.0);
                    let ma = st.a.step(0.0, 15.0, 1.0, dt);
                    let mb = st.b.step(0.0, 15.0, 1.0, dt);
                    let mc = st.c.step(0.0, 15.0, 1.0, dt);
                    let md = st.d.step(0.0, 14.0, 1.0, dt);
                    let done = st.close_fade <= 0.01
                        && st.a.value <= 0.02
                        && st.b.value <= 0.02
                        && st.c.value <= 0.02
                        && st.d.value.abs() <= 0.02;
                    if done {
                        st.a.snap(0.0);
                        st.b.snap(0.0);
                        st.c.snap(0.0);
                        st.d.snap(0.0);
                    }
                    ((ma || mb || mc || md || st.close_fade > 0.0) && !done, done)
                }
            }
        }
    }

    pub(crate) fn step(
        &self,
        now: Duration,
        target: PopupMorphTarget,
        cx: &mut Context<'_>,
    ) -> anyhow::Result<()> {
        let want_open = *cx.read(self.open)?;
        let mut st = self.inner.borrow_mut();
        if !st.enabled {
            st.clock.reset();
            let s = if want_open {
                PopupSpringSample::settled_open(st.mode)
            } else {
                PopupSpringSample {
                    mode: st.mode,
                    open_dir: false,
                    a: 0.0,
                    b: 0.0,
                    c: 0.0,
                    d: 0.0,
                    e: 0.0,
                    close_fade: 0.0,
                }
            };
            drop(st);
            cx.set(self.sample, s)?;
            cx.set(
                self.content_pose,
                (0.0, 0.0, 1.0, 1.0, if want_open { 1.0 } else { 0.0 }),
            )?;
            if let Some(fx) = self.trigger_fx {
                cx.set(fx, (1.0, 0.0, 0.0))?;
            }
            cx.set(self.settled_open, want_open)?;
            cx.set(self.active, false)?;
            if !want_open {
                cx.set(self.exiting, false)?;
            }
            return Ok(());
        }

        if want_open != st.prev_open {
            st.prev_open = want_open;
            if want_open {
                st.close_fade = 1.0;
                if st.mode == PopupOpeningMode::Morph && st.c.value < 0.05 && st.a.value < 0.05 {
                    st.d.snap(1.0);
                }
            }
        }

        let dt = st.clock.dt(now);
        let (moving, done_close) = Self::step_springs(&mut st, want_open, dt);
        let sample = st.sample(want_open);
        if !moving {
            st.clock.reset();
        }
        drop(st);

        let (pose, trig_fx) = if let Some(pb) = target.panel {
            let (panel_box, trig_box) =
                relative_trigger_box(pb, target.trigger, target.placement, target.alignment);
            let geom = sample.evaluate(panel_box, trig_box, target.panel_radius);
            let trig = if done_close {
                (1.0, 0.0, 0.0)
            } else {
                (geom.trigger_opacity, geom.trigger_ox, geom.trigger_oy)
            };
            (
                (
                    geom.content_tx,
                    geom.content_ty,
                    geom.content_sx,
                    geom.content_sy,
                    geom.content_opacity,
                ),
                trig,
            )
        } else {
            let trig = if done_close {
                (1.0, 0.0, 0.0)
            } else {
                sample.trigger_only()
            };
            let op = match sample.mode {
                PopupOpeningMode::Grow => smoothstep(0.30, 0.70, sample.a),
                PopupOpeningMode::Stretch => smoothstep(0.18, 0.65, sample.a),
                PopupOpeningMode::Morph => smoothstep(0.18, 0.78, sample.c),
            };
            ((0.0, 0.0, 1.0, 1.0, op), trig)
        };

        cx.set(self.sample, sample)?;
        cx.set(self.content_pose, pose)?;
        if let Some(fx) = self.trigger_fx {
            cx.set(fx, trig_fx)?;
        }
        cx.set(self.active, moving)?;
        if !moving {
            cx.set(self.settled_open, want_open)?;
            if done_close {
                cx.set(self.exiting, false)?;
            }
        }
        Ok(())
    }
}

/// Signal-isolated one-shot entrance driver for mounted overlay surfaces.
///
/// Advances via cubic ease-out starting at `FIRST_FRAME_LEAD` on the initial mount paint and
/// stops requesting frames as soon as progress reaches `1.0`.
#[derive(Clone)]
pub(crate) struct EntranceMotion {
    progress: Signal<f32>,
    active: Signal<bool>,
    duration: Duration,
    start_instant: Instant,
    start_frame: Rc<Cell<Option<Duration>>>,
}

impl EntranceMotion {
    pub(crate) fn new(cx: &mut Context<'_>, enabled: bool, duration: Duration) -> Self {
        let animate = enabled && !duration.is_zero();
        let initial = if animate {
            eased_progress(FIRST_FRAME_LEAD, duration)
        } else {
            1.0
        };
        let progress = cx.signal(initial);
        let active = cx
            .derived(move |r| Ok(animate && *r.read(progress)? < 1.0))
            .expect("entrance motion active signal");
        Self {
            progress,
            active,
            duration,
            start_instant: Instant::now(),
            start_frame: Rc::new(Cell::new(None)),
        }
    }

    pub(crate) fn progress(&self) -> Signal<f32> {
        self.progress
    }

    pub(crate) fn active(&self) -> Signal<bool> {
        self.active
    }

    pub(crate) fn step(&self, now: Duration, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let frame_elapsed = match self.start_frame.get() {
            Some(t) => now.saturating_sub(t).saturating_add(FIRST_FRAME_LEAD),
            None => {
                self.start_frame.set(Some(now));
                FIRST_FRAME_LEAD
            }
        };
        let wall_elapsed = self
            .start_instant
            .elapsed()
            .saturating_add(FIRST_FRAME_LEAD);
        let next = eased_progress(frame_elapsed.max(wall_elapsed), self.duration);
        cx.set(self.progress, next)
    }
}

/// Computes a lightweight directional entrance translation for an anchored overlay, returning an empty slice at rest.
pub(crate) fn placement_entrance_transform(
    placement: OverlayPlacement,
    progress: f32,
    distance_px: f32,
) -> Rc<[Transform]> {
    if progress >= 1.0 - 1e-4 || distance_px <= 0.0 {
        return Rc::from([]);
    }
    let shift = distance_px * (1.0 - progress.clamp(0.0, 1.0));
    let (tx, ty) = match placement {
        OverlayPlacement::Below => (0.0, -shift),
        OverlayPlacement::Above => (0.0, shift),
        OverlayPlacement::Right => (-shift, 0.0),
        OverlayPlacement::Left => (shift, 0.0),
    };
    Rc::from([Transform::Translate(px(tx).into(), px(ty).into())])
}

/// Paints a spring-morphed overlay surface's shadows, optional backdrop, background fill, and
/// border using one shared geometry so none of the layers split apart mid-animation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_morphed_surface_chrome(
    paint_cx: &mut PaintContext<'_>,
    origin: Origin,
    size: Size,
    radius: Pixels,
    shadows: &[BoxShadow],
    shadow_fade: f32,
    bg: &Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_color: Rgba,
    surface_fade: f32,
    paint_backdrop: impl FnOnce(&mut PaintContext<'_>) -> Result<()>,
) -> Result<()> {
    let radii = Corners::all(radius);
    if shadow_fade > 0.01 {
        for shadow in shadows.iter().filter(|s| !s.inset) {
            let mut s = *shadow;
            s.color.alpha = (f32::from(s.color.alpha) * shadow_fade).round() as u8;
            if s.color.alpha > 0 {
                paint_cx.paint_shadow(origin, size, radii, s)?;
            }
        }
    }
    paint_backdrop(paint_cx)?;
    let fade = if surface_fade.is_finite() {
        surface_fade.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if fade <= 0.01 || size.width.get() <= 0.0 || size.height.get() <= 0.0 {
        return Ok(());
    }
    match bg {
        Fill::Solid(c) => {
            let alpha = (f32::from(c.alpha) * fade).round() as u8;
            if alpha > 0 {
                paint_cx.fill_rounded_rect(
                    origin,
                    size,
                    radii,
                    Fill::Solid(Rgba::new(c.red, c.green, c.blue, alpha)),
                )?;
            }
        }
        other => {
            if fade >= 0.999 {
                paint_cx.fill_rounded_rect(origin, size, radii, other.clone())?;
            } else {
                paint_cx.with_opacity(fade, |cx| {
                    cx.fill_rounded_rect(origin, size, radii, other.clone())
                })?;
            }
        }
    }
    if border_width.get() > 0.0 && border_style != BorderStyle::None && border_color.alpha > 0 {
        let alpha = (f32::from(border_color.alpha) * fade).round() as u8;
        if alpha > 0 {
            let fill = Some(Fill::Solid(Rgba::new(
                border_color.red,
                border_color.green,
                border_color.blue,
                alpha,
            )));
            let paint = BorderPaint {
                widths: Edges::all(border_width),
                styles: Edges::all(border_style),
                fills: Edges {
                    top: fill.clone(),
                    right: fill.clone(),
                    bottom: fill.clone(),
                    left: fill,
                },
                radii,
                corner_curve: CornerCurve::Circular,
            };
            paint_cx.stroke_rect(origin, size, paint)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_entrance_transform_clears_at_rest_and_slides_by_side() {
        assert!(placement_entrance_transform(OverlayPlacement::Below, 1.0, 6.0).is_empty());
        assert!(placement_entrance_transform(OverlayPlacement::Below, 0.5, 0.0).is_empty());

        let below = placement_entrance_transform(OverlayPlacement::Below, 0.0, 6.0);
        assert_eq!(below.len(), 1);
        let above = placement_entrance_transform(OverlayPlacement::Above, 0.0, 6.0);
        assert_eq!(above.len(), 1);
        assert_ne!(below, above);
    }
}
