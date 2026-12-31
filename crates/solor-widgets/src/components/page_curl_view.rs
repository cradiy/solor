//! Interactive page-curl container supporting touch corner-grab dragging, mouse dragging,
//! trackpad two-finger horizontal swipe, velocity/reversal-protected commit and rebound,
//! single-page and two-page spread layouts, and programmatic animated turns.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    AnyElement, Context, Instant, IntoElement, Render, Signal, SnapshotTransition, StyleRefinement,
    Styled, component, div,
    pointer::{
        PointerId, PointerKind, ScrollPhase, TouchPanEvent, TouchPanPhase, TouchPanResponse,
    },
    snapshot_transition,
    style::Property,
};
use solor_effects::{PageCurl, PageCurlHandle};
pub use solor_effects::{PageCurlBack, PageCurlDirection, PageCurlLayout};

use crate::appearance::resolve_widget_theme;

/// Static value, reactive [`Signal`], or [`Property`] accepted by [`PageCurlView`] configuration
/// methods (`page_count`, `layout`, `back`).
#[derive(Clone)]
pub enum PageCurlProp<T: Clone + 'static> {
    /// Fixed static value.
    Value(T),
    /// Reactive signal read whenever a turn begins.
    Signal(Signal<T>),
    /// Reactive property read whenever a turn begins.
    Property(Property<T>),
}

impl<T: Clone + 'static> PageCurlProp<T> {
    fn read_in(&self, cx: &Context<'_>) -> Result<T> {
        match self {
            Self::Value(v) => Ok(v.clone()),
            Self::Signal(sig) => Ok(cx.read(*sig)?.clone()),
            Self::Property(prop) => prop.read_in(cx),
        }
    }
}

impl<T: Clone + 'static> From<Signal<T>> for PageCurlProp<T> {
    fn from(sig: Signal<T>) -> Self {
        Self::Signal(sig)
    }
}

impl<T: Clone + 'static> From<Property<T>> for PageCurlProp<T> {
    fn from(prop: Property<T>) -> Self {
        Self::Property(prop)
    }
}

impl From<usize> for PageCurlProp<usize> {
    fn from(v: usize) -> Self {
        Self::Value(v)
    }
}

impl From<PageCurlLayout> for PageCurlProp<PageCurlLayout> {
    fn from(v: PageCurlLayout) -> Self {
        Self::Value(v)
    }
}

impl From<PageCurlBack> for PageCurlProp<PageCurlBack> {
    fn from(v: PageCurlBack) -> Self {
        Self::Value(v)
    }
}

