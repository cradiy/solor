use super::{CollisionIndex, Hitbox};
use solor::{Pixels, layout::Origin, px};

/// A circle moving linearly during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleHitbox {
    center: Origin,
    radius: Pixels,
    delta: Origin,
    groups: u32,
    mask: u32,
}

/// First contact of a moving circle with another shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleContact {
    /// Fraction of the step in `0..=1`. Initial overlaps have time zero.
    pub time: f32,
    /// Outward unit normal on the other shape, pointing toward the circle.
    /// Circles with coincident initial centers return `[0, 0]`.
    pub normal: [f32; 2],
}

impl CircleHitbox {
    /// Creates a stationary circle in group `1` that accepts all groups.
    pub fn new(center: Origin, radius: Pixels) -> Self {
        Self {
            center,
            radius,
            delta: Origin::default(),
            groups: 1,
            mask: u32::MAX,
        }
    }

    /// Sets the groups this circle belongs to, one bit per group.
    pub const fn belongs_to(mut self, groups: u32) -> Self {
        self.groups = groups;
        self
    }

    /// Sets the groups this circle accepts. Both shapes must accept each other.
    pub const fn collides_with(mut self, mask: u32) -> Self {
        self.mask = mask;
        self
    }

    /// Sets the total displacement from the start of this step.
    pub fn moving_by(mut self, delta: Origin) -> Self {
        self.delta = delta;
        self
    }

    /// Sweeps both circles over the same step. Grazing and separating touches
    /// miss, as do non-finite inputs and circles with nonpositive radii.
    pub fn contact(self, other: Self) -> Option<CircleContact> {
        if self.mask & other.groups == 0
            || other.mask & self.groups == 0
            || !self.valid()
            || !other.valid()
        {
            return None;
        }
        let difference = |a: Pixels, b: Pixels| f64::from(a) - f64::from(b);
        Sweep::disk(
            [
                difference(self.center.x, other.center.x),
                difference(self.center.y, other.center.y),
            ],
            [
                difference(self.delta.x, other.delta.x),
                difference(self.delta.y, other.delta.y),
            ],
            f64::from(self.radius) + f64::from(other.radius),
        )
        .map(Sweep::contact)
    }

    /// Sweeps against a moving rectangle, including its corner arcs. If the center
    /// starts inside the rectangle, the normal points through a nearest face.
    pub fn contact_rect(self, rect: Hitbox) -> Option<CircleContact> {
        if !self.valid() || !rect.valid() {
            return None;
        }
        self.sweep_rect(&rect).map(Sweep::contact)
    }

    fn valid(self) -> bool {
        self.radius > px(0.)
            && [
                self.center.x,
                self.center.y,
                self.delta.x,
                self.delta.y,
                self.radius,
            ]
            .into_iter()
            .all(|v| v.get().is_finite())
    }

    fn sweep_rect(self, rect: &Hitbox) -> Option<Sweep> {
        if self.mask & rect.groups == 0 || rect.mask & self.groups == 0 {
            return None;
        }
        let center = [
            f64::from(self.center.x) - f64::from(rect.start.x),
            f64::from(self.center.y) - f64::from(rect.start.y),
        ];
        let delta = [
            f64::from(self.delta.x) - (f64::from(rect.end.x) - f64::from(rect.start.x)),
            f64::from(self.delta.y) - (f64::from(rect.end.y) - f64::from(rect.start.y)),
        ];
        let size = [f64::from(rect.size.width), f64::from(rect.size.height)];
        let radius = f64::from(self.radius);
        let mut offset = [0.; 2];
        let mut face = None;
        let mut entry = 0.;
        // Find the last slab the center enters in the radius-expanded bounds.
        for k in 0..2 {
            let gap = center[k] - center[k].clamp(0., size[k]);
            offset[k] = gap;
            if gap.abs() < radius {
                continue;
            }
            if gap * delta[k] >= 0. {
                return None;
            }
            let time = (gap.abs() - radius) / delta[k].abs();
            if time > 1. {
                return None;
            }
            if time >= entry {
                entry = time;
                face = Some(k);
            }
        }
        if let Some(k) = face {
            let j = 1 - k;
            let along = center[j] + entry * delta[j];
            if (0.0..=size[j]).contains(&along) {
                let mut normal = [0.; 2];
                normal[k] = offset[k].signum() as f32;
                return Some(Sweep {
                    time: entry,
                    normal,
                });
            }
            // The expanded corner is round. Test the original trajectory
            // against that corner to exclude passes through the empty square.
            offset[j] = if along < 0. {
                center[j]
            } else {
                center[j] - size[j]
            };
        } else if offset == [0.; 2] {
            let [x, y] = center;
            let nearest = [
                (x, [-1., 0.]),
                (size[0] - x, [1., 0.]),
                (y, [0., -1.]),
                (size[1] - y, [0., 1.]),
            ]
            .into_iter()
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
            return Some(Sweep {
                time: 0.,
                normal: nearest.1,
            });
        }
        Sweep::disk(offset, delta, radius)
    }
}

impl<Id: Copy> CollisionIndex<Id> {
    /// Returns the first indexed rectangle hit during this step, accounting for
    /// both motions and collision masks. Rebuild order breaks ties.
    pub fn sweep_circle(&self, circle: CircleHitbox) -> Option<(Id, CircleContact)> {
        if !circle.valid() {
            return None;
        }
        let bounds = |center: Pixels, delta: Pixels| {
            let start = f64::from(center);
            let end = start + f64::from(delta);
            let radius = f64::from(circle.radius);
            (start.min(end) - radius, start.max(end) + radius)
        };
        let (left, right) = bounds(circle.center.x, circle.delta.x);
        let (top, bottom) = bounds(circle.center.y, circle.delta.y);
        self.candidates([left, top], [right, bottom], circle.mask)
            .filter_map(|(index, id, rect)| Some((index, id, circle.sweep_rect(rect)?)))
            .min_by(|a, b| a.2.time.total_cmp(&b.2.time).then(a.0.cmp(&b.0)))
            .map(|(_, id, hit)| (id, hit.contact()))
    }
}

struct Sweep {
    time: f64,
    normal: [f32; 2],
}

impl Sweep {
    fn contact(self) -> CircleContact {
        CircleContact {
            time: self.time as f32,
            normal: self.normal,
        }
    }

    fn disk([x, y]: [f64; 2], [vx, vy]: [f64; 2], radius: f64) -> Option<Self> {
        let distance_sq = x * x + y * y;
        let gap = distance_sq - radius * radius;
        if gap < 0. {
            let distance = distance_sq.sqrt();
            let normal = if distance == 0. {
                [0.; 2]
            } else {
                [(x / distance) as f32, (y / distance) as f32]
            };
            return Some(Self { time: 0., normal });
        }

        let approach = -(x * vx + y * vy);
        if approach <= 0. {
            return None;
        }
        // The cross product preserves small perpendicular offsets on long sweeps.
        let speed_sq = vx * vx + vy * vy;
        let cross = x * vy - y * vx;
        let discriminant = radius * radius * speed_sq - cross * cross;
        if discriminant <= 0. {
            return None;
        }
        let root = discriminant.sqrt();
        let time = gap / (approach + root);
        if time > 1. {
            return None;
        }
        // Resolve the normal in the motion basis to avoid subtracting large positions.
        let scale = radius * speed_sq;
        Some(Self {
            time,
            normal: [
                ((cross * vy - root * vx) / scale) as f32,
                ((-cross * vx - root * vy) / scale) as f32,
            ],
        })
    }
}
