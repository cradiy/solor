//! Detent, drag, velocity, elastic edge overscroll, and nested scroll coordination for [`super::BottomSheet`].
use std::{cell::Cell, rc::Rc, time::Duration};

use solor::{
    Instant, ScrollHandle,
    pointer::{PointerId, ScrollDelta, TouchPanEvent, TouchPanPhase, TouchPanResponse},
    px,
};

use super::sheet_frame::{SheetMetrics, SheetPose};

pub(super) const DEFAULT_ANIMATION_DURATION: Duration = Duration::from_millis(260);
const EDGE_REBOUND_DURATION: Duration = Duration::from_millis(320);
const TOUCH_SLOP_PX: f32 = 8.0;
const DISMISS_DRAG_THRESHOLD: f32 = 72.0;
const DISMISS_REVERSAL_VELOCITY: f32 = -120.0;
const DETENT_DISTANCE_THRESHOLD: f32 = 48.0;
const DETENT_VELOCITY_THRESHOLD: f32 = 450.0;
const FLICK_ROUTE_WINDOW_SECS: f32 = 0.18;
const FLICK_ROUTE_VELOCITY: f32 = 600.0;
const VELOCITY_STALE_TIMEOUT: Duration = Duration::from_millis(100);
const MAX_VELOCITY: f32 = 6500.0;
const SCROLL_INERTIA_DECAY: f32 = 5.5;
const SCROLL_INERTIA_STOP_VELOCITY: f32 = 12.0;
const SCROLL_INERTIA_MIN_LAUNCH_VELOCITY: f32 = 120.0;
const RUBBER_BAND_EXTENT: f32 = 112.0;
const OVERPULL_LIMIT: f32 = 48.0;

#[inline]
pub(super) fn rubber_band(distance: f32) -> f32 {
    RUBBER_BAND_EXTENT * distance / (RUBBER_BAND_EXTENT + distance.abs())
}

#[inline]
pub(super) fn rubber_band_overpull(pull_up: f32, max_room: f32) -> f32 {
    if pull_up <= 0.0 || max_room <= 0.0 {
        return 0.0;
    }
    (OVERPULL_LIMIT * pull_up / (OVERPULL_LIMIT + pull_up)).min(max_room)
}

/// Cubic ease-out motion (`1 - (1 - t)^3`) stepped deterministically by frame `dt`.
#[derive(Clone, Copy, Debug)]
pub(super) struct SheetMotion {
    pub from: f32,
    pub to: f32,
    pub elapsed: f32,
    pub duration: f32,
}

impl SheetMotion {
    pub fn new(from: f32, to: f32, duration: Duration) -> Self {
        Self {
            from,
            to,
            elapsed: 0.0,
            duration: duration.as_secs_f32(),
        }
    }

    pub fn value(&self) -> (f32, bool) {
        if self.duration <= 0.0 || (self.from - self.to).abs() < 1e-4 {
            return (self.to, false);
        }
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        (self.from + (self.to - self.from) * eased, t < 1.0)
    }

