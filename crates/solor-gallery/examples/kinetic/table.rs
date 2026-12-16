use anyhow::Result;
use solor::{
    Gradient, color_stop,
    layout::{Origin, Size},
    linear_gradient,
    pointer::PointerId,
    px, rgb, rgba,
};
use solor_game::{CircleHitbox, DrawContext, Game, GameInput, GamePointer, UpdateContext};

struct Ball {
    // Keep positions relative to the table when its layout changes.
    position: [f32; 2],
    previous: [f32; 2],
    velocity: [f32; 2],
    drag: Option<Drag>,
    finish: Gradient,
}

impl Ball {
    fn new(position: [f32; 2], velocity: [f32; 2], colors: [u32; 3]) -> Result<Self> {
        let [light, mid, dark] = colors.map(rgb);
        Ok(Self {
            position,
            previous: position,
            velocity,
            drag: None,
            finish: linear_gradient(
                148.,
                [
                    color_stop(light, 0.08),
                    color_stop(mid, 0.52),
                    color_stop(dark, 1.),
                ],
            )?,
        })
    }

    fn follow(&mut self, pointer: &GamePointer, offset: [f32; 2], extent: [f32; 2], radius: f32) {
        let at = pointer.position;
        for (axis, value) in [at.x.get(), at.y.get()].into_iter().enumerate() {
            let edge = extent[axis];
            self.position[axis] = (value + offset[axis]).clamp(radius, edge - radius) / edge;
        }
        if pointer.released {
            self.drag = None;
            self.velocity = limited(pointer.release_velocity);
        } else {
            self.drag = Some(Drag {
                id: pointer.id,
                offset,
            });
        }
    }

    fn sweep(&self, extent: [f32; 2], radius: f32) -> CircleHitbox {
        let [w, h] = extent;
        let [x, y] = self.previous;
        CircleHitbox::new(
            Origin {
                x: px(x * w),
                y: px(y * h),
            },
            px(radius),
        )
        .moving_by(Origin {
            x: px((self.position[0] - x) * w),
            y: px((self.position[1] - y) * h),
        })
    }

    fn contact_velocity(&self, extent: [f32; 2], dt: f32) -> [f32; 2] {
        if self.drag.is_some() {
            limited(std::array::from_fn(|k| {
                (self.position[k] - self.previous[k]) * extent[k] / dt
            }))
        } else {
            self.velocity
        }
    }
}

fn limited([x, y]: [f32; 2]) -> [f32; 2] {
    let limit = (x.hypot(y) / 440.).max(1.);
    [x / limit, y / limit]
}

fn collide(a: &mut Ball, b: &mut Ball, extent: [f32; 2], radius: f32, dt: f32) -> bool {
    let wa = f32::from(a.drag.is_none());
    let wb = f32::from(b.drag.is_none());
    if wa + wb == 0. {
        return false;
    }
    let Some(hit) = b.sweep(extent, radius).contact(a.sweep(extent, radius)) else {
        return false;
    };
    let normal = if hit.normal == [0.; 2] {
        [1., 0.]
    } else {
        hit.normal
    };
    let va = a.contact_velocity(extent, dt);
    let vb = b.contact_velocity(extent, dt);
    let closing = |k: usize| (va[k] - vb[k]) * normal[k];
    let approach = (closing(0) + closing(1)).max(0.);
    // Restore separation along the impact normal, including travel after the bounce.
    let gap = |k: usize| (b.position[k] - a.position[k]) * extent[k] * normal[k];
    let separation = 2. * radius + approach * (1. - hit.time) * dt;
    let correction = (separation - gap(0) - gap(1)).max(0.);
    for k in 0..2 {
        let share = normal[k] / (wa + wb);
        let push = correction * share / extent[k];
        a.position[k] -= wa * push;
        b.position[k] += wb * push;
        let impulse = 2. * approach * share;
        a.velocity[k] -= wa * impulse;
        b.velocity[k] += wb * impulse;
    }
    if approach > 0. {
        if a.drag.is_some() {
            b.velocity = limited(b.velocity);
        } else if b.drag.is_some() {
            a.velocity = limited(a.velocity);
        }
    }
    approach > 0.
}

struct Drag {
    id: PointerId,
    offset: [f32; 2],
}

#[derive(PartialEq, Eq)]
pub enum Control {
    Left,
    Right,
    Up,
    Down,
    Reverse,
    Drag,
}

pub struct Table {
    balls: [Ball; 6],
    impacts: u32,
}

fn geometry(size: Size) -> ([f32; 2], f32) {
    let w = size.width.get();
    let h = size.height.get();
    ([w, h], (w.min(h) * 0.065).min(38.))
}

