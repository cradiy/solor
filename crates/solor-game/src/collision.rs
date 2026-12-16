use solor::{
    layout::{Origin, Size},
    px,
};

mod tracker;
pub use tracker::{ContactEvent, ContactTracker};

/// An axis-aligned world rectangle moving linearly during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitbox {
    start: Origin,
    end: Origin,
    size: Size,
    groups: u32,
    mask: u32,
}

/// First contact between two hitboxes during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Fraction of the step in `0..=1`. An initial overlap has time zero.
    pub time: f32,
    /// Signs pointing away from the second box on each blocking axis.
    /// Both axes are set on a corner hit and neither on an initial overlap.
    pub normal: [i8; 2],
}

struct Interval {
    enter: Contact,
    exit: f64,
}

impl Hitbox {
    /// Creates a stationary rectangle in group `1` that accepts all groups.
    pub fn new(origin: Origin, size: Size) -> Self {
        Self {
            start: origin,
            end: origin,
            size,
            groups: 1,
            mask: u32::MAX,
        }
    }

    /// Sets the groups this box belongs to. Each bit represents one group.
    pub const fn belongs_to(mut self, groups: u32) -> Self {
        self.groups = groups;
        self
    }

    /// Sets the groups this box accepts, e.g. `PLAYER | TERRAIN`.
    /// Each box must accept at least one group of the other. Zero disables contacts.
    pub const fn collides_with(mut self, mask: u32) -> Self {
        self.mask = mask;
        self
    }

    /// Sets the total displacement from the start of this step.
    pub fn moving_by(mut self, delta: Origin) -> Self {
        self.end = Origin {
            x: self.start.x + delta.x,
            y: self.start.y + delta.y,
        };
        self
    }

    /// Tests relative motion, including crossings between sampled positions.
    /// Empty or non-finite boxes, tangential motion and separating edges do not collide.
    pub fn contact(self, other: Self) -> Option<Contact> {
        if !self.valid() || !other.valid() {
            return None;
        }
        Some(self.sweep(&other)?.enter)
    }

    fn valid(self) -> bool {
        self.size.width > px(0.)
            && self.size.height > px(0.)
            && [
                self.start.x,
                self.start.y,
                self.end.x,
                self.end.y,
                self.size.width,
                self.size.height,
            ]
            .into_iter()
            .all(|v| v.get().is_finite())
    }

    fn sweep(&self, other: &Self) -> Option<Interval> {
        if self.mask & other.groups == 0 || other.mask & self.groups == 0 {
            return None;
        }
        // Intersect the open intervals during which the projections overlap.
        // Equal entry and exit times describe a graze, not a corner impact.
        let axis = |start, end, size, other_start, other_end, other_size| {
            let gap = f64::from(other_start) - f64::from(start);
            let speed = (f64::from(end) - f64::from(start))
                - (f64::from(other_end) - f64::from(other_start));
            let near = gap - f64::from(size);
            let far = gap + f64::from(other_size);
            if speed > 0. {
                Some((near / speed, far / speed, -1))
            } else if speed < 0. {
                Some((far / speed, near / speed, 1))
            } else {
                (near < 0. && far > 0.).then_some((f64::NEG_INFINITY, f64::INFINITY, 0))
            }
        };
        let (x, exit_x, nx) = axis(
            self.start.x,
            self.end.x,
            self.size.width,
            other.start.x,
            other.end.x,
            other.size.width,
        )?;
        let (y, exit_y, ny) = axis(
            self.start.y,
            self.end.y,
            self.size.height,
            other.start.y,
            other.end.y,
            other.size.height,
        )?;
        let entry = x.max(y);
        let exit = exit_x.min(exit_y);
        if entry > 1. || entry.max(0.) >= exit {
            return None;
        }
        Some(Interval {
            enter: Contact {
                time: if entry > 0. { entry as f32 } else { 0. },
                normal: [
                    if x == entry && x >= 0. { nx } else { 0 },
                    if y == entry && y >= 0. { ny } else { 0 },
                ],
            },
            exit,
        })
    }
}

/// A reusable sweep-and-prune index for one simulation step. IDs belong to the game.
pub struct CollisionIndex<Id> {
    boxes: Vec<(Id, Hitbox)>,
    spans: Vec<Span>,
    axis: usize,
}

struct Span {
    index: usize,
    min: [f64; 2],
    max: [f64; 2],
}

impl<Id> Default for CollisionIndex<Id> {
    fn default() -> Self {
        Self {
            boxes: Vec::new(),
            spans: Vec::new(),
            axis: 0,
        }
    }
}

impl<Id: Copy> CollisionIndex<Id> {
    /// Replaces the snapshot while reusing its storage. Supply one entry per
    /// object with a unique ID. Empty or non-finite hitboxes are skipped.
    pub fn rebuild(&mut self, bodies: impl IntoIterator<Item = (Id, Hitbox)>) {
        self.boxes.clear();
        self.spans.clear();
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut total = [0.; 2];
        for (id, body) in bodies {
            if body.groups == 0 || body.mask == 0 || !body.valid() {
                continue;
            }
            let min = [
                f64::from(body.start.x.min(body.end.x)),
                f64::from(body.start.y.min(body.end.y)),
            ];
            let max = [
                f64::from(body.start.x.max(body.end.x)) + f64::from(body.size.width),
                f64::from(body.start.y.max(body.end.y)) + f64::from(body.size.height),
            ];
            for d in 0..2 {
                lo[d] = lo[d].min(min[d]);
                hi[d] = hi[d].max(max[d]);
                total[d] += max[d] - min[d];
            }
            self.spans.push(Span {
                index: self.boxes.len(),
                min,
                max,
            });
            self.boxes.push((id, body));
        }
        if self.spans.len() < 2 {
            return;
        }
        // Prefer the axis with less total coverage relative to its world span.
        self.axis = usize::from(total[1] * (hi[0] - lo[0]) < total[0] * (hi[1] - lo[1]));
        let axis = self.axis;
        self.spans.sort_unstable_by(|a, b| {
            a.min[axis]
                .total_cmp(&b.min[axis])
                .then(a.index.cmp(&b.index))
        });
    }

    /// Yields each colliding pair once, with the first supplied ID first.
    /// The traversal is spatial, not ordered by time of impact.
    pub fn contacts(&self) -> impl Iterator<Item = (Id, Id, Contact)> + '_ {
        self.intervals().map(|(a, b, hit)| (a, b, hit.enter))
    }

    fn intervals(&self) -> impl Iterator<Item = (Id, Id, Interval)> + '_ {
        let axis = self.axis;
        let cross = 1 - axis;
        self.spans.iter().enumerate().flat_map(move |(i, a)| {
            self.spans[i + 1..]
                .iter()
                .take_while(move |b| b.min[axis] <= a.max[axis])
                .filter_map(move |b| {
                    if a.max[cross] < b.min[cross] || b.max[cross] < a.min[cross] {
                        return None;
                    }
                    let (first, lhs) = &self.boxes[a.index.min(b.index)];
                    let (second, rhs) = &self.boxes[a.index.max(b.index)];
                    Some((*first, *second, lhs.sweep(rhs)?))
                })
        })
    }
}