    pub fn step(&mut self, dt: f32) -> (f32, bool) {
        self.elapsed += dt.max(0.0);
        self.value()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GestureRoute {
    Continuous,
    Sheet,
    List,
}

#[derive(Clone, Copy, Debug)]
struct SurfaceTouch {
    id: PointerId,
    start_x: f32,
    start_y: f32,
    last_y: f32,
    started: Instant,
    sampled: Instant,
    velocity: f32,
    claimed: bool,
    route: GestureRoute,
    last_consumer: GestureRoute,
    initial_offset: f32,
    initial_max: f32,
    tracked_offset: f32,
}

#[derive(Clone, Copy, Debug)]
struct ScrollMotion {
    /// Velocity in finger coordinates (negative = scrolling content down, positive = up).
    velocity: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HandleDrag {
    pub pointer_id: PointerId,
    pub start_y: f32,
}

/// Coordinates sheet slide animations, detent resizing, handle drags, surface touch-scroll
/// handoff, scroll inertia, and elastic edge overscroll.
pub(super) struct SheetController {
    pub expandable: bool,
    pub drag_to_dismiss: bool,
    pub animation_duration: Duration,
    pub metrics: Rc<Cell<SheetMetrics>>,
    pub body_scroll: Option<ScrollHandle>,
    pub expanded: bool,
    pub drag_expansion: f32,
    pub sheet_offset: f32,
    pub sheet_velocity: f32,
    pub sheet_sample: Option<(f32, Instant)>,
    pub slide_motion: Option<SheetMotion>,
    pub resize_motion: Option<SheetMotion>,
    pub overpull_motion: Option<SheetMotion>,
    pub edge_pull: f32,
    pub edge_motion: Option<SheetMotion>,
    scroll_motion: Option<ScrollMotion>,
    pub handle_drag: Option<HandleDrag>,
    surface_touch: Option<SurfaceTouch>,
    pub closing: bool,
    pub last_frame_time: Option<Duration>,
}

impl SheetController {
    pub fn new(
        expandable: bool,
        drag_to_dismiss: bool,
        initial_expanded: bool,
        animation_duration: Duration,
        animations_enabled: bool,
        metrics: Rc<Cell<SheetMetrics>>,
        body_scroll: Option<ScrollHandle>,
    ) -> Self {
        let slide_motion = (animations_enabled && !animation_duration.is_zero())
            .then(|| SheetMotion::new(1.0, 0.0, animation_duration));
        Self {
            expandable,
            drag_to_dismiss,
            animation_duration,
            metrics,
            body_scroll,
            expanded: expandable && initial_expanded,
            drag_expansion: f32::from(expandable && initial_expanded),
            sheet_offset: 0.0,
            sheet_velocity: 0.0,
            sheet_sample: None,
            slide_motion,
            resize_motion: None,
            overpull_motion: None,
            edge_pull: 0.0,
            edge_motion: None,
            scroll_motion: None,
            handle_drag: None,
            surface_touch: None,
            closing: false,
            last_frame_time: None,
        }
    }

    fn effective_duration(&self, animations_enabled: bool) -> Duration {
        if animations_enabled {
            self.animation_duration
        } else {
            Duration::ZERO
        }
    }

    fn is_dragging_sheet(&self) -> bool {
        self.handle_drag.is_some()
            || self
                .surface_touch
                .is_some_and(|g| g.claimed && g.route != GestureRoute::List)
    }

    pub fn current_expansion(&self) -> f32 {
        if !self.expandable {
            return 0.0;
        }
        if self.is_dragging_sheet() {
            self.drag_expansion
        } else {
            self.resize_motion
                .as_ref()
                .map_or(f32::from(self.expanded), |m| m.value().0)
        }
    }

    pub fn current_motion(&self) -> f32 {
        self.slide_motion
            .as_ref()
            .map_or(if self.closing { 1.0 } else { 0.0 }, |m| m.value().0)
    }

    pub fn current_overpull(&self) -> f32 {
        if self.expandable || self.closing {
            return 0.0;
        }
        if self.sheet_offset < 0.0 {
            let m = self.metrics.get();
            let max_room = (m.max_height - m.collapsed).max(0.0);
            return rubber_band_overpull(-self.sheet_offset, max_room);
        }
        self.overpull_motion
            .as_ref()
            .map_or(0.0, |m| m.value().0.max(0.0))
    }

    pub fn edge_visual(&self) -> f32 {
        self.edge_motion
            .as_ref()
            .map_or_else(|| rubber_band(self.edge_pull), |m| m.value().0)
    }

    pub fn current_pose(&self) -> SheetPose {
        SheetPose {
            expansion: self.current_expansion(),
            drag_offset: if self.expandable {
                self.sheet_offset
            } else {
                self.sheet_offset.max(0.0)
            },
            overpull: self.current_overpull(),
            motion: self.current_motion().max(0.0),
        }
    }

    pub fn backdrop_alpha_factor(&self) -> f32 {
        let m = self.metrics.get();
        let motion = self.current_motion();
        let expansion = self.current_expansion();
        let dismiss_fraction = if self.expandable {
            let gap = (m.max_height - m.collapsed).max(0.0);
            (self.sheet_offset - expansion * gap).max(0.0) / m.collapsed.max(1.0)
        } else {
            self.sheet_offset.max(0.0) / m.height.max(1.0)
        };
        (1.0 - motion - dismiss_fraction).clamp(0.0, 1.0)
    }

    pub fn needs_animation_frame(&self, animations_enabled: bool) -> bool {
        let slide_active = self.slide_motion.as_ref().is_some_and(|m| m.value().1);
        let resize_active = self.resize_motion.as_ref().is_some_and(|m| m.value().1);
        let overpull_active = self.overpull_motion.as_ref().is_some_and(|m| m.value().1);
        let edge_active = self.edge_motion.as_ref().is_some_and(|m| m.value().1);
        if !animations_enabled {
            return self.scroll_motion.is_some();
        }
        slide_active
            || resize_active
            || overpull_active
            || edge_active
            || self.scroll_motion.is_some()
    }

    /// Starts or updates the slide-out exit animation. Returns `true` if exit is already settled.
    pub fn begin_close(&mut self, animations_enabled: bool) -> bool {
        let m = self.metrics.get();
        let current_motion = self.current_motion();
        let drag_fraction = if self.expandable {
            let gap = (m.max_height - m.collapsed).max(0.0);
            let below = (self.sheet_offset - self.current_expansion() * gap).max(0.0);
            below / m.collapsed.max(1.0)
        } else {
            self.sheet_offset.max(0.0) / m.height.max(1.0)
        };
        let from = (current_motion + drag_fraction).clamp(0.0, 1.0);
        self.sheet_offset = 0.0;
        self.handle_drag = None;
        self.surface_touch = None;
        self.scroll_motion = None;
        self.resize_motion = None;
        self.overpull_motion = None;
        self.edge_pull = 0.0;
        self.edge_motion = None;
        self.closing = true;
        self.last_frame_time = None;
        let dur = self.effective_duration(animations_enabled);
        if dur.is_zero() || from >= 0.998 {
            self.slide_motion = None;
            true
        } else {
            self.slide_motion = Some(SheetMotion::new(from, 1.0, dur));
            false
        }
    }

    /// Cancels an in-progress exit animation when `open` transitions back to `true`.
    pub fn cancel_close(&mut self, animations_enabled: bool) {
        if !self.closing {
            return;
        }
        let from = self.current_motion().clamp(0.0, 1.0);
        self.closing = false;
        self.last_frame_time = None;
        let dur = self.effective_duration(animations_enabled);
        if dur.is_zero() || from <= 0.002 {
            self.slide_motion = None;
        } else {
            self.slide_motion = Some(SheetMotion::new(from, 0.0, dur));
        }
    }

    fn release_edge(&mut self, animations_enabled: bool) {
        let from = self.edge_visual();
        self.edge_pull = 0.0;
        if from.abs() > 0.1 && animations_enabled {
            self.edge_motion = Some(SheetMotion::new(from, 0.0, EDGE_REBOUND_DURATION));
        } else {
            self.edge_motion = None;
        }
    }

    pub fn begin_handle_drag(&mut self, pointer_id: PointerId, y: f32, now: Instant) -> bool {
        if self.closing || (!self.expandable && !self.drag_to_dismiss) {
            return false;
        }
        self.scroll_motion = None;
        self.edge_motion = None;
        self.edge_pull = 0.0;
        self.surface_touch = None;
        self.sheet_velocity = 0.0;
        self.sheet_sample = Some((0.0, now));
        self.drag_expansion = self.current_expansion();
        self.resize_motion = None;
        self.overpull_motion = None;
        self.slide_motion = None;
        self.sheet_offset = 0.0;
        self.handle_drag = Some(HandleDrag {
            pointer_id,
            start_y: y,
        });
        true
    }

    pub fn update_handle_drag(&mut self, pointer_id: PointerId, y: f32, now: Instant) -> bool {
        let Some(drag) = self.handle_drag else {
            return false;
        };
        if drag.pointer_id != pointer_id {
            return false;
        }
        let raw_delta = y - drag.start_y;
        let delta = self.clamp_sheet_offset(raw_delta);
        if let Some((previous, sampled)) = self.sheet_sample {
            let dt = now.saturating_duration_since(sampled).as_secs_f32();
            if dt > 0.001 && (delta - previous).abs() > 0.001 {
                let inst = ((delta - previous) / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
                self.sheet_velocity = if self.sheet_velocity == 0.0
                    || inst.signum() != self.sheet_velocity.signum()
                {
                    inst
                } else {
                    self.sheet_velocity * 0.35 + inst * 0.65
                };
            }
        }
        self.sheet_sample = Some((delta, now));
        self.sheet_offset = delta;
        true
    }

    pub fn finish_handle_drag(
        &mut self,
        pointer_id: PointerId,
        y: Option<f32>,
        cancelled: bool,
        animations_enabled: bool,
        now: Instant,
    ) -> (bool /* handled */, bool /* should_dismiss */) {
        let Some(drag) = self.handle_drag else {
            return (false, false);
        };
        if drag.pointer_id != pointer_id {
            return (false, false);
        }
        if let Some(end_y) = y
            && !cancelled
        {
            let _ = self.update_handle_drag(pointer_id, end_y, now);
        }
        self.handle_drag = None;
        let should_dismiss = self.settle_sheet_drag(cancelled, animations_enabled, now);
        (true, should_dismiss)
    }

    fn clamp_sheet_offset(&self, delta: f32) -> f32 {
        if self.expandable {
            let m = self.metrics.get();
            let gap = (m.max_height - m.collapsed).max(0.0);
            let min_off = self.drag_expansion * gap - gap;
            if self.drag_to_dismiss {
                delta.max(min_off)
            } else {
                delta.clamp(min_off, self.drag_expansion * gap)
            }
        } else if self.drag_to_dismiss {
            delta
        } else {
            delta.min(0.0)
        }
    }

    fn settle_sheet_drag(
        &mut self,
        cancelled: bool,
        animations_enabled: bool,
        now: Instant,
    ) -> bool {
        if self.sheet_sample.is_some_and(|(_, sampled)| {
            now.saturating_duration_since(sampled) >= VELOCITY_STALE_TIMEOUT
        }) {
            self.sheet_velocity = 0.0;
        }
        let dur = self.effective_duration(animations_enabled);
        let m = self.metrics.get();
        let gap = (m.max_height - m.collapsed).max(0.0);
        let below_fit = self.sheet_offset - self.drag_expansion * gap;

        if self.expandable && below_fit > 0.0 {
            self.expanded = false;
            self.resize_motion = None;
            if !cancelled
                && self.drag_to_dismiss
                && below_fit >= DISMISS_DRAG_THRESHOLD
                && self.sheet_velocity >= DISMISS_REVERSAL_VELOCITY
            {
                self.sheet_offset = below_fit;
                return true;
            }
            let from = (below_fit / m.collapsed.max(1.0)).clamp(0.0, 1.0);
            self.sheet_offset = 0.0;
            self.last_frame_time = None;
            if !dur.is_zero() && from > 0.002 {
                self.slide_motion = Some(SheetMotion::new(from, 0.0, dur));
            } else {
                self.slide_motion = None;
            }
            return false;
        }

        if self.expandable
            && (self.expanded || self.sheet_offset < 0.0 || self.drag_expansion > 0.0)
        {
            let from = if gap > 1.0 {
                (self.drag_expansion - self.sheet_offset / gap).clamp(0.0, 1.0)
            } else {
                f32::from(self.expanded)
            };
            if !cancelled {
                if self.sheet_velocity < -DETENT_VELOCITY_THRESHOLD && self.sheet_offset < 0.0 {
                    self.expanded = true;
                } else if self.sheet_velocity > DETENT_VELOCITY_THRESHOLD && self.sheet_offset > 0.0
                {
                    self.expanded = false;
                } else if self.sheet_offset < -DETENT_DISTANCE_THRESHOLD {
                    self.expanded = true;
                } else if self.sheet_offset > DETENT_DISTANCE_THRESHOLD {
                    self.expanded = false;
                }
            }
            let to = f32::from(self.expanded);
            self.sheet_offset = 0.0;
            self.last_frame_time = None;
            if !dur.is_zero() && (from - to).abs() > 0.002 {
                self.resize_motion = Some(SheetMotion::new(from, to, dur));
            } else {
                self.resize_motion = None;
            }
            return false;
        }

        if !self.expandable && self.sheet_offset < 0.0 {
            let overpull = self.current_overpull();
            self.sheet_offset = 0.0;
            self.slide_motion = None;
            self.last_frame_time = None;
            if !dur.is_zero() && overpull > 0.1 {
                self.overpull_motion = Some(SheetMotion::new(overpull, 0.0, dur));
            } else {
                self.overpull_motion = None;
            }
            return false;
        }

        if !cancelled
            && self.drag_to_dismiss
            && self.sheet_offset >= DISMISS_DRAG_THRESHOLD
            && self.sheet_velocity >= DISMISS_REVERSAL_VELOCITY
        {
            return true;
        }

        let from = (self.sheet_offset / m.height.max(1.0)).clamp(0.0, 1.0);
        self.sheet_offset = 0.0;
        self.overpull_motion = None;
        self.last_frame_time = None;
        if !dur.is_zero() && from > 0.002 {
            self.slide_motion = Some(SheetMotion::new(from, 0.0, dur));
        } else {
            self.slide_motion = None;
        }
        false
    }

    fn body_is_scrollable(&self) -> bool {
        self.body_scroll
            .as_ref()
            .and_then(|s| s.metrics())
            .is_some_and(|m| m.max_offset.height.get() > 0.5)
    }

    /// Scrolls the sheet body by `finger_dy` (in finger coordinates: negative = scroll down,
    /// positive = scroll up). Returns the unconsumed `finger_dy`.
    fn scroll_body_by_finger(&self, finger_dy: f32, tracked_offset: Option<&mut f32>) -> f32 {
        if finger_dy.abs() < 0.001 {
            return 0.0;
        }
        let Some(scroll) = &self.body_scroll else {
            return finger_dy;
        };
        let Ok(consumed) = scroll.scroll_by(ScrollDelta {
            x: px(0.0),
            y: px(-finger_dy),
        }) else {
            return finger_dy;
        };
        if let Some(tracked) = tracked_offset {
            *tracked = (*tracked + consumed.y.get()).max(0.0);
        }
        finger_dy + consumed.y.get()
    }

    fn apply_touch_drag(&mut self, gesture: &mut SurfaceTouch, mut delta: f32) {
        let m = self.metrics.get();
        let gap = if self.expandable {
            (m.max_height - m.collapsed).max(0.0)
        } else {
            0.0
        };
        let body_scrollable = self.body_is_scrollable();

        if gesture.route == GestureRoute::Sheet {
            if self.expandable {
                let mut extension = self.drag_expansion * gap - self.sheet_offset - delta;
                extension = extension.min(gap);
                if !self.drag_to_dismiss {
                    extension = extension.max(0.0);
                }
                self.sheet_offset = self.drag_expansion * gap - extension;
            } else {
                self.sheet_offset = self.clamp_sheet_offset(self.sheet_offset + delta);
            }
            gesture.last_consumer = GestureRoute::Sheet;
            return;
        }

        // Reverse any active elastic pull before scrolling back into bounds.
        if self.edge_pull != 0.0 {
            if delta.signum() == self.edge_pull.signum() {
                self.edge_pull += delta;
                return;
            }
            let used = delta.abs().min(self.edge_pull.abs()) * delta.signum();
            self.edge_pull += used;
            delta -= used;
        }

        let mut extension = self.drag_expansion * gap - self.sheet_offset;

        // 1) Dragging UP in Continuous mode expands the sheet first before scrolling the list.
        if gesture.route != GestureRoute::List && self.expandable && delta < 0.0 {
            let consumed = (-delta).min((gap - extension).max(0.0));
            if consumed > 0.0 {
                gesture.last_consumer = GestureRoute::Sheet;
                extension += consumed;
                delta += consumed;
            }
        }

        // 2) Scroll the body list with remaining delta.
        if delta.abs() > 0.001 && self.body_scroll.is_some() {
            let remaining = self.scroll_body_by_finger(delta, Some(&mut gesture.tracked_offset));
            if (remaining - delta).abs() > 0.001 {
                gesture.last_consumer = GestureRoute::List;
            }
            delta = remaining;
        }

        // 3) Dragging DOWN after list hits top collapses the sheet and slides toward dismiss,
        //    while upward pulls on a non-expandable, non-scrollable sheet drive bottom-anchored
        //    overpull instead of detaching the body from the sheet floor.
        if gesture.route != GestureRoute::List {
            if delta > 0.0 {
                if self.expandable {
                    extension -= delta;
                    if !self.drag_to_dismiss {
                        extension = extension.max(0.0);
                    }
                    gesture.last_consumer = GestureRoute::Sheet;
                    delta = 0.0;
                } else if self.drag_to_dismiss || self.sheet_offset < 0.0 {
                    self.sheet_offset = self.clamp_sheet_offset(self.sheet_offset + delta);
                    gesture.last_consumer = GestureRoute::Sheet;
                    delta = 0.0;
                }
            } else if delta < 0.0 && !self.expandable && !body_scrollable {
                self.sheet_offset = self.clamp_sheet_offset(self.sheet_offset + delta);
                gesture.last_consumer = GestureRoute::Sheet;
                delta = 0.0;
            }
            if self.expandable {
                self.sheet_offset = self.drag_expansion * gap - extension;
            }
        }

        // 4) Elastic list-edge pull only applies when the body actually overflows and scrolls.
        if body_scrollable && delta.abs() > 0.001 {
            self.edge_pull += delta;
        }
    }

    /// Processes an ancestor [`TouchPanEvent`] from `PointerRouter`.
    /// Returns `(response, should_dismiss)`.
    pub fn on_touch_pan(
        &mut self,
        event: &TouchPanEvent,
        animations_enabled: bool,
        now: Instant,
    ) -> (TouchPanResponse, bool) {
        if self.closing || self.handle_drag.is_some() {
            return (TouchPanResponse::Ignore, false);
        }
        if !self.expandable && !self.drag_to_dismiss {
            return (TouchPanResponse::Ignore, false);
        }

        match event.phase {
            TouchPanPhase::Start => {
                let (initial_offset, initial_max) = self
                    .body_scroll
                    .as_ref()
                    .and_then(|s| s.metrics())
                    .map_or((0.0, 0.0), |m| {
                        (m.offset.y.get(), m.max_offset.height.get())
                    });
                self.scroll_motion = None;
                self.overpull_motion = None;
                self.edge_motion = None;
                self.edge_pull = 0.0;
                self.surface_touch = Some(SurfaceTouch {
                    id: event.sample.id,
                    start_x: event.sample.position.x.get(),
                    start_y: event.sample.position.y.get(),
                    last_y: event.sample.position.y.get(),
                    started: now,
                    sampled: now,
                    velocity: 0.0,
                    claimed: false,
                    route: GestureRoute::Continuous,
                    last_consumer: GestureRoute::Sheet,
                    initial_offset,
                    initial_max,
                    tracked_offset: initial_offset,
                });
                (TouchPanResponse::Pending, false)
            }
            TouchPanPhase::Move => {
                let Some(mut gesture) = self.surface_touch.take() else {
                    return (TouchPanResponse::Ignore, false);
                };
                if gesture.id != event.sample.id {
                    self.surface_touch = Some(gesture);
                    return (TouchPanResponse::Ignore, false);
                }
                let pos_x = event.sample.position.x.get();
                let pos_y = event.sample.position.y.get();
                let total_x = pos_x - gesture.start_x;
                let total_y = pos_y - gesture.start_y;

                if !gesture.claimed {
                    if total_x.abs() > TOUCH_SLOP_PX && total_x.abs() >= total_y.abs() {
                        return (TouchPanResponse::Ignore, false);
                    }
                    if total_y.abs() < TOUCH_SLOP_PX {
                        self.surface_touch = Some(gesture);
                        return (TouchPanResponse::Pending, false);
                    }
                    let elapsed = now
                        .saturating_duration_since(gesture.started)
                        .as_secs_f32()
                        .max(0.001);
                    let available = if total_y < 0.0 {
                        gesture.initial_max - gesture.initial_offset > 0.5
                    } else {
                        gesture.initial_offset > 0.5
                    };
                    gesture.route = if elapsed < FLICK_ROUTE_WINDOW_SECS
                        && total_y.abs() / elapsed > FLICK_ROUTE_VELOCITY
                    {
                        if available {
                            GestureRoute::List
                        } else {
                            GestureRoute::Sheet
                        }
                    } else {
                        GestureRoute::Continuous
                    };
                    gesture.claimed = true;
                    if gesture.route != GestureRoute::List {
                        self.drag_expansion = self.current_expansion();
                        self.resize_motion = None;
                        self.slide_motion = None;
                        self.sheet_offset = 0.0;
                        self.sheet_velocity = 0.0;
                        self.sheet_sample = Some((0.0, now));
                    }
                }

                let elapsed = now
                    .saturating_duration_since(gesture.started)
                    .as_secs_f32()
                    .max(0.001);
                let dt = now.saturating_duration_since(gesture.sampled).as_secs_f32();
                let delta = pos_y - gesture.last_y;
                if dt > 0.001 && delta.abs() > 0.001 {
                    let inst = (delta / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
                    gesture.velocity =
                        if gesture.velocity == 0.0 || inst.signum() != gesture.velocity.signum() {
                            inst
                        } else {
                            gesture.velocity * 0.35 + inst * 0.65
                        };
                    if gesture.route == GestureRoute::Continuous
                        && elapsed < FLICK_ROUTE_WINDOW_SECS
                        && inst.abs() > FLICK_ROUTE_VELOCITY
                    {
                        gesture.route = gesture.last_consumer;
                        if gesture.route == GestureRoute::List {
                            self.resize_motion = None;
                            self.expanded = self.drag_expansion >= 0.5;
                            self.sheet_offset = 0.0;
                        }
                    }
                }
                gesture.last_y = pos_y;
                gesture.sampled = now;
                self.apply_touch_drag(&mut gesture, delta);
                self.surface_touch = Some(gesture);
                (TouchPanResponse::Claim, false)
            }
            TouchPanPhase::End | TouchPanPhase::Cancel => {
                let cancelled = event.phase == TouchPanPhase::Cancel;
                let Some(mut gesture) = self.surface_touch.take() else {
                    return (TouchPanResponse::Ignore, false);
                };
                if gesture.id != event.sample.id {
                    self.surface_touch = Some(gesture);
                    return (TouchPanResponse::Ignore, false);
                }
                let pos_x = event.sample.position.x.get();
                let pos_y = event.sample.position.y.get();
                let total_x = pos_x - gesture.start_x;
                let total_y = pos_y - gesture.start_y;

                // Handle coalesced fast flick that jumped past slop directly onto End.
                if !gesture.claimed
                    && !cancelled
                    && total_y.abs() >= TOUCH_SLOP_PX
                    && total_y.abs() > total_x.abs()
                {
                    let elapsed = now
                        .saturating_duration_since(gesture.started)
                        .as_secs_f32()
                        .max(0.001);
                    let available = if total_y < 0.0 {
                        gesture.initial_max - gesture.initial_offset > 0.5
                    } else {
                        gesture.initial_offset > 0.5
                    };
                    gesture.route = if elapsed < FLICK_ROUTE_WINDOW_SECS
                        && total_y.abs() / elapsed > FLICK_ROUTE_VELOCITY
                    {
                        if available {
                            GestureRoute::List
                        } else {
                            GestureRoute::Sheet
                        }
                    } else {
                        GestureRoute::Continuous
                    };
                    gesture.claimed = true;
                    if gesture.route != GestureRoute::List {
                        self.drag_expansion = self.current_expansion();
                        self.resize_motion = None;
                        self.slide_motion = None;
                        self.sheet_offset = 0.0;
                        self.sheet_velocity = 0.0;
                        self.sheet_sample = Some((0.0, now));
                    }
                }

                if !gesture.claimed {
                    return (TouchPanResponse::Ignore, false);
                }

                let final_delta = pos_y - gesture.last_y;
                if !cancelled && final_delta.abs() > 0.5 {
                    let dt = now.saturating_duration_since(gesture.sampled).as_secs_f32();
                    if dt > 0.001 {
                        gesture.velocity = (final_delta / dt).clamp(-MAX_VELOCITY, MAX_VELOCITY);
                    }
                    gesture.sampled = now;
                    self.apply_touch_drag(&mut gesture, final_delta);
                }

                let recent =
                    now.saturating_duration_since(gesture.sampled) < VELOCITY_STALE_TIMEOUT;
                let mut should_dismiss = false;
                if gesture.route != GestureRoute::List {
                    self.sheet_sample = Some((self.sheet_offset, gesture.sampled));
                    self.sheet_velocity = if recent { gesture.velocity } else { 0.0 };
                    should_dismiss = self.settle_sheet_drag(cancelled, animations_enabled, now);
                }

                // Launch list scroll inertia only when list owned the gesture (or sheet is at full height).
                if !cancelled
                    && !should_dismiss
                    && !self.closing
                    && self.edge_pull.abs() < 0.5
                    && recent
                    && gesture.velocity.abs() > SCROLL_INERTIA_MIN_LAUNCH_VELOCITY
                    && let Some(scroll) = &self.body_scroll
                    && let Some(metrics) = scroll.metrics()
                {
                    let available = if gesture.velocity < 0.0 {
                        metrics.max_offset.height.get() - gesture.tracked_offset > 0.5
                    } else {
                        gesture.tracked_offset > 0.5
                    };
                    let m = self.metrics.get();
                    let at_full_height = !self.expandable || (m.max_height - m.height).abs() < 0.5;
                    if available
                        && gesture.last_consumer == GestureRoute::List
                        && (gesture.route == GestureRoute::List || at_full_height)
                    {
                        self.scroll_motion = Some(ScrollMotion {
                            velocity: gesture.velocity,
                        });
                        self.last_frame_time = None;
                    }
                }

                self.release_edge(animations_enabled);
                (TouchPanResponse::Claim, should_dismiss)
            }
        }
    }

    /// Advances active slide, detent resize, scroll inertia, and edge rebound animations.
    /// Returns `(still_animating, exit_finished)`.
    pub fn tick(&mut self, now: Duration, animations_enabled: bool) -> (bool, bool) {
        let dt = self
            .last_frame_time
            .map(|prev| now.saturating_sub(prev).as_secs_f32().clamp(0.001, 0.05))
            .unwrap_or(1.0 / 60.0);
        self.last_frame_time = Some(now);

        let mut exit_finished = false;
        let mut slide_active = false;
        if let Some(mut slide) = self.slide_motion {
            let (_, moving) = slide.step(dt);
            if moving {
                self.slide_motion = Some(slide);
                slide_active = true;
            } else {
                self.slide_motion = None;
                if self.closing {
                    exit_finished = true;
                }
            }
        } else if self.closing {
            exit_finished = true;
        }

        let mut resize_active = false;
        if let Some(mut resize) = self.resize_motion {
            let (_, moving) = resize.step(dt);
            if moving {
                self.resize_motion = Some(resize);
                resize_active = true;
            } else {
                self.resize_motion = None;
            }
        }

        let mut overpull_active = false;
        if let Some(mut overpull) = self.overpull_motion {
            let (_, moving) = overpull.step(dt);
            if moving {
                self.overpull_motion = Some(overpull);
                overpull_active = true;
            } else {
                self.overpull_motion = None;
            }
        }

        if !resize_active
            && !self.closing
            && let Some(mut motion) = self.scroll_motion.take()
        {
            let decay = (-SCROLL_INERTIA_DECAY * dt).exp();
            let delta = motion.velocity * (1.0 - decay) / SCROLL_INERTIA_DECAY;
            let remaining = self.scroll_body_by_finger(delta, None);
            motion.velocity *= decay;
            if remaining.abs() > 0.1 {
                if self.body_is_scrollable() {
                    self.edge_pull = remaining + motion.velocity * 0.025;
                    self.release_edge(animations_enabled);
                }
            } else if motion.velocity.abs() > SCROLL_INERTIA_STOP_VELOCITY {
                self.scroll_motion = Some(motion);
            }
        }

        let mut edge_active = false;
        if let Some(mut edge) = self.edge_motion {
            let (_, moving) = edge.step(dt);
            if moving {
                self.edge_motion = Some(edge);
                edge_active = true;
            } else {
                self.edge_motion = None;
            }
        }

        let still_animating = slide_active
            || resize_active
            || overpull_active
            || edge_active
            || self.scroll_motion.is_some();
        if !still_animating {
            self.last_frame_time = None;
        }
        (still_animating, exit_finished)
    }
}
