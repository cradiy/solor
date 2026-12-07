//! Retained drag state, variable-height midpoint reordering, edge autoscroll, and motion timing
//! for [`super::ReorderableList`] and [`super::ReorderHandle`].
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use anyhow::Result;
use solor::{
    Context, Instant, Pixels, ScrollHandle, SharedString, Signal,
    platform::SurfaceRect,
    pointer::{PointerId, ScrollDelta},
    px,
};

const SETTLE_DURATION: Duration = Duration::from_millis(180);
const ROW_DRAG_THRESHOLD_PX: f32 = 4.0;
const EDGE_ZONE_MAX_PX: f32 = 56.0;
const MAX_AUTOSCROLL_PX_PER_SEC: f32 = 600.0;

/// Proposed item move in a [`super::ReorderableList`].
///
/// Apply by removing `from` and inserting at `to` (for example with [`apply_reorder`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderEvent {
    /// Stable identifier of the moved row.
    pub id: SharedString,
    /// Original index before the move.
    pub from: usize,
    /// Proposed destination index after removing `from`.
    pub to: usize,
}

/// Applies a validated [`ReorderEvent`] move (`remove(from)` then `insert(to)`).
///
/// Returns `true` if `items` was modified, or `false` if `from == to` or an index is out of range.
pub fn apply_reorder<T>(items: &mut Vec<T>, from: usize, to: usize) -> bool {
    let len = items.len();
    if from >= len || to >= len || from == to {
        return false;
    }
    let item = items.remove(from);
    items.insert(to, item);
    true
}

