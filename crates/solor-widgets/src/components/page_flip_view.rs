//! Interactive 3D rigid-page flip container (Flipboard / hardcover spread style) supporting
//! axis-aware touch dragging, mouse dragging, trackpad two-finger swipe, velocity/reversal-protected
//! commit and mid-way rebound, and programmatic animated turns.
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
use solor_effects::PageFlip;
pub use solor_effects::{PageFlipAxis, PageFlipDirection};

use crate::appearance::resolve_widget_theme;

type PageBuilder = Rc<dyn Fn(usize, &mut Context<'_>) -> AnyElement>;
type PageChangeCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;

const DEFAULT_FLIP_DURATION: Duration = Duration::from_millis(480);
const TOUCH_SLOP_PX: f32 = 8.0;
const MOUSE_DRAG_SLOP_PX: f32 = 6.0;
const COMMIT_PROGRESS_THRESHOLD: f32 = 0.42;
const TRACKPAD_COMMIT_THRESHOLD: f32 = 0.36;
const COMMIT_FLICK_VELOCITY: f32 = 420.0;
const REVERSAL_VELOCITY: f32 = 180.0;
const MAX_VELOCITY: f32 = 6500.0;
const VELOCITY_STALE_TIMEOUT: Duration = Duration::from_millis(100);
const TRACKPAD_SETTLE_DELAY: Duration = Duration::from_millis(115);
const TRACKPAD_COOLDOWN: Duration = Duration::from_millis(260);
const DEFAULT_EDGE_TAP_FRACTION: f32 = 0.22;

/// Static value, reactive [`Signal`], or [`Property`] accepted by [`PageFlipView`] configuration
/// methods (`page_count`, `axis`).
#[derive(Clone)]
pub enum PageFlipProp<T: Clone + 'static> {
    /// Fixed static value.
    Value(T),
    /// Reactive signal read whenever a flip begins.
    Signal(Signal<T>),
    /// Reactive property read whenever a flip begins.
    Property(Property<T>),
}

impl<T: Clone + 'static> PageFlipProp<T> {
    fn read_in(&self, cx: &Context<'_>) -> Result<T> {
        match self {
            Self::Value(v) => Ok(v.clone()),
            Self::Signal(sig) => Ok(cx.read(*sig)?.clone()),
            Self::Property(prop) => prop.read_in(cx),
        }
    }
}

impl<T: Clone + 'static> From<Signal<T>> for PageFlipProp<T> {
    fn from(sig: Signal<T>) -> Self {
        Self::Signal(sig)
    }
}

impl<T: Clone + 'static> From<Property<T>> for PageFlipProp<T> {
    fn from(prop: Property<T>) -> Self {
        Self::Property(prop)
    }
}

impl From<usize> for PageFlipProp<usize> {
    fn from(v: usize) -> Self {
        Self::Value(v)
    }
}

impl From<PageFlipAxis> for PageFlipProp<PageFlipAxis> {
    fn from(v: PageFlipAxis) -> Self {
        Self::Value(v)
    }
}

#[derive(Clone, Copy, Debug)]
struct FlipConfigSnapshot {
    axis: PageFlipAxis,
    duration: Duration,
    perspective: f32,
    shadow_strength: f32,
    reduced_motion: bool,
}

impl FlipConfigSnapshot {
    fn build(self, direction: PageFlipDirection) -> PageFlip {
        let dur = if self.reduced_motion {
            Duration::ZERO
        } else {
            self.duration
        };
        PageFlip::next()
            .axis(self.axis)
            .direction(direction)
            .duration(dur)
            .perspective(self.perspective)
            .shadow_strength(self.shadow_strength)
    }
}

struct BoundView {
    page: Signal<usize>,
    page_count: PageFlipProp<usize>,
    axis: PageFlipProp<PageFlipAxis>,
    duration: Duration,
    perspective: f32,
    shadow_strength: f32,
    reduced_motion: Option<Signal<bool>>,
    on_page_change: Option<PageChangeCallback>,
}

impl BoundView {
    fn read_count(&self, cx: &Context<'_>) -> Result<usize> {
        self.page_count.read_in(cx)
    }

    fn read_config(&self, cx: &Context<'_>) -> Result<FlipConfigSnapshot> {
        let reduced_motion = match self.reduced_motion {
            Some(sig) => *cx.read(sig)?,
            None => false,
        };
        Ok(FlipConfigSnapshot {
            axis: self.axis.read_in(cx)?,
            duration: self.duration,
            perspective: self.perspective,
            shadow_strength: self.shadow_strength,
            reduced_motion,
        })
    }
}

