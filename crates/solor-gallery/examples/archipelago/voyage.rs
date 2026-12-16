use super::{EDGE, TILE, point, terrain, translate};
use anyhow::Result;
use solor::{
    layout::{Origin, Size},
    px, rgb,
};
use solor_game::{ParticleTrail, PathSearch, PathStatus, SpriteAtlas, Tilemap, WorldDrawContext};
use std::collections::VecDeque;

const CELL: f32 = TILE / terrain::SUBDIVISIONS as f32;
const HULL: Size = Size {
    width: px(12.),
    height: px(4.),
};
const WATERLINE: f32 = 4.;
const SPEED: f32 = 72.;
const PER_TICK: usize = 256;
const MAX_SEARCH: usize = 48_000;

// The sail may overhang land. Only the hull needs clearance.
fn hull(at: Origin) -> Origin {
    point(
        at.x.get() - HULL.width.get() * 0.5,
        at.y.get() + WATERLINE - HULL.height.get() * 0.5,
    )
}

fn center(at: Origin) -> Origin {
    point(
        at.x.get() + HULL.width.get() * 0.5,
        at.y.get() - WATERLINE + HULL.height.get() * 0.5,
    )
}

fn waypoint(x: u32, y: u32) -> Origin {
    center(point(x as f32 * CELL - EDGE, y as f32 * CELL - EDGE))
}