pub(crate) type ReorderCallback = Rc<dyn Fn(ReorderEvent, &mut Context<'_>) -> Result<()>>;

/// Computes destination index by comparing the dragged row's midpoint against sibling centers.
pub(crate) fn compute_destination_index(
    from: usize,
    dragged_center_y: f32,
    rects: &[(f32, f32)],
) -> usize {
    if from >= rects.len() {
        return from;
    }
    let mut to = from;
    while to + 1 < rects.len() {
        let (top, h) = rects[to + 1];
        if dragged_center_y > top + h * 0.5 {
            to += 1;
        } else {
            break;
        }
    }
    while to > 0 {
        let (top, h) = rects[to - 1];
        if dragged_center_y < top + h * 0.5 {
            to -= 1;
        } else {
            break;
        }
    }
    to
}

/// Computes target content-space top Y coordinates for all rows under candidate order `from -> to`.
pub(crate) fn compute_target_tops(
    from: usize,
    to: usize,
    dragged_top_y: f32,
    rects: &[(f32, f32)],
    gap: f32,
) -> Vec<f32> {
    let len = rects.len();
    let mut targets: Vec<f32> = rects.iter().map(|&(top, _)| top).collect();
    if len == 0 || from >= len || to >= len {
        return targets;
    }
    let mut order: Vec<usize> = (0..len).collect();
    order.remove(from);
    order.insert(to, from);
    let mut cursor_y = rects[0].0;
    for i in order {
        targets[i] = cursor_y;
        cursor_y += rects[i].1 + gap;
    }
    targets[from] = dragged_top_y;
    targets
}

/// Computes normalized vertical autoscroll speed (`-600..=600 px/s`) near viewport edges.
pub(crate) fn edge_autoscroll_velocity(
    pointer_y: f32,
    viewport_top: f32,
    viewport_height: f32,
) -> f32 {
    if viewport_height <= 0.0 || !pointer_y.is_finite() {
        return 0.0;
    }
    let edge = (viewport_height * 0.25).min(EDGE_ZONE_MAX_PX);
    if edge <= 0.0 {
        return 0.0;
    }
    let viewport_bottom = viewport_top + viewport_height;
    let factor = if pointer_y < viewport_top + edge {
        -((viewport_top + edge - pointer_y) / edge).clamp(0.0, 1.0)
    } else if pointer_y > viewport_bottom - edge {
        ((pointer_y - (viewport_bottom - edge)) / edge).clamp(0.0, 1.0)
    } else {
        0.0
    };
    factor * MAX_AUTOSCROLL_PX_PER_SEC
}

#[derive(Clone, Copy, Debug)]
struct RowMotion {
    from_y: f32,
    target_y: f32,
    started: Instant,
}

impl RowMotion {
    fn sample(&self, now: Instant, duration: Duration) -> (f32, bool) {
        if self.from_y == self.target_y || duration.is_zero() {
            return (self.target_y, false);
        }
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let total = duration.as_secs_f32().max(1e-4);
        let t = (elapsed / total).clamp(0.0, 1.0);
        let inv = 1.0 - t;
        let eased = 1.0 - inv * inv * inv;
        let y = self.from_y + (self.target_y - self.from_y) * eased;
        (y, t < 1.0)
    }
}

#[derive(Clone, Debug)]
struct ActiveDrag {
    id: SharedString,
    pointer_id: PointerId,
    start_pointer_y: f32,
    pointer_y: f32,
    grab_offset_y: f32,
    from: usize,
    to: usize,
    claimed: bool,
    last_frame: Option<Instant>,
}

struct ReorderInner {
    items_signal: Option<Signal<Vec<SharedString>>>,
    keys: Vec<SharedString>,
    gap: f32,
    enabled: bool,
    handle_only: bool,
    transition_duration: Duration,
    viewport: Option<SurfaceRect>,
    row_rects: HashMap<SharedString, (f32, f32)>,
    offset_signals: HashMap<SharedString, Signal<f32>>,
    motions: HashMap<SharedString, RowMotion>,
    active_drag: Option<ActiveDrag>,
    on_reorder: Option<ReorderCallback>,
}

impl Default for ReorderInner {
    fn default() -> Self {
        Self {
            items_signal: None,
            keys: Vec::new(),
            gap: 8.0,
            enabled: true,
            handle_only: false,
            transition_duration: SETTLE_DURATION,
            viewport: None,
            row_rects: HashMap::new(),
            offset_signals: HashMap::new(),
            motions: HashMap::new(),
            active_drag: None,
            on_reorder: None,
        }
    }
}

impl ReorderInner {
    fn current_scroll_y(&self, scroll: &ScrollHandle) -> f32 {
        scroll.metrics().map_or(0.0, |m| m.offset.y.get())
    }

    /// Maps a viewport-space pointer Y coordinate into content space (`surface_y + scroll_y`),
    /// matching the coordinate frame recorded by `ReorderState::record_row`.
    fn content_y(&self, pointer_y: f32, scroll: &ScrollHandle) -> f32 {
        pointer_y + self.current_scroll_y(scroll)
    }

    fn ordered_rects(&self) -> Option<Vec<(f32, f32)>> {
        let mut rects = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            rects.push(*self.row_rects.get(key)?);
        }
        Some(rects)
    }

    fn update_destination(&mut self, scroll: &ScrollHandle) {
        let Some(rects) = self.ordered_rects() else {
            return;
        };
        let content_y = self
            .active_drag
            .as_ref()
            .map(|d| self.content_y(d.pointer_y, scroll));
        if let (Some(drag), Some(cy)) = (self.active_drag.as_mut(), content_y) {
            let Some(from) = self.keys.iter().position(|k| *k == drag.id) else {
                return;
            };
            drag.from = from;
            let dragged_top = cy - drag.grab_offset_y;
            let dragged_center = dragged_top + rects[from].1 * 0.5;
            drag.to = compute_destination_index(from, dragged_center, &rects);
        }
    }
}

pub(crate) struct ReorderSetup {
    pub(crate) items_signal: Signal<Vec<SharedString>>,
    pub(crate) keys: Vec<SharedString>,
    pub(crate) gap: Pixels,
    pub(crate) enabled: bool,
    pub(crate) handle_only: bool,
    pub(crate) transition_duration: Duration,
    pub(crate) on_reorder: Option<ReorderCallback>,
}

/// Retained interaction, animation, and scroll state shared across [`super::ReorderableList`]
/// and [`super::ReorderHandle`].
#[derive(Clone)]
pub struct ReorderState {
    scroll: ScrollHandle,
    dragged_item: Signal<Option<SharedString>>,
    elevated_item: Signal<Option<SharedString>>,
    animating: Signal<bool>,
    inner: Rc<RefCell<ReorderInner>>,
}