struct ActiveDrag {
    axis: PageFlipAxis,
    direction: PageFlipDirection,
    original_page: usize,
    target_page: usize,
    start_primary: f32,
    progress: f32,
    last_primary: f32,
    last_sample: Instant,
    velocity: f32,
}

struct PendingPointer {
    id: PointerId,
    start_x: f32,
    start_y: f32,
}

struct TouchDrag {
    id: PointerId,
    start_x: f32,
    start_y: f32,
    active: Option<ActiveDrag>,
}

struct TrackpadDrag {
    accumulated: f32,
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

/// Controller for triggering programmatic 3D page flips and observing flip state on a
/// [`PageFlipView`].
#[derive(Clone)]
pub struct PageFlipController {
    inner: Rc<ControllerInner>,
}

impl PartialEq for PageFlipController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for PageFlipController {}

impl PageFlipController {
    /// Creates a new controller scoped to `cx`. Pass it to [`PageFlipView::controller`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        let transition = SnapshotTransition::new(cx);
        transition.prewarm(PageFlip::shader());
        Self {
            inner: Rc::new(ControllerInner {
                transition,
                bound: RefCell::new(None),
                gestures: RefCell::new(GestureState::new()),
                trackpad_tick: cx.signal(false),
            }),
        }
    }

    /// Returns `true` while a 3D flip animation or interactive drag is active.
    pub fn is_flipping(&self) -> bool {
        self.inner.transition.is_active()
    }

    /// Reactive signal reporting whether a flip is currently active.
    pub fn flipping_signal(&self) -> Signal<bool> {
        self.inner.transition.active_signal()
    }

    /// Advances to the next page with a smooth 3D flip if not already on the last page.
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

    /// Returns to the previous page with a smooth 3D flip if not already on page `0`.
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

    /// Flips directly to `target_page`.
    pub fn turn_to(&self, cx: &mut Context<'_>, target_page: usize) -> Result<bool> {
        if self.inner.gestures.borrow().has_active_interaction() {
            return Ok(false);
        }
        let (page_sig, spec, on_change) = {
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
                PageFlipDirection::Next
            } else {
                PageFlipDirection::Previous
            };
            let cfg = bound.read_config(cx)?;
            (
                bound.page,
                cfg.build(direction).into_spec(),
                bound.on_page_change.clone(),
            )
        };
        self.inner
            .transition
            .start(cx, spec, move |cx| cx.set(page_sig, target_page))?;
        if let Some(cb) = on_change {
            cb(target_page, cx)?;
        }
        Ok(true)
    }
}

/// Interactive 3D rigid-page flip container powered by [`PageFlip`].
///
/// Automatically adapts touch dragging, mouse dragging, and trackpad two-finger swiping to the
/// configured [`PageFlipAxis`] (`Horizontal` left/right or `Vertical` Flipboard up/down).
pub struct PageFlipView {
    page: Signal<usize>,
    page_count: PageFlipProp<usize>,
    render_page: PageBuilder,
    controller: Option<PageFlipController>,
    axis: PageFlipProp<PageFlipAxis>,
    duration: Duration,
    perspective: f32,
    shadow_strength: f32,
    interactive: bool,
    trackpad_swipe: bool,
    tap_edges_to_turn: bool,
    edge_tap_fraction: f32,
    on_page_change: Option<PageChangeCallback>,
    user_style: StyleRefinement,
}

