//! Synchronous direct delivery to live nodes from accepted hit geometry.
mod swipe;

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    time::Duration,
};

use crate::state::Runtime;
use anyhow::{Context as _, ensure};

use super::{
    Handlers, PinchContext, PinchEvent, PinchPhase, PointerButton, PointerDownContext,
    PointerEvent, PointerFrame, PointerId, PointerInput, PointerSample, ScrollContext, ScrollDelta,
    ScrollEvent, ScrollPhase, TouchPanEvent, TouchPanPhase, TouchPanResponse,
    frame::{CachedGeometry, Recipients},
    hover::HoverChange,
    velocity::MotionSamples,
};
use crate::{
    Context, Instance, Instant, NodeId, Result, ScrollAxis, Ui, ViewId, WindowControl,
    platform::{SurfaceRect, TextInputScrollBounds},
    text::{TextInputAction, TextInputState, TextSystem},
};

struct Press {
    owner: NodeId,
    button: PointerButton,
    captured: bool,
    eligible: bool,
}

const MULTI_CLICK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(450);
const MULTI_CLICK_SLOP_PX: f32 = 4.0;
const TOUCH_SCROLL_SLOP_PX: f32 = 8.0;

#[derive(Clone, Copy)]
struct TouchScroll {
    target: NodeId,
    axis: Option<ScrollAxis>,
    id: PointerId,
    start: crate::layout::Origin,
    last: crate::layout::Origin,
    motion: MotionSamples,
    drag_frame: Option<Duration>,
    start_time: Instant,
    active: bool,
    last_consumer: Option<NodeId>,
}

impl TouchScroll {
    fn new(
        target: NodeId,
        id: PointerId,
        start: crate::layout::Origin,
        time: Option<Duration>,
    ) -> Self {
        Self {
            target,
            axis: None,
            id,
            start,
            last: start,
            drag_frame: None,
            motion: MotionSamples::new(start, time.unwrap_or_default()),
            start_time: Instant::now(),
            active: false,
            last_consumer: None,
        }
    }

    fn activate(&mut self, position: crate::layout::Origin, instance: &Instance) -> bool {
        if self.active {
            return false;
        }
        let x = (position.x - self.start.x).get().abs();
        let y = (position.y - self.start.y).get().abs();
        if x.hypot(y) < TOUCH_SCROLL_SLOP_PX {
            return false;
        }
        self.active = true;
        if instance.list_handles.contains_key(&self.target)
            || instance.bodies.get(&self.target).is_some_and(|body| {
                let axes = body.scroll_axes;
                axes.x != axes.y || axes.wheel == super::scroll::WheelPolicy::DominantAxis
            })
        {
            self.axis = Some(if x > y {
                ScrollAxis::Horizontal
            } else {
                ScrollAxis::Vertical
            });
        }
        true
    }

    fn project(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        match self.axis {
            Some(ScrollAxis::Horizontal) => [x, 0.],
            Some(ScrollAxis::Vertical) => [0., y],
            None => [x, y],
        }
    }

    // Resampled moves can trail the display clock. The final contact already
    // scrolls by delta, so only integrate the rest of the first frame.
    fn aligned_release(&self, now: Duration, delta: ScrollDelta) -> Option<Duration> {
        let frame = self.drag_frame?;
        let (end, interval) = self.motion.last_interval()?;
        let lag = frame.checked_sub(end)?;
        if lag.is_zero() || lag > interval || now.checked_sub(end)? > interval + lag {
            return None;
        }

        let [vx, vy] = self.motion.velocity(now);
        let dx = -delta.x.get();
        let dy = -delta.y.get();
        let speed_squared = vx * vx + vy * vy;
        if speed_squared == 0. || !speed_squared.is_finite() {
            return None;
        }
        let seconds = ((dx * vx + dy * vy) / speed_squared).max(0.);
        if seconds > interval.as_secs_f32()
            || (dx - vx * seconds).hypot(dy - vy * seconds) > TOUCH_SCROLL_SLOP_PX
        {
            return None;
        }
        Some(
            frame
                .checked_add(Duration::from_secs_f32(seconds))?
                .max(now),
        )
    }

    fn release_velocity(
        &self,
        now: Duration,
        config: super::TouchFlingConfig,
    ) -> Option<(f32, f32)> {
        if !config.enabled {
            return None;
        }
        let [dx, dy] = self.project(self.motion.velocity(now));
        let vx = (-dx).clamp(-config.max_velocity, config.max_velocity);
        let vy = (-dy).clamp(-config.max_velocity, config.max_velocity);
        let speed = vx.hypot(vy);
        (speed > 0. && speed >= config.min_velocity).then_some((vx, vy))
    }
}

#[derive(Clone, Copy)]
struct ActiveTouchFling {
    target: NodeId,
    sample: PointerSample,
    vx: f32,
    vy: f32,
    last_frame: Option<std::time::Duration>,
    config: super::TouchFlingConfig,
}

#[derive(Clone, Copy)]
enum TextDragKind {
    Input,
    ReadOnlyLabel,
    SelectionScope { anchor_label: NodeId },
}

#[derive(Clone, Copy)]
struct TextSelectionDrag {
    owner: NodeId,
    anchor_start: usize,
    anchor_end: usize,
    granularity: super::frame::SelectionGranularity,
    kind: TextDragKind,
}

#[derive(Clone, Copy)]
struct RangeClickPress {
    owner: NodeId,
    down_byte: usize,
    dragged: bool,
}

#[derive(Clone, Copy)]
struct TextClickStreak {
    owner: NodeId,
    position: crate::layout::Origin,
    at: Instant,
    count: u8,
}

#[derive(Clone, Copy)]
struct ActiveTouchPan {
    id: PointerId,
    owner: NodeId,
    start: crate::layout::Origin,
    last: crate::layout::Origin,
    claimed: bool,
}

#[derive(Clone, Copy)]
struct ActivePinch {
    owner: NodeId,
    last: PointerSample,
}

#[derive(Default)]
struct TouchPinch {
    contacts: smallvec::SmallVec<[(PointerId, PointerSample); 4]>,
    pair: Option<([PointerId; 2], f32)>,
}

impl TouchPinch {
    fn upsert(&mut self, sample: PointerSample) {
        if let Some((_, existing)) = self.contacts.iter_mut().find(|(id, _)| *id == sample.id) {
            *existing = sample;
        } else {
            self.contacts.push((sample.id, sample));
        }
    }

    fn remove(&mut self, id: PointerId) {
        self.contacts.retain(|(cid, _)| *cid != id);
    }

    fn pair_midpoint_and_distance(&self, ids: [PointerId; 2]) -> Option<(PointerSample, f32)> {
        let first = self
            .contacts
            .iter()
            .find_map(|(id, sample)| (*id == ids[0]).then_some(*sample))?;
        let second = self
            .contacts
            .iter()
            .find_map(|(id, sample)| (*id == ids[1]).then_some(*sample))?;
        let dx = second.position.x.get() - first.position.x.get();
        let dy = second.position.y.get() - first.position.y.get();
        let mid = PointerSample {
            id: first.id,
            kind: super::PointerKind::Touch,
            position: crate::layout::Origin {
                x: crate::px((first.position.x.get() + second.position.x.get()) * 0.5),
                y: crate::px((first.position.y.get() + second.position.y.get()) * 0.5),
            },
            modifiers: first.modifiers,
        };
        Some((mid, dx.hypot(dy)))
    }
}

#[derive(Default)]
pub(crate) struct PointerRouter {
    fixed_size: bool,
    pub(crate) frame: Option<PointerFrame>,
    pub(crate) scroll_offsets: HashMap<NodeId, crate::layout::Origin>,
    pub(super) scroll_pending: bool,
    pub(super) scroll_rows: RefCell<super::scroll_rows::ScrollRows>,
    pub(super) geometry: OnceCell<CachedGeometry>,
    presses: HashMap<PointerId, Vec<Press>>,
    text_drags: HashMap<PointerId, TextSelectionDrag>,
    range_clicks: HashMap<PointerId, RangeClickPress>,
    last_text_click: Option<TextClickStreak>,
    pub(crate) scope_anchor: Option<(NodeId, NodeId, usize)>,
    touch_pan: Option<ActiveTouchPan>,
    back_swipe: Option<swipe::Swipe>,
    touch_scroll: Option<TouchScroll>,
    touch_fling: Option<ActiveTouchFling>,
    active_pinch: Option<ActivePinch>,
    touch_pinch: TouchPinch,
    pub(super) hover: super::hover::Hover,
}

impl PointerRouter {
    pub(crate) fn mark_drag_frame(&mut self, time: Duration) {
        if let Some(scroll) = &mut self.touch_scroll
            && scroll.active
        {
            scroll.drag_frame.get_or_insert(time);
        }
    }

    pub(crate) fn has_active_fling(&self) -> bool {
        self.touch_fling.is_some()
    }
    pub(crate) fn callback_focus<'a>(
        &'a self,
        focused: Option<NodeId>,
        request: &'a mut Option<crate::FocusHandle>,
    ) -> crate::keyboard::CallbackFocus<'a> {
        crate::keyboard::CallbackFocus {
            request,
            target: focused.zip(self.frame.as_ref()),
        }
    }

    pub(crate) fn frame_listeners(&self) -> &[NodeId] {
        self.frame
            .as_ref()
            .map_or(&[], PointerFrame::frame_listeners)
    }
    pub(crate) fn invalidate_geometry(&mut self) {
        self.geometry.take();
        *self.scroll_rows.get_mut() = Default::default();
    }

    pub(crate) fn retire(&mut self, node: NodeId) {
        self.scroll_offsets.remove(&node);
        self.hover.retire(node);
        self.presses.retain(|_, presses| {
            presses.retain(|press| press.owner != node);
            !presses.is_empty()
        });
        self.text_drags.retain(|_, drag| {
            drag.owner != node
                && !matches!(
                    drag.kind,
                    TextDragKind::SelectionScope { anchor_label } if anchor_label == node
                )
        });
        self.range_clicks.retain(|_, click| click.owner != node);
        if self
            .last_text_click
            .is_some_and(|click| click.owner == node)
        {
            self.last_text_click = None;
        }
        if self
            .scope_anchor
            .is_some_and(|(scope, label, _)| scope == node || label == node)
        {
            self.scope_anchor = None;
        }
        if let Some(ts) = &mut self.touch_scroll
            && ts.last_consumer == Some(node)
        {
            ts.last_consumer = None;
        }
        if self.active_pinch.is_some_and(|pinch| pinch.owner == node) {
            self.active_pinch = None;
            self.touch_pinch.pair = None;
        }
    }

    fn has_text_drag(&self, id: PointerId) -> bool {
        self.text_drags.contains_key(&id)
    }

    fn capture(&self, id: PointerId) -> Option<NodeId> {
        self.presses
            .get(&id)?
            .iter()
            .find(|p| p.captured)
            .map(|p| p.owner)
    }

    fn release(&mut self, id: PointerId, button: PointerButton) -> Option<Press> {
        let presses = self.presses.get_mut(&id)?;
        let index = presses.iter().position(|p| p.button == button)?;
        let press = presses.swap_remove(index);
        if presses.is_empty() {
            self.presses.remove(&id);
        }
        Some(press)
    }
}

// The callback can change signals, but structural reconciliation occurs only at flush.
struct Delivery<'a> {
    sample_time: Option<Duration>,
    back_events: [Option<crate::BackEvent>; 2],
    back_drag: Option<crate::back::BackDrag>,
    consumed: bool,
    focus_request: Option<crate::FocusHandle>,
    touch_fling: super::TouchFlingConfig,
    tasks: &'a crate::Tasks,
    instance: &'a mut Instance,
    state: &'a mut Runtime<()>,
    engine: &'a TextSystem,
}

impl Instance {
    fn is_pointer_active(&self, id: NodeId) -> bool {
        self.bodies
            .get(&id)
            .is_some_and(|b| !b.disabled && !b.inert)
    }

    fn hit_scroll(&self, position: crate::layout::Origin) -> Option<NodeId> {
        let frame = self.pointer.frame.as_ref()?;
        self.hit_recipient(position, |r| frame.scroll_target(r.scroll?))
    }