fn delta(from: Origin, to: Origin) -> Origin {
    Origin {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

struct Plot {
    goal: Origin,
    search: PathSearch,
    coast: terrain::CoastCache,
    remaining: usize,
}

enum Course {
    Manual,
    Plotting(Box<Plot>),
    Sailing(VecDeque<Origin>),
    Blocked,
}

pub(super) struct Voyage {
    pub(super) berth: (u32, u32),
    course: Course,
}

impl Voyage {
    pub(super) fn new(berth: (u32, u32)) -> Self {
        Self {
            berth,
            course: Course::Manual,
        }
    }

    pub(super) fn hint(&self) -> &'static str {
        match self.course {
            Course::Manual => "Tap water to sail   ·   Arrows to steer   ·   Esc to exit",
            Course::Plotting(_) => "Charting a course…   ·   Arrows to take over",
            Course::Sailing(_) => "Under sail   ·   Tap to reroute   ·   Arrows to take over",
            Course::Blocked => "No route found   ·   Try another point on the water",
        }
    }

    pub(super) fn plot(&mut self, map: Tilemap, at: Origin, tap: Origin) {
        let goal = translate(tap, 0., -WATERLINE);
        let (Some(start), Some(end)) = (map.cell_at(hull(at)), map.cell_at(hull(goal))) else {
            self.course = Course::Blocked;
            return;
        };
        let mut coast = terrain::CoastCache::default();
        self.course = if !clear(map, &mut coast, goal, goal) {
            Course::Blocked
        } else if clear(map, &mut coast, at, goal) {
            Course::Sailing(VecDeque::from([goal]))
        } else {
            Course::Plotting(Box::new(Plot {
                goal,
                search: map.find_path(start, end),
                coast,
                remaining: MAX_SEARCH,
            }))
        };
    }

    pub(super) fn sail(
        &mut self,
        map: Tilemap,
        mut at: Origin,
        dx: f32,
        dy: f32,
        dt: f32,
        wake: &mut ParticleTrail,
    ) -> Origin {
        let mut remaining = SPEED * dt;
        if dx != 0. || dy != 0. {
            self.course = Course::Manual;
            let scale = remaining / dx.hypot(dy);
            let next = translate(at, dx * scale, dy * scale);
            let end = map
                .move_and_slide(hull(at), HULL, delta(at, next), terrain::land)
                .map_or(at, |m| center(m.origin));
            wake.advance(at, end, dt);
            return end;
        }
        if let Course::Plotting(plot) = &mut self.course {
            let budget = PER_TICK.min(plot.remaining);
            plot.remaining -= budget;
            let status = plot.search.advance(budget, |x, y| {
                let p = waypoint(x, y);
                p != translate(p, 0., 0.) || !clear(map, &mut plot.coast, p, p)
            });
            self.course = match status {
                PathStatus::Searching if plot.remaining > 0 => {
                    wake.advance(at, at, dt);
                    return at;
                }
                PathStatus::Searching | PathStatus::Unreachable => Course::Blocked,
                PathStatus::Found(path) => {
                    Course::Sailing(route(map, &mut plot.coast, at, path, plot.goal))
                }
            };
        }
        if let Course::Sailing(points) = &mut self.course {
            while let Some(&goal) = points.front() {
                let d = delta(at, goal);
                let distance = d.x.get().hypot(d.y.get());
                if distance > remaining {
                    let t = remaining / distance;
                    let end = translate(at, d.x.get() * t, d.y.get() * t);
                    wake.advance(at, end, remaining / SPEED);
                    return end;
                }
                points.pop_front();
                wake.advance(at, goal, distance / SPEED);
                at = goal;
                remaining -= distance;
            }
            self.course = Course::Manual;
        }
        wake.advance(at, at, remaining / SPEED);
        at
    }

    pub(super) fn draw(&self, world: &mut WorldDrawContext<'_, '_>, at: Origin) -> Result<()> {
        let waterline = |p: Origin| point(p.x.get(), p.y.get() + WATERLINE);
        let goal = match &self.course {
            Course::Plotting(plot) => plot.goal,
            Course::Sailing(points) => {
                // Anchor the dots at the destination so they stay fixed on the chart.
                let mut route = points.iter().copied().rev();
                let Some(goal) = route.next() else {
                    return Ok(());
                };
                let mut start = goal;
                let mut offset = 6.;
                for next in route.chain([at]) {
                    let d = delta(start, next);
                    let length = d.x.get().hypot(d.y.get());
                    while offset < length {
                        let t = offset / length;
                        let dot = translate(start, d.x.get() * t, d.y.get() * t);
                        world.fill_circle(waterline(dot), px(1.1), rgb(0xfff8e3))?;
                        offset += 6.;
                    }
                    offset -= length;
                    start = next;
                }
                goal
            }
            _ => return Ok(()),
        };
        let goal = waterline(goal);
        world.fill_circle(goal, px(4.), rgb(0x15384d))?;
        world.fill_circle(goal, px(3.), rgb(0xfff8e3))?;
        world.fill_circle(goal, px(2.), rgb(0xf05c34))
    }
}

pub(super) fn draw_wake(
    world: &mut WorldDrawContext<'_, '_>,
    wake: &ParticleTrail,
    atlas: &SpriteAtlas,
    coast: Tilemap,
) -> Result<()> {
    for particle in wake.particles() {
        let [dx, dy] = particle.direction;
        let p = particle.position;
        let t = particle.progress;
        let foam = atlas.frame(terrain::FOAM + (t * 8.) as usize)?;
        for side in [-1., 1.] {
            let ripple = (p.x.get() * 1.7 + p.y.get() * 2.3 + side).sin();
            let spread = side * (1.5 + 9. * t + ripple * t * 2.);
            let x = p.x.get() - dy * spread;
            let y = p.y.get() + WATERLINE + dx * spread;
            if coast
                .cell_at(point(x, y))
                .is_some_and(|(x, y)| terrain::land(x, y))
            {
                continue;
            }
            let w = 3. - 1.5 * t + ripple;
            let h = 2. - t;
            world.sprite(
                point(x - w * 0.5, y - h * 0.5),
                Size {
                    width: px(w),
                    height: px(h),
                },
                foam.clone(),
            )?;
        }
    }
    Ok(())
}

fn clear(map: Tilemap, coast: &mut terrain::CoastCache, at: Origin, goal: Origin) -> bool {
    let (start, end) = (hull(at), hull(goal));
    map.move_and_slide(start, HULL, delta(start, end), |x, y| coast.land(x, y))
        .is_some_and(|m| {
            (m.hit_x.is_none() || m.origin.x == end.x) && (m.hit_y.is_none() || m.origin.y == end.y)
        })
}

// Only skip a turn if the entire hull can travel the shortcut.
fn route(
    map: Tilemap,
    coast: &mut terrain::CoastCache,
    from: Origin,
    path: &[(u32, u32)],
    goal: Origin,
) -> VecDeque<Origin> {
    let mut points = VecDeque::new();
    let mut anchor = from;
    let mut previous = from;
    for next in path
        .iter()
        .enumerate()
        .filter_map(|(i, &(x, y))| {
            if i > 0
                && i + 1 < path.len()
                && (path[i - 1].0 == path[i + 1].0 || path[i - 1].1 == path[i + 1].1)
            {
                return None;
            }
            Some(waypoint(x, y))
        })
        .chain([goal])
    {
        if !clear(map, coast, anchor, next) {
            points.push_back(previous);
            anchor = previous;
        }
        previous = next;
    }
    points.push_back(goal);
    points
}
