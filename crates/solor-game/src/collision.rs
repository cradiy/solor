use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
};

mod circle;
mod query;
mod tracker;
pub use tracker::{ContactEvent, ContactTracker};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Rect(Size),
    Circle(Pixels),
}

fn coordinates(point: Origin) -> [f64; 2] {
    [point.x.into(), point.y.into()]
}

fn difference(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn rect_distance_sq([x, y]: [f64; 2], min: [f64; 2], max: [f64; 2]) -> f64 {
    let dx = x - x.clamp(min[0], max[0]);
    let dy = y - y.clamp(min[1], max[1]);
    dx * dx + dy * dy
}

/// A world-space rectangle or circle moving linearly during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitbox {
    start: Origin,
    delta: Origin,
    shape: Shape,
    groups: u32,
    mask: u32,
}

/// First contact along a motion or ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// Fraction of the step or ray in `0..=1`. An initial overlap has time zero.
    pub time: f32,
    /// Points from the second shape toward the first. Curved surfaces return
    /// a unit normal. Rectangle corners mark both blocking axes with ±1.
    /// Overlapping rectangles and concentric circles return zero.
    pub normal: [f32; 2],
}

struct Interval {
    entry: f64,
    exit: f64,
    normal: [f32; 2],
}

impl Hitbox {
    /// Creates a stationary rectangle in group `1` that accepts all groups.
    pub fn new(origin: Origin, size: Size) -> Self {
        Self::stationary(origin, Shape::Rect(size))
    }

    /// Creates a stationary circle in group `1` that accepts all groups.
    pub fn circle(center: Origin, radius: Pixels) -> Self {
        Self::stationary(center, Shape::Circle(radius))
    }

    fn stationary(start: Origin, shape: Shape) -> Self {
        Self {
            start,
            delta: Origin::default(),
            shape,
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
        self.delta = delta;
        self
    }

    /// Tests relative motion, including crossings between sampled positions.
    /// Empty or non-finite boxes, tangential motion and separating edges do not collide.
    pub fn contact(self, other: Self) -> Option<Contact> {
        if !self.valid() || !other.valid() {
            return None;
        }
        Some(self.sweep(&other)?.contact())
    }

    fn valid(self) -> bool {
        let positive = |v: Pixels| v > px(0.) && v.get().is_finite();
        let valid_size = match self.shape {
            Shape::Rect(size) => positive(size.width) && positive(size.height),
            Shape::Circle(radius) => positive(radius),
        };
        valid_size
            && [self.start.x, self.start.y, self.delta.x, self.delta.y]
                .into_iter()
                .all(|v| v.get().is_finite())
    }

    fn end(&self) -> [f64; 2] {
        let [x, y] = coordinates(self.start);
        [x + f64::from(self.delta.x), y + f64::from(self.delta.y)]
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let [x, y] = coordinates(self.start);
        let [u, v] = self.end();
        let (left, top, right, bottom) = match self.shape {
            Shape::Rect(size) => (0., 0., f64::from(size.width), f64::from(size.height)),
            Shape::Circle(radius) => {
                let r = f64::from(radius);
                (-r, -r, r, r)
            }
        };
        (
            [x.min(u) + left, y.min(v) + top],
            [x.max(u) + right, y.max(v) + bottom],
        )
    }

    fn sweep(&self, other: &Self) -> Option<Interval> {
        if self.mask & other.groups == 0 || other.mask & self.groups == 0 {
            return None;
        }
        let offset = difference(coordinates(self.start), coordinates(other.start));
        let delta = difference(coordinates(self.delta), coordinates(other.delta));
        match (self.shape, other.shape) {
            (Shape::Rect(a), Shape::Rect(b)) => Interval::rect(offset, delta, a, b),
            (Shape::Circle(a), Shape::Circle(b)) => {
                Interval::disk(offset, delta, f64::from(a) + f64::from(b))
            }
            (Shape::Circle(r), Shape::Rect(size)) => Interval::circle_rect(offset, delta, r, size),
            (Shape::Rect(size), Shape::Circle(r)) => {
                let mut hit =
                    Interval::circle_rect(offset.map(|x| -x), delta.map(|v| -v), r, size)?;
                hit.normal = hit.normal.map(|v| -v);
                Some(hit)
            }
        }
    }
}

impl Interval {
    fn contact(&self) -> Contact {
        Contact {
            time: self.entry as f32,
            normal: self.normal,
        }
    }

    fn rect(offset: [f64; 2], delta: [f64; 2], a: Size, b: Size) -> Option<Self> {
        // Intersect the open intervals during which the projections overlap.
        // Equal entry and exit times describe a graze, not a corner impact.
        let axis = |k: usize, size: Pixels, other: Pixels| {
            let speed = delta[k];
            let near = -offset[k] - f64::from(size);
            let far = f64::from(other) - offset[k];
            if speed > 0. {
                Some((near / speed, far / speed, -1.))
            } else if speed < 0. {
                Some((far / speed, near / speed, 1.))
            } else {
                (near < 0. && far > 0.).then_some((f64::NEG_INFINITY, f64::INFINITY, 0.))
            }
        };
        let (x, exit_x, nx) = axis(0, a.width, b.width)?;
        let (y, exit_y, ny) = axis(1, a.height, b.height)?;
        let entry = x.max(y);
        let exit = exit_x.min(exit_y);
        if entry > 1. || entry.max(0.) >= exit {
            return None;
        }
        Some(Self {
            entry: if entry > 0. { entry } else { 0. },
            exit,
            normal: [
                if x == entry && x >= 0. { nx } else { 0. },
                if y == entry && y >= 0. { ny } else { 0. },
            ],
        })
    }
}

/// A reusable sweep-and-prune index for one simulation step. IDs belong to the game.
pub struct CollisionIndex<Id> {
    boxes: Vec<(Id, Hitbox)>,
    spans: Vec<Span>,
    axis: usize,
    blocks: Vec<Block>,
}

const BLOCK_SIZE: usize = 32;

struct Block {
    end: f64,
    prefix_end: f64,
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
            blocks: Vec::new(),
        }
    }
}

impl<Id: Copy> CollisionIndex<Id> {
    /// Replaces the snapshot while reusing its storage. Supply one entry per
    /// object with a unique ID. Empty, non-finite and disabled boxes (zero group
    /// or mask) are excluded from both contacts and spatial queries.
    pub fn rebuild(&mut self, bodies: impl IntoIterator<Item = (Id, Hitbox)>) {
        self.boxes.clear();
        self.spans.clear();
        self.blocks.clear();
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut total = [0.; 2];
        for (id, body) in bodies {
            if body.groups == 0 || body.mask == 0 || !body.valid() {
                continue;
            }
            let (min, max) = body.bounds();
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
        if self.spans.is_empty() {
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
        let mut prefix_end = f64::NEG_INFINITY;
        for spans in self.spans.chunks(BLOCK_SIZE) {
            let end = spans
                .iter()
                .map(|s| s.max[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            prefix_end = prefix_end.max(end);
            self.blocks.push(Block { end, prefix_end });
        }
    }

    /// Yields each colliding pair once, with the first supplied ID first.
    /// The traversal is spatial, not ordered by time of impact.
    pub fn contacts(&self) -> impl Iterator<Item = (Id, Id, Contact)> + '_ {
        self.intervals().map(|(a, b, hit)| (a, b, hit.contact()))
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