    fn hit_pinch(
        &self,
        position: crate::layout::Origin,
        kind: super::PointerKind,
    ) -> Option<NodeId> {
        self.hit_recipient_for_kind(position, kind, |r| r.pinch)
    }

    fn hit_recipient(
        &self,
        position: crate::layout::Origin,
        select: impl FnOnce(Recipients) -> Option<NodeId>,
    ) -> Option<NodeId> {
        self.hit_recipient_for_kind(position, super::PointerKind::Mouse, select)
    }

    fn hit_recipient_for_kind(
        &self,
        position: crate::layout::Origin,
        kind: super::PointerKind,
        select: impl FnOnce(Recipients) -> Option<NodeId>,
    ) -> Option<NodeId> {
        let (leaf, recipients) = self.pointer.frame.as_ref()?.hit_for_kind(position, kind)?;
        let recipient = select(recipients)?;
        // A retired or inert frontmost hit blocks everything underneath, even if its ancestor survives.
        (self.bodies.get(&leaf).is_some_and(|b| !b.inert) && self.bodies.contains_key(&recipient))
            .then_some(recipient)
    }
}

impl Delivery<'_> {
    fn handlers(&mut self, target: NodeId) -> Option<(&Handlers, Context<'_>)> {
        let node = self.instance.bodies.get_mut(&target)?;
        Some((
            node.handlers.as_deref()?,
            Context {
                focus: Some(
                    self.instance
                        .pointer
                        .callback_focus(self.instance.focused, &mut self.focus_request),
                ),
                tasks: self.tasks,
                state: self.state,
                engine: self.engine,
                owned: Some(&mut node.owned),
            },
        ))
    }

    fn sync_mouse_position(&mut self) -> Result<()> {
        let next = self.instance.pointer.hover.active_mouse_position();
        self.state.set(self.instance.mouse_position, next)?;
        Ok(())
    }

    fn hover_changed(&mut self) -> Result<()> {
        let mut hover = std::mem::take(&mut self.instance.pointer.hover);
        let changes = hover.reconcile(
            self.instance.pointer.frame.as_ref(),
            &self.instance.bodies,
            self.instance.pointer.fixed_size,
            |id| !self.instance.blocked_by_modal(id),
        );
        self.instance.pointer.hover = hover;
        let mut result = Ok(());
        for (id, change) in changes {
            let (handlers, mut cx) = self.handlers(id).expect("live hover listener");
            match change {
                HoverChange::Presence(entered) => {
                    if let Some(handler) = &handlers.hover {
                        result = result.and(handler(entered, &mut cx));
                    }
                }
                HoverChange::Position(position) => {
                    if let Some(handler) = &handlers.hover_position {
                        result = result.and(handler(position, &mut cx));
                    }
                }
            }
        }
        result
    }

    fn event(
        &self,
        node: NodeId,
        sample: PointerSample,
        button: Option<PointerButton>,
    ) -> Result<PointerEvent> {
        let event = self
            .instance
            .pointer
            .frame
            .as_ref()
            .and_then(|frame| frame.event(node, sample, button))
            .context("recipient missing from accepted pointer frame")?;
        let content = event.content_position();
        ensure!(
            content.x.get().is_finite() && content.y.get().is_finite(),
            "invalid local pointer position"
        );
        Ok(event)
    }

    fn next_text_click_count(
        &mut self,
        owner: NodeId,
        sample: PointerSample,
        allow_drag: bool,
    ) -> u8 {
        if sample.modifiers.shift || !allow_drag {
            self.instance.pointer.last_text_click = None;
            return 1;
        }
        let now = Instant::now();
        let next = match self.instance.pointer.last_text_click {
            Some(prev)
                if prev.owner == owner
                    && now.saturating_duration_since(prev.at) <= MULTI_CLICK_INTERVAL
                    && (sample.position.x - prev.position.x).get().abs() <= MULTI_CLICK_SLOP_PX
                    && (sample.position.y - prev.position.y).get().abs() <= MULTI_CLICK_SLOP_PX =>
            {
                match prev.count {
                    1 => 2,
                    2 => 3,
                    _ => 1,
                }
            }
            _ => 1,
        };
        self.instance.pointer.last_text_click = Some(TextClickStreak {
            owner,
            position: sample.position,
            at: now,
            count: next,
        });
        next
    }

    fn apply_scope_selection(
        &mut self,
        scope: NodeId,
        anchor_label: NodeId,
        anchor_range: std::ops::Range<usize>,
        head_label: NodeId,
        head_range: std::ops::Range<usize>,
    ) -> bool {
        let labels: Vec<NodeId> = self
            .instance
            .pointer
            .frame
            .as_ref()
            .map_or_else(Vec::new, |frame| {
                frame.selection_scope_labels(scope).to_vec()
            });
        let Some(anchor_idx) = labels.iter().position(|&id| id == anchor_label) else {
            return false;
        };
        let Some(head_idx) = labels.iter().position(|&id| id == head_label) else {
            return false;
        };
        let mut any_changed = false;
        for (idx, label_id) in labels.into_iter().enumerate() {
            let Ok(text_body) = self
                .instance
                .scene
                .body::<crate::styled_body::StyledBody<crate::text::Text>>(label_id)
            else {
                continue;
            };
            let Some(sel) = text_body.content.selection.as_ref() else {
                continue;
            };
            let selection = {
                let current = sel.state.borrow();
                let text = current.text.as_str();
                let len = text.len();
                let a_start = text.floor_char_boundary(anchor_range.start.min(len));
                let a_end = text
                    .floor_char_boundary(anchor_range.end.min(len))
                    .max(a_start);
                if anchor_idx == head_idx {
                    if idx != anchor_idx {
                        crate::text::TextSelection::caret(0)
                    } else {
                        super::frame::drag_selection(text, anchor_range.clone(), head_range.clone())
                    }
                } else if head_idx > anchor_idx {
                    if idx < anchor_idx || idx > head_idx {
                        crate::text::TextSelection::caret(0)
                    } else if idx == anchor_idx {
                        crate::text::TextSelection {
                            anchor: a_start,
                            head: len,
                        }
                    } else if idx == head_idx {
                        crate::text::TextSelection {
                            anchor: 0,
                            head: text.floor_char_boundary(head_range.end.min(len)),
                        }
                    } else {
                        crate::text::TextSelection {
                            anchor: 0,
                            head: len,
                        }
                    }
                } else if idx < head_idx || idx > anchor_idx {
                    crate::text::TextSelection::caret(0)
                } else if idx == head_idx {
                    crate::text::TextSelection {
                        anchor: len,
                        head: text.floor_char_boundary(head_range.start.min(len)),
                    }
                } else if idx == anchor_idx {
                    crate::text::TextSelection {
                        anchor: a_end,
                        head: 0,
                    }
                } else {
                    crate::text::TextSelection {
                        anchor: len,
                        head: 0,
                    }
                }
            };
            if sel.set_selection(selection, Some(self.state)) {
                self.instance.repaints.borrow_mut().invalidate(label_id);
                any_changed = true;
            }
        }
        any_changed
    }

    fn press_target(
        &mut self,
        sample: PointerSample,
        button: PointerButton,
    ) -> Result<Option<NodeId>> {
        let Some(frame) = self.instance.pointer.frame.as_ref() else {
            return Ok(None);
        };
        let Some((leaf, recipients)) = frame.hit_for_kind(sample.position, sample.kind) else {
            if button == PointerButton::Primary {
                self.instance.pointer.last_text_click = None;
                self.instance
                    .set_focus(None, false, self.state, self.engine, self.tasks);
            }
            return Ok(None);
        };
        let Some(body) = self.instance.bodies.get(&leaf) else {
            return Ok(None);
        };
        if body.inert {
            return Ok(None);
        }
        if button == PointerButton::Primary && body.visible {
            let focus_target = recipients
                .focus
                .filter(|id| self.instance.bodies.get(id).is_some_and(|b| b.can_focus()));
            let mut next_focus = focus_target;
            let scope_owner = recipients.selection_scope.filter(|&scope| {
                self.instance
                    .bodies
                    .get(&scope)
                    .is_some_and(|b| b.can_focus())
                    && frame.has_selection_scope(scope)
            });
            let hit_selectable_in_scope = scope_owner.is_some() && frame.has_selectable_text(leaf);
            let hit_scope_backdrop = scope_owner.is_some()
                && focus_target == scope_owner
                && recipients.pointer.is_none();

            if let Some(owner) = focus_target.filter(|&owner| frame.has_text_field(owner)) {
                let already_focused = self.instance.focused == Some(owner);
                let allow_drag = sample.kind != super::PointerKind::Touch;
                let click_count = self.next_text_click_count(owner, sample, allow_drag);
                if let Some(frame) = self.instance.pointer.frame.as_ref()
                    && let Some((anchor_range, granularity)) = frame.begin_text_selection(
                        owner,
                        sample.position,
                        sample.modifiers.shift,
                        already_focused,
                        click_count,
                        allow_drag,
                        self.engine.cell_size().is_some(),
                        self.state,
                    )?
                {
                    self.instance.pointer.text_drags.insert(
                        sample.id,
                        TextSelectionDrag {
                            owner,
                            anchor_start: anchor_range.start,
                            anchor_end: anchor_range.end,
                            granularity,
                            kind: TextDragKind::Input,
                        },
                    );
                }
            } else if let Some(scope) =
                scope_owner.filter(|_| hit_selectable_in_scope || hit_scope_backdrop)
            {
                next_focus = Some(scope);
                let already_focused = self.instance.focused == Some(scope);
                let allow_drag = sample.kind != super::PointerKind::Touch;
                if hit_selectable_in_scope {
                    let click_count = self.next_text_click_count(leaf, sample, allow_drag);
                    let (down_byte, closest, has_range_click) = self
                        .instance
                        .pointer
                        .frame
                        .as_ref()
                        .map_or((None, None, false), |frame| {
                            (
                                frame.selectable_character_at(leaf, sample.position),
                                frame.selectable_closest_caret(leaf, sample.position),
                                frame.has_range_click(leaf),
                            )
                        });
                    if has_range_click && let Some(down_byte) = down_byte {
                        self.instance.pointer.range_clicks.insert(
                            sample.id,
                            RangeClickPress {
                                owner: leaf,
                                down_byte,
                                dragged: sample.modifiers.shift || click_count >= 2,
                            },
                        );
                    }
                    if let Some(byte) = closest {
                        if sample.modifiers.shift
                            && already_focused
                            && let Some((prev_scope, prev_label, prev_byte)) =
                                self.instance.pointer.scope_anchor
                            && prev_scope == scope
                        {
                            self.apply_scope_selection(
                                scope,
                                prev_label,
                                prev_byte..prev_byte,
                                leaf,
                                byte..byte,
                            );
                            if allow_drag {
                                self.instance.pointer.text_drags.insert(
                                    sample.id,
                                    TextSelectionDrag {
                                        owner: scope,
                                        anchor_start: prev_byte,
                                        anchor_end: prev_byte,
                                        granularity: super::frame::SelectionGranularity::Character,
                                        kind: TextDragKind::SelectionScope {
                                            anchor_label: prev_label,
                                        },
                                    },
                                );
                            }
                        } else if let Ok(text_body) =
                            self.instance
                                .scene
                                .body::<crate::styled_body::StyledBody<crate::text::Text>>(leaf)
                            && let Some(sel) = text_body.content.selection.as_ref()
                        {
                            let (anchor_range, granularity) = {
                                let current = sel.state.borrow();
                                let text = current.text.as_str();
                                let byte = text.floor_char_boundary(byte.min(text.len()));
                                if click_count == 2 {
                                    (
                                        crate::text::word_range_at(text, byte),
                                        super::frame::SelectionGranularity::Word,
                                    )
                                } else if click_count >= 3 {
                                    (
                                        crate::text::line_range_at(text, byte),
                                        super::frame::SelectionGranularity::Line,
                                    )
                                } else {
                                    (byte..byte, super::frame::SelectionGranularity::Character)
                                }
                            };
                            self.instance.pointer.scope_anchor =
                                Some((scope, leaf, anchor_range.start));
                            self.apply_scope_selection(
                                scope,
                                leaf,
                                anchor_range.clone(),
                                leaf,
                                anchor_range.clone(),
                            );
                            if allow_drag {
                                self.instance.pointer.text_drags.insert(
                                    sample.id,
                                    TextSelectionDrag {
                                        owner: scope,
                                        anchor_start: anchor_range.start,
                                        anchor_end: anchor_range.end,
                                        granularity,
                                        kind: TextDragKind::SelectionScope { anchor_label: leaf },
                                    },
                                );
                            }
                        }
                    }
                } else {
                    self.instance.pointer.last_text_click = None;
                    let nearest = self
                        .instance
                        .pointer
                        .frame
                        .as_ref()
                        .and_then(|frame| frame.scope_position_at(scope, sample.position));
                    if let Some((nearest_label, _, byte)) = nearest {
                        if sample.modifiers.shift
                            && already_focused
                            && let Some((prev_scope, prev_label, prev_byte)) =
                                self.instance.pointer.scope_anchor
                            && prev_scope == scope
                        {
                            self.apply_scope_selection(
                                scope,
                                prev_label,
                                prev_byte..prev_byte,
                                nearest_label,
                                byte..byte,
                            );
                            if allow_drag {
                                self.instance.pointer.text_drags.insert(
                                    sample.id,
                                    TextSelectionDrag {
                                        owner: scope,
                                        anchor_start: prev_byte,
                                        anchor_end: prev_byte,
                                        granularity: super::frame::SelectionGranularity::Character,
                                        kind: TextDragKind::SelectionScope {
                                            anchor_label: prev_label,
                                        },
                                    },
                                );
                            }
                        } else {
                            self.instance.pointer.scope_anchor = Some((scope, nearest_label, byte));
                            self.apply_scope_selection(
                                scope,
                                nearest_label,
                                byte..byte,
                                nearest_label,
                                byte..byte,
                            );
                            if allow_drag {
                                self.instance.pointer.text_drags.insert(
                                    sample.id,
                                    TextSelectionDrag {
                                        owner: scope,
                                        anchor_start: byte,
                                        anchor_end: byte,
                                        granularity: super::frame::SelectionGranularity::Character,
                                        kind: TextDragKind::SelectionScope {
                                            anchor_label: nearest_label,
                                        },
                                    },
                                );
                            }
                        }
                    }
                }
            } else if let Some(owner) =
                focus_target.filter(|&owner| frame.has_selectable_text(owner))
            {
                let already_focused = self.instance.focused == Some(owner);
                let allow_drag = sample.kind != super::PointerKind::Touch;
                let click_count = self.next_text_click_count(owner, sample, allow_drag);
                let (down_byte, closest, has_range_click) = self
                    .instance
                    .pointer
                    .frame
                    .as_ref()
                    .map_or((None, None, false), |frame| {
                        (
                            frame.selectable_character_at(owner, sample.position),
                            frame.selectable_closest_caret(owner, sample.position),
                            frame.has_range_click(owner),
                        )
                    });
                if has_range_click && let Some(down_byte) = down_byte {
                    self.instance.pointer.range_clicks.insert(
                        sample.id,
                        RangeClickPress {
                            owner,
                            down_byte,
                            dragged: sample.modifiers.shift || click_count >= 2,
                        },
                    );
                }
                if let Some(byte) = closest
                    && let Ok(text_body) = self
                        .instance
                        .scene
                        .body::<crate::styled_body::StyledBody<crate::text::Text>>(owner)
                    && let Some(sel) = text_body.content.selection.as_ref()
                {
                    let (selection, anchor_range, granularity) = {
                        let current = sel.state.borrow();
                        let text = current.text.as_str();
                        let byte = text.floor_char_boundary(byte.min(text.len()));
                        if sample.modifiers.shift && already_focused {
                            let anchor = current.anchor.min(text.len());
                            (
                                crate::text::TextSelection { anchor, head: byte },
                                anchor..anchor,
                                super::frame::SelectionGranularity::Character,
                            )
                        } else if click_count == 2 {
                            let range = crate::text::word_range_at(text, byte);
                            (
                                crate::text::TextSelection {
                                    anchor: range.start,
                                    head: range.end,
                                },
                                range,
                                super::frame::SelectionGranularity::Word,
                            )
                        } else if click_count >= 3 {
                            let range = crate::text::line_range_at(text, byte);
                            (
                                crate::text::TextSelection {
                                    anchor: range.start,
                                    head: range.end,
                                },
                                range,
                                super::frame::SelectionGranularity::Line,
                            )
                        } else {
                            (
                                crate::text::TextSelection::caret(byte),
                                byte..byte,
                                super::frame::SelectionGranularity::Character,
                            )
                        }
                    };
                    if sel.set_selection(selection, Some(self.state)) {
                        self.instance.repaints.borrow_mut().invalidate(owner);
                    }
                    if allow_drag {
                        self.instance.pointer.text_drags.insert(
                            sample.id,
                            TextSelectionDrag {
                                owner,
                                anchor_start: anchor_range.start,
                                anchor_end: anchor_range.end,
                                granularity,
                                kind: TextDragKind::ReadOnlyLabel,
                            },
                        );
                    }
                }
            } else {
                self.instance.pointer.last_text_click = None;
                if frame.has_range_click(leaf)
                    && let Some(down_byte) = frame.selectable_character_at(leaf, sample.position)
                {
                    self.instance.pointer.range_clicks.insert(
                        sample.id,
                        RangeClickPress {
                            owner: leaf,
                            down_byte,
                            dragged: false,
                        },
                    );
                }
            }
            // A cell drag includes both endpoint graphemes, but a click still places a caret.
            if !sample.modifiers.shift
                && let Some(drag) = self.instance.pointer.text_drags.get_mut(&sample.id)
                && drag.granularity == super::frame::SelectionGranularity::Character
                && self.engine.cell_size().is_some()
                && let Some(frame) = self.instance.pointer.frame.as_ref()
                && !matches!(drag.kind, TextDragKind::Input)
            {
                let label = match drag.kind {
                    TextDragKind::SelectionScope { anchor_label } => anchor_label,
                    _ => drag.owner,
                };
                drag.granularity = super::frame::SelectionGranularity::Cell;
                let range = frame.selectable_drag_range(
                    label,
                    sample.position,
                    drag.anchor_start,
                    drag.granularity,
                );
                drag.anchor_start = range.start;
                drag.anchor_end = range.end;
            }
            self.consumed |= next_focus.is_some()
                || self.instance.pointer.has_text_drag(sample.id)
                || self.instance.pointer.range_clicks.contains_key(&sample.id);
            self.instance
                .set_focus(next_focus, false, self.state, self.engine, self.tasks);
        }
        Ok(recipients
            .pointer
            .filter(|id| self.instance.is_pointer_active(*id)))
    }

    fn invoke_custom_pan(
        &mut self,
        owner: NodeId,
        event: TouchPanEvent,
    ) -> Result<TouchPanResponse> {
        if !self.instance.is_pointer_active(owner) || self.instance.blocked_by_modal(owner) {
            return Ok(TouchPanResponse::Ignore);
        }
        let Some((handlers, mut cx)) = self.handlers(owner) else {
            return Ok(TouchPanResponse::Ignore);
        };
        if let Some(handler) = &handlers.touch_pan {
            return handler(&event, &mut cx);
        }
        Ok(TouchPanResponse::Ignore)
    }

    fn down(
        &mut self,
        sample: PointerSample,
        button: PointerButton,
    ) -> Result<Option<WindowControl>> {
        let mut interrupted_touch_pan = false;
        if button == PointerButton::Primary && sample.kind == super::PointerKind::Touch {
            self.instance.pointer.touch_pinch.upsert(sample);
            self.instance.pointer.touch_fling = None;
            if let Some(tp) = self.instance.pointer.touch_pan
                && tp.id != sample.id
            {
                self.instance.pointer.touch_pan = None;
                interrupted_touch_pan = true;
                let cancel_sample = PointerSample {
                    id: tp.id,
                    position: tp.last,
                    ..sample
                };
                let _ = self.invoke_touch_pan(
                    tp.owner,
                    TouchPanEvent {
                        sample: cancel_sample,
                        phase: TouchPanPhase::Cancel,
                        start: tp.start,
                        delta: ScrollDelta::default(),
                    },
                )?;
            }
            if self
                .instance
                .pointer
                .touch_scroll
                .is_some_and(|ts| ts.id != sample.id)
            {
                self.instance.pointer.touch_scroll = None;
            }
            if self.instance.pointer.touch_pinch.pair.is_some() {
                self.consumed = true;
                return Ok(None);
            }
            if self.instance.pointer.touch_pinch.contacts.len() >= 2 {
                let ids = [
                    self.instance.pointer.touch_pinch.contacts[0].0,
                    self.instance.pointer.touch_pinch.contacts[1].0,
                ];
                if let Some((mid, dist)) = self
                    .instance
                    .pointer
                    .touch_pinch
                    .pair_midpoint_and_distance(ids)
                    && self
                        .instance
                        .hit_pinch(mid.position, super::PointerKind::Touch)
                        .is_some()
                {
                    self.pinch(mid, 1.0, PinchPhase::Start)?;
                    if self.instance.pointer.active_pinch.is_some() {
                        self.instance.pointer.touch_pinch.pair = Some((ids, dist));
                        self.cancel_presses_only(ids[0])?;
                        self.cancel_presses_only(ids[1])?;
                        self.consumed = true;
                        return Ok(None);
                    }
                }
            }
        }
        let router = &self.instance.pointer;
        if router
            .presses
            .get(&sample.id)
            .is_some_and(|active| active.iter().any(|p| p.button == button))
        {
            return Ok(None);
        }
        let capture = router.capture(sample.id);
        if capture.is_none() && !self.instance.active_overlays.is_empty() {
            let hit_leaf = self
                .instance
                .pointer
                .frame
                .as_ref()
                .and_then(|frame| frame.hit_for_kind(sample.position, sample.kind))
                .map(|(leaf, _)| leaf);
            if self.instance.handle_overlay_pointer_down(
                hit_leaf,
                self.tasks,
                self.engine,
                self.state,
                &mut self.focus_request,
            )? {
                self.consumed = true;
                return Ok(None);
            }
        }
        if button == PointerButton::Secondary
            && capture.is_none()
            && let Some(menu_owner) = self
                .instance
                .hit_recipient_for_kind(sample.position, sample.kind, |r| r.context_menu)
                .filter(|id| {
                    self.instance.is_pointer_active(*id) && !self.instance.blocked_by_modal(*id)
                })
        {
            let event = self.event(menu_owner, sample, Some(button))?;
            if let Some((handlers, mut cx)) = self.handlers(menu_owner)
                && let Some(context_menu) = &handlers.context_menu
            {
                context_menu(&event, &mut cx)?;
                self.consumed = true;
            }
        }
        let target = match capture {
            Some(owner) => Some(owner),
            None => self.press_target(sample, button)?,
        };
        let mut window_control = None;
        if let Some(owner) = target.filter(|&id| self.instance.is_pointer_active(id)) {
            self.consumed = true;
            let event = self.event(owner, sample, Some(button))?;
            let fixed_size = self.instance.pointer.fixed_size;
            let (handlers, context) = self.handlers(owner).expect("live recipient");
            let control = handlers.window_control(fixed_size);
            let mut cx = PointerDownContext {
                context,
                capture: false,
            };
            if let Some(down) = &handlers.down {
                down(&event, &mut cx)?;
            }
            let captured = cx.capture && capture.is_none();
            if button == PointerButton::Primary
                && capture.is_none()
                && !captured
                && let Some(control @ (WindowControl::Drag | WindowControl::Resize(_))) = control
            {
                window_control = Some(control);
            } else {
                let eligible = button == PointerButton::Primary
                    && capture.is_none()
                    && !captured
                    && (handlers.click.is_some() || control.is_some());
                if captured {
                    self.instance.pointer.text_drags.remove(&sample.id);
                }
                let presses = self.instance.pointer.presses.entry(sample.id).or_default();
                if captured {
                    for press in presses.iter_mut() {
                        press.eligible = false;
                    }
                }
                presses.push(Press {
                    owner,
                    button,
                    captured,
                    eligible,
                });
            }
        }
        let mut touch_pan_claimed = false;
        if !interrupted_touch_pan
            && window_control.is_none()
            && button == PointerButton::Primary
            && sample.kind == super::PointerKind::Touch
            && self.instance.pointer.touch_pan.is_none()
            && self.instance.pointer.capture(sample.id).is_none()
            && !self.instance.pointer.has_text_drag(sample.id)
            && let Some(pan_owner) = self.touch_pan_target(sample)?
        {
            match self.invoke_touch_pan(
                pan_owner,
                TouchPanEvent {
                    sample,
                    phase: TouchPanPhase::Start,
                    start: sample.position,
                    delta: ScrollDelta::default(),
                },
            )? {
                TouchPanResponse::Claim => {
                    touch_pan_claimed = true;
                    self.consumed = true;
                    self.instance.pointer.touch_pan = Some(ActiveTouchPan {
                        id: sample.id,
                        owner: pan_owner,
                        start: sample.position,
                        last: sample.position,
                        claimed: true,
                    });
                    self.cancel_presses_only(sample.id)?;
                }
                TouchPanResponse::Pending => {
                    self.instance.pointer.touch_pan = Some(ActiveTouchPan {
                        id: sample.id,
                        owner: pan_owner,
                        start: sample.position,
                        last: sample.position,
                        claimed: false,
                    });
                }
                TouchPanResponse::Ignore => {}
            }
        }
        if !touch_pan_claimed
            && !interrupted_touch_pan
            && window_control.is_none()
            && button == PointerButton::Primary
            && sample.kind == super::PointerKind::Touch
            && self.instance.pointer.touch_scroll.is_none()
            && self.instance.pointer.capture(sample.id).is_none()
            && !self.instance.pointer.has_text_drag(sample.id)
            && let Some(target) = self.instance.hit_scroll(sample.position)
            && !self.instance.blocked_by_modal(target)
        {
            self.instance.pointer.touch_scroll = Some(TouchScroll::new(
                target,
                sample.id,
                sample.position,
                self.sample_time,
            ));
        }
        Ok(window_control)
    }

    fn scroll(&mut self, sample: PointerSample, delta: ScrollDelta) -> Result<ScrollDelta> {
        let Some(owner) = self.instance.hit_scroll(sample.position) else {
            return Ok(delta);
        };
        self.scroll_inner(owner, sample, delta, ScrollPhase::Wheel)
            .map(|(remaining, _)| remaining)
    }

    fn scroll_inner(
        &mut self,
        mut owner: NodeId,
        sample: PointerSample,
        mut delta: ScrollDelta,
        phase: ScrollPhase,
    ) -> Result<(ScrollDelta, Option<NodeId>)> {
        let allow_built_in = !(phase == ScrollPhase::Wheel && sample.modifiers.control);
        let vertical_input = phase == ScrollPhase::Wheel && delta.x == crate::px(0.);
        let mut consumer = None;
        if self.instance.blocked_by_modal(owner) {
            return Ok((delta, None));
        }
        while let Some(frame) = self.instance.pointer.frame.as_ref() {
            let Some(body) = self
                .instance
                .bodies
                .get(&owner)
                .filter(|b| b.visible && !b.inert)
            else {
                break;
            };
            let viewport = frame.scroll_viewport(owner);
            let parent = frame.scroll_parent(owner);
            let listener = body.handlers.as_ref().is_some_and(|h| h.scroll.is_some());
            let remainder = body
                .handlers
                .as_ref()
                .is_some_and(|h| h.scroll_remainder.is_some());
            // A drag stays on its original branch even when content passes under the finger.
            if viewport.is_none() && (!listener || frame.event(owner, sample, None).is_none()) {
                break;
            }
            let before = delta;
            let mut stopped = false;
            if listener {
                (delta, stopped) =
                    self.scroll_callback(owner, sample, delta, phase, false, allow_built_in)?;
            }
            if allow_built_in
                && let Some(viewport) = viewport
                && delta != ScrollDelta::default()
            {
                delta = self.instance.scroll_children(
                    owner,
                    viewport,
                    delta,
                    vertical_input,
                    self.state,
                )?;
            }
            if remainder && !stopped && delta != ScrollDelta::default() {
                (delta, stopped) =
                    self.scroll_callback(owner, sample, delta, phase, true, allow_built_in)?;
            }
            if consumer.is_none() && delta != before {
                consumer = Some(owner);
            }
            if stopped || delta == ScrollDelta::default() {
                break;
            }
            let Some(next) = parent else { break };
            owner = next;
        }
        Ok((delta, consumer))
    }

    fn scroll_callback(
        &mut self,
        owner: NodeId,
        sample: PointerSample,
        delta: ScrollDelta,
        phase: ScrollPhase,
        after: bool,
        allow_built_in: bool,
    ) -> Result<(ScrollDelta, bool)> {
        let pointer = self.event(owner, sample, None)?;
        let built_in = allow_built_in
            && self.instance.bodies[&owner].scroll_axes != super::ScrollAxes::default();
        let (handlers, context) = self.handlers(owner).expect("live scroll listener");
        let callback = if after {
            &handlers.scroll_remainder
        } else {
            &handlers.scroll
        };
        let mut cx = ScrollContext {
            context,
            phase,
            stopped: false,
            available: delta,
            remaining: None,
        };
        callback.as_ref().expect("registered scroll listener")(
            &ScrollEvent { pointer, delta },
            &mut cx,
        )?;
        let default = if after || built_in {
            delta
        } else {
            ScrollDelta::default()
        };
        Ok((cx.remaining.unwrap_or(default), cx.stopped))
    }

    fn invoke_pinch(
        &mut self,
        owner: NodeId,
        sample: PointerSample,
        scale: f32,
        phase: PinchPhase,
    ) -> Result<bool> {
        if self.instance.blocked_by_modal(owner)
            || !self
                .instance
                .bodies
                .get(&owner)
                .is_some_and(|b| b.visible && !b.disabled && !b.inert)
        {
            return Ok(false);
        }
        let Some(pointer) = self
            .instance
            .pointer
            .frame
            .as_ref()
            .and_then(|frame| frame.event(owner, sample, None))
        else {
            return Ok(false);
        };
        let Some((handlers, context)) = self.handlers(owner) else {
            return Ok(false);
        };
        let Some(callback) = &handlers.pinch else {
            return Ok(false);
        };
        let mut cx = PinchContext {
            context,
            propagate: false,
        };
        callback(
            &PinchEvent {
                pointer,
                scale,
                phase,
            },
            &mut cx,
        )?;
        Ok(!cx.propagate)
    }

    fn bubble_pinch(
        &mut self,
        mut owner: NodeId,
        sample: PointerSample,
        scale: f32,
        phase: PinchPhase,
    ) -> Result<Option<NodeId>> {
        if self.instance.blocked_by_modal(owner) {
            return Ok(None);
        }
        loop {
            let parent = self
                .instance
                .pointer
                .frame
                .as_ref()
                .and_then(|frame| frame.pinch_parent(owner));
            if self.invoke_pinch(owner, sample, scale, phase)? {
                return Ok(Some(owner));
            }
            let Some(next) = parent else {
                return Ok(None);
            };
            owner = next;
        }
    }

    fn pinch(&mut self, sample: PointerSample, scale: f32, phase: PinchPhase) -> Result<()> {
        match phase {
            PinchPhase::Start => {
                self.instance.pointer.active_pinch = None;
                if let Some(start) = self.instance.hit_pinch(sample.position, sample.kind)
                    && let Some(owner) = self.bubble_pinch(start, sample, scale, phase)?
                {
                    self.consumed = true;
                    self.instance.pointer.active_pinch = Some(ActivePinch {
                        owner,
                        last: sample,
                    });
                }
            }
            PinchPhase::Update => {
                if let Some(mut active) = self.instance.pointer.active_pinch {
                    if self.invoke_pinch(active.owner, sample, scale, phase)? {
                        active.last = sample;
                        self.instance.pointer.active_pinch = Some(active);
                        self.consumed = true;
                        return Ok(());
                    }
                    let parent = self
                        .instance
                        .pointer
                        .frame
                        .as_ref()
                        .and_then(|frame| frame.pinch_parent(active.owner));
                    if let Some(parent) = parent
                        && self.bubble_pinch(parent, sample, scale, phase)?.is_some()
                    {
                        self.consumed = true;
                    }
                    return Ok(());
                }
                if let Some(start) = self.instance.hit_pinch(sample.position, sample.kind)
                    && self.bubble_pinch(start, sample, scale, phase)?.is_some()
                {
                    self.consumed = true;
                }
            }
            PinchPhase::End | PinchPhase::Cancel => {
                if let Some(active) = self.instance.pointer.active_pinch.take() {
                    if self.invoke_pinch(active.owner, sample, scale, phase)? {
                        self.consumed = true;
                        return Ok(());
                    }
                    let parent = self
                        .instance
                        .pointer
                        .frame
                        .as_ref()
                        .and_then(|frame| frame.pinch_parent(active.owner));
                    if let Some(parent) = parent
                        && self.bubble_pinch(parent, sample, scale, phase)?.is_some()
                    {
                        self.consumed = true;
                    }
                } else if let Some(start) = self.instance.hit_pinch(sample.position, sample.kind)
                    && self.bubble_pinch(start, sample, scale, phase)?.is_some()
                {
                    self.consumed = true;
                }
            }
        }
        Ok(())
    }

    fn drag_scroll(
        &mut self,
        ts: &mut TouchScroll,
        sample: PointerSample,
        delta: ScrollDelta,
    ) -> Result<()> {
        let [x, y] = ts.project([delta.x.get(), delta.y.get()]);
        if x != 0. || y != 0. {
            let anchor = PointerSample {
                position: ts.start,
                ..sample
            };
            let (_, consumer) = self.scroll_inner(
                ts.target,
                anchor,
                ScrollDelta {
                    x: crate::px(x),
                    y: crate::px(y),
                },
                ScrollPhase::Drag,
            )?;
            ts.last_consumer = consumer.or(ts.last_consumer);
        }
        Ok(())
    }

    fn resolve_touch_fling_config(
        &self,
        target: Option<NodeId>,
    ) -> Result<super::TouchFlingConfig> {
        let mut friction_override = None;
        let mut base_config = None;
        let mut current = target;
        while let Some(id) = current {
            if let Some(ov) = self
                .instance
                .bodies
                .get(&id)
                .and_then(|body| body.handlers.as_deref())
                .and_then(|handlers| handlers.touch_fling.as_ref())
            {
                if friction_override.is_none()
                    && let Some(friction) = &ov.friction
                {
                    friction_override = Some(friction.read(self.state)?);
                }
                if let Some(config) = &ov.config {
                    base_config = Some(config.read(self.state)?);
                    break;
                }
            }
            current = self.instance.scene.parent(id).ok().flatten();
        }
        let mut config = base_config.unwrap_or(self.touch_fling);
        if let Some(friction) = friction_override {
            config.friction_per_sec = friction;
        }
        config.validate()?;
        Ok(config)
    }

    fn moved(&mut self, sample: PointerSample) -> Result<()> {
        if sample.kind == super::PointerKind::Touch {
            self.instance.pointer.touch_pinch.upsert(sample);
            if let Some((ids, prev_dist)) = self.instance.pointer.touch_pinch.pair
                && ids.contains(&sample.id)
            {
                if let Some((mid, dist)) = self
                    .instance
                    .pointer
                    .touch_pinch
                    .pair_midpoint_and_distance(ids)
                {
                    if prev_dist > 1.0 && dist > 1.0 {
                        let scale = dist / prev_dist;
                        self.instance.pointer.touch_pinch.pair = Some((ids, dist));
                        self.pinch(mid, scale, PinchPhase::Update)?;
                    } else if dist > 1.0 {
                        self.instance.pointer.touch_pinch.pair = Some((ids, dist));
                    }
                }
                self.consumed = true;
                return Ok(());
            }
        }
        if let Some(mut tp) = self.instance.pointer.touch_pan
            && tp.id == sample.id
        {
            let delta = ScrollDelta {
                x: sample.position.x - tp.last.x,
                y: sample.position.y - tp.last.y,
            };
            tp.last = sample.position;
            let response = self.invoke_touch_pan(
                tp.owner,
                TouchPanEvent {
                    sample,
                    phase: TouchPanPhase::Move,
                    start: tp.start,
                    delta,
                },
            )?;
            match response {
                TouchPanResponse::Claim => {
                    self.consumed = true;
                    let was_claimed = tp.claimed;
                    tp.claimed = true;
                    self.instance.pointer.touch_pan = Some(tp);
                    self.instance.pointer.touch_scroll = None;
                    if !was_claimed {
                        self.cancel_presses_only(sample.id)?;
                    }
                    return Ok(());
                }
                TouchPanResponse::Pending => {
                    self.instance.pointer.touch_pan = Some(tp);
                    return Ok(());
                }
                TouchPanResponse::Ignore => {
                    self.instance.pointer.touch_pan = None;
                }
            }
        }
        if let Some(mut ts) = self.instance.pointer.touch_scroll
            && ts.id == sample.id
        {
            ts.drag_frame = None;
            let now = self.sample_time.unwrap_or_else(|| ts.start_time.elapsed());
            let started = ts.activate(sample.position, self.instance);
            let delta = ScrollDelta {
                x: ts.last.x - sample.position.x,
                y: ts.last.y - sample.position.y,
            };
            ts.motion.record(sample.position, now);
            ts.last = sample.position;
            if started {
                self.cancel_presses_only(sample.id)?;
            }
            if ts.active {
                self.consumed = true;
                self.drag_scroll(&mut ts, sample, delta)?;
            }
            self.instance.pointer.touch_scroll = Some(ts);
            if ts.active {
                return Ok(());
            }
        }
        if let Some(drag) = self.instance.pointer.text_drags.get(&sample.id).copied() {
            let valid = self.instance.is_pointer_active(drag.owner)
                && self
                    .instance
                    .bodies
                    .get(&drag.owner)
                    .is_some_and(|b| b.visible && b.can_focus());
            if valid && self.instance.pointer.frame.is_some() {
                self.consumed = true;
                match drag.kind {
                    TextDragKind::SelectionScope { anchor_label } => {
                        if let Some(frame) = self.instance.pointer.frame.as_ref()
                            && let Some((head_label, _, head_byte)) =
                                frame.scope_position_at(drag.owner, sample.position)
                            && self.apply_scope_selection(
                                drag.owner,
                                anchor_label,
                                drag.anchor_start..drag.anchor_end,
                                head_label,
                                frame.selectable_drag_range(
                                    head_label,
                                    sample.position,
                                    head_byte,
                                    drag.granularity,
                                ),
                            )
                            && let Some(rc) = self.instance.pointer.range_clicks.get_mut(&sample.id)
                        {
                            rc.dragged = true;
                        }
                    }
                    TextDragKind::ReadOnlyLabel => {
                        if let Some(frame) = self.instance.pointer.frame.as_ref()
                            && let Some(byte) =
                                frame.selectable_closest_caret(drag.owner, sample.position)
                            && let Ok(text_body) = self
                                .instance
                                .scene
                                .body::<crate::styled_body::StyledBody<crate::text::Text>>(
                                    drag.owner,
                                )
                            && let Some(sel) = text_body.content.selection.as_ref()
                        {
                            let selection = {
                                let current = sel.state.borrow();
                                let text = current.text.as_str();
                                let target = frame.selectable_drag_range(
                                    drag.owner,
                                    sample.position,
                                    byte,
                                    drag.granularity,
                                );
                                super::frame::drag_selection(
                                    text,
                                    drag.anchor_start..drag.anchor_end,
                                    target,
                                )
                            };
                            if sel.set_selection(selection, Some(self.state)) {
                                self.instance.repaints.borrow_mut().invalidate(drag.owner);
                                if let Some(rc) =
                                    self.instance.pointer.range_clicks.get_mut(&sample.id)
                                {
                                    rc.dragged = true;
                                }
                            }
                        }
                    }
                    TextDragKind::Input => {
                        if let Some(frame) = self.instance.pointer.frame.as_ref() {
                            frame.extend_text_selection(
                                drag.owner,
                                sample.position,
                                drag.anchor_start..drag.anchor_end,
                                drag.granularity,
                                self.state,
                            )?;
                        }
                    }
                }
                return Ok(());
            }
            self.instance.pointer.text_drags.remove(&sample.id);
        }
        let capture = self.instance.pointer.capture(sample.id);
        let target = capture.or_else(|| {
            self.instance
                .hit_recipient_for_kind(sample.position, sample.kind, |r| r.pointer)
        });
        if let Some(presses) = self.instance.pointer.presses.get_mut(&sample.id) {
            for press in presses {
                press.eligible &= target == Some(press.owner);
            }
        }
        let Some(target) = target
            .filter(|&id| self.instance.is_pointer_active(id))
            .filter(|&id| capture.is_some() || !self.instance.blocked_by_modal(id))
        else {
            return Ok(());
        };
        let event = self.event(target, sample, None)?;
        self.consumed |= capture.is_some();
        let (handlers, mut cx) = self.handlers(target).expect("live recipient");
        if let Some(moved) = &handlers.moved {
            moved(&event, &mut cx)?;
            self.consumed = true;
        }
        Ok(())
    }

    fn up(
        &mut self,
        sample: PointerSample,
        button: PointerButton,
    ) -> Result<Option<WindowControl>> {
        if button == PointerButton::Primary && sample.kind == super::PointerKind::Touch {
            if let Some((ids, _)) = self.instance.pointer.touch_pinch.pair
                && ids.contains(&sample.id)
            {
                let mid = self
                    .instance
                    .pointer
                    .touch_pinch
                    .pair_midpoint_and_distance(ids)
                    .map_or(sample, |(mid, _)| mid);
                self.instance.pointer.touch_pinch.pair = None;
                self.instance.pointer.touch_pinch.remove(sample.id);
                self.pinch(mid, 1.0, PinchPhase::End)?;
                self.consumed = true;
                return Ok(None);
            }
            self.instance.pointer.touch_pinch.remove(sample.id);
        }
        if button == PointerButton::Primary
            && let Some(tp) = self.instance.pointer.touch_pan
            && tp.id == sample.id
        {
            self.instance.pointer.touch_pan = None;
            let delta = ScrollDelta {
                x: sample.position.x - tp.last.x,
                y: sample.position.y - tp.last.y,
            };
            let response = self.invoke_touch_pan(
                tp.owner,
                TouchPanEvent {
                    sample,
                    phase: TouchPanPhase::End,
                    start: tp.start,
                    delta,
                },
            )?;
            if tp.claimed || response == TouchPanResponse::Claim {
                self.consumed = true;
                if !tp.claimed {
                    self.cancel_presses_only(sample.id)?;
                }
                self.instance.pointer.touch_scroll = None;
                return Ok(None);
            }
        }
        if button == PointerButton::Primary
            && let Some(mut ts) = self.instance.pointer.touch_scroll
            && ts.id == sample.id
        {
            self.instance.pointer.touch_scroll = None;
            let now = self.sample_time.unwrap_or_else(|| ts.start_time.elapsed());
            if ts.activate(sample.position, self.instance) {
                self.cancel_presses_only(sample.id)?;
            }
            if ts.active {
                self.consumed = true;
                let delta = ScrollDelta {
                    x: ts.last.x - sample.position.x,
                    y: ts.last.y - sample.position.y,
                };
                let aligned = self
                    .sample_time
                    .and_then(|at| ts.aligned_release(at, delta));
                if delta != ScrollDelta::default() {
                    if aligned.is_none() {
                        ts.motion.record(sample.position, now);
                    }
                    self.drag_scroll(&mut ts, sample, delta)?;
                }
                let target = ts.last_consumer.or(Some(ts.target));
                let config = self.resolve_touch_fling_config(target)?;
                if let Some((vx, vy)) = ts.release_velocity(now, config) {
                    self.instance.pointer.touch_fling = Some(ActiveTouchFling {
                        target: ts.target,
                        sample: PointerSample {
                            position: ts.start,
                            ..sample
                        },
                        vx,
                        vy,
                        last_frame: aligned.or(self.sample_time),
                        config,
                    });
                }
                return Ok(None);
            }
        }
        if button == PointerButton::Primary {
            self.consumed |= self
                .instance
                .pointer
                .text_drags
                .remove(&sample.id)
                .is_some();
            if let Some(rc) = self.instance.pointer.range_clicks.remove(&sample.id)
                && !rc.dragged
                && self.instance.is_pointer_active(rc.owner)
                && let Some(up_byte) = self
                    .instance
                    .pointer
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.selectable_character_at(rc.owner, sample.position))
                && let Ok(text_body) = self
                    .instance
                    .scene
                    .body::<crate::styled_body::StyledBody<crate::text::Text>>(rc.owner)
                && let Some(sel) = text_body.content.selection.as_ref()
                && (!sel.selectable || sel.state.borrow().range().is_empty())
                && let Some(down_idx) = sel.range_index_at(rc.down_byte)
                && sel.range_index_at(up_byte) == Some(down_idx)
                && let Some(range_click) = sel.range_click.as_ref()
            {
                let mut cx = Context {
                    focus: Some(
                        self.instance
                            .pointer
                            .callback_focus(self.instance.focused, &mut self.focus_request),
                    ),
                    tasks: self.tasks,
                    state: self.state,
                    engine: self.engine,
                    owned: self
                        .instance
                        .bodies
                        .get_mut(&rc.owner)
                        .map(|node| &mut node.owned),
                };
                (range_click.callback)(down_idx, &mut cx)?;
                self.consumed = true;
            }
        }
        let capture = self.instance.pointer.capture(sample.id);
        let Some(press) = self.instance.pointer.release(sample.id, button) else {
            return Ok(None);
        };
        self.consumed = true;
        let Some(target) = capture
            .or_else(|| {
                self.instance
                    .hit_recipient_for_kind(sample.position, sample.kind, |r| r.pointer)
            })
            .filter(|&id| self.instance.is_pointer_active(id))
        else {
            return Ok(None);
        };
        let event = self.event(target, sample, Some(button))?;
        let fixed_size = self.instance.pointer.fixed_size;
        let (handlers, mut cx) = self.handlers(target).expect("live recipient");
        if let Some(up) = &handlers.up {
            up(&event, &mut cx)?;
        }
        if press.eligible && target == press.owner {
            if let Some(click) = &handlers.click {
                click(&mut cx)?;
            }
            return Ok(handlers.window_control(fixed_size));
        }
        Ok(None)
    }

    fn cancel_ids(&mut self, ids: Vec<PointerId>) -> Result<()> {
        let mut result = Ok(());
        for id in ids {
            result = result.and(self.cancel(id));
        }
        result
    }

    fn cancel(&mut self, id: PointerId) -> Result<()> {
        if let Some((ids, _)) = self.instance.pointer.touch_pinch.pair
            && ids.contains(&id)
        {
            let mid = self
                .instance
                .pointer
                .touch_pinch
                .pair_midpoint_and_distance(ids)
                .map(|(mid, _)| mid);
            self.instance.pointer.touch_pinch.pair = None;
            self.instance.pointer.touch_pinch.remove(id);
            if let Some(mid) = mid {
                self.pinch(mid, 1.0, PinchPhase::Cancel)?;
            }
            self.consumed = true;
        } else {
            self.instance.pointer.touch_pinch.remove(id);
        }
        if let Some(tp) = self.instance.pointer.touch_pan
            && tp.id == id
        {
            self.consumed |= tp.claimed;
            self.instance.pointer.touch_pan = None;
            let _ = self.invoke_touch_pan(
                tp.owner,
                TouchPanEvent {
                    sample: PointerSample {
                        id,
                        kind: super::PointerKind::Touch,
                        position: tp.last,
                        modifiers: Default::default(),
                    },
                    phase: TouchPanPhase::Cancel,
                    start: tp.start,
                    delta: ScrollDelta::default(),
                },
            )?;
        }
        if let Some(ts) = self.instance.pointer.touch_scroll
            && ts.id == id
        {
            self.consumed |= ts.active;
            self.instance.pointer.touch_scroll = None;
        }
        self.cancel_presses_only(id)
    }

    fn cancel_presses_only(&mut self, id: PointerId) -> Result<()> {
        let router = &mut self.instance.pointer;
        self.consumed |= router.text_drags.remove(&id).is_some();
        self.consumed |= router.range_clicks.remove(&id).is_some();
        let Some(presses) = router.presses.remove(&id) else {
            return Ok(());
        };
        self.consumed = true;
        let mut result = Ok(());
        for (index, press) in presses.iter().enumerate() {
            if presses[..index]
                .iter()
                .any(|previous| previous.owner == press.owner)
            {
                continue;
            }
            let (handlers, mut cx) = self.handlers(press.owner).expect("live press owner");
            if let Some(cancel) = &handlers.cancel {
                result = result.and(cancel(id, &mut cx));
            }
        }
        result
    }

    fn advance_touch_fling(&mut self, now: std::time::Duration) -> Result<()> {
        let Some(mut fling) = self.instance.pointer.touch_fling else {
            return Ok(());
        };
        let dt = match fling.last_frame {
            Some(prev) => now.saturating_sub(prev).as_secs_f32().clamp(0.0, 0.05),
            None => 1.0 / 60.0,
        };
        if dt <= 0.0 {
            return Ok(());
        }
        fling.last_frame = Some(now);
        let k = fling.config.friction_per_sec;
        let decay = (-k * dt).exp();
        let factor = (1.0 - decay) / k;
        let dx = fling.vx * factor;
        let dy = fling.vy * factor;
        fling.vx *= decay;
        fling.vy *= decay;
        let delta = ScrollDelta {
            x: crate::px(dx),
            y: crate::px(dy),
        };
        let (remaining, _) = if delta != ScrollDelta::default() {
            self.scroll_inner(
                fling.target,
                fling.sample,
                delta,
                ScrollPhase::Fling {
                    velocity: [fling.vx, fling.vy],
                },
            )?
        } else {
            (delta, None)
        };
        if dx.abs() > 1e-4 && remaining.x.get().abs() >= dx.abs() - 1e-4 {
            fling.vx = 0.0;
        }
        if dy.abs() > 1e-4 && remaining.y.get().abs() >= dy.abs() - 1e-4 {
            fling.vy = 0.0;
        }
        if fling.vx.hypot(fling.vy) < fling.config.stop_velocity {
            self.instance.pointer.touch_fling = None;
        } else {
            self.instance.pointer.touch_fling = Some(fling);
        }
        Ok(())
    }
}

