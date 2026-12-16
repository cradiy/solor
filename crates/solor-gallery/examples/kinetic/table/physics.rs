use smallvec::SmallVec;
use solor::{layout::Origin, px};
use solor_game::CircleHitbox;
use std::cmp::Ordering;

const MAX_IMPACTS_PER_TICK: u32 = 32;
const MAX_SEPARATION_PASSES: usize = 256;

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
    Driver(usize),
}

// A pointer may sweep much farther than a free ball can travel in one tick.
// Keep the sweep velocity in Body until the path ends or another impact redirects it.
struct Pushes<const N: usize> {
    pairs: [[bool; N]; N],
    release: [Option<[f32; 2]>; N],
}

impl<const N: usize> Pushes<N> {
    fn redirect(&mut self, index: usize, bodies: &mut [Body; N]) {
        if self.release[index].take().is_some() {
            bodies[index].velocity = limited(bodies[index].velocity);
        }
    }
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
            Target::Ball(b) | Target::Driver(b) => {
                [x - bodies[b].velocity[0], y - bodies[b].velocity[1]]
            }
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
            Target::Ball(b) => Some(b),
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
    pushes: &Pushes<N>,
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
            if pushes.pairs[a][b] || (body.dragged && bodies[b].dragged) {
                continue;
            }
            if let Some(hit) = paths[b].contact(paths[a]) {
                let time = hit.time * dt;
                // A drag drives a carried ball, which in turn drives a free ball.
                let priority = |i: usize| (bodies[i].dragged, pushes.release[i].is_some());
                match priority(a).cmp(&priority(b)) {
                    Ordering::Greater => {
                        consider(time, b, Target::Driver(a), hit.normal.map(|n| -n));
                    }
                    Ordering::Less => consider(time, a, Target::Driver(b), hit.normal),
                    Ordering::Equal => consider(time, a, Target::Ball(b), hit.normal),
                }
            }
        }
    }
    first
}

fn resolve_impacts<const N: usize>(
    impacts: &mut [Impact],
    bodies: &mut [Body; N],
    pushes: &mut Pushes<N>,
    extent: [f32; 2],
    radius: f32,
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
                pushes.redirect(a, bodies);
                bodies[a].center[axis] = if hit.normal[axis] < 0. {
                    radius
                } else {
                    extent[axis] - radius
                };
            }
            Target::Driver(b) => {
                pushes.pairs[a][b] = true;
                pushes.pairs[b][a] = true;
                let release = limited(bodies[a].velocity);
                bodies[a].velocity = release;
                let carry = hit.approach(bodies);
                pushes.release[a] = (carry > 0.).then_some(release);
                if carry > 0. {
                    for (k, n) in hit.normal.into_iter().enumerate() {
                        bodies[a].velocity[k] -= n * carry;
                    }
                }
            }
            Target::Ball(b) => {
                pushes.redirect(a, bodies);
                pushes.redirect(b, bodies);
            }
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
    let mut pushes = Pushes {
        pairs: [[false; N]; N],
        release: [None; N],
    };
    let mut impacts = SmallVec::new();
    while remaining > 0. && hits < MAX_IMPACTS_PER_TICK {
        let time = next_impacts(
            bodies,
            &order,
            &pushes,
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
        let count = resolve_impacts(&mut impacts, bodies, &mut pushes, extent, radius);
        if count == 0 {
            break;
        }
        hits += count;
    }
    if remaining > 0. {
        advance(bodies, remaining);
    }
    for (body, release) in bodies.iter_mut().zip(pushes.release) {
        if let Some(velocity) = release {
            body.velocity = velocity;
        }
    }
    resolve_overlaps(bodies, &order, extent, radius);
    hits
}

fn separation(a: Body, b: Body, diameter: f32, tolerance: f32, width: f32) -> Option<[f32; 2]> {
    if a.dragged && b.dragged {
        return None;
    }
    let x = a.center[0] - b.center[0];
    let y = a.center[1] - b.center[1];
    let distance_sq = x * x + y * y;
    if distance_sq >= (diameter - tolerance).powi(2) {
        return None;
    }
    let distance = distance_sq.sqrt();
    let depth = diameter - distance;
    let share = if a.dragged || b.dragged {
        depth
    } else {
        depth * 0.5
    };
    if distance == 0. {
        // A free ball released on top of a held one needs room to escape.
        let inward = if a.center[0] > width * 0.5 {
            -share
        } else {
            share
        };
        return Some([if a.dragged { -inward } else { inward }, 0.]);
    }
    Some([x * (share / distance), y * (share / distance)])
}

// Accumulate corrections before moving any ball so a tightly packed row
// can spread out without a pair jumping past the next neighbor.
fn resolve_overlaps<const N: usize>(
    bodies: &mut [Body; N],
    order: &[usize],
    extent: [f32; 2],
    radius: f32,
) {
    let diameter = radius * 2.;
    let tolerance = (extent[0].max(extent[1]) * f32::EPSILON).max(0.0001);
    // Simultaneous grabs can make full separation impossible.
    for _ in 0..MAX_SEPARATION_PASSES {
        let mut shifts = [[0.; 2]; N];
        let mut pinned = [[false; 2]; N];
        for (i, &a) in order.iter().enumerate() {
            for &b in &order[..i] {
                let Some(delta) = separation(bodies[a], bodies[b], diameter, tolerance, extent[0])
                else {
                    continue;
                };
                for (k, shift) in delta.into_iter().enumerate() {
                    shifts[a][k] += shift;
                    shifts[b][k] -= shift;
                    pinned[a][k] |= bodies[b].dragged && shift != 0.;
                    pinned[b][k] |= bodies[a].dragged && shift != 0.;
                }
            }
        }

        let mut moved = false;
        for (i, body) in bodies.iter_mut().enumerate() {
            if body.dragged {
                continue;
            }
            for (axis, edge) in extent.into_iter().enumerate() {
                let x = body.center[axis] + shifts[i][axis];
                let bounded = x.clamp(radius, edge - radius);
                if x != bounded && (pinned[i][axis] || (x - bounded) * body.velocity[axis] > 0.) {
                    body.velocity[axis] = 0.;
                }
                moved |= bounded != body.center[axis];
                body.center[axis] = bounded;
            }
        }
        if !moved {
            break;
        }
    }
}
