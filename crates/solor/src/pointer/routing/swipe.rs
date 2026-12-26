use super::{
    Delivery, MotionSamples, PointerId, PointerRouter, PointerSample, Recipients, TouchPanEvent,
    TouchPanPhase, TouchPanResponse,
};
use crate::{BackEvent, Instance, Instant, NodeId, PageDrag, Result, ScrollAxis, layout::Size};

const DRAG_SLOP: f32 = 12.;
const FLICK_SPEED: f32 = 600.;

pub(super) struct Swipe {
    owner: NodeId,
    child_pending: bool,
    size: Size,
    start_direction: PageDrag,
    started: Instant,
    samples: MotionSamples,
    claimed: bool,
}

impl PageDrag {
    fn accepts_start(self, x: f32, y: f32) -> bool {
        let horizontal = x.abs() > y.abs() * 1.5;
        let vertical = y.abs() > x.abs() * 1.5;
        match self {
            Self::Right => horizontal && x > 0.,
            Self::Left => horizontal && x < 0.,
            Self::Up => vertical && y < 0.,
            Self::Down => vertical && y > 0.,
            Self::Horizontal => horizontal,
            Self::Vertical => vertical,
            Self::Free => true,
        }
    }
}

impl Instance {
    fn back_candidate(
        &self,
        mut owner: NodeId,
        leaf: NodeId,
        hit: Recipients,
    ) -> Option<(NodeId, PageDrag)> {
        let frame = self.pointer.frame.as_ref()?;
        if self.back.nodes.is_empty()
            || hit.focus.is_some()
            || hit.context_menu.is_some()
            || hit.selection_scope.is_some()
            || frame.has_selectable_text(leaf)
            || frame.has_range_click(leaf)
        {
            return None;
        }
        if let Some(pointer) = hit.pointer {
            // A list row may be tapped, but a drag must cancel its pending click.
            let handlers = self.bodies.get(&pointer)?.handlers.as_ref()?;
            if hit.scroll.is_none() || handlers.click.is_none() || handlers.moved.is_some() {
                return None;
            }
        }
        let mut direction = loop {
            if let Some(handlers) = &self.bodies.get(&owner)?.handlers {
                if handlers.touch_pan_exclude {
                    return None;
                }
                if let Some(back) = &handlers.back {
                    break back.swipe?;
                }
            }
            owner = self.scene.parent(owner).ok()??;
        };
        // Nested viewports can reserve different axes for the same contact.
        let first = hit.scroll.and_then(|id| frame.scroll_target(id));
        for scroll in std::iter::successors(first, |id| frame.scroll_parent(*id)) {
            let body = self.bodies.get(&scroll)?;
            let axes = body.scroll_axes;
            let axis = match (axes.x, axes.y) {
                (true, true) => return None,
                (true, false) => ScrollAxis::Horizontal,
                (false, true) => ScrollAxis::Vertical,
                (false, false) if self.list_handles.contains_key(&scroll) => ScrollAxis::Vertical,
                (false, false) => return None,
            };
            use PageDrag::*;
            direction = match (axis, direction) {
                (ScrollAxis::Horizontal, Left | Right | Horizontal)
                | (ScrollAxis::Vertical, Up | Down | Vertical) => return None,
                (ScrollAxis::Horizontal, Free) => Vertical,
                (ScrollAxis::Vertical, Free) => Horizontal,
                _ => direction,
            };
        }
        Some((owner, direction))
    }
}

impl PointerRouter {
    pub(crate) fn interrupt_back_swipe(&mut self, event: BackEvent) -> Option<PointerId> {
        let swipe = self.back_swipe.as_ref()?;
        if swipe.claimed && event == BackEvent::Committed {
            // The system can finish this preview directly. Its touch release is now stale.
            self.touch_pan = None;
            self.back_swipe = None;
            return None;
        }
        Some(self.touch_pan?.id)
    }
}