impl PointerInput {
    fn validate(self) -> Result<()> {
        let sample = match self {
            Self::Scroll(p, delta) => {
                ensure!(
                    delta.x.get().is_finite() && delta.y.get().is_finite(),
                    "invalid scroll distance"
                );
                p
            }
            Self::Pinch { sample, scale, .. } => {
                ensure!(
                    scale.is_finite() && scale > 0.0,
                    "pinch scale must be finite and positive"
                );
                sample
            }
            Self::Move(p) | Self::Down(p, _) | Self::Up(p, _) => p,
            Self::Leave(_) | Self::Cancel(_) => return Ok(()),
        };
        ensure!(
            sample.position.x.get().is_finite() && sample.position.y.get().is_finite(),
            "invalid pointer position"
        );
        Ok(())
    }
}

impl Ui {
    fn with_pointer_delivery<T>(
        &mut self,
        view: ViewId,
        deliver: impl FnOnce(&mut Delivery<'_>) -> Result<T>,
    ) -> Result<T> {
        let instance = self
            .instances
            .get_mut(&view)
            .context("pointer view is no longer mounted")?;
        let mut delivery = Delivery {
            sample_time: None,
            back_events: [None; 2],
            back_drag: None,
            consumed: false,
            focus_request: None,
            touch_fling: self.touch_fling,
            instance,
            tasks: &self.tasks,
            state: self.state.get_mut(),
            engine: &self.engine,
        };
        let result = deliver(&mut delivery)?;
        delivery.instance.apply_focus_request(
            delivery.focus_request,
            delivery.state,
            delivery.engine,
            delivery.tasks,
        );
        // Flush the preview capture before applying the first drag sample.
        let drag = delivery.back_drag;
        for event in delivery.back_events.into_iter().flatten() {
            self.route_back(view, event, drag)?;
        }
        Ok(result)
    }

    pub(crate) fn window_control_at(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> Option<WindowControl> {
        let instance = self.instances.get(&view)?;
        let mut has_context_menu = false;
        let id = instance.hit_recipient(position, |r| {
            has_context_menu = r.context_menu.is_some();
            r.pointer
        })?;
        if !instance.is_pointer_active(id) || instance.blocked_by_modal(id) {
            return None;
        }
        instance
            .bodies
            .get(&id)?
            .handlers
            .as_ref()?
            .window_control(instance.pointer.fixed_size)
            .filter(|control| !has_context_menu || *control != WindowControl::Drag)
    }

    pub(crate) fn file_drop_target(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> Option<NodeId> {
        self.instances
            .get(&view)?
            .hit_recipient(position, |r| r.file_drop)
    }

    pub(crate) fn focused_text_input_hit(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> bool {
        self.instances.get(&view).is_some_and(|instance| {
            instance.effective_focus().is_some_and(|focus| {
                instance.text_input_signal().is_some()
                    && instance.hit_recipient(position, |r| r.focus) == Some(focus)
            })
        })
    }

    pub(crate) fn focused_text_input_bounds(&self, view: ViewId) -> Option<SurfaceRect> {
        let instance = self.instances.get(&view)?;
        instance
            .pointer
            .frame
            .as_ref()?
            .bounds(instance.effective_focus()?)
    }

    pub(crate) fn focused_text_input_scroll_bounds(
        &self,
        view: ViewId,
    ) -> Option<TextInputScrollBounds> {
        let instance = self.instances.get(&view)?;
        let focus = instance.effective_focus()?;
        Some(
            instance
                .pointer
                .frame
                .as_ref()?
                .text_input_scroll(focus)?
                .bounds,
        )
    }

    pub(crate) fn scroll_focused_text_input(
        &mut self,
        view: ViewId,
        delta: ScrollDelta,
    ) -> Result<bool> {
        let (instance, state) = self.instance_and_state(view)?;
        let Some(scroll) = instance
            .effective_focus()
            .and_then(|focus| instance.pointer.frame.as_ref()?.text_input_scroll(focus))
        else {
            return Ok(false);
        };
        let mut moved = false;
        if delta.x != crate::px(0.)
            && let Some((label, presented)) = scroll.horizontal
            && let Some(source) = instance.text_input_signal()
            && let Ok(body) = instance
                .scene
                .body::<crate::styled_body::StyledBody<crate::text::Text>>(label)
        {
            let input = state.read(source)?;
            if input.preedit().is_none()
                && body
                    .content
                    .scroll_input_horizontally(presented, input.reveal_offset(), delta.x)
            {
                instance.repaints.borrow_mut().invalidate(label);
                instance.acknowledge_focused_caret_scroll(label, state);
                moved = true;
            }
        }
        let y = delta.y;
        let target = if y < crate::px(0.) {
            scroll.above
        } else {
            scroll.below
        };
        let Some(target) = target.filter(|_| y != crate::px(0.)) else {
            return Ok(moved);
        };
        if !instance
            .bodies
            .get(&target.node)
            .is_some_and(|body| body.visible)
            || instance.scene.is_pending()
        {
            return Ok(moved);
        }
        let delta = ScrollDelta {
            x: crate::px(0.),
            y: y.max(crate::px(0.) - target.distance).min(target.distance),
        };
        Ok(
            instance.scroll_children(target.node, target.viewport, delta, false, state)? != delta
                || moved,
        )
    }

    /// Returns the focus generation token when the view's focused node is read-only
    /// selectable text (either a selectable `Label` or a `selection_scope` container).
    /// Always mutually exclusive with [`Self::text_input_session`].
    pub fn readonly_text_selection_session(&self, view: ViewId) -> Result<Option<u64>> {
        let instance = self.instance(view)?;
        let Some(focus) = instance.effective_focus() else {
            return Ok(None);
        };
        if instance.text_input_signal().is_some() {
            return Ok(None);
        }
        let is_scope = instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope);
        let is_label = instance
            .scene
            .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            .ok()
            .and_then(|b| b.content.selection.as_ref())
            .is_some_and(|s| s.selectable);
        Ok((is_scope || is_label).then(|| instance.focus_generation.get()))
    }

    pub(crate) fn focused_readonly_text_hit(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> bool {
        let Some(instance) = self.instances.get(&view) else {
            return false;
        };
        let Some(focus) = instance.effective_focus() else {
            return false;
        };
        if instance.text_input_signal().is_some() {
            return false;
        }
        let Some(frame) = instance.pointer.frame.as_ref() else {
            return false;
        };
        let Some((leaf, recipients)) = frame.hit(position) else {
            return false;
        };
        if instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope)
        {
            recipients.selection_scope == Some(focus) && frame.has_selectable_text(leaf)
        } else {
            leaf == focus && frame.has_selectable_text(focus)
        }
    }

    pub(crate) fn focused_readonly_text_bounds(&self, view: ViewId) -> Option<SurfaceRect> {
        let instance = self.instances.get(&view)?;
        let focus = instance.effective_focus()?;
        instance.pointer.frame.as_ref()?.bounds(focus)
    }

    pub(crate) fn focused_readonly_text_scroll_bounds(
        &self,
        view: ViewId,
    ) -> Option<TextInputScrollBounds> {
        let instance = self.instances.get(&view)?;
        let focus = instance.effective_focus()?;
        Some(
            instance
                .pointer
                .frame
                .as_ref()?
                .readonly_text_scroll(focus)?
                .bounds,
        )
    }

    pub(crate) fn scroll_focused_readonly_text(
        &mut self,
        view: ViewId,
        delta: ScrollDelta,
    ) -> Result<bool> {
        let (instance, state) = self.instance_and_state(view)?;
        let Some(scroll) = instance
            .effective_focus()
            .and_then(|focus| instance.pointer.frame.as_ref()?.readonly_text_scroll(focus))
        else {
            return Ok(false);
        };
        let y = delta.y;
        let target = if y < crate::px(0.) {
            scroll.above
        } else {
            scroll.below
        };
        let Some(target) = target.filter(|_| y != crate::px(0.)) else {
            return Ok(false);
        };
        if !instance
            .bodies
            .get(&target.node)
            .is_some_and(|body| body.visible)
            || instance.scene.is_pending()
        {
            return Ok(false);
        }
        let delta = ScrollDelta {
            x: crate::px(0.),
            y: y.max(crate::px(0.) - target.distance).min(target.distance),
        };
        Ok(instance.scroll_children(target.node, target.viewport, delta, false, state)? != delta)
    }

    /// Summarizes the focused read-only selection for platform handles and floating menus.
    pub fn readonly_text_selection_state(
        &self,
        view: ViewId,
        session: u64,
    ) -> Option<crate::text::ReadOnlySelectionState> {
        if self.readonly_text_selection_session(view).ok()? != Some(session) {
            return None;
        }
        let instance = self.instances.get(&view)?;
        let focus = instance.effective_focus()?;
        if instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope)
        {
            let labels = instance.selection_scope_labels(focus);
            let mut has_text = false;
            let mut all_selected = true;
            let mut direction = 0i8;
            for label_id in labels {
                let Ok(text_body) = instance
                    .scene
                    .body::<crate::styled_body::StyledBody<crate::text::Text>>(label_id)
                else {
                    continue;
                };
                let Some(sel) = text_body.content.selection.as_ref() else {
                    continue;
                };
                if !sel.selectable {
                    continue;
                }
                let state = sel.state.borrow();
                if !state.text.is_empty() {
                    has_text = true;
                    if state.range().len() != state.text.len() {
                        all_selected = false;
                    }
                }
                if direction == 0 && state.anchor != state.head {
                    direction = if state.anchor < state.head { 1 } else { -1 };
                }
            }
            return Some(crate::text::ReadOnlySelectionState {
                direction,
                has_text,
                all_selected: has_text && all_selected,
            });
        }
        let text_body = instance
            .scene
            .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            .ok()?;
        let sel = text_body.content.selection.as_ref()?;
        let state = sel.state.borrow();
        let has_text = !state.text.is_empty();
        let all_selected = has_text && state.range().len() == state.text.len();
        let direction = match state.anchor.cmp(&state.head) {
            std::cmp::Ordering::Less => 1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => -1,
        };
        Some(crate::text::ReadOnlySelectionState {
            direction,
            has_text,
            all_selected,
        })
    }

    /// Returns the currently selected read-only text (joined with `\n` across a selection scope),
    /// or `None` when the session is stale or nothing is selected.
    pub fn readonly_text_selected_text(&self, view: ViewId, session: u64) -> Option<String> {
        if self.readonly_text_selection_session(view).ok()? != Some(session) {
            return None;
        }
        let instance = self.instances.get(&view)?;
        let focus = instance.effective_focus()?;
        if instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope)
        {
            let labels = instance.selection_scope_labels(focus);
            let mut parts = Vec::new();
            for label_id in labels {
                if let Ok(text_body) = instance
                    .scene
                    .body::<crate::styled_body::StyledBody<crate::text::Text>>(label_id)
                    && let Some(sel) = text_body.content.selection.as_ref()
                    && sel.selectable
                {
                    let snap = sel.snapshot();
                    if !snap.is_empty() {
                        parts.push(snap.selected_text().to_owned());
                    }
                }
            }
            return (!parts.is_empty()).then(|| parts.join("\n"));
        }
        let text_body = instance
            .scene
            .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            .ok()?;
        let sel = text_body.content.selection.as_ref()?;
        let snap = sel.snapshot();
        (!snap.is_empty()).then(|| snap.selected_text().to_owned())
    }

    /// Selects all text in the focused read-only label or selection scope.
    pub fn readonly_text_select_all(&mut self, view: ViewId, session: u64) -> Result<bool> {
        if self.readonly_text_selection_session(view)? != Some(session) {
            return Ok(false);
        }
        let (instance, state) = self.instance_and_state(view)?;
        let Some(focus) = instance.effective_focus() else {
            return Ok(false);
        };
        if instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope)
        {
            let labels = instance.selection_scope_labels(focus);
            let mut has_text = false;
            for label_id in labels {
                if let Ok(text_body) = instance
                    .scene
                    .body::<crate::styled_body::StyledBody<crate::text::Text>>(label_id)
                    && let Some(sel) = text_body.content.selection.as_ref()
                    && sel.selectable
                {
                    if !sel.state.borrow().text.is_empty() {
                        has_text = true;
                    }
                    if sel.select_all(Some(state)) {
                        instance.repaints.borrow_mut().invalidate(label_id);
                    }
                }
            }
            return Ok(has_text);
        }
        if let Ok(text_body) = instance
            .scene
            .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            && let Some(sel) = text_body.content.selection.as_ref()
            && sel.selectable
        {
            let has_text = !sel.state.borrow().text.is_empty();
            if sel.select_all(Some(state)) {
                instance.repaints.borrow_mut().invalidate(focus);
            }
            return Ok(has_text);
        }
        Ok(false)
    }

