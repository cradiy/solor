use anyhow::Result;
use solor::{
    Gradient, color_stop,
    layout::{Origin, Size},
    linear_gradient,
    pointer::{PointerEvent, PointerId},
    px, rgb, rgba,
};
use solor_game::{DrawContext, Game, UpdateContext};

struct Ball {
    // Keep positions relative to the table when its layout changes.
    position: [f32; 2],
    previous: [f32; 2],
    velocity: [f32; 2],
    finish: Gradient,
}

impl Ball {
    fn new(position: [f32; 2], velocity: [f32; 2], colors: [u32; 3]) -> Result<Self> {
        let [light, mid, dark] = colors.map(rgb);
        Ok(Self {
            position,
            previous: position,
            velocity,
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
}

#[derive(Clone, Copy)]
struct Drag {
    id: PointerId,
    index: usize,
    offset: [f32; 2],
}

#[derive(PartialEq, Eq)]
pub enum Control {
    Left,
    Right,
    Up,
    Down,
    Reverse,
}

pub struct Table {
    balls: [Ball; 6],
    drag: Option<Drag>,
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
            drag: None,
            impacts: 0,
        })
    }

    pub fn grab(&mut self, event: &PointerEvent) -> bool {
        let ([w, h], radius) = geometry(event.content_size());
        let p = event.content_position();
        if radius > 0. && self.drag.is_none() {
            for (index, ball) in self.balls.iter().enumerate().rev() {
                let dx = ball.position[0] * w - p.x.get();
                let dy = ball.position[1] * h - p.y.get();
                if dx.hypot(dy) <= radius + 3. {
                    self.drag = Some(Drag {
                        id: event.pointer_id(),
                        index,
                        offset: [dx, dy],
                    });
                    return true;
                }
            }
        }
        false
    }

    pub fn holds(&self, id: PointerId) -> bool {
        self.drag.is_some_and(|drag| drag.id == id)
    }

    pub fn reposition(&mut self, event: &PointerEvent) {
        let (extent, radius) = geometry(event.content_size());
        if let Some(drag) = self.drag
            && radius > 0.
        {
            let p = event.content_position();
            let ball = &mut self.balls[drag.index];
            for (axis, value) in [p.x.get(), p.y.get()].into_iter().enumerate() {
                let edge = extent[axis];
                ball.position[axis] =
                    (value + drag.offset[axis]).clamp(radius, edge - radius) / edge;
            }
            ball.previous = ball.position;
        }
    }

    pub fn release(&mut self) {
        self.drag = None;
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
        let held = self.drag.map(|drag| drag.index);
        if held != Some(0) {
            let v = &mut self.balls[0].velocity;
            if cx.input.pressed(Control::Reverse) {
                *v = [-v[0], -v[1]];
            }
            let axis = |negative, positive| {
                f32::from(cx.input.held(positive)) - f32::from(cx.input.held(negative))
            };
            let acceleration = 640. * cx.delta_seconds();
            v[0] += axis(Control::Left, Control::Right) * acceleration;
            v[1] += axis(Control::Up, Control::Down) * acceleration;
            let limit = (v[0].hypot(v[1]) / 440.).max(1.);
            *v = [v[0] / limit, v[1] / limit];
        }
        let mut hits = 0;
        for (i, ball) in self.balls.iter_mut().enumerate() {
            ball.previous = ball.position;
            if held != Some(i) {
                for (axis, edge) in extent.into_iter().enumerate() {
                    ball.position[axis] += ball.velocity[axis] * cx.delta_seconds() / edge;
                }
            }
        }

        for i in 0..self.balls.len() {
            let (left, right) = self.balls.split_at_mut(i);
            let b = &mut right[0];
            for (j, a) in left.iter_mut().enumerate() {
                let dx = (b.position[0] - a.position[0]) * extent[0];
                let dy = (b.position[1] - a.position[1]) * extent[1];
                let distance = dx.hypot(dy);
                if distance >= 2. * r {
                    continue;
                }
                let normal = if distance > 0. {
                    [dx / distance, dy / distance]
                } else {
                    [1., 0.]
                };
                // A held ball acts as an immovable cushion.
                let wa = f32::from(held != Some(j));
                let wb = f32::from(held != Some(i));
                let closing = |k: usize| (wa * a.velocity[k] - wb * b.velocity[k]) * normal[k];
                let approach = closing(0) + closing(1);
                hits += u32::from(approach > 0.);
                for k in 0..2 {
                    let share = normal[k] / (wa + wb);
                    let push = (2. * r - distance) * share / extent[k];
                    a.position[k] -= wa * push;
                    b.position[k] += wb * push;
                    let impulse = 2. * approach.max(0.) * share;
                    a.velocity[k] -= wa * impulse;
                    b.velocity[k] += wb * impulse;
                }
            }
        }

        for (i, ball) in self.balls.iter_mut().enumerate() {
            for (k, edge) in extent.into_iter().enumerate() {
                let limit = r / edge;
                let p = &mut ball.position[k];
                let v = &mut ball.velocity[k];
                if held != Some(i) && ((*p < limit && *v < 0.) || (*p > 1. - limit && *v > 0.)) {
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
        for (i, ball) in self.balls.iter().enumerate() {
            let pose = |k: usize| ball.previous[k] + (ball.position[k] - ball.previous[k]) * t;
            let at = |dx: f32, dy: f32| Origin {
                x: px(pose(0) * w + dx * r),
                y: px(pose(1) * h + dy * r),
            };
            cx.fill_circle(at(0.06, 0.18), px(r * 1.02), rgba(0x00162260))?;
            if self.drag.is_some_and(|d| d.index == i) {
                cx.fill_circle(at(0., 0.), px(r * 1.13), rgba(0xffffffb0))?;
            }
            cx.fill_circle(at(0., 0.), px(r), ball.finish.clone())?;
            cx.fill_circle(at(-0.32, -0.38), px(r * 0.19), rgba(0xffffff99))?;
            cx.fill_circle(at(-0.04, -0.55), px(r * 0.065), rgba(0xffffff88))?;
        }
        Ok(())
    }
}