impl PageFlipView {
    /// Creates an interactive 3D page-flip container rendering `0..page_count` controlled by `page`.
    pub fn new<E: IntoElement>(
        page: Signal<usize>,
        page_count: impl Into<PageFlipProp<usize>>,
        render_page: impl Fn(usize, &mut Context<'_>) -> E + 'static,
    ) -> Self {
        Self {
            page,
            page_count: page_count.into(),
            render_page: Rc::new(move |idx, cx| render_page(idx, cx).into_element()),
            controller: None,
            axis: PageFlipProp::Value(PageFlipAxis::Horizontal),
            duration: DEFAULT_FLIP_DURATION,
            perspective: 3.4,
            shadow_strength: 0.85,
            interactive: true,
            trackpad_swipe: true,
            tap_edges_to_turn: false,
            edge_tap_fraction: DEFAULT_EDGE_TAP_FRACTION,
            on_page_change: None,
            user_style: StyleRefinement::default(),
        }
    }

    /// Attaches an external [`PageFlipController`].
    pub fn controller(mut self, controller: PageFlipController) -> Self {
        self.controller = Some(controller);
        self
    }

    /// Selects horizontal or vertical flip orientation (accepts a value, [`Signal`], or [`Property`]).
    pub fn axis(mut self, axis: impl Into<PageFlipProp<PageFlipAxis>>) -> Self {
        self.axis = axis.into();
        self
    }

    /// Sets the base flip animation duration (`480ms` by default).
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Sets the normalized 3D perspective camera distance (`2.0..=8.0`, default `3.4`).
    pub fn perspective(mut self, distance: f32) -> Self {
        self.perspective = distance.clamp(2.0, 8.0);
        self
    }

    /// Sets shadow intensity (`0.0..=1.0`, default `0.85`).
    pub fn shadow_strength(mut self, strength: f32) -> Self {
        self.shadow_strength = strength.clamp(0.0, 1.0);
        self
    }

    /// Enables or disables touch/mouse interactive dragging (`true` by default).
    pub fn interactive(mut self, enabled: bool) -> Self {
        self.interactive = enabled;
        self
    }

    /// Enables or disables trackpad two-finger swipe flipping (`true` by default).
    pub fn trackpad_swipe(mut self, enabled: bool) -> Self {
        self.trackpad_swipe = enabled;
        self
    }

    /// When `true`, tapping the leading/trailing edge strip without dragging turns pages.
    pub fn tap_edges_to_turn(mut self, enabled: bool) -> Self {
        self.tap_edges_to_turn = enabled;
        self
    }

    /// Sets the fraction of each edge tap zone (`0.05..=0.45`, default `0.22`).
    pub fn edge_tap_fraction(mut self, fraction: f32) -> Self {
        self.edge_tap_fraction = fraction.clamp(0.05, 0.45);
        self
    }

    /// Registers a callback invoked whenever a flip commits to a new page index.
    pub fn on_page_change(
        mut self,
        f: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_page_change = Some(Rc::new(f));
        self
    }
}

impl Styled for PageFlipView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

fn axis_components(axis: PageFlipAxis, x: f32, y: f32) -> (f32, f32) {
    match axis {
        PageFlipAxis::Horizontal => (x, y),
        PageFlipAxis::Vertical => (y, x),
    }
}

fn drag_progress(direction: PageFlipDirection, start: f32, current: f32, extent: f32) -> f32 {
    let travel = (extent * 0.82).max(160.0);
    let delta = match direction {
        PageFlipDirection::Next => start - current,
        PageFlipDirection::Previous => current - start,
    };
    (delta / travel).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct DragSpan {
    start: f32,
    current: f32,
    extent: f32,
}

fn begin_interactive_drag(
    inner: &ControllerInner,
    axis: PageFlipAxis,
    direction: PageFlipDirection,
    span: DragSpan,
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
            PageFlipDirection::Next => {
                if current + 1 >= count {
                    return Ok(None);
                }
                current + 1
            }
            PageFlipDirection::Previous => {
                if current == 0 {
                    return Ok(None);
                }
                current - 1
            }
        };
        (bound.page, current, target, bound.read_config(cx)?)
    };

    let spec = cfg.build(direction).axis(axis).into_spec();
    inner
        .transition
        .start_interactive(cx, spec, move |cx| cx.set(page_sig, target_page))?;
    let progress = drag_progress(direction, span.start, span.current, span.extent);
    inner.transition.set_progress(cx, progress)?;
    Ok(Some(ActiveDrag {
        axis,
        direction,
        original_page,
        target_page,
        start_primary: span.start,
        progress,
        last_primary: span.current,
        last_sample: now,
        velocity: 0.0,
    }))
}