    /// Clears the selection in the focused read-only label or selection scope.
    pub fn readonly_text_clear_selection(&mut self, view: ViewId, session: u64) -> Result<bool> {
        if self.readonly_text_selection_session(view)? != Some(session) {
            return Ok(false);
        }
        let (instance, state) = self.instance_and_state(view)?;
        let Some(focus) = instance.effective_focus() else {
            return Ok(false);
        };
        if instance
            .bodies
            .get(&focus)
            .is_some_and(|b| b.selection_scope)
        {
            return Ok(instance.clear_selection_scope(focus, state));
        }
        if let Ok(text_body) = instance
            .scene
            .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            && let Some(sel) = text_body.content.selection.as_ref()
            && sel.selectable
            && sel.clear_selection(Some(state))
        {
            instance.repaints.borrow_mut().invalidate(focus);
            return Ok(true);
        }
        Ok(false)
    }

    /// Updates the focused read-only selection via a platform touch gesture (long-press word
    /// selection or anchor/head handle dragging).
    pub fn readonly_text_select_at(
        &mut self,
        view: ViewId,
        session: u64,
        position: crate::layout::Origin,
        op: crate::text::ReadOnlySelectionOp,
    ) -> Result<bool> {
        if self.readonly_text_selection_session(view)? != Some(session) {
            return Ok(false);
        }
        self.with_pointer_delivery(view, |delivery| {
            let Some(focus) = delivery.instance.effective_focus() else {
                return Ok(false);
            };
            let is_scope = delivery
                .instance
                .bodies
                .get(&focus)
                .is_some_and(|b| b.selection_scope);
            if is_scope {
                match op {
                    crate::text::ReadOnlySelectionOp::Word => {
                        let hit = delivery.instance.pointer.frame.as_ref().and_then(|frame| {
                            let (leaf, recipients) = frame.hit(position)?;
                            if recipients.selection_scope != Some(focus)
                                || !frame.has_selectable_text(leaf)
                            {
                                return None;
                            }
                            let byte = frame.selectable_closest_caret(leaf, position)?;
                            Some((leaf, byte))
                        });
                        let Some((leaf, byte)) = hit else {
                            return Ok(false);
                        };
                        let range = {
                            let Ok(text_body) = delivery
                                .instance
                                .scene
                                .body::<crate::styled_body::StyledBody<crate::text::Text>>(
                                leaf,
                            ) else {
                                return Ok(false);
                            };
                            let Some(sel) = text_body.content.selection.as_ref() else {
                                return Ok(false);
                            };
                            let current = sel.state.borrow();
                            let text = current.text.as_str();
                            let clamped = text.floor_char_boundary(byte.min(text.len()));
                            crate::text::word_range_at(text, clamped)
                        };
                        if range.is_empty() {
                            return Ok(false);
                        }
                        delivery.instance.pointer.scope_anchor = Some((focus, leaf, range.start));
                        delivery.apply_scope_selection(focus, leaf, range.clone(), leaf, range);
                        return Ok(true);
                    }
                    crate::text::ReadOnlySelectionOp::Anchor
                    | crate::text::ReadOnlySelectionOp::Head => {
                        let target = delivery
                            .instance
                            .pointer
                            .frame
                            .as_ref()
                            .and_then(|frame| frame.scope_position_at(focus, position));
                        let Some((target_label, _, target_byte)) = target else {
                            return Ok(false);
                        };
                        let labels = delivery.instance.selection_scope_labels(focus);
                        let mut first: Option<(NodeId, usize, usize)> = None;
                        let mut last: Option<(NodeId, usize, usize)> = None;
                        for label_id in labels {
                            let Ok(text_body) = delivery
                                .instance
                                .scene
                                .body::<crate::styled_body::StyledBody<crate::text::Text>>(
                                label_id,
                            ) else {
                                continue;
                            };
                            let Some(sel) = text_body.content.selection.as_ref() else {
                                continue;
                            };
                            let st = sel.state.borrow();
                            if st.anchor != st.head {
                                if first.is_none() {
                                    first = Some((label_id, st.anchor, st.head));
                                }
                                last = Some((label_id, st.anchor, st.head));
                            }
                        }
                        let (Some((f_id, f_a, f_h)), Some((l_id, l_a, l_h))) = (first, last) else {
                            return Ok(false);
                        };
                        let (cur_anchor, cur_head) = if f_id == l_id {
                            ((f_id, f_a), (f_id, f_h))
                        } else if f_a <= f_h {
                            ((f_id, f_a), (l_id, l_h))
                        } else {
                            ((l_id, l_a), (f_id, f_h))
                        };
                        let (new_anchor, new_head) = match op {
                            crate::text::ReadOnlySelectionOp::Anchor => {
                                if (target_label, target_byte) == cur_head {
                                    return Ok(false);
                                }
                                ((target_label, target_byte), cur_head)
                            }
                            crate::text::ReadOnlySelectionOp::Head => {
                                if (target_label, target_byte) == cur_anchor {
                                    return Ok(false);
                                }
                                (cur_anchor, (target_label, target_byte))
                            }
                            crate::text::ReadOnlySelectionOp::Word => unreachable!(),
                        };
                        delivery.instance.pointer.scope_anchor =
                            Some((focus, new_anchor.0, new_anchor.1));
                        return Ok(delivery.apply_scope_selection(
                            focus,
                            new_anchor.0,
                            new_anchor.1..new_anchor.1,
                            new_head.0,
                            new_head.1..new_head.1,
                        ));
                    }
                }
            }
            let Some(byte) = delivery.instance.pointer.frame.as_ref().and_then(|frame| {
                if op == crate::text::ReadOnlySelectionOp::Word {
                    let (leaf, _) = frame.hit(position)?;
                    if leaf != focus {
                        return None;
                    }
                }
                frame.selectable_closest_caret(focus, position)
            }) else {
                return Ok(false);
            };
            let Ok(text_body) = delivery
                .instance
                .scene
                .body::<crate::styled_body::StyledBody<crate::text::Text>>(focus)
            else {
                return Ok(false);
            };
            let Some(sel) = text_body.content.selection.as_ref() else {
                return Ok(false);
            };
            let next_selection = {
                let current = sel.state.borrow();
                let text = current.text.as_str();
                let byte = text.floor_char_boundary(byte.min(text.len()));
                match op {
                    crate::text::ReadOnlySelectionOp::Word => {
                        let range = crate::text::word_range_at(text, byte);
                        if range.is_empty() {
                            return Ok(false);
                        }
                        crate::text::TextSelection {
                            anchor: range.start,
                            head: range.end,
                        }
                    }
                    crate::text::ReadOnlySelectionOp::Anchor => {
                        if current.anchor == current.head || byte == current.head {
                            return Ok(false);
                        }
                        crate::text::TextSelection {
                            anchor: byte,
                            head: current.head,
                        }
                    }
                    crate::text::ReadOnlySelectionOp::Head => {
                        if current.anchor == current.head || byte == current.anchor {
                            return Ok(false);
                        }
                        crate::text::TextSelection {
                            anchor: current.anchor,
                            head: byte,
                        }
                    }
                }
            };
            let changed = sel.set_selection(next_selection, Some(delivery.state));
            if changed {
                delivery.instance.repaints.borrow_mut().invalidate(focus);
            }
            Ok(changed || op == crate::text::ReadOnlySelectionOp::Word)
        })
    }