type PageBuilder = Rc<dyn Fn(usize, &mut Context<'_>) -> AnyElement>;
type PageChangeCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;

const DEFAULT_TURN_DURATION: Duration = Duration::from_millis(520);
const TOUCH_SLOP_PX: f32 = 8.0;
const MOUSE_DRAG_SLOP_PX: f32 = 6.0;
const COMMIT_PROGRESS_THRESHOLD: f32 = 0.38;
const TRACKPAD_COMMIT_THRESHOLD: f32 = 0.34;
const COMMIT_FLICK_VELOCITY: f32 = 420.0;
const REVERSAL_VELOCITY: f32 = 180.0;
const MAX_VELOCITY: f32 = 6500.0;
const VELOCITY_STALE_TIMEOUT: Duration = Duration::from_millis(100);
const TRACKPAD_SETTLE_DELAY: Duration = Duration::from_millis(115);
const TRACKPAD_COOLDOWN: Duration = Duration::from_millis(260);
const DEFAULT_EDGE_TAP_FRACTION: f32 = 0.22;

#[derive(Clone, Copy, Debug)]
struct CurlConfigSnapshot {
    layout: PageCurlLayout,
    back: PageCurlBack,
    duration: Duration,
    curl_radius: f32,
    shadow_strength: f32,
    reduced_motion: bool,
}

impl CurlConfigSnapshot {
    fn build(self, direction: PageCurlDirection) -> PageCurl {
        let dur = if self.reduced_motion {
            Duration::ZERO
        } else {
            self.duration
        };
        PageCurl::next()
            .layout(self.layout)
            .direction(direction)
            .back(self.back)
            .duration(dur)
            .curl_radius(self.curl_radius)
            .shadow_strength(self.shadow_strength)
    }
}

struct BoundView {
    page: Signal<usize>,
    page_count: PageCurlProp<usize>,
    layout: PageCurlProp<PageCurlLayout>,
    back: PageCurlProp<PageCurlBack>,
    duration: Duration,
    curl_radius: f32,
    shadow_strength: f32,
    reduced_motion: Option<Signal<bool>>,
    on_page_change: Option<PageChangeCallback>,
}

impl BoundView {
    fn read_count(&self, cx: &Context<'_>) -> Result<usize> {
        self.page_count.read_in(cx)
    }

    fn read_config(&self, cx: &Context<'_>) -> Result<CurlConfigSnapshot> {
        let reduced_motion = match self.reduced_motion {
            Some(sig) => *cx.read(sig)?,
            None => false,
        };
        Ok(CurlConfigSnapshot {
            layout: self.layout.read_in(cx)?,
            back: self.back.read_in(cx)?,
            duration: self.duration,
            curl_radius: self.curl_radius,
            shadow_strength: self.shadow_strength,
            reduced_motion,
        })
    }
}

struct ActiveDrag {
    direction: PageCurlDirection,
    original_page: usize,
    target_page: usize,
    handle: PageCurlHandle,
    progress: f32,
    last_x: f32,
    last_sample: Instant,
    velocity_x: f32,
}

struct PendingPointer {
    id: PointerId,
    start_x: f32,
    start_y: f32,
    started: Instant,
}

struct TouchDrag {
    id: PointerId,
    start_x: f32,
    start_y: f32,
    active: Option<ActiveDrag>,
}

struct TrackpadDrag {
    accumulated_x: f32,
    anchor_y: f32,
    active: ActiveDrag,
    last_scroll_at: Instant,
    peak_velocity: f32,
}

struct TrackpadCooldown {
    until: Instant,
    sign: f32,
}

struct GestureState {
    touch: Option<TouchDrag>,
    mouse_pending: Option<PendingPointer>,
    mouse_active: Option<(PointerId, ActiveDrag)>,
    trackpad: Option<TrackpadDrag>,
    trackpad_cooldown: Option<TrackpadCooldown>,
}

impl GestureState {
    fn new() -> Self {
        Self {
            touch: None,
            mouse_pending: None,
            mouse_active: None,
            trackpad: None,
            trackpad_cooldown: None,
        }
    }

    fn has_active_interaction(&self) -> bool {
        self.touch.as_ref().is_some_and(|t| t.active.is_some())
            || self.mouse_active.is_some()
            || self.trackpad.is_some()
    }
}

struct ControllerInner {
    transition: SnapshotTransition,
    bound: RefCell<Option<BoundView>>,
    gestures: RefCell<GestureState>,
    trackpad_tick: Signal<bool>,
}

/// Controller for triggering programmatic page turns and observing active curl state on a
/// [`PageCurlView`].
#[derive(Clone)]
pub struct PageCurlController {
    inner: Rc<ControllerInner>,
}

impl PartialEq for PageCurlController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for PageCurlController {}

impl PageCurlController {
    /// Creates a new controller scoped to `cx`. Pass it to [`PageCurlView::controller`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        let transition = SnapshotTransition::new(cx);
        transition.prewarm(PageCurl::shader());
        Self {
            inner: Rc::new(ControllerInner {
                transition,
                bound: RefCell::new(None),
                gestures: RefCell::new(GestureState::new()),
                trackpad_tick: cx.signal(false),
            }),
        }
    }

    /// Returns `true` while a page curl animation or interactive drag is active.
    pub fn is_turning(&self) -> bool {
        self.inner.transition.is_active()
    }

    /// Reactive signal reporting whether a page turn is currently active.
    pub fn turning_signal(&self) -> Signal<bool> {
        self.inner.transition.active_signal()
    }

    /// Advances to the next page with a smooth animated curl if not already on the last page.
    /// Returns `true` if a page turn was initiated.
    pub fn turn_next(&self, cx: &mut Context<'_>) -> Result<bool> {
        let target = {
            let bound = self.inner.bound.borrow();
            let Some(bound) = bound.as_ref() else {
                return Ok(false);
            };
            let current = *cx.read(bound.page)?;
            let count = bound.read_count(cx)?;
            if current + 1 >= count {
                return Ok(false);
            }
            current + 1
        };
        self.turn_to(cx, target)
    }

    /// Returns to the previous page with a smooth animated curl if not already on page `0`.
    /// Returns `true` if a page turn was initiated.
    pub fn turn_previous(&self, cx: &mut Context<'_>) -> Result<bool> {
        let target = {
            let bound = self.inner.bound.borrow();
            let Some(bound) = bound.as_ref() else {
                return Ok(false);
            };
            let current = *cx.read(bound.page)?;
            if current == 0 {
                return Ok(false);
            }
            current - 1
        };
        self.turn_to(cx, target)
    }

    /// Turns directly to `target_page`, choosing [`PageCurlDirection::Next`] when advancing or
    /// [`PageCurlDirection::Previous`] when moving backward.
    /// Returns `true` if a page turn was initiated.
    pub fn turn_to(&self, cx: &mut Context<'_>, target_page: usize) -> Result<bool> {
        if self.inner.gestures.borrow().has_active_interaction() {
            return Ok(false);
        }
        let (page_sig, direction, spec, on_change) = {
            let bound = self.inner.bound.borrow();
            let Some(bound) = bound.as_ref() else {
                return Ok(false);
            };
            let count = bound.read_count(cx)?;
            if count == 0 || target_page >= count {
                return Ok(false);
            }
            let current = *cx.read(bound.page)?;
            if current == target_page {
                return Ok(false);
            }
            let direction = if target_page > current {
                PageCurlDirection::Next
            } else {
                PageCurlDirection::Previous
            };
            let cfg = bound.read_config(cx)?;
            (
                bound.page,
                direction,
                cfg.build(direction).into_spec(),
                bound.on_page_change.clone(),
            )
        };
        let _ = direction;
        self.inner
            .transition
            .start(cx, spec, move |cx| cx.set(page_sig, target_page))?;
        if let Some(cb) = on_change {
            cb(target_page, cx)?;
        }
        Ok(true)
    }
}

