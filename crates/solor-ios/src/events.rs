//! Touch and Apple Pencil pointer tracking for UIKit touch streams.
use solor::{
    layout::Origin,
    pointer::{Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
};
use std::collections::HashMap;

/// Input device classification mapped from `UITouchType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchKind {
    /// Direct or indirect finger touch.
    Touch,
    /// Apple Pencil / stylus contact.
    Pen,
}

impl TouchKind {
    fn pointer_kind(self) -> PointerKind {
        match self {
            Self::Touch => PointerKind::Touch,
            Self::Pen => PointerKind::Pen,
        }
    }
}

/// Lifecycle phase of a UIKit touch callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchPhase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// Maps live `UITouch` object addresses to monotonic [`PointerId`] values.
#[derive(Default)]
pub(crate) struct TouchTracker {
    next_id: u64,
    active: HashMap<usize, PointerId>,
}

impl TouchTracker {
    /// Processes one touch contact transition and returns the normalized Solor pointer input.
    pub(crate) fn handle(
        &mut self,
        touch_key: usize,
        phase: TouchPhase,
        kind: TouchKind,
        x: f64,
        y: f64,
    ) -> Option<PointerInput> {
        let position = Origin {
            x: px(sanitize_coord(x)),
            y: px(sanitize_coord(y)),
        };
        match phase {
            TouchPhase::Began => {
                let id = *self.active.entry(touch_key).or_insert_with(|| {
                    self.next_id = self.next_id.wrapping_add(1).max(1);
                    PointerId(self.next_id)
                });
                let sample = PointerSample {
                    id,
                    kind: kind.pointer_kind(),
                    position,
                    modifiers: Modifiers::default(),
                };
                Some(PointerInput::Down(sample, PointerButton::Primary))
            }
            TouchPhase::Moved => {
                let id = *self.active.get(&touch_key)?;
                let sample = PointerSample {
                    id,
                    kind: kind.pointer_kind(),
                    position,
                    modifiers: Modifiers::default(),
                };
                Some(PointerInput::Move(sample))
            }
            TouchPhase::Ended => {
                let id = self.active.remove(&touch_key)?;
                let sample = PointerSample {
                    id,
                    kind: kind.pointer_kind(),
                    position,
                    modifiers: Modifiers::default(),
                };
                Some(PointerInput::Up(sample, PointerButton::Primary))
            }
            TouchPhase::Cancelled => {
                let id = self.active.remove(&touch_key)?;
                Some(PointerInput::Cancel(id))
            }
        }
    }

    /// Cancels all active touches, e.g. when the scene resigns active status.
    pub(crate) fn cancel_all(&mut self) -> Vec<PointerInput> {
        let mut ids: Vec<PointerId> = self.active.drain().map(|(_, id)| id).collect();
        ids.sort_by_key(|id| id.0);
        ids.into_iter().map(PointerInput::Cancel).collect()
    }

    /// Returns the number of currently tracked active touch contacts.
    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.active.len()
    }
}

fn sanitize_coord(value: f64) -> f32 {
    if value.is_finite() { value as f32 } else { 0.0 }
}

#[cfg(test)]
#[path = "../tests/unit/events.rs"]
mod tests;
