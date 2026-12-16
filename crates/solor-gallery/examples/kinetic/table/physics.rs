use smallvec::SmallVec;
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
}

enum Target {
    Rail(usize),
    Ball(usize),
}

struct Impact {
    time: f32,
    ball: usize,
    target: Target,
    normal: [f32; 2],
    closing: f32,
    impulse: f32,
}

impl Impact {
    fn relative_velocity(&self, bodies: &[Body]) -> [f32; 2] {
        let [x, y] = bodies[self.ball].velocity;
        match self.target {
            Target::Rail(_) => [x, y],
            Target::Ball(b) => [x - bodies[b].velocity[0], y - bodies[b].velocity[1]],
        }
    }

    fn approach(&self, bodies: &[Body]) -> f32 {
        let [x, y] = self.relative_velocity(bodies);
        x * self.normal[0] + y * self.normal[1]
    }

    // Project the accumulated impulse onto the nonnegative range so a contact
    // can give back an earlier correction but never pull two balls together.
    fn solve(&mut self, bodies: &mut [Body]) -> bool {
        let movable = match self.target {
            Target::Ball(b) if !bodies[b].dragged => Some(b),
            _ => None,
        };
        let error = self.approach(bodies) + self.closing;
        let correction = if movable.is_some() {
            error * 0.5
        } else {
            error
        };
        let next = (self.impulse + correction).max(0.);
        let change = next - self.impulse;
        if change == 0. {
            return false;
        }
        self.impulse = next;
        for (k, n) in self.normal.into_iter().enumerate() {
            bodies[self.ball].velocity[k] -= n * change;
            if let Some(b) = movable {
                bodies[b].velocity[k] += n * change;
            }
        }
        true
    }
}

fn next_impacts<const N: usize>(
    bodies: &[Body; N],
    order: &[usize; N],
    pushed: &[[bool; N]; N],
    extent: [f32; 2],
    radius: f32,
    dt: f32,
    impacts: &mut SmallVec<[Impact; 4]>,
) -> f32 {
    let paths = bodies.each_ref().map(|body| body.path(radius, dt));
    impacts.clear();
    let mut first = dt;
    // Converting table-relative positions back to pixels can shift a contact
    // by a rounding unit. Compare relative travel so fast drags stay distinct.
    let tolerance = extent[0].max(extent[1]) * f32::EPSILON;
    let simultaneous = |hit: &Impact, at: f32| {
        let [x, y] = hit.relative_velocity(bodies);
        (hit.time - at) * x.abs().max(y.abs()) <= tolerance
    };
    let mut consider = |time: f32, ball, target, normal| {
        let mut hit = Impact {
            time,
            ball,
            target,
            normal,
            closing: 0.,
            impulse: 0.,
        };
        hit.closing = hit.approach(bodies);
        if hit.closing <= 0. || !simultaneous(&hit, first) {
            return;
        }
        if time < first {
            first = time;
            impacts.retain(|old| simultaneous(old, first));
        }
        impacts.push(hit);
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
                    let mut normal = [0.; 2];
                    normal[axis] = speed.signum();
                    consider(time.max(0.), a, Target::Rail(axis), normal);
                }
            }
        }
        for &b in &order[..i] {
            if pushed[a][b] || (body.dragged && bodies[b].dragged) {
                continue;
            }
            if let Some(hit) = paths[b].contact(paths[a]) {
                if body.dragged {
                    consider(hit.time * dt, b, Target::Ball(a), hit.normal.map(|n| -n));
                } else {
                    consider(hit.time * dt, a, Target::Ball(b), hit.normal);
                }
            }
        }
    }
    first
}

fn resolve_impacts<const N: usize>(
    impacts: &mut [Impact],
    bodies: &mut [Body; N],
    pushed: &mut [[bool; N]; N],
    extent: [f32; 2],
    radius: f32,
    remaining: f32,
) -> u32 {
    // Each contact aims to reverse its pre-impact closing speed. A shared ball
    // couples the impulses, so revisit contacts until their corrections settle.
    for _ in 0..24 {
        let mut changed = false;
        for hit in &mut *impacts {
            changed |= hit.solve(bodies);
        }
        if !changed || impacts.len() == 1 {
            break;
        }
    }
    let mut hits = 0;
    for hit in impacts {
        if hit.impulse == 0. {
            continue;
        }
        hits += 1;
        let a = hit.ball;
        match hit.target {
            Target::Rail(axis) => {
                bodies[a].center[axis] = if hit.normal[axis] < 0. {
                    radius
                } else {
                    extent[axis] - radius
                };
            }
            Target::Ball(b) if bodies[b].dragged => {
                // A fast pointer can outrun the speed cap. Carry the ball clear of its path.
                pushed[a][b] = true;
                pushed[b][a] = true;
                bodies[a].velocity = limited(bodies[a].velocity);
                let push = hit.approach(bodies).max(0.) * remaining;
                for (k, n) in hit.normal.into_iter().enumerate() {
                    bodies[a].center[k] -= n * push;
                }
            }
            Target::Ball(_) => {}
        }
    }
    hits
}

fn advance(bodies: &mut [Body], dt: f32) {
    for body in bodies {
        for k in 0..2 {
            body.center[k] += body.velocity[k] * dt;
        }
    }
}

pub(super) fn step<const N: usize>(
    bodies: &mut [Body; N],
    extent: [f32; 2],
    radius: f32,
    dt: f32,
) -> u32 {
    // Keep solver iteration order independent of drawing order.
    let mut order: [usize; N] = std::array::from_fn(|i| i);
    order.sort_unstable_by(|&a, &b| {
        let [x, y] = bodies[a].center;
        let [u, v] = bodies[b].center;
        x.total_cmp(&u).then_with(|| y.total_cmp(&v))
    });
    let mut remaining = dt;
    let mut hits = 0;
    let mut pushed = [[false; N]; N];
    let mut impacts = SmallVec::new();
    while remaining > 0. && hits < MAX_IMPACTS_PER_TICK {
        let time = next_impacts(
            bodies,
            &order,
            &pushed,
            extent,
            radius,
            remaining,
            &mut impacts,
        );
        if impacts.is_empty() {
            break;
        }
        advance(bodies, time);
        remaining -= time;
        let count = resolve_impacts(&mut impacts, bodies, &mut pushed, extent, radius, remaining);
        if count == 0 {
            break;
        }
        hits += count;
    }
    if remaining > 0. {
        advance(bodies, remaining);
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
