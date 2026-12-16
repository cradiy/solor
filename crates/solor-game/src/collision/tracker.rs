use super::{CollisionIndex, Contact};
use std::{collections::HashMap, hash::Hash};

/// A change in contact between two objects during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContactEvent {
    /// The pair first touched, or already overlapped when tracking began.
    Enter(Contact),
    /// The pair remained in contact throughout this step.
    Stay,
    /// The pair separated, disappeared or stopped matching collision groups.
    Exit {
        /// Fraction of the step at separation. Missing pairs leave at time zero.
        time: f32,
    },
}

impl ContactEvent {
    /// Fraction of the simulation step, with continuing contacts at time zero.
    pub fn time(self) -> f32 {
        match self {
            Self::Enter(contact) => contact.time,
            Self::Stay => 0.,
            Self::Exit { time } => time,
        }
    }
}

/// Tracks contacts across successive index snapshots using stable object IDs.
/// Use a new ID when replacing an object between steps.
pub struct ContactTracker<Id> {
    active: HashMap<(Id, Id), bool>,
    events: Vec<(Id, Id, ContactEvent)>,
}

impl<Id> Default for ContactTracker<Id> {
    fn default() -> Self {
        Self {
            active: HashMap::new(),
            events: Vec::new(),
        }
    }
}

impl<Id: Copy + Ord + Hash> ContactTracker<Id> {
    /// Call once per simulation step after rebuilding the index. Events are ordered
    /// by time, then by ascending ID pair. Enter normals refer to the smaller ID.
    /// A pass through a box produces both enter and exit in this step.
    /// History advances even if the caller stops reading events early.
    pub fn update<'a>(
        &'a mut self,
        index: &CollisionIndex<Id>,
    ) -> impl Iterator<Item = (Id, Id, ContactEvent)> + use<'a, Id> {
        use ContactEvent::{Enter, Exit, Stay};

        for (mut a, mut b, mut hit) in index.intervals() {
            if a > b {
                std::mem::swap(&mut a, &mut b);
                hit.enter.normal = hit.enter.normal.map(|v| -v);
            }
            let leaving = hit.exit <= 1.;
            let was_active = if leaving {
                self.active.remove(&(a, b)).is_some()
            } else {
                self.active.insert((a, b), true).is_some()
            };

            if !was_active || hit.enter.time > 0. {
                // A discontinuous move can break contact before the pair meets again.
                if was_active {
                    self.events.push((a, b, Exit { time: 0. }));
                }
                self.events.push((a, b, Enter(hit.enter)));
            } else if !leaving {
                self.events.push((a, b, Stay));
            }
            if leaving {
                let time = hit.exit as f32;
                self.events.push((a, b, Exit { time }));
            }
        }

        // Only pairs still touching at the end of this step were marked above.
        self.active.retain(|&(a, b), seen| {
            if !*seen {
                self.events.push((a, b, Exit { time: 0. }));
            }
            std::mem::take(seen)
        });
        self.events.sort_unstable_by(|a, b| {
            a.2.time()
                .total_cmp(&b.2.time())
                .then_with(|| (a.0, a.1).cmp(&(b.0, b.1)))
                .then_with(|| matches!(a.2, Exit { .. }).cmp(&matches!(b.2, Exit { .. })))
        });
        self.events.drain(..)
    }
}
