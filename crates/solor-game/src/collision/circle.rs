use super::Interval;
use solor::{Pixels, layout::Size};

impl Interval {
    pub(super) fn circle_rect(
        center: [f64; 2],
        delta: [f64; 2],
        radius: Pixels,
        size: Size,
    ) -> Option<Self> {
        let size = [f64::from(size.width), f64::from(size.height)];
        let r = f64::from(radius);
        let (entry, normal) = rounded_entry(center, delta, r, size)?;

        // A line intersects a convex shape in one interval. When the circle
        // finishes outside, the reverse sweep enters at the forward exit.
        let end = [center[0] + delta[0], center[1] + delta[1]];
        let dx = end[0] - end[0].clamp(0., size[0]);
        let dy = end[1] - end[1].clamp(0., size[1]);
        let exit = if entry == 1. || dx * dx + dy * dy < r * r {
            f64::INFINITY
        } else {
            let (back, _) = rounded_entry(end, delta.map(|v| -v), r, size)?;
            1. - back
        };
        Some(Self {
            entry,
            exit,
            normal,
        })
    }

    pub(super) fn disk([x, y]: [f64; 2], [vx, vy]: [f64; 2], radius: f64) -> Option<Self> {
        let distance_sq = x * x + y * y;
        let gap = distance_sq - radius * radius;
        let approach = -(x * vx + y * vy);
        if gap >= 0. && approach <= 0. {
            return None;
        }
        let speed_sq = vx * vx + vy * vy;
        if gap < 0. {
            let distance = distance_sq.sqrt();
            let normal = if distance == 0. {
                [0.; 2]
            } else {
                [(x / distance) as f32, (y / distance) as f32]
            };
            let exit = if speed_sq == 0. {
                f64::INFINITY
            } else {
                let root = (approach * approach - speed_sq * gap).sqrt();
                if approach < 0. {
                    gap / (approach - root)
                } else {
                    (approach + root) / speed_sq
                }
            };
            return Some(Self {
                entry: 0.,
                exit,
                normal,
            });
        }
        // The cross product preserves small perpendicular offsets on long sweeps.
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
            entry: time,
            exit: (approach + root) / speed_sq,
            normal: [
                ((cross * vy - root * vx) / scale) as f32,
                ((-cross * vx - root * vy) / scale) as f32,
            ],
        })
    }
}

fn rounded_entry(
    center: [f64; 2],
    delta: [f64; 2],
    radius: f64,
    size: [f64; 2],
) -> Option<(f64, [f32; 2])> {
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
            return Some((entry, normal));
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
        // Compare distances so negating a zero offset keeps the same face on ties.
        let nearest = [
            (x, [-1., 0.]),
            (size[0] - x, [1., 0.]),
            (y, [0., -1.]),
            (size[1] - y, [0., 1.]),
        ]
        .into_iter()
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))?;
        return Some((0., nearest.1));
    }
    let hit = Interval::disk(offset, delta, radius)?;
    Some((hit.entry, hit.normal))
}