impl Delivery<'_> {
    pub(super) fn touch_pan_target(&mut self, sample: PointerSample) -> Result<Option<NodeId>> {
        let instance = &self.instance;
        let Some((leaf, hit)) = instance
            .pointer
            .frame
            .as_ref()
            .and_then(|frame| frame.hit_for_kind(sample.position, sample.kind))
        else {
            return Ok(None);
        };
        let Some(owner) = hit.touch_pan else {
            return Ok(None);
        };
        if instance.bodies.get(&leaf).is_none_or(|b| b.inert) {
            return Ok(None);
        }
        let custom = instance
            .bodies
            .get(&owner)
            .and_then(|b| b.handlers.as_ref())
            .is_some_and(|h| h.touch_pan.is_some());
        if let Some((host, start_direction)) = instance.back_candidate(owner, leaf, hit)
            && instance.can_swipe_back(host, self.state)?
        {
            let size = self.event(host, sample, None)?.bounds().size;
            if size.width.get() > 0. && size.height.get() > 0. {
                self.instance.pointer.back_swipe = Some(Swipe {
                    owner: host,
                    child_pending: custom,
                    size,
                    start_direction,
                    started: Instant::now(),
                    samples: MotionSamples::new(
                        sample.position,
                        self.sample_time.unwrap_or_default(),
                    ),
                    claimed: false,
                });
                return Ok(Some(owner));
            }
        }
        Ok(custom.then_some(owner))
    }

    pub(super) fn invoke_touch_pan(
        &mut self,
        owner: NodeId,
        event: TouchPanEvent,
    ) -> Result<TouchPanResponse> {
        use TouchPanResponse::{Claim, Ignore, Pending};
        let Some(mut swipe) = self.instance.pointer.back_swipe.take() else {
            return self.invoke_custom_pan(owner, event);
        };
        if swipe.child_pending {
            let response = self.invoke_custom_pan(owner, event)?;
            if response == Claim
                || matches!(event.phase, TouchPanPhase::End | TouchPanPhase::Cancel)
            {
                return Ok(response);
            }
            swipe.child_pending = response == Pending;
        }
        if event.phase == TouchPanPhase::Cancel {
            if swipe.claimed {
                self.back_events[0] = Some(BackEvent::Cancelled);
            }
            return Ok(Ignore);
        }
        let pos = event.sample.position;
        let dx = (pos.x - event.start.x).get();
        let dy = (pos.y - event.start.y).get();
        let now = self.sample_time.unwrap_or_else(|| swipe.started.elapsed());
        if !swipe.claimed {
            if event.phase == TouchPanPhase::End {
                return Ok(Ignore);
            }
            let distance = dx.hypot(dy);
            if distance >= super::TOUCH_SCROLL_SLOP_PX
                && !swipe.start_direction.accepts_start(dx, dy)
            {
                return Ok(if swipe.child_pending { Pending } else { Ignore });
            }
            if distance < DRAG_SLOP || swipe.child_pending {
                self.instance.pointer.back_swipe = Some(swipe);
                return Ok(Pending);
            }
            if !self.instance.can_swipe_back(swipe.owner, self.state)? {
                return Ok(Ignore);
            }
            swipe.claimed = true;
            self.back_events[0] = Some(BackEvent::Started { edge: None });
        }
        let u = dx / swipe.size.width.get();
        let v = dy / swipe.size.height.get();
        // Extending along this ray to progress 1 moves the entire page off screen.
        let extent = u.abs().max(v.abs());
        self.back_drag = Some(crate::back::BackDrag {
            offset: crate::layout::Origin {
                x: crate::px(dx),
                y: crate::px(dy),
            },
            direction: if extent > 0. {
                [u / extent, v / extent]
            } else {
                [0., 0.]
            },
        });
        let progress = extent.min(1.);
        let update = Some(BackEvent::Progress { progress });
        if event.phase == TouchPanPhase::End {
            let [vx, vy] = swipe.samples.velocity(now);
            let distance = dx.hypot(dy);
            let speed = (dx * vx + dy * vy) / distance.max(1.);
            let commit = distance >= DRAG_SLOP
                && speed > -FLICK_SPEED
                && (progress >= 1. / 3. || (distance >= 3. * DRAG_SLOP && speed >= FLICK_SPEED));
            self.back_events = [
                update,
                Some(if commit {
                    BackEvent::Committed
                } else {
                    BackEvent::Cancelled
                }),
            ];
        } else {
            swipe.samples.record(pos, now);
            self.back_events[1] = update;
            self.instance.pointer.back_swipe = Some(swipe);
        }
        Ok(Claim)
    }
}