/// Interactive page-turning container powered by [`PageCurl`].
///
/// Supports:
/// - **Mobile / touch corner grab**: drag horizontally from anywhere or from corners; vertical
///   scroll gestures pass through cleanly to inner scrollable content;
/// - **Desktop mouse grab**: press and drag horizontally to grab and curl the page corner;
/// - **Trackpad two-finger horizontal swipe**: continuous live scrubbing with idle settle and
///   single-turn inertia lock;
/// - **Zero-jump mid-way commit & rebound**: releasing mid-turn either glides cleanly out along
///   the exact release fold angle or unwinds smoothly back to flat and rolls back the page signal;
/// - **Single-page and two-page spread** modes (`PageCurlLayout::Single` / `Spread`).
pub struct PageCurlView {
    page: Signal<usize>,
    page_count: PageCurlProp<usize>,
    render_page: PageBuilder,
    controller: Option<PageCurlController>,
    layout: PageCurlProp<PageCurlLayout>,
    back: PageCurlProp<PageCurlBack>,
    duration: Duration,
    curl_radius: f32,
    shadow_strength: f32,
    interactive: bool,
    trackpad_swipe: bool,
    tap_edges_to_turn: bool,
    edge_tap_fraction: f32,
    on_page_change: Option<PageChangeCallback>,
    user_style: StyleRefinement,
}

