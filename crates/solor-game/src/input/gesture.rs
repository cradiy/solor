use super::{Contact, GameInput, GamePointer};
use solor::{Pixels, layout::Origin};

/// A pointer gesture sampled in viewport-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameGesture {
    /// A single contact released within the drag threshold.
    Tap(GamePointer),
    /// Keep the world point under `from` anchored at `to` while scaling.
    PanZoom {
        /// Previous drag position or pinch midpoint.
        from: Origin,
        /// Current drag position or pinch midpoint.
        to: Origin,
        /// Relative magnification, one for a single pointer.
        scale: f32,
    },
}

/// A floating stick in viewport-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragStick {
    /// Initial contact position.
    pub center: Origin,
    /// Distance from the center at full deflection.
    pub radius: Pixels,
    /// Direction and speed after the radial dead zone, with positive Y down.
    pub vector: [f32; 2],
}

impl DragStick {
    /// Center of the handle, constrained to the stick's travel.
    pub fn knob(&self) -> Origin {
        Origin {
            x: self.center.x + self.radius * self.vector[0],
            y: self.center.y + self.radius * self.vector[1],
        }
    }
}

pub(super) struct DragBinding {
    index: usize,
    dead_zone: Pixels,
    radius: Pixels,
}

pub(super) enum Tracking {
    Single(f32),
    Shared { from: Origin, end: Option<Origin> },
    Superseded,
}

impl Tracking {
    fn shared(from: Origin) -> Self {
        Self::Shared { from, end: None }
    }

    pub(super) fn begin(contacts: &mut [Contact], action: usize, position: Origin) -> Self {
        let mut partner = None;
        for contact in contacts {
            if contact.action != action {
                continue;
            }
            let p = &contact.pointer;
            let state = &mut contact.tracking;
            if p.released {
                *state = Self::Superseded;
            } else if partner.is_some() {
                // An extra finger must not reset a pinch already in progress.
                return Self::shared(position);
            } else {
                partner = Some((p.position, state));
            }
        }
        if let Some((at, state)) = partner {
            *state = Self::shared(at);
            Self::shared(position)
        } else {
            Self::Single(0.)
        }
    }

    pub(super) fn lift(contacts: &mut [Contact], action: usize) {
        let mut pair = contacts
            .iter_mut()
            .filter_map(|contact| match &mut contact.tracking {
                Self::Shared { end, .. } if contact.action == action => {
                    Some((&contact.pointer, end))
                }
                _ => None,
            });
        if let (Some((a, a_end)), Some((b, b_end))) = (pair.next(), pair.next())
            && (a.released || b.released)
        {
            a_end.get_or_insert(a.position);
            b_end.get_or_insert(b.position);
        }
    }

    pub(super) fn finish_step(&mut self, p: &GamePointer) {
        *self = match self {
            Self::Single(_) => Self::Single(p.max_distance_sq),
            _ => Self::shared(p.position),
        };
    }
}

impl<A: Eq> GameInput<A> {
    pub(crate) fn configure_drag_stick(&mut self, action: A, dead_zone: Pixels, radius: Pixels) {
        let index = self.action_index(action);
        self.drag_sticks.retain(|binding| binding.index != index);
        if dead_zone.is_extent() && radius.is_extent() && radius > dead_zone {
            self.drag_sticks.push(DragBinding {
                index,
                dead_zone,
                radius,
            });
        }
    }

    /// Samples the oldest active pointer bound to a [drag stick](crate::GameView::drag_stick).
    /// The stick appears once the contact leaves its dead zone and remains visible
    /// until release or cancellation, even when it returns to the center.
    pub fn drag_stick(&self, action: A) -> Option<DragStick> {
        self.sample_drag_stick(&action)
    }

    pub(super) fn sample_drag_stick(&self, action: &A) -> Option<DragStick> {
        if self.pointers.is_empty() || self.drag_sticks.is_empty() {
            return None;
        }
        let index = self.button_index(action)?;
        let binding = self.drag_sticks.iter().find(|b| b.index == index)?;
        let p = &self
            .pointers
            .iter()
            .find(|c| c.action == index && !c.pointer.released)?
            .pointer;
        let dead = binding.dead_zone.get();
        if p.max_distance_sq <= dead * dead {
            return None;
        }
        let x = (p.position.x - p.start.x).get();
        let y = (p.position.y - p.start.y).get();
        let length = x.hypot(y);
        let vector = if length > dead {
            let speed = ((length - dead) / (binding.radius.get() - dead)).min(1.);
            [x * speed / length, y * speed / length]
        } else {
            [0.; 2]
        };
        Some(DragStick {
            center: p.start,
            radius: binding.radius,
            vector,
        })
    }

    /// Samples the latest gesture for an action. Crossing the drag threshold
    /// includes movement since the press. A pinch uses the first two contacts
    /// and continues as a drag when one lifts.
    pub fn gesture(&self, action: A, drag_threshold: Pixels) -> Option<GameGesture> {
        let index = self.button_index(&action)?;
        let mut contacts = self.pointers.iter().filter(|contact| {
            contact.action == index && !matches!(contact.tracking, Tracking::Superseded)
        });
        let first = contacts.next()?;
        if let Some(second) = contacts.next() {
            return Some(pinch(first, second));
        }
        let p = &first.pointer;
        let mut from = p.previous;
        if let Tracking::Single(previous) = first.tracking {
            let threshold = drag_threshold.get().max(0.).powi(2);
            if p.max_distance_sq <= threshold {
                return p.released.then_some(GameGesture::Tap(*p));
            }
            if previous <= threshold {
                from = p.start;
            }
        }
        Some(GameGesture::PanZoom {
            from,
            to: p.position,
            scale: 1.,
        })
    }
}

fn pinch(a: &Contact, b: &Contact) -> GameGesture {
    let sample = |contact: &Contact| {
        let p = &contact.pointer;
        match contact.tracking {
            Tracking::Shared { from, end } => (from, end.unwrap_or(p.position), p.position),
            _ => (p.previous, p.position, p.position),
        }
    };
    let (a0, a1, at) = sample(a);
    let (b0, b1, bt) = sample(b);
    let span = |a: Origin, b: Origin| (a.x - b.x).get().hypot((a.y - b.y).get());
    let before = span(a0, b0);
    let after = span(a1, b1);
    // Once a finger lifts, remaining movement only translates the pair.
    GameGesture::PanZoom {
        from: Origin {
            x: (a0.x + b0.x) * 0.5,
            y: (a0.y + b0.y) * 0.5,
        },
        to: Origin {
            x: (a1.x + b1.x) * 0.5 + (at.x - a1.x) + (bt.x - b1.x),
            y: (a1.y + b1.y) * 0.5 + (at.y - a1.y) + (bt.y - b1.y),
        },
        scale: if before > 0. && after > 0. {
            after / before
        } else {
            1.
        },
    }
}