impl Table {
    pub fn new() -> Result<Self> {
        Ok(Self {
            balls: [
                Ball::new([0.17, 0.32], [172., 88.], [0xfffefa, 0xfff3d1, 0xcbaf8b])?,
                Ball::new([0.38, 0.68], [-72., 146.], [0xffdc91, 0xffad34, 0xd15b0d])?,
                Ball::new([0.48, 0.18], [95., -128.], [0xddcbff, 0xa88bf9, 0x6442b4])?,
                Ball::new([0.62, 0.51], [-163., -52.], [0xffaaa0, 0xff605d, 0xc02147])?,
                Ball::new([0.82, 0.25], [-138., 117.], [0xaffff0, 0x42e1cb, 0x108878])?,
                Ball::new([0.76, 0.81], [-104., -100.], [0xa5dfff, 0x55a0ff, 0x2b53c7])?,
            ],
            impacts: 0,
        })
    }

    pub fn cancel_drags(&mut self) {
        for ball in &mut self.balls {
            ball.drag = None;
        }
    }

    fn drag_balls(&mut self, input: &GameInput<Control>, extent: [f32; 2], radius: f32) {
        // Finish existing grabs first. A released pointer ID can be reused within a tick.
        for ball in &mut self.balls {
            if let Some(drag) = ball.drag.take()
                && let Some(pointer) = input
                    .pointers(Control::Drag)
                    .find(|p| !p.pressed && p.id == drag.id)
            {
                ball.follow(pointer, drag.offset, extent, radius);
            }
        }
        for pointer in input.pointers(Control::Drag).filter(|p| p.pressed) {
            for ball in self.balls.iter_mut().rev() {
                let dx = ball.position[0] * extent[0] - pointer.start.x.get();
                let dy = ball.position[1] * extent[1] - pointer.start.y.get();
                if ball.drag.is_none() && dx.hypot(dy) <= radius + 3. {
                    ball.follow(pointer, [dx, dy], extent, radius);
                    break;
                }
            }
        }
    }
}

impl Game for Table {
    type Action = Control;
    type Event = u32;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let (extent, r) = geometry(cx.size);
        if r <= 0. {
            return;
        }
        for ball in &mut self.balls {
            ball.previous = ball.position;
        }
        self.drag_balls(cx.input, extent, r);
        if self.balls[0].drag.is_none() {
            let v = &mut self.balls[0].velocity;
            if cx.input.pressed(Control::Reverse) {
                *v = [-v[0], -v[1]];
            }
            let acceleration = 640. * cx.delta_seconds();
            v[0] += cx.input.axis(Control::Left, Control::Right) * acceleration;
            v[1] += cx.input.axis(Control::Up, Control::Down) * acceleration;
            *v = limited(*v);
        }
        let mut hits = 0;
        for ball in &mut self.balls {
            if ball.drag.is_none() {
                for (axis, edge) in extent.into_iter().enumerate() {
                    ball.position[axis] += ball.velocity[axis] * cx.delta_seconds() / edge;
                }
            }
        }

        for i in 0..self.balls.len() {
            let (left, right) = self.balls.split_at_mut(i);
            let b = &mut right[0];
            for a in left {
                hits += u32::from(collide(a, b, extent, r, cx.delta_seconds()));
            }
        }

        for ball in &mut self.balls {
            if ball.drag.is_some() {
                ball.previous = ball.position;
                continue;
            }
            for (k, edge) in extent.into_iter().enumerate() {
                let limit = r / edge;
                let p = &mut ball.position[k];
                let v = &mut ball.velocity[k];
                if (*p < limit && *v < 0.) || (*p > 1. - limit && *v > 0.) {
                    *v = -*v;
                    hits += 1;
                }
                *p = p.clamp(limit, 1. - limit);
            }
        }
        if hits > 0 {
            self.impacts += hits;
            cx.emit(self.impacts);
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let ([w, h], r) = geometry(cx.size);
        let t = cx.interpolation();
        for ball in &self.balls {
            let pose = |k: usize| ball.previous[k] + (ball.position[k] - ball.previous[k]) * t;
            let at = |dx: f32, dy: f32| Origin {
                x: px(pose(0) * w + dx * r),
                y: px(pose(1) * h + dy * r),
            };
            cx.fill_circle(at(0.06, 0.18), px(r * 1.02), rgba(0x00162260))?;
            if ball.drag.is_some() {
                cx.fill_circle(at(0., 0.), px(r * 1.13), rgba(0xffffffb0))?;
            }
            cx.fill_circle(at(0., 0.), px(r), ball.finish.clone())?;
            cx.fill_circle(at(-0.32, -0.38), px(r * 0.19), rgba(0xffffff99))?;
            cx.fill_circle(at(-0.04, -0.55), px(r * 0.065), rgba(0xffffff88))?;
        }
        Ok(())
    }
}