impl PageCurlView {
    /// Creates an interactive page-curl container rendering `0..page_count` controlled by `page`.
    pub fn new<E: IntoElement>(
        page: Signal<usize>,
        page_count: impl Into<PageCurlProp<usize>>,
        render_page: impl Fn(usize, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        Self {
            page,
            page_count: page_count.into(),
            render_page: Rc::new(move |idx, cx| render_page(idx, cx).into_element()),
            controller: None,
            layout: PageCurlProp::Value(PageCurlLayout::Single),
            back: PageCurlProp::Value(PageCurlBack::default()),
            duration: DEFAULT_TURN_DURATION,
            curl_radius: 0.115,
            shadow_strength: 0.85,
            interactive: true,
            trackpad_swipe: true,
            tap_edges_to_turn: false,
            edge_tap_fraction: DEFAULT_EDGE_TAP_FRACTION,
            on_page_change: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Attaches an external [`PageCurlController`] for programmatic turns and state observation.
    pub fn controller(mut self, controller: PageCurlController) -> Self {
        self.controller = Some(controller);
        self
    }

    /// Selects single-page or two-page spread binding (accepts a value, [`Signal`], or [`Property`]).
    pub fn layout(mut self, layout: impl Into<PageCurlProp<PageCurlLayout>>) -> Self {
        self.layout = layout.into();
        self
    }

    /// Configures the back-face paper appearance in single-page mode (accepts a value, [`Signal`],
    /// or [`Property`]).
    pub fn back(mut self, back: impl Into<PageCurlProp<PageCurlBack>>) -> Self {
        self.back = back.into();
        self
    }

    /// Sets the base turn animation duration (`520ms` by default).
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the cylinder radius fraction (`0.04..=0.25`, default `0.115`).
    pub fn curl_radius(mut self, fraction: f32) -> Self {
        self.curl_radius = fraction.clamp(0.04, 0.25);
        self
    }

    /// Sets shadow intensity (`0.0..=1.0`, default `0.85`).
    pub fn shadow_strength(mut self, strength: f32) -> Self {
        self.shadow_strength = strength.clamp(0.0, 1.0);
        self
    }

    /// Enables or disables pointer/touch interactive corner-grab curling (`true` by default).
    pub fn interactive(mut self, enabled: bool) -> Self {
        self.interactive = enabled;
        self
    }

    /// Enables or disables trackpad two-finger horizontal swipe curling (`true` by default).
    pub fn trackpad_swipe(mut self, enabled: bool) -> Self {
        self.trackpad_swipe = enabled;
        self
    }

    /// When `true`, tapping the left or right edge strip without dragging turns to the previous
    /// or next page (`false` by default).
    pub fn tap_edges_to_turn(mut self, enabled: bool) -> Self {
        self.tap_edges_to_turn = enabled;
        self
    }

    /// Sets the width fraction of each edge tap zone when [`Self::tap_edges_to_turn`] is enabled
    /// (`0.05..=0.45`, default `0.22`).
    pub fn edge_tap_fraction(mut self, fraction: f32) -> Self {
        self.edge_tap_fraction = fraction.clamp(0.05, 0.45);
        self
    }

    /// Registers a callback invoked whenever a turn commits to a new page index.
    pub fn on_page_change(
        mut self,
        f: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_page_change = Some(Rc::new(f));
        self
    }
}

impl Styled for PageCurlView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn begin_interactive_drag(
    inner: &ControllerInner,
    direction: PageCurlDirection,
    anchor: [f32; 2],
    initial_finger: [f32; 2],
    size: (f32, f32),
    now: Instant,
    cx: &mut Context<'_>,
) -> Result<Option<ActiveDrag>> {
    if inner.transition.is_active() {
        return Ok(None);
    }
    let (page_sig, original_page, target_page, cfg) = {
        let bound = inner.bound.borrow();
        let Some(bound) = bound.as_ref() else {
            return Ok(None);
        };
        let count = bound.read_count(cx)?;
        let current = *cx.read(bound.page)?;
        let target = match direction {
            PageCurlDirection::Next => {
                if current + 1 >= count {
                    return Ok(None);
                }
                current + 1
            }
            PageCurlDirection::Previous => {
                if current == 0 {
                    return Ok(None);
                }
                current - 1
            }
        };
        (bound.page, current, target, bound.read_config(cx)?)
    };

    let w = size.0.max(1.0);
    let h = size.1.max(1.0);
    let aspect = h / w;
    let (spec, handle) = cfg.build(direction).into_interactive_spec(anchor, aspect);
    inner
        .transition
        .start_interactive(cx, spec, move |cx| cx.set(page_sig, target_page))?;
    let progress = handle.set_finger(initial_finger, aspect);
    inner.transition.set_progress(cx, progress)?;
    Ok(Some(ActiveDrag {
        direction,
        original_page,
        target_page,
        handle,
        progress,
        last_x: initial_finger[0] * w,
        last_sample: now,
        velocity_x: 0.0,
    }))
}

fn update_active_drag(
    inner: &ControllerInner,
    drag: &mut ActiveDrag,
    local_x: f32,
    local_y: f32,
    size: (f32, f32),
    now: Instant,
    cx: &mut Context<'_>,
) -> Result<()> {
    let w = size.0.max(1.0);
    let h = size.1.max(1.0);
    let dt = now
        .saturating_duration_since(drag.last_sample)
        .as_secs_f32();
    let dx = local_x - drag.last_x;
    if dt > 0.001 && dx.abs() > 0.01 {
        let inst = (dx / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
        drag.velocity_x = if drag.velocity_x == 0.0 || inst.signum() != drag.velocity_x.signum() {
            inst
        } else {
            drag.velocity_x * 0.35 + inst * 0.65
        };
        drag.last_x = local_x;
        drag.last_sample = now;
    }
    let finger = [local_x / w, local_y / h];
    drag.progress = drag.handle.set_finger(finger, h / w);
    inner.transition.set_progress(cx, drag.progress)
}

fn settle_active_drag(
    inner: &ControllerInner,
    drag: ActiveDrag,
    cancelled: bool,
    now: Instant,
    commit_threshold: f32,
    override_velocity: Option<f32>,
    cx: &mut Context<'_>,
) -> Result<bool> {
    let (page_sig, cfg, on_change) = {
        let bound = inner.bound.borrow();
        let Some(bound) = bound.as_ref() else {
            inner.transition.cancel(cx)?;
            return Ok(false);
        };
        (
            bound.page,
            bound.read_config(cx)?,
            bound.on_page_change.clone(),
        )
    };

    let vx = match override_velocity {
        Some(v) => v,
        None => {
            if now.saturating_duration_since(drag.last_sample) >= VELOCITY_STALE_TIMEOUT {
                0.0
            } else {
                drag.velocity_x
            }
        }
    };

    let should_commit = if cancelled {
        false
    } else {
        match drag.direction {
            PageCurlDirection::Next => {
                if vx > REVERSAL_VELOCITY {
                    false
                } else if vx < -COMMIT_FLICK_VELOCITY && drag.progress > 0.06 {
                    true
                } else {
                    drag.progress >= commit_threshold
                }
            }
            PageCurlDirection::Previous => {
                if vx < -REVERSAL_VELOCITY {
                    false
                } else if vx > COMMIT_FLICK_VELOCITY && drag.progress > 0.06 {
                    true
                } else {
                    drag.progress >= commit_threshold
                }
            }
        }
    };

    let base_secs = if cfg.reduced_motion {
        0.0
    } else {
        cfg.duration.as_secs_f32()
    };

    if should_commit {
        let dur = Duration::from_secs_f32(base_secs * (1.0 - drag.progress).clamp(0.32, 0.92));
        drag.handle.begin_commit(drag.progress);
        inner.transition.finish(cx, dur)?;
        if let Some(cb) = on_change {
            cb(drag.target_page, cx)?;
        }
        Ok(true)
    } else {
        let dur = Duration::from_secs_f32(base_secs * drag.progress.clamp(0.28, 0.82));
        let original = drag.original_page;
        drag.handle.begin_revert(drag.progress);
        inner
            .transition
            .revert(cx, dur, move |cx| cx.set(page_sig, original))?;
        Ok(false)
    }
}

impl Render for PageCurlView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, None);
        let reduced_motion = theme_runtime.map(|rt| {
            let state = rt.state_signal();
            cx.derived(move |r| Ok(r.read(state)?.reduced_motion))
                .expect("page curl reduced motion")
        });

        let controller = self
            .controller
            .unwrap_or_else(|| PageCurlController::new(cx));
        *controller.inner.bound.borrow_mut() = Some(BoundView {
            page: self.page,
            page_count: self.page_count,
            layout: self.layout,
            back: self.back,
            duration: self.duration,
            curl_radius: self.curl_radius,
            shadow_strength: self.shadow_strength,
            reduced_motion,
            on_page_change: self.on_page_change,
        });

        let page_sig = self.page;
        let render_page = self.render_page;
        // Cached viewport-space `(origin_x, origin_y, width, height)` of the curl surface.
        let surface_rect = Rc::new(Cell::new((0.0_f32, 0.0_f32, 400.0_f32, 600.0_f32)));

        let page_content =
            div()
                .w_full()
                .h_full()
                .overflow_hidden()
                .child_match(page_sig, move |&idx| {
                    let render_page = Rc::clone(&render_page);
                    Some(component(move |cx| render_page(idx, cx)))
                });

        let mut root = div()
            .relative()
            .w_full()
            .h_full()
            .overflow_hidden()
            .paint({
                let surface_rect = Rc::clone(&surface_rect);
                move |paint_cx| {
                    let b = paint_cx.view_bounds();
                    if b.size.width.get() > 1.0 && b.size.height.get() > 1.0 {
                        surface_rect.set((
                            b.origin.x.get(),
                            b.origin.y.get(),
                            b.size.width.get(),
                            b.size.height.get(),
                        ));
                    }
                    Ok(())
                }
            })
            .child(snapshot_transition(
                controller.inner.transition.clone(),
                page_content,
            ));

        if self.interactive {
            // 1. Mobile / touch corner-grab gesture via `on_touch_pan`.
            root = root.on_touch_pan({
                let inner = Rc::clone(&controller.inner);
                let surface_rect = Rc::clone(&surface_rect);
                move |event: &TouchPanEvent, cx| {
                    let now = Instant::now();
                    let (ox, oy, rw, rh) = surface_rect.get();
                    let w = rw.max(1.0);
                    let h = rh.max(1.0);
                    let lx = event.sample.position.x.get() - ox;
                    let ly = event.sample.position.y.get() - oy;

                    match event.phase {
                        TouchPanPhase::Start => {
                            if inner.transition.is_active() {
                                return Ok(TouchPanResponse::Ignore);
                            }
                            inner.gestures.borrow_mut().touch = Some(TouchDrag {
                                id: event.sample.id,
                                start_x: lx,
                                start_y: ly,
                                active: None,
                            });
                            Ok(TouchPanResponse::Pending)
                        }
                        TouchPanPhase::Move => {
                            let mut touch = match inner.gestures.borrow_mut().touch.take() {
                                Some(t) if t.id == event.sample.id => t,
                                other => {
                                    inner.gestures.borrow_mut().touch = other;
                                    return Ok(TouchPanResponse::Ignore);
                                }
                            };
                            if let Some(active) = touch.active.as_mut() {
                                update_active_drag(&inner, active, lx, ly, (w, h), now, cx)?;
                                inner.gestures.borrow_mut().touch = Some(touch);
                                return Ok(TouchPanResponse::Claim);
                            }
                            let dx = lx - touch.start_x;
                            let dy = ly - touch.start_y;
                            if dx.hypot(dy) < TOUCH_SLOP_PX {
                                inner.gestures.borrow_mut().touch = Some(touch);
                                return Ok(TouchPanResponse::Pending);
                            }
                            // Yield to vertical scrolling inside the page.
                            if dy.abs() > dx.abs() * 1.15 {
                                return Ok(TouchPanResponse::Ignore);
                            }
                            let direction = if dx < 0.0 {
                                PageCurlDirection::Next
                            } else {
                                PageCurlDirection::Previous
                            };
                            let anchor_x = match direction {
                                PageCurlDirection::Next => 1.0,
                                PageCurlDirection::Previous => 0.0,
                            };
                            let anchor = [anchor_x, (touch.start_y / h).clamp(0.0, 1.0)];
                            let initial_finger =
                                [(lx / w).clamp(-0.2, 1.2), (ly / h).clamp(-0.2, 1.2)];
                            let Some(active) = begin_interactive_drag(
                                &inner,
                                direction,
                                anchor,
                                initial_finger,
                                (w, h),
                                now,
                                cx,
                            )?
                            else {
                                return Ok(TouchPanResponse::Ignore);
                            };
                            touch.active = Some(active);
                            inner.gestures.borrow_mut().touch = Some(touch);
                            Ok(TouchPanResponse::Claim)
                        }
                        TouchPanPhase::End | TouchPanPhase::Cancel => {
                            let cancelled = event.phase == TouchPanPhase::Cancel;
                            let touch = match inner.gestures.borrow_mut().touch.take() {
                                Some(t) if t.id == event.sample.id => t,
                                other => {
                                    inner.gestures.borrow_mut().touch = other;
                                    return Ok(TouchPanResponse::Ignore);
                                }
                            };
                            let Some(mut active) = touch.active else {
                                return Ok(TouchPanResponse::Ignore);
                            };
                            if !cancelled {
                                update_active_drag(&inner, &mut active, lx, ly, (w, h), now, cx)?;
                            }
                            settle_active_drag(
                                &inner,
                                active,
                                cancelled,
                                now,
                                COMMIT_PROGRESS_THRESHOLD,
                                None,
                                cx,
                            )?;
                            Ok(TouchPanResponse::Claim)
                        }
                    }
                }
            });

            // 2. Mouse / pen corner-grab dragging + optional edge tap-to-turn.
            let tap_edges = self.tap_edges_to_turn;
            let edge_tap_fraction = self.edge_tap_fraction;
            root = root
                .on_pointer_down({
                    let inner = Rc::clone(&controller.inner);
                    move |event, cx| {
                        if !event.is_primary_action() || event.sample.kind == PointerKind::Touch {
                            return Ok(());
                        }
                        if inner.transition.is_active() {
                            return Ok(());
                        }
                        let b = event.bounds();
                        let lx = event.sample.position.x.get() - b.origin.x.get();
                        let ly = event.sample.position.y.get() - b.origin.y.get();
                        cx.capture_pointer();
                        inner.gestures.borrow_mut().mouse_pending = Some(PendingPointer {
                            id: event.pointer_id(),
                            start_x: lx,
                            start_y: ly,
                            started: Instant::now(),
                        });
                        Ok(())
                    }
                })
                .on_pointer_move({
                    let inner = Rc::clone(&controller.inner);
                    let surface_rect = Rc::clone(&surface_rect);
                    move |event, cx| {
                        if event.sample.kind == PointerKind::Touch {
                            return Ok(());
                        }
                        let now = Instant::now();
                        let b = event.bounds();
                        let (_, _, rw, rh) = surface_rect.get();
                        let w = b.size.width.get().max(rw).max(1.0);
                        let h = b.size.height.get().max(rh).max(1.0);
                        let lx = event.sample.position.x.get() - b.origin.x.get();
                        let ly = event.sample.position.y.get() - b.origin.y.get();

                        let active_hit = inner
                            .gestures
                            .borrow()
                            .mouse_active
                            .as_ref()
                            .is_some_and(|(id, _)| *id == event.pointer_id());
                        if active_hit {
                            let mut active = inner
                                .gestures
                                .borrow_mut()
                                .mouse_active
                                .take()
                                .expect("active mouse drag");
                            update_active_drag(&inner, &mut active.1, lx, ly, (w, h), now, cx)?;
                            inner.gestures.borrow_mut().mouse_active = Some(active);
                            return Ok(());
                        }

                        let pending = {
                            let mut g = inner.gestures.borrow_mut();
                            if g.mouse_pending
                                .as_ref()
                                .is_some_and(|p| p.id == event.pointer_id())
                            {
                                g.mouse_pending.take()
                            } else {
                                None
                            }
                        };
                        let Some(pending) = pending else {
                            return Ok(());
                        };
                        let dx = lx - pending.start_x;
                        let dy = ly - pending.start_y;
                        if dx.hypot(dy) < MOUSE_DRAG_SLOP_PX {
                            inner.gestures.borrow_mut().mouse_pending = Some(pending);
                            return Ok(());
                        }
                        if dy.abs() > dx.abs() * 1.15 {
                            return Ok(());
                        }
                        let direction = if dx < 0.0 {
                            PageCurlDirection::Next
                        } else {
                            PageCurlDirection::Previous
                        };
                        let anchor_x = match direction {
                            PageCurlDirection::Next => 1.0,
                            PageCurlDirection::Previous => 0.0,
                        };
                        let anchor = [anchor_x, (pending.start_y / h).clamp(0.0, 1.0)];
                        let finger = [(lx / w).clamp(-0.2, 1.2), (ly / h).clamp(-0.2, 1.2)];
                        if let Some(active) = begin_interactive_drag(
                            &inner,
                            direction,
                            anchor,
                            finger,
                            (w, h),
                            now,
                            cx,
                        )? {
                            let _ = pending.started;
                            inner.gestures.borrow_mut().mouse_active =
                                Some((event.pointer_id(), active));
                        }
                        Ok(())
                    }
                })
                .on_pointer_up({
                    let inner = Rc::clone(&controller.inner);
                    let controller_for_tap = controller.clone();
                    let surface_rect = Rc::clone(&surface_rect);
                    move |event, cx| {
                        if event.sample.kind == PointerKind::Touch {
                            return Ok(());
                        }
                        let now = Instant::now();
                        let b = event.bounds();
                        let (_, _, rw, rh) = surface_rect.get();
                        let w = b.size.width.get().max(rw).max(1.0);
                        let h = b.size.height.get().max(rh).max(1.0);
                        let lx = event.sample.position.x.get() - b.origin.x.get();
                        let ly = event.sample.position.y.get() - b.origin.y.get();

                        let active = {
                            let mut g = inner.gestures.borrow_mut();
                            if g.mouse_active
                                .as_ref()
                                .is_some_and(|(id, _)| *id == event.pointer_id())
                            {
                                g.mouse_active.take().map(|(_, drag)| drag)
                            } else {
                                None
                            }
                        };
                        if let Some(mut active) = active {
                            update_active_drag(&inner, &mut active, lx, ly, (w, h), now, cx)?;
                            settle_active_drag(
                                &inner,
                                active,
                                false,
                                now,
                                COMMIT_PROGRESS_THRESHOLD,
                                None,
                                cx,
                            )?;
                            return Ok(());
                        }

                        let pending = {
                            let mut g = inner.gestures.borrow_mut();
                            if g.mouse_pending
                                .as_ref()
                                .is_some_and(|p| p.id == event.pointer_id())
                            {
                                g.mouse_pending.take()
                            } else {
                                None
                            }
                        };
                        if tap_edges && pending.is_some() {
                            let frac = (lx / w).clamp(0.0, 1.0);
                            if frac >= 1.0 - edge_tap_fraction {
                                let _ = controller_for_tap.turn_next(cx)?;
                            } else if frac <= edge_tap_fraction {
                                let _ = controller_for_tap.turn_previous(cx)?;
                            }
                        }
                        Ok(())
                    }
                })
                .on_pointer_cancel({
                    let inner = Rc::clone(&controller.inner);
                    move |id, cx| {
                        let active = {
                            let mut g = inner.gestures.borrow_mut();
                            if g.mouse_pending.as_ref().is_some_and(|p| p.id == id) {
                                g.mouse_pending = None;
                            }
                            if g.mouse_active.as_ref().is_some_and(|(aid, _)| *aid == id) {
                                g.mouse_active.take().map(|(_, drag)| drag)
                            } else {
                                None
                            }
                        };
                        if let Some(active) = active {
                            settle_active_drag(
                                &inner,
                                active,
                                true,
                                Instant::now(),
                                COMMIT_PROGRESS_THRESHOLD,
                                None,
                                cx,
                            )?;
                        }
                        Ok(())
                    }
                });
        }

        if self.trackpad_swipe {
            let trackpad_tick = controller.inner.trackpad_tick;
            root = root
                .on_scroll({
                    let inner = Rc::clone(&controller.inner);
                    let surface_rect = Rc::clone(&surface_rect);
                    move |event, cx| {
                        // Only handle host wheel/trackpad scroll here; touch uses `on_touch_pan`.
                        if cx.phase() != ScrollPhase::Wheel {
                            return Ok(());
                        }
                        let dx = event.delta.x.get();
                        let dy = event.delta.y.get();
                        if dx.abs() < 0.01 {
                            return Ok(());
                        }

                        let now = Instant::now();
                        let b = event.pointer.bounds();
                        let (_, _, rw, rh) = surface_rect.get();
                        let w = b.size.width.get().max(rw).max(1.0);
                        let h = b.size.height.get().max(rh).max(1.0);
                        let travel = (w * 0.65).max(220.0);

                        // Ignore vertical-dominant scrolling unless a trackpad curl is already open.
                        let has_trackpad = inner.gestures.borrow().trackpad.is_some();
                        if !has_trackpad && dy.abs() > dx.abs() * 1.1 {
                            return Ok(());
                        }

                        // Ignore residual inertia tail right after a settled trackpad turn.
                        if !has_trackpad {
                            let in_cooldown = {
                                let mut g = inner.gestures.borrow_mut();
                                if g.mouse_active.is_some()
                                    || g.touch.as_ref().is_some_and(|t| t.active.is_some())
                                {
                                    true
                                } else if let Some(cd) = g.trackpad_cooldown.as_ref() {
                                    if now < cd.until && dx.signum() == cd.sign {
                                        true
                                    } else if now >= cd.until || dx.signum() != cd.sign {
                                        g.trackpad_cooldown = None;
                                        false
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            };
                            if in_cooldown || inner.transition.is_active() {
                                cx.stop_propagation();
                                return Ok(());
                            }
                        }

                        let mut existing = inner.gestures.borrow_mut().trackpad.take();
                        if existing.is_none() {
                            let direction = if dx > 0.0 {
                                PageCurlDirection::Next
                            } else {
                                PageCurlDirection::Previous
                            };
                            let ly = event.pointer.sample.position.y.get() - b.origin.y.get();
                            let anchor_y = (ly / h).clamp(0.15, 0.85);
                            let anchor_x = match direction {
                                PageCurlDirection::Next => 1.0,
                                PageCurlDirection::Previous => 0.0,
                            };
                            let initial_progress = (dx.abs() / travel).clamp(0.0, 1.0);
                            let fx = match direction {
                                PageCurlDirection::Next => 1.0 - initial_progress,
                                PageCurlDirection::Previous => initial_progress,
                            };
                            let Some(active) = begin_interactive_drag(
                                &inner,
                                direction,
                                [anchor_x, anchor_y],
                                [fx, anchor_y],
                                (w, h),
                                now,
                                &mut *cx,
                            )?
                            else {
                                return Ok(());
                            };
                            existing = Some(TrackpadDrag {
                                accumulated_x: dx,
                                anchor_y,
                                active,
                                last_scroll_at: now,
                                peak_velocity: 0.0,
                            });
                            cx.set(trackpad_tick, true)?;
                        } else if let Some(tp) = existing.as_mut() {
                            let dt = now
                                .saturating_duration_since(tp.last_scroll_at)
                                .as_secs_f32();
                            tp.accumulated_x += dx;
                            // Clamp so swiping back past start stops cleanly at 0.0.
                            match tp.active.direction {
                                PageCurlDirection::Next => {
                                    tp.accumulated_x = tp.accumulated_x.clamp(0.0, travel * 1.15);
                                }
                                PageCurlDirection::Previous => {
                                    tp.accumulated_x = tp.accumulated_x.clamp(-travel * 1.15, 0.0);
                                }
                            }
                            if dt > 0.001 {
                                let inst_v = (-dx / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
                                tp.peak_velocity = tp.peak_velocity * 0.4 + inst_v * 0.6;
                            }
                            tp.last_scroll_at = now;
                            let progress = (tp.accumulated_x.abs() / travel).clamp(0.0, 1.0);
                            let fx = match tp.active.direction {
                                PageCurlDirection::Next => 1.0 - progress,
                                PageCurlDirection::Previous => progress,
                            };
                            tp.active.progress =
                                tp.active.handle.set_finger([fx, tp.anchor_y], h / w);
                            inner
                                .transition
                                .set_progress(&mut *cx, tp.active.progress)?;
                        }

                        inner.gestures.borrow_mut().trackpad = existing;
                        cx.stop_propagation();
                        Ok(())
                    }
                })
                .on_frame_when(trackpad_tick, {
                    let inner = Rc::clone(&controller.inner);
                    move |_now_dur, cx| {
                        let now = Instant::now();
                        let ready_to_settle = {
                            let g = inner.gestures.borrow();
                            match g.trackpad.as_ref() {
                                None => {
                                    drop(g);
                                    cx.set(trackpad_tick, false)?;
                                    return Ok(());
                                }
                                Some(tp) => {
                                    now.saturating_duration_since(tp.last_scroll_at)
                                        >= TRACKPAD_SETTLE_DELAY
                                }
                            }
                        };
                        if ready_to_settle {
                            let Some(tp) = inner.gestures.borrow_mut().trackpad.take() else {
                                cx.set(trackpad_tick, false)?;
                                return Ok(());
                            };
                            let sign = match tp.active.direction {
                                PageCurlDirection::Next => 1.0,
                                PageCurlDirection::Previous => -1.0,
                            };
                            inner.gestures.borrow_mut().trackpad_cooldown =
                                Some(TrackpadCooldown {
                                    until: now + TRACKPAD_COOLDOWN,
                                    sign,
                                });
                            settle_active_drag(
                                &inner,
                                tp.active,
                                false,
                                now,
                                TRACKPAD_COMMIT_THRESHOLD,
                                Some(tp.peak_velocity),
                                cx,
                            )?;
                            cx.set(trackpad_tick, false)?;
                        }
                        Ok(())
                    }
                });
        }

        root.style().refine(&self.user_style);
        root
    }
}
