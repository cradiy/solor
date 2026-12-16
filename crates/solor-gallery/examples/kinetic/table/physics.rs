use solor::{layout::Origin, px};
use solor_game::CircleHitbox;

const MAX_IMPACTS_PER_TICK: u32 = 32;

/// A ball in table pixels. A dragged ball follows its prescribed path for this tick.
#[derive(Clone, Copy)]
pub(super) struct Body {
    pub center: [f32; 2],
    pub velocity: [f32; 2],
    pub dragged: bool,
}

pub(super) fn limited([x, y]: [f32; 2]) -> [f32; 2] {
    let limit = (x.hypot(y) / 440.).max(1.);
    [x / limit, y / limit]
}

impl Body {
    fn path(&self, radius: f32, dt: f32) -> CircleHitbox {
        let point = |[x, y]: [f32; 2]| Origin { x: px(x), y: px(y) };
        CircleHitbox::new(point(self.center), px(radius))
            .moving_by(point(self.velocity.map(|v| v * dt)))
    }

    fn approach(&self, other: &Self, normal: [f32; 2]) -> f32 {
        let along = |k: usize| (self.velocity[k] - other.velocity[k]) * normal[k];
        along(0) + along(1)
    }
}

enum Impact {
    Rail {
        ball: usize,
        axis: usize,
    },
    Pair {
        a: usize,
        b: usize,
        normal: [f32; 2],
    },
}

fn next_impact<const N: usize>(
    bodies: &[Body; N],
    order: &[usize; N],
    pushed: &[[bool; N]; N],
    extent: [f32; 2],
    radius: f32,
    dt: f32,
) -> Option<(f32, Impact)> {
    let paths = bodies.each_ref().map(|body| body.path(radius, dt));
    let mut first = None;
    let mut consider = |time: f32, hit| {
        if first.as_ref().is_none_or(|&(best, _)| time < best) {
            first = Some((time, hit));
        }
    };
    for (i, &a) in order.iter().enumerate() {
        let body = &bodies[a];
        if !body.dragged {
            for (axis, edge) in extent.into_iter().enumerate() {
                let speed = body.velocity[axis];
                if speed == 0. {
                    continue;
                }
                let rail = if speed < 0. { radius } else { edge - radius };
                let time = (rail - body.center[axis]) / speed;
                if time <= dt {
                    consider(time.max(0.), Impact::Rail { ball: a, axis });
                }
            }
        }
        for &b in &order[..i] {
            if pushed[a][b] || (body.dragged && bodies[b].dragged) {
                continue;
            }
            if let Some(hit) = paths[b].contact(paths[a])
                && body.approach(&bodies[b], hit.normal) > 0.
            {
                consider(
                    hit.time * dt,
                    Impact::Pair {
                        a,
                        b,
                        normal: hit.normal,
                    },
                );
            }
        }
    }
    first
}

fn bounce(a: &mut Body, b: &mut Body, normal: [f32; 2], remaining: f32) {
    let closing = a.approach(b, normal);
    if !a.dragged && !b.dragged {
        // Equal masses exchange the normal component of velocity.
        for (k, n) in normal.into_iter().enumerate() {
            a.velocity[k] -= closing * n;
            b.velocity[k] += closing * n;
        }
        return;
    }
    let (held, free, outward) = if a.dragged {
        (a, b, normal)
    } else {
        (b, a, normal.map(|n| -n))
    };
    free.velocity = limited(std::array::from_fn(|k| {
        free.velocity[k] + 2. * closing * outward[k]
    }));
    // A fast pointer can outrun the speed cap. Carry the ball clear of its path.
    let push = held.approach(free, outward).max(0.) * remaining;
    for (k, n) in outward.into_iter().enumerate() {
        free.center[k] += n * push;
    }
}

pub(super) fn step<const N: usize>(
    bodies: &mut [Body; N],
    extent: [f32; 2],
    radius: f32,
    dt: f32,
) -> u32 {
    // Break ties by initial position, independently of drawing order.
    let mut order: [usize; N] = std::array::from_fn(|i| i);
    order.sort_unstable_by(|&a, &b| {
        let [x, y] = bodies[a].center;
        let [u, v] = bodies[b].center;
        x.total_cmp(&u).then_with(|| y.total_cmp(&v))
    });
    let mut remaining = dt;
    let mut hits = 0;
    let mut pushed = [[false; N]; N];
    // Bound zero-time impacts while allowing unrelated balls to finish the tick.
    while remaining > 0. {
        let impact = if hits < MAX_IMPACTS_PER_TICK {
            next_impact(bodies, &order, &pushed, extent, radius, remaining)
        } else {
            None
        };
        let advance = impact.as_ref().map_or(remaining, |&(time, _)| time);
        for body in &mut *bodies {
            for k in 0..2 {
                body.center[k] += body.velocity[k] * advance;
            }
        }
        remaining -= advance;
        match impact {
            None => break,
            Some((_, Impact::Rail { ball, axis })) => {
                let body = &mut bodies[ball];
                body.center[axis] = if body.velocity[axis] < 0. {
                    radius
                } else {
                    extent[axis] - radius
                };
                body.velocity[axis] *= -1.;
            }
            Some((_, Impact::Pair { a, b, normal })) => {
                // A continuous drag supplies one impulse per ball over its sampled path.
                pushed[a][b] = bodies[a].dragged || bodies[b].dragged;
                let [a, b] = bodies.get_disjoint_mut([a, b]).unwrap();
                bounce(a, b, normal, remaining);
            }
        }
        hits += 1;
    }
    resolve_overlaps(bodies, &order, extent, radius);
    hits
}

// Resizing the table or releasing overlapping grabs can start a tick inside another ball.
fn resolve_overlaps(bodies: &mut [Body], order: &[usize], extent: [f32; 2], radius: f32) {
    for (i, &a) in order.iter().enumerate() {
        for &b in &order[..i] {
            let [a, b] = bodies.get_disjoint_mut([a, b]).unwrap();
            if a.dragged && b.dragged {
                continue;
            }
            let [x, y] = [b.center[0] - a.center[0], b.center[1] - a.center[1]];
            let distance_sq = x * x + y * y;
            if distance_sq >= 4. * radius * radius {
                continue;
            }
            let distance = distance_sq.sqrt();
            let normal = if distance > 0. {
                [x / distance, y / distance]
            } else {
                [1., 0.]
            };
            let share = (2. * radius - distance) / (f32::from(!a.dragged) + f32::from(!b.dragged));
            for (k, n) in normal.into_iter().enumerate() {
                if !a.dragged {
                    a.center[k] -= share * n;
                }
                if !b.dragged {
                    b.center[k] += share * n;
                }
            }
        }
    }
    for body in bodies {
        for (axis, edge) in extent.into_iter().enumerate() {
            let bounded = body.center[axis].clamp(radius, edge - radius);
            if bounded != body.center[axis] {
                // A position correction can pin a ball against a rail.
                body.center[axis] = bounded;
                body.velocity[axis] = 0.;
            }
        }
    }
}