    pub(crate) fn focused_text_input_offset(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> Option<usize> {
        let instance = self.instances.get(&view)?;
        let state = self.state.try_borrow().ok()?;
        let input = state.read(instance.text_input_signal()?).ok()?;
        instance.pointer.frame.as_ref()?.text_input_offset(
            instance.effective_focus()?,
            input,
            position,
        )
    }

    /// Applies an edit to the focused input. Returns false when the view has no input target.
    pub fn dispatch_text_input(
        &mut self,
        view: ViewId,
        event: crate::text::TextInputEvent,
    ) -> Result<bool> {
        self.with_pointer_delivery(view, |delivery| {
            let Some(focus) = delivery.instance.effective_focus() else {
                return Ok(false);
            };
            let Some((handlers, mut cx)) = delivery.handlers(focus) else {
                return Ok(false);
            };
            let Some(binding) = handlers.text_input.as_ref() else {
                return Ok(false);
            };
            if let Some(handler) = handlers.text_input_handler.as_ref()
                && handler(&event, &mut cx)?
            {
                return Ok(true);
            }
            let input = binding.state;
            let mode = binding.mode;
            let ime_enabled = binding.ime_enabled.read_in(&cx)?;
            match event {
                crate::text::TextInputEvent::DeleteSurrounding { before, after } => {
                    if mode == crate::text::TextInputMode::Password || !ime_enabled {
                        return Ok(false);
                    }
                    cx.update_in_place(input, |s| s.delete_surrounding(before, after))??
                }
                crate::text::TextInputEvent::Commit(text) => {
                    cx.update_in_place(input, |s| s.commit(&text))?;
                }
                crate::text::TextInputEvent::Preedit(preedit) => {
                    if !preedit.text.is_empty() && !ime_enabled {
                        return Ok(false);
                    }
                    if let Some(selection) = preedit.selection {
                        selection.validate(&preedit.text)?;
                    }
                    cx.update_in_place(input, |s| s.replace_preedit(preedit))?;
                }
            }
            Ok(true)
        })
    }

    /// Runs the matching editor's software keyboard action after committing its preedit.
    pub fn dispatch_text_input_action(
        &mut self,
        view: ViewId,
        session: u64,
        action: TextInputAction,
    ) -> Result<bool> {
        self.with_pointer_delivery(view, |delivery| {
            if delivery.instance.focus_generation.get() != session {
                return Ok(false);
            }
            let Some(focus) = delivery.instance.effective_focus() else {
                return Ok(false);
            };
            let Some((handlers, mut cx)) = delivery.handlers(focus) else {
                return Ok(false);
            };
            let Some(input) = handlers.text_input.as_ref() else {
                return Ok(false);
            };
            let Some(handler) = handlers
                .text_input_action
                .as_ref()
                .filter(|handler| handler.action == action)
            else {
                return Ok(false);
            };
            if let Some(preedit_text) = cx
                .read(input.state)?
                .preedit()
                .map(|preedit| preedit.text.clone())
            {
                let handled = match handlers.text_input_handler.as_ref() {
                    Some(text_handler) => {
                        text_handler(&crate::text::TextInputEvent::Commit(preedit_text), &mut cx)?
                    }
                    None => false,
                };
                if !handled {
                    cx.update_in_place(input.state, TextInputState::finish_preedit)??;
                }
            }
            (handler.callback)(&mut cx)?;
            Ok(true)
        })
    }

    pub(crate) fn file_handle_drop_target(
        &self,
        view: ViewId,
        position: crate::layout::Origin,
    ) -> Option<NodeId> {
        self.instances
            .get(&view)?
            .hit_recipient(position, |r| r.file_handle_drop)
    }

    pub(crate) fn file_drop_hover(
        &mut self,
        view: ViewId,
        target: NodeId,
        hovered: bool,
    ) -> Result<()> {
        self.with_pointer_delivery(view, |delivery| {
            if let Some((handlers, mut cx)) = delivery.handlers(target)
                && let Some(handler) = &handlers.file_drop_hover
            {
                handler(hovered, &mut cx)?;
            }
            Ok(())
        })
    }

    pub(crate) fn drop_files(
        &mut self,
        view: ViewId,
        target: NodeId,
        paths: &[std::path::PathBuf],
    ) -> Result<bool> {
        self.with_pointer_delivery(view, |delivery| {
            if let Some((handlers, mut cx)) = delivery.handlers(target) {
                if let Some(handler) = &handlers.file_drop {
                    handler(paths, &mut cx)?;
                    return Ok(true);
                }
                if let Some(handler) = &handlers.file_handle_drop {
                    let files: Vec<_> = paths.iter().map(solor_io::FileHandle::from_path).collect();
                    handler(&files, &mut cx)?;
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    pub(crate) fn drop_file_handles(
        &mut self,
        view: ViewId,
        target: NodeId,
        files: &[solor_io::FileHandle],
    ) -> Result<bool> {
        self.with_pointer_delivery(view, |delivery| {
            if let Some((handlers, mut cx)) = delivery.handlers(target)
                && let Some(handler) = &handlers.file_handle_drop
            {
                handler(files, &mut cx)?;
                return Ok(true);
            }
            Ok(false)
        })
    }

    /// Enables or disables native resize and maximize actions for a mounted window.
    /// An explicit cursor style always applies, including on a fixed-size window.
    pub fn set_window_resizable(&mut self, view: ViewId, resizable: bool) -> Result<()> {
        self.with_pointer_delivery(view, |delivery| {
            let fixed = !resizable;
            if delivery.instance.pointer.fixed_size != fixed {
                delivery.instance.pointer.fixed_size = fixed;
                delivery.hover_changed()?;
            }
            Ok(())
        })
    }

    /// Returns the cursor for this mouse in the accepted view, or the default arrow outside it.
    /// While a mounted element holds pointer capture, its effective cursor takes precedence.
    pub fn pointer_cursor(&self, view: ViewId, pointer: PointerId) -> crate::style::Cursor {
        let Some(instance) = self.instances.get(&view) else {
            return crate::style::Cursor::Default;
        };
        if let Some(owner) = instance.pointer.capture(pointer)
            && instance.bodies.contains_key(&owner)
        {
            let captured_cursor = instance
                .pointer
                .frame
                .as_ref()
                .and_then(|frame| frame.node_cursor(owner))
                .or_else(|| {
                    let handlers = instance.bodies.get(&owner)?.handlers.as_deref()?;
                    match handlers.window_control(instance.pointer.fixed_size) {
                        Some(WindowControl::Resize(edge)) => {
                            Some(crate::style::Cursor::Resize(edge))
                        }
                        _ => None,
                    }
                });
            if let Some(cursor) = captured_cursor {
                return cursor;
            }
        }
        instance.pointer.hover.cursor(pointer)
    }

    /// Earliest time an idle host should record this view for pending updates or pointer feedback.
    /// A host rechecks this after input and after accepting a frame.
    pub fn next_redraw(&self, view: ViewId) -> Option<Instant> {
        let instance = self.instances.get(&view)?;
        let layout_pending = instance.scene.is_pending();
        if self.has_pending_bindings()
            || !instance.repaints.borrow().dirty.is_empty()
            || self
                .snapshot_after_layout
                .iter()
                .any(|(v, _, _)| *v == view)
            || instance.tracked_scroll.iter().any(|(&node, tracked)| {
                tracked.has_request() && (layout_pending || instance.scroll_metrics(node).is_some())
            })
            || instance.pointer.scroll_pending
            || instance.pointer.has_active_fling()
            || instance.lists.iter().any(|(path, list)| {
                list.dirty.get()
                    && (layout_pending
                        || instance
                            .nodes
                            .get(path)
                            .is_some_and(|&node| instance.scene.geometry(node).is_some()))
            })
        {
            return Some(Instant::now());
        }
        #[cfg(any(feature = "gif", feature = "webp"))]
        {
            instance
                .repaints
                .borrow()
                .image_deadlines
                .values()
                .copied()
                .min()
        }
        #[cfg(not(any(feature = "gif", feature = "webp")))]
        {
            None
        }
    }

    /// Makes this submission's snapshot authoritative for input. Active sequences whose
    /// recipients disappear from the accepted frame are canceled after the switch.
    pub fn accept_pointer_frame(&mut self, frame: PointerFrame) -> Result<()> {
        self.with_pointer_delivery(frame.view, |delivery| {
            let bodies = &delivery.instance.bodies;
            let router = &mut delivery.instance.pointer;
            let canceled: Vec<_> = router
                .presses
                .iter()
                .filter(|(_, presses)| {
                    presses.iter().any(|p| {
                        !frame.has_recipient(p.owner)
                            || !bodies
                                .get(&p.owner)
                                .is_some_and(|b| b.visible && !b.disabled && !b.inert)
                    })
                })
                .map(|(&id, _)| id)
                .collect();
            router.text_drags.retain(|_, drag| {
                let active_target = match drag.kind {
                    TextDragKind::Input => frame.has_text_field(drag.owner),
                    TextDragKind::ReadOnlyLabel => frame.has_selectable_text(drag.owner),
                    TextDragKind::SelectionScope { .. } => frame.has_selection_scope(drag.owner),
                };
                active_target
                    && bodies
                        .get(&drag.owner)
                        .is_some_and(|b| b.visible && !b.disabled && !b.inert)
            });
            router.range_clicks.retain(|_, rc| {
                frame.has_range_click(rc.owner)
                    && bodies
                        .get(&rc.owner)
                        .is_some_and(|b| b.visible && !b.disabled && !b.inert)
            });
            let changed = router
                .frame
                .as_ref()
                .is_none_or(|old| !old.same_hover_geometry(&frame));
            if frame.is_current(router) {
                router.scroll_pending = false;
            }
            router.frame = Some(frame);
            let result = delivery.cancel_ids(canceled);
            if changed {
                result.and(delivery.hover_changed())
            } else {
                result
            }
        })
    }

    /// Delivers host input against the view's accepted frame. Returns the native operation requested by this event.
    pub fn dispatch_pointer(
        &mut self,
        view: ViewId,
        input: PointerInput,
    ) -> Result<Option<WindowControl>> {
        self.route_pointer(view, input, None)
            .map(|(control, _)| control)
    }

    pub(crate) fn dispatch_embedded_scroll(
        &mut self,
        view: ViewId,
        sample: PointerSample,
        delta: ScrollDelta,
    ) -> Result<bool> {
        self.route_pointer(view, PointerInput::Scroll(sample, delta), None)
            .map(|(_, consumed)| consumed)
    }

    pub(crate) fn dispatch_embedded_pinch(
        &mut self,
        view: ViewId,
        sample: PointerSample,
        scale: f32,
        phase: PinchPhase,
    ) -> Result<bool> {
        self.route_pointer(
            view,
            PointerInput::Pinch {
                sample,
                scale,
                phase,
            },
            None,
        )
        .map(|(_, consumed)| consumed)
    }

    pub(crate) fn route_pointer(
        &mut self,
        view: ViewId,
        input: PointerInput,
        time: Option<Duration>,
    ) -> Result<(Option<WindowControl>, bool)> {
        self.with_pointer_delivery(view, |delivery| {
            delivery.sample_time = time;
            input.validate()?;
            if matches!(input, PointerInput::Scroll(_, d) if d == ScrollDelta::default()) {
                return Ok((None, false));
            }
            let router = &mut delivery.instance.pointer;
            router.hover.observe(input);
            delivery.sync_mouse_position()?;
            let hover = delivery.hover_changed();
            let routed = match input {
                PointerInput::Down(sample, button) => delivery.down(sample, button),
                PointerInput::Scroll(sample, delta) => {
                    return hover
                        .and(delivery.scroll(sample, delta))
                        .map(|remaining| (None, delta != remaining));
                }
                PointerInput::Pinch {
                    sample,
                    scale,
                    phase,
                } => delivery.pinch(sample, scale, phase).map(|()| None),
                PointerInput::Move(sample) => delivery.moved(sample).map(|()| None),
                PointerInput::Up(sample, button) => delivery.up(sample, button),
                PointerInput::Cancel(id) => delivery.cancel(id).map(|()| None),
                PointerInput::Leave(id)
                    if delivery.instance.pointer.capture(id).is_none()
                        && !delivery.instance.pointer.has_text_drag(id) =>
                {
                    delivery.cancel(id).map(|()| None)
                }
                PointerInput::Leave(_) => Ok(None),
            };
            hover
                .and(routed)
                .map(|control| (control, delivery.consumed))
        })
    }

    pub(crate) fn advance_touch_fling(
        &mut self,
        view: ViewId,
        now: std::time::Duration,
    ) -> Result<()> {
        if !self
            .instances
            .get(&view)
            .is_some_and(|instance| instance.pointer.has_active_fling())
        {
            return Ok(());
        }
        self.with_pointer_delivery(view, |delivery| delivery.advance_touch_fling(now))
    }

    /// Cancels every active pointer on view deactivation, even if a callback reports an error.
    pub fn cancel_pointers(&mut self, view: ViewId) -> Result<()> {
        self.with_pointer_delivery(view, |delivery| {
            let ids = delivery.instance.pointer.presses.keys().copied().collect();
            delivery.instance.pointer.text_drags.clear();
            delivery.instance.pointer.range_clicks.clear();
            delivery.instance.pointer.last_text_click = None;
            delivery.instance.pointer.scope_anchor = None;
            if let Some(tp) = delivery.instance.pointer.touch_pan.take() {
                let _ = delivery.invoke_touch_pan(
                    tp.owner,
                    TouchPanEvent {
                        sample: PointerSample {
                            id: tp.id,
                            kind: super::PointerKind::Touch,
                            position: tp.last,
                            modifiers: Default::default(),
                        },
                        phase: TouchPanPhase::Cancel,
                        start: tp.start,
                        delta: ScrollDelta::default(),
                    },
                );
            }
            delivery.instance.pointer.touch_scroll = None;
            delivery.instance.pointer.touch_fling = None;
            delivery.instance.pointer.touch_pinch.contacts.clear();
            delivery.instance.pointer.touch_pinch.pair = None;
            if let Some(active) = delivery.instance.pointer.active_pinch.take() {
                let _ = delivery.invoke_pinch(active.owner, active.last, 1.0, PinchPhase::Cancel);
            }
            delivery.instance.pointer.hover.clear();
            delivery.sync_mouse_position()?;
            delivery.hover_changed().and(delivery.cancel_ids(ids))
        })
    }
}