impl ReorderState {
    /// Creates a new retained [`ReorderState`].
    pub fn new(cx: &mut Context<'_>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            dragged_item: cx.signal(None),
            elevated_item: cx.signal(None),
            animating: cx.signal(false),
            inner: Rc::new(RefCell::new(ReorderInner::default())),
        }
    }

    /// Returns the internal vertical [`ScrollHandle`] driving list scrolling and autoscroll.
    pub fn scroll_handle(&self) -> ScrollHandle {
        self.scroll.clone()
    }

    /// Returns a signal carrying the identifier of the row currently being dragged, if any.
    pub fn dragged_item_signal(&self) -> Signal<Option<SharedString>> {
        self.dragged_item
    }

    /// Reads the identifier of the currently dragged row, if any.
    pub fn dragged_item(&self, cx: &Context<'_>) -> Result<Option<SharedString>> {
        Ok(cx.read(self.dragged_item)?.clone())
    }

    /// Cancels an active drag without emitting `on_reorder`, letting rows return smoothly to place.
    pub fn cancel(&self, cx: &mut Context<'_>) -> Result<()> {
        let cancelled = {
            let mut inner = self.inner.borrow_mut();
            inner.active_drag.take().is_some()
        };
        if cancelled {
            cx.set(self.dragged_item, None)?;
            self.reconcile(Instant::now(), cx)?;
        }
        Ok(())
    }

    pub(crate) fn animating_signal(&self) -> Signal<bool> {
        self.animating
    }

    pub(crate) fn elevated_item_signal(&self) -> Signal<Option<SharedString>> {
        self.elevated_item
    }

    pub(crate) fn sync_derived(
        &self,
        keys: Vec<SharedString>,
        gap: Pixels,
        enabled: bool,
        handle_only: bool,
        transition_duration: Duration,
        on_reorder: Option<ReorderCallback>,
    ) {
        let mut inner = self.inner.borrow_mut();
        inner.gap = gap.get().max(0.0);
        inner.enabled = enabled;
        inner.handle_only = handle_only;
        inner.transition_duration = transition_duration;
        inner.on_reorder = on_reorder;
        if inner.keys != keys {
            let live: HashSet<SharedString> = keys.iter().cloned().collect();
            inner.row_rects.retain(|k, _| live.contains(k));
            inner.motions.retain(|k, _| live.contains(k));
            inner.keys = keys;
        }
    }

    pub(crate) fn configure(&self, setup: ReorderSetup, cx: &mut Context<'_>) -> Result<()> {
        let mut changed_keys = false;
        let now = Instant::now();
        {
            let mut inner = self.inner.borrow_mut();
            inner.items_signal = Some(setup.items_signal);
            inner.gap = setup.gap.get().max(0.0);
            inner.enabled = setup.enabled;
            inner.handle_only = setup.handle_only;
            inner.transition_duration = setup.transition_duration;
            inner.on_reorder = setup.on_reorder;

            if inner.keys != setup.keys {
                changed_keys = true;
                let live: HashSet<SharedString> = setup.keys.iter().cloned().collect();
                inner.row_rects.retain(|k, _| live.contains(k));
                inner.offset_signals.retain(|k, _| live.contains(k));
                inner.motions.retain(|k, _| live.contains(k));
                inner.keys = setup.keys;
            }
        }
        if !setup.enabled {
            self.cancel(cx)?;
        } else if changed_keys {
            self.reconcile(now, cx)?;
        }
        Ok(())
    }

    pub(crate) fn handle_only(&self) -> bool {
        self.inner.borrow().handle_only
    }

    pub(crate) fn row_offset_signal(
        &self,
        key: &SharedString,
        cx: &mut Context<'_>,
    ) -> Signal<f32> {
        let mut inner = self.inner.borrow_mut();
        *inner
            .offset_signals
            .entry(key.clone())
            .or_insert_with(|| cx.signal(0.0))
    }

    pub(crate) fn record_viewport(&self, bounds: SurfaceRect) {
        self.inner.borrow_mut().viewport = Some(bounds);
    }

    pub(crate) fn record_row(&self, key: &SharedString, bounds: SurfaceRect) {
        let mut inner = self.inner.borrow_mut();
        let scroll_y = inner.current_scroll_y(&self.scroll);
        let natural_top = bounds.origin.y.get() + scroll_y;
        let height = bounds.size.height.get();
        inner.row_rects.insert(key.clone(), (natural_top, height));
    }

    pub(crate) fn begin_drag(
        &self,
        key: &SharedString,
        pointer_id: PointerId,
        pointer_y: f32,
        immediate: bool,
        cx: &mut Context<'_>,
    ) -> Result<bool> {
        if !pointer_y.is_finite() {
            return Ok(false);
        }
        let now = Instant::now();
        let started = {
            let mut inner = self.inner.borrow_mut();
            if !inner.enabled || inner.active_drag.is_some() {
                return Ok(false);
            }
            let Some(from) = inner.keys.iter().position(|k| k == key) else {
                return Ok(false);
            };
            let Some(&(natural_top, _)) = inner.row_rects.get(key) else {
                return Ok(false);
            };
            let cur_y = inner
                .motions
                .get(key)
                .map(|m| m.sample(now, inner.transition_duration).0)
                .unwrap_or(natural_top);
            let content_y = inner.content_y(pointer_y, &self.scroll);
            inner.active_drag = Some(ActiveDrag {
                id: key.clone(),
                pointer_id,
                start_pointer_y: pointer_y,
                pointer_y,
                grab_offset_y: content_y - cur_y,
                from,
                to: from,
                claimed: immediate,
                last_frame: Some(now),
            });
            immediate
        };
        if started {
            cx.set(self.dragged_item, Some(key.clone()))?;
            cx.set(self.elevated_item, Some(key.clone()))?;
            self.reconcile(now, cx)?;
        }
        Ok(true)
    }

    pub(crate) fn move_drag(
        &self,
        pointer_id: PointerId,
        pointer_y: f32,
        cx: &mut Context<'_>,
    ) -> Result<bool> {
        if !pointer_y.is_finite() {
            return Ok(false);
        }
        let now = Instant::now();
        let newly_claimed: Option<SharedString>;
        let should_reconcile: bool;
        {
            let mut inner = self.inner.borrow_mut();
            let Some(drag) = inner
                .active_drag
                .as_mut()
                .filter(|d| d.pointer_id == pointer_id)
            else {
                return Ok(false);
            };
            drag.pointer_y = pointer_y;
            if !drag.claimed && (pointer_y - drag.start_pointer_y).abs() <= ROW_DRAG_THRESHOLD_PX {
                return Ok(false);
            }
            newly_claimed = if !drag.claimed {
                drag.claimed = true;
                Some(drag.id.clone())
            } else {
                None
            };
            should_reconcile = true;
        }
        if let Some(id) = newly_claimed {
            cx.set(self.dragged_item, Some(id.clone()))?;
            cx.set(self.elevated_item, Some(id))?;
        }
        if should_reconcile {
            self.reconcile(now, cx)?;
        }
        Ok(true)
    }

    pub(crate) fn end_drag(
        &self,
        pointer_id: PointerId,
        pointer_y: f32,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let now = Instant::now();
        let (proposal, callback) = {
            let mut inner = self.inner.borrow_mut();
            let Some(mut drag) = inner.active_drag.take() else {
                return Ok(());
            };
            if drag.pointer_id != pointer_id {
                inner.active_drag = Some(drag);
                return Ok(());
            }
            if pointer_y.is_finite() {
                drag.pointer_y = pointer_y;
            }
            let was_claimed = drag.claimed;
            inner.active_drag = Some(drag);
            inner.update_destination(&self.scroll);
            let drag = inner.active_drag.take().unwrap();
            let event = if was_claimed && drag.from != drag.to {
                Some(ReorderEvent {
                    id: drag.id,
                    from: drag.from,
                    to: drag.to,
                })
            } else {
                None
            };
            (event, inner.on_reorder.clone())
        };
        cx.set(self.dragged_item, None)?;
        if let (Some(event), Some(cb)) = (proposal, callback) {
            cb(event, cx)?;
            self.sync_post_drop_rects(now, cx)?;
        }
        self.reconcile(now, cx)
    }

    fn sync_post_drop_rects(&self, now: Instant, cx: &Context<'_>) -> Result<()> {
        let items_sig = self.inner.borrow().items_signal;
        let Some(items_sig) = items_sig else {
            return Ok(());
        };
        let new_keys = cx.read(items_sig)?.clone();
        let mut inner = self.inner.borrow_mut();
        if inner.keys == new_keys {
            return Ok(());
        }
        // Snapshot current visual Y positions before keys shift into their post-drop slots.
        let dur = inner.transition_duration;
        for key in &new_keys {
            if let Some(&(old_top, _)) = inner.row_rects.get(key) {
                let visual_y = inner
                    .motions
                    .get(key)
                    .map(|m| m.sample(now, dur).0)
                    .unwrap_or(old_top);
                inner.motions.insert(
                    key.clone(),
                    RowMotion {
                        from_y: visual_y,
                        target_y: visual_y,
                        started: now,
                    },
                );
            }
        }
        // Restack known heights sequentially so natural tops match the upcoming layout immediately.
        let start_top = inner
            .keys
            .first()
            .and_then(|k| inner.row_rects.get(k).map(|r| r.0))
            .unwrap_or(0.0);
        let gap = inner.gap;
        let mut cursor_y = start_top;
        let mut new_rects = HashMap::with_capacity(new_keys.len());
        for key in &new_keys {
            if let Some(&(_, h)) = inner.row_rects.get(key) {
                new_rects.insert(key.clone(), (cursor_y, h));
                cursor_y += h + gap;
            }
        }
        if new_rects.len() == new_keys.len() {
            inner.row_rects = new_rects;
        }
        inner.keys = new_keys;
        Ok(())
    }

    pub(crate) fn cancel_for_pointer(
        &self,
        pointer_id: PointerId,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let matches = self
            .inner
            .borrow()
            .active_drag
            .as_ref()
            .is_some_and(|d| d.pointer_id == pointer_id);
        if matches {
            self.cancel(cx)?;
        }
        Ok(())
    }

    pub(crate) fn move_by_step(
        &self,
        key: &SharedString,
        delta: isize,
        cx: &mut Context<'_>,
    ) -> Result<bool> {
        let (proposal, callback) = {
            let inner = self.inner.borrow();
            if !inner.enabled || inner.active_drag.is_some() {
                return Ok(false);
            }
            let Some(from) = inner.keys.iter().position(|k| k == key) else {
                return Ok(false);
            };
            let target = (from as isize + delta)
                .clamp(0, inner.keys.len().saturating_sub(1) as isize)
                as usize;
            if target == from {
                return Ok(false);
            }
            (
                ReorderEvent {
                    id: key.clone(),
                    from,
                    to: target,
                },
                inner.on_reorder.clone(),
            )
        };
        if let Some(cb) = callback {
            cb(proposal, cx)?;
            self.sync_post_drop_rects(Instant::now(), cx)?;
            self.reconcile(Instant::now(), cx)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn tick(&self, _frame_elapsed: Duration, cx: &mut Context<'_>) -> Result<()> {
        let now = Instant::now();
        let autoscroll_dy = {
            let mut inner = self.inner.borrow_mut();
            let vp = inner.viewport;
            let metrics = self.scroll.metrics();
            let Some(drag) = inner.active_drag.as_mut().filter(|d| d.claimed) else {
                drop(inner);
                return self.reconcile(now, cx);
            };
            let dt = drag
                .last_frame
                .map(|prev| now.saturating_duration_since(prev).as_secs_f32().min(0.05))
                .unwrap_or(0.0);
            drag.last_frame = Some(now);
            match (vp, metrics) {
                (Some(vp), Some(m)) if m.max_offset.height.get() > 0.0 => {
                    let v = edge_autoscroll_velocity(
                        drag.pointer_y,
                        vp.origin.y.get(),
                        vp.size.height.get(),
                    );
                    if v != 0.0 && dt > 0.0 {
                        Some(v * dt)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        if let Some(dy) = autoscroll_dy {
            let _ = self.scroll.scroll_by(ScrollDelta {
                x: px(0.0),
                y: px(dy),
            });
        }
        self.reconcile(now, cx)
    }

    fn reconcile(&self, now: Instant, cx: &mut Context<'_>) -> Result<()> {
        let mut updates: Vec<(Signal<f32>, f32)> = Vec::new();
        let mut moving = false;
        let current_elevated = cx.read(self.elevated_item)?.clone();
        let mut keep_elevated = false;

        {
            let mut inner = self.inner.borrow_mut();
            inner.update_destination(&self.scroll);
            let Some(rects) = inner.ordered_rects() else {
                drop(inner);
                cx.set(self.animating, false)?;
                if current_elevated.is_some() {
                    cx.set(self.elevated_item, None)?;
                }
                return Ok(());
            };
            let drag_content_top = inner.active_drag.as_ref().filter(|d| d.claimed).map(|d| {
                let cy = inner.content_y(d.pointer_y, &self.scroll);
                (d.from, d.to, cy - d.grab_offset_y, d.id.clone())
            });
            let targets = match &drag_content_top {
                Some((from, to, dragged_top, _)) => {
                    compute_target_tops(*from, *to, *dragged_top, &rects, inner.gap)
                }
                None => rects.iter().map(|&(top, _)| top).collect(),
            };

            if let (Some(vp), Some(m), Some(drag)) = (
                inner.viewport,
                self.scroll.metrics(),
                inner.active_drag.as_ref().filter(|d| d.claimed),
            ) {
                let speed = edge_autoscroll_velocity(
                    drag.pointer_y,
                    vp.origin.y.get(),
                    vp.size.height.get(),
                );
                let off_y = m.offset.y.get();
                let max_y = m.max_offset.height.get();
                if (speed < 0.0 && off_y > 0.0) || (speed > 0.0 && off_y < max_y) {
                    moving = true;
                }
            }

            let dur = inner.transition_duration;
            let keys = inner.keys.clone();
            for (idx, target) in targets.into_iter().enumerate() {
                let key = &keys[idx];
                let natural_top = rects[idx].0;
                let is_dragged = drag_content_top
                    .as_ref()
                    .is_some_and(|(_, _, _, id)| id == key);
                let direct = is_dragged || dur.is_zero();

                let motion = inner.motions.entry(key.clone()).or_insert(RowMotion {
                    from_y: target,
                    target_y: target,
                    started: now,
                });
                if direct {
                    motion.from_y = target;
                    motion.target_y = target;
                } else if (motion.target_y - target).abs() > 0.01 {
                    let cur_y = motion.sample(now, dur).0;
                    motion.from_y = cur_y;
                    motion.target_y = target;
                    motion.started = now;
                }
                let (visual_y, active) = motion.sample(now, dur);
                moving |= active;
                if is_dragged || (active && current_elevated.as_ref() == Some(key)) {
                    keep_elevated = true;
                }
                if let Some(&sig) = inner.offset_signals.get(key) {
                    updates.push((sig, visual_y - natural_top));
                }
            }
        }

        for (sig, offset) in updates {
            cx.set(sig, offset)?;
        }
        cx.set(self.animating, moving)?;
        if !keep_elevated && current_elevated.is_some() {
            cx.set(self.elevated_item, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_height_midpoint_and_target_tops_preserve_gaps() {
        // 3 rows of heights [40, 80, 50] with 8px gap:
        // natural tops = [0, 48, 136], centers = [20, 88, 161].
        let rects = [(0.0, 40.0), (48.0, 80.0), (136.0, 50.0)];

        // Dragging row 0 downward past row 1 center (88) lands at index 1.
        assert_eq!(compute_destination_index(0, 95.0, &rects), 1);
        // Dragging row 0 past row 2 center (161) lands at index 2.
        assert_eq!(compute_destination_index(0, 170.0, &rects), 2);
        // Dragging row 2 upward above row 1 center (88) lands at index 1; above row 0 center (20) -> 0.
        assert_eq!(compute_destination_index(2, 80.0, &rects), 1);
        assert_eq!(compute_destination_index(2, 15.0, &rects), 0);

        // Moving row 0 -> 1: row 1 moves up to y=0, row 2 stays at y=136, row 0 sits at dragged_top=60.
        let targets = compute_target_tops(0, 1, 60.0, &rects, 8.0);
        assert_eq!(targets, vec![60.0, 0.0, 136.0]);

        // Moving row 0 -> 2: row 1 at y=0, row 2 at 80+8=88, row 0 at dragged_top=150.
        let targets2 = compute_target_tops(0, 2, 150.0, &rects, 8.0);
        assert_eq!(targets2, vec![150.0, 0.0, 88.0]);
    }

    #[test]
    fn edge_autoscroll_velocity_scales_within_top_and_bottom_zones() {
        assert_eq!(edge_autoscroll_velocity(150.0, 0.0, 300.0), 0.0);
        assert!(edge_autoscroll_velocity(0.0, 0.0, 300.0) == -600.0);
        assert!(edge_autoscroll_velocity(300.0, 0.0, 300.0) == 600.0);
        let mid_top = edge_autoscroll_velocity(28.0, 0.0, 300.0);
        assert!((mid_top + 300.0).abs() < 1e-3, "got {mid_top}");
    }

    #[test]
    fn apply_reorder_validates_bounds_and_moves_item() {
        let mut items = vec!["a", "b", "c"];
        assert!(!apply_reorder(&mut items, 1, 1));
        assert!(!apply_reorder(&mut items, 0, 5));
        assert!(apply_reorder(&mut items, 0, 2));
        assert_eq!(items, vec!["b", "c", "a"]);
        assert!(apply_reorder(&mut items, 2, 1));
        assert_eq!(items, vec!["b", "a", "c"]);
    }
}
