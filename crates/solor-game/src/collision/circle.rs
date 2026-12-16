use solor::{Pixels, layout::Origin};

/// A circle moving linearly during one simulation step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleHitbox {
    center: Origin,
    radius: Pixels,
    delta: Origin,
}

/// First contact between two moving circles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleContact {
    /// Fraction of the step in `0..=1`. Initial overlaps have time zero.
    pub time: f32,
    /// Unit direction from the other center toward this one at contact.
    /// Coincident initial centers have no unique normal and return `[0, 0]`.
    pub normal: [f32; 2],
}

impl CircleHitbox {
    /// Creates a stationary circle at a world-space center.
    pub fn new(center: Origin, radius: Pixels) -> Self {
        Self {
            center,
            radius,
            delta: Origin::default(),
        }
    }

    /// Sets the total displacement from the start of this step.
    pub fn moving_by(mut self, delta: Origin) -> Self {
        self.delta = delta;
        self
    }

    /// Sweeps both circles over the same step. Grazing and separating touches
    /// miss, as do non-finite inputs and circles with nonpositive radii.
    pub fn contact(self, other: Self) -> Option<CircleContact> {
        let difference = |a: Pixels, b: Pixels| f64::from(a) - f64::from(b);
        let x = difference(self.center.x, other.center.x);
        let y = difference(self.center.y, other.center.y);
        let vx = difference(self.delta.x, other.delta.x);
        let vy = difference(self.delta.y, other.delta.y);
        let radius = f64::from(self.radius) + f64::from(other.radius);
        if self.radius.get() <= 0.
            || other.radius.get() <= 0.
            || ![x, y, vx, vy, radius].into_iter().all(f64::is_finite)
        {
            return None;
        }

        let distance_sq = x * x + y * y;
        let gap = distance_sq - radius * radius;
        if gap < 0. {
            let distance = distance_sq.sqrt();
            let normal = if distance == 0. {
                [0.; 2]
            } else {
                [(x / distance) as f32, (y / distance) as f32]
            };
            return Some(CircleContact { time: 0., normal });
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
        Some(CircleContact {
            time: time as f32,
            normal: [
                ((cross * vy - root * vx) / scale) as f32,
                ((-cross * vx - root * vy) / scale) as f32,
            ],
        })
    }
}