fn update_active_drag(
    inner: &ControllerInner,
    drag: &mut ActiveDrag,
    primary: f32,
    extent: f32,
    now: Instant,
    cx: &mut Context<'_>,
) -> Result<()> {
    let dt = now
        .saturating_duration_since(drag.last_sample)
        .as_secs_f32();
    let dp = primary - drag.last_primary;
    if dt > 0.001 && dp.abs() > 0.01 {
        let inst = (dp / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
        drag.velocity = if drag.velocity == 0.0 || inst.signum() != drag.velocity.signum() {
            inst
        } else {
            drag.velocity * 0.35 + inst * 0.65
        };
        drag.last_primary = primary;
        drag.last_sample = now;
    }
    drag.progress = drag_progress(drag.direction, drag.start_primary, primary, extent);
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

    let vel = match override_velocity {
        Some(v) => v,
        None => {
            if now.saturating_duration_since(drag.last_sample) >= VELOCITY_STALE_TIMEOUT {
                0.0
            } else {
                drag.velocity
            }
        }
    };

    let should_commit = if cancelled {
        false
    } else {
        match drag.direction {
            PageFlipDirection::Next => {
                if vel > REVERSAL_VELOCITY {
                    false
                } else if vel < -COMMIT_FLICK_VELOCITY && drag.progress > 0.06 {
                    true
                } else {
                    drag.progress >= commit_threshold
                }
            }
            PageFlipDirection::Previous => {
                if vel < -REVERSAL_VELOCITY {
                    false
                } else if vel > COMMIT_FLICK_VELOCITY && drag.progress > 0.06 {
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
        let dur = Duration::from_secs_f32(base_secs * (1.0 - drag.progress).clamp(0.30, 0.92));
        inner.transition.finish(cx, dur)?;
        if let Some(cb) = on_change {
            cb(drag.target_page, cx)?;
        }
        Ok(true)
    } else {
        let dur = Duration::from_secs_f32(base_secs * drag.progress.clamp(0.28, 0.82));
        let original = drag.original_page;
        inner
            .transition
            .revert(cx, dur, move |cx| cx.set(page_sig, original))?;
        Ok(false)
    }
}

fn current_axis(inner: &ControllerInner, cx: &Context<'_>) -> Result<PageFlipAxis> {
    let bound = inner.bound.borrow();
    match bound.as_ref() {
        Some(b) => b.axis.read_in(cx),
        None => Ok(PageFlipAxis::Horizontal),
    }
}

impl Render for PageFlipView {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, None);
        let reduced_motion = theme_runtime.map(|rt| {
            let state = rt.state_signal();
            cx.derived(move |r| Ok(r.read(state)?.reduced_motion))
                .expect("page flip reduced motion")
        });

        let controller = self
            .controller
            .unwrap_or_else(|| PageFlipController::new(cx));
        *controller.inner.bound.borrow_mut() = Some(BoundView {
            page: self.page,
            page_count: self.page_count,
            axis: self.axis,
            duration: self.duration,
            perspective: self.perspective,
            shadow_strength: self.shadow_strength,
            reduced_motion,
            on_page_change: self.on_page_change,
        });

        let page_sig = self.page;
        let render_page = self.render_page;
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
            // 1. Axis-aware touch drag via `on_touch_pan`.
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
                                let (primary, _) = axis_components(active.axis, lx, ly);
                                let (extent, _) = axis_components(active.axis, w, h);
                                update_active_drag(&inner, active, primary, extent, now, cx)?;
                                inner.gestures.borrow_mut().touch = Some(touch);
                                return Ok(TouchPanResponse::Claim);
                            }
                            let axis = current_axis(&inner, cx)?;
                            let (dp, dc) =
                                axis_components(axis, lx - touch.start_x, ly - touch.start_y);
                            if dp.hypot(dc) < TOUCH_SLOP_PX {
                                inner.gestures.borrow_mut().touch = Some(touch);
                                return Ok(TouchPanResponse::Pending);
                            }
                            if dc.abs() > dp.abs() * 1.15 {
                                return Ok(TouchPanResponse::Ignore);
                            }
                            let direction = if dp < 0.0 {
                                PageFlipDirection::Next
                            } else {
                                PageFlipDirection::Previous
                            };
                            let (start_p, _) = axis_components(axis, touch.start_x, touch.start_y);
                            let (curr_p, _) = axis_components(axis, lx, ly);
                            let (extent, _) = axis_components(axis, w, h);
                            let Some(active) = begin_interactive_drag(
                                &inner,
                                axis,
                                direction,
                                DragSpan {
                                    start: start_p,
                                    current: curr_p,
                                    extent,
                                },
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
                                let (primary, _) = axis_components(active.axis, lx, ly);
                                let (extent, _) = axis_components(active.axis, w, h);
                                update_active_drag(&inner, &mut active, primary, extent, now, cx)?;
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

            // 2. Axis-aware mouse dragging + optional edge tap-to-turn.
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
                                .expect("active mouse flip");
                            let (primary, _) = axis_components(active.1.axis, lx, ly);
                            let (extent, _) = axis_components(active.1.axis, w, h);
                            update_active_drag(&inner, &mut active.1, primary, extent, now, cx)?;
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
                        let axis = current_axis(&inner, cx)?;
                        let (dp, dc) =
                            axis_components(axis, lx - pending.start_x, ly - pending.start_y);
                        if dp.hypot(dc) < MOUSE_DRAG_SLOP_PX {
                            inner.gestures.borrow_mut().mouse_pending = Some(pending);
                            return Ok(());
                        }
                        if dc.abs() > dp.abs() * 1.15 {
                            return Ok(());
                        }
                        let direction = if dp < 0.0 {
                            PageFlipDirection::Next
                        } else {
                            PageFlipDirection::Previous
                        };
                        let (start_p, _) = axis_components(axis, pending.start_x, pending.start_y);
                        let (curr_p, _) = axis_components(axis, lx, ly);
                        let (extent, _) = axis_components(axis, w, h);
                        if let Some(active) = begin_interactive_drag(
                            &inner,
                            axis,
                            direction,
                            DragSpan {
                                start: start_p,
                                current: curr_p,
                                extent,
                            },
                            now,
                            cx,
                        )? {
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
                            let (primary, _) = axis_components(active.axis, lx, ly);
                            let (extent, _) = axis_components(active.axis, w, h);
                            update_active_drag(&inner, &mut active, primary, extent, now, cx)?;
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
                            let axis = current_axis(&inner, cx)?;
                            let (primary, _) = axis_components(axis, lx, ly);
                            let (extent, _) = axis_components(axis, w, h);
                            let frac = (primary / extent).clamp(0.0, 1.0);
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
                        if cx.phase() != ScrollPhase::Wheel {
                            return Ok(());
                        }
                        let axis = current_axis(&inner, cx)?;
                        let (dp, dc) =
                            axis_components(axis, event.delta.x.get(), event.delta.y.get());
                        if dp.abs() < 0.01 {
                            return Ok(());
                        }

                        let now = Instant::now();
                        let b = event.pointer.bounds();
                        let (_, _, rw, rh) = surface_rect.get();
                        let w = b.size.width.get().max(rw).max(1.0);
                        let h = b.size.height.get().max(rh).max(1.0);
                        let (extent, _) = axis_components(axis, w, h);
                        let travel = (extent * 0.65).max(200.0);

                        let has_trackpad = inner.gestures.borrow().trackpad.is_some();
                        if !has_trackpad && dc.abs() > dp.abs() * 1.1 {
                            return Ok(());
                        }

                        if !has_trackpad {
                            let in_cooldown = {
                                let mut g = inner.gestures.borrow_mut();
                                if g.mouse_active.is_some()
                                    || g.touch.as_ref().is_some_and(|t| t.active.is_some())
                                {
                                    true
                                } else if let Some(cd) = g.trackpad_cooldown.as_ref() {
                                    if now < cd.until && dp.signum() == cd.sign {
                                        true
                                    } else {
                                        g.trackpad_cooldown = None;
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
                            let direction = if dp > 0.0 {
                                PageFlipDirection::Next
                            } else {
                                PageFlipDirection::Previous
                            };
                            let start_p = match direction {
                                PageFlipDirection::Next => travel,
                                PageFlipDirection::Previous => 0.0,
                            };
                            let curr_p = match direction {
                                PageFlipDirection::Next => travel - dp.abs(),
                                PageFlipDirection::Previous => dp.abs(),
                            };
                            let Some(mut active) = begin_interactive_drag(
                                &inner,
                                axis,
                                direction,
                                DragSpan {
                                    start: start_p,
                                    current: curr_p,
                                    extent: travel / 0.82,
                                },
                                now,
                                &mut *cx,
                            )?
                            else {
                                return Ok(());
                            };
                            active.progress = (dp.abs() / travel).clamp(0.0, 1.0);
                            inner.transition.set_progress(&mut *cx, active.progress)?;
                            existing = Some(TrackpadDrag {
                                accumulated: dp,
                                active,
                                last_scroll_at: now,
                                peak_velocity: 0.0,
                            });
                            cx.set(trackpad_tick, true)?;
                        } else if let Some(tp) = existing.as_mut() {
                            let dt = now
                                .saturating_duration_since(tp.last_scroll_at)
                                .as_secs_f32();
                            tp.accumulated += dp;
                            match tp.active.direction {
                                PageFlipDirection::Next => {
                                    tp.accumulated = tp.accumulated.clamp(0.0, travel * 1.15);
                                }
                                PageFlipDirection::Previous => {
                                    tp.accumulated = tp.accumulated.clamp(-travel * 1.15, 0.0);
                                }
                            }
                            if dt > 0.001 {
                                let inst_v = (-dp / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
                                tp.peak_velocity = tp.peak_velocity * 0.4 + inst_v * 0.6;
                            }
                            tp.last_scroll_at = now;
                            tp.active.progress = (tp.accumulated.abs() / travel).clamp(0.0, 1.0);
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
                        let ready = {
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
                        if ready {
                            let Some(tp) = inner.gestures.borrow_mut().trackpad.take() else {
                                cx.set(trackpad_tick, false)?;
                                return Ok(());
                            };
                            let sign = match tp.active.direction {
                                PageFlipDirection::Next => 1.0,
                                PageFlipDirection::Previous => -1.0,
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
