//! Pan the chart or tap a boat to sail along the coast.
mod terrain;

use anyhow::Result;
use solor::{
    Render, Styled, Ui, component, div,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::PointerButton,
    px, rgb, rgba,
    style::PointerEvents,
    text,
};
use solor_game::{
    Camera2D, DrawContext, Game, GameClock, SpriteAtlas, Tilemap, UpdateContext, game,
};
use solor_platform::{WindowOptions, run_window};
use std::time::Duration;
use terrain::{BOAT, SUBDIVISIONS};

const EXPLORE: &str = "Tap a boat to sail   ·   Arrows to pan   ·   Space to zoom";
const SAIL: &str = "Tap or steer with arrows   ·   Tap boat or Esc to exit";

const SIDE: u32 = 100_000;
const TILE: f32 = 16.;
const EDGE: f32 = SIDE as f32 * TILE * 0.5;

fn main() -> Result<()> {
    run_window(
        WindowOptions::new("Archipelago").size(px(960.), px(600.)),
        Ui::new(),
        view()?,
    )
}

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn view() -> Result<impl Render> {
    let grid = |n: u32| {
        let side = px(TILE / n as f32);
        Tilemap::new(
            SIDE * n,
            SIDE * n,
            Size {
                width: side,
                height: side,
            },
        )
        .map(|map| map.at(point(-EDGE, -EDGE)))
    };
    let map = Chart {
        grid: grid(1)?,
        coast: grid(SUBDIVISIONS)?,
        voyage: None,
        atlas: terrain::atlas()?,
        center: Origin::default(),
        target: Origin::default(),
        zoom: 2.,
        detail: false,
    };
    Ok(component(move |cx| {
        let help = cx.signal(solor::SharedString::from(EXPLORE));
        div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(rgb(0x114663))
            .child(
                game(map)
                    .w_full()
                    .h_full()
                    .auto_focus()
                    .clock(GameClock::variable(Duration::from_millis(50)))
                    .bind(Key::ArrowLeft, Action::West)
                    .bind(Key::ArrowRight, Action::East)
                    .bind(Key::ArrowUp, Action::North)
                    .bind(Key::ArrowDown, Action::South)
                    .bind(Key::Space, Action::Zoom)
                    .bind(Key::Escape, Action::Leave)
                    .bind(PointerButton::Primary, Action::Go)
                    .on_event(move |hint, cx| cx.set(help, hint.into())),
            )
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .bottom(px(20.))
                    .flex_col()
                    .gap(px(4.))
                    .rounded(px(14.))
                    .px(px(18.))
                    .py(px(12.))
                    .bg(rgba(0x092637ed))
                    .pointer_events(PointerEvents::None)
                    .child(
                        text("Archipelago")
                            .font_weight(700)
                            .text_size(px(20.))
                            .text_color(rgb(0xfff0c0)),
                    )
                    .child(text(help).text_size(px(13.)).text_color(rgb(0xc5ece8))),
            )
    }))
}

#[derive(PartialEq, Eq)]
enum Action {
    West,
    East,
    North,
    South,
    Zoom,
    Go,
    Leave,
}

struct Voyage {
    berth: (u32, u32),
    destination: Option<Origin>,
}

fn translate(at: Origin, dx: f32, dy: f32) -> Origin {
    let limit = EDGE - TILE * 0.5;
    point(
        (at.x.get() + dx).clamp(-limit, limit),
        (at.y.get() + dy).clamp(-limit, limit),
    )
}

impl Voyage {
    fn sail(&mut self, coast: Tilemap, at: Origin, dx: f32, dy: f32, dt: f32) -> Origin {
        let step = 72. * dt;
        let next = if dx != 0. || dy != 0. {
            self.destination = None;
            let scale = step / dx.hypot(dy);
            translate(at, dx * scale, dy * scale)
        } else if let Some(goal) = self.destination {
            let dx = (goal.x - at.x).get();
            let dy = (goal.y - at.y).get();
            let distance = dx.hypot(dy);
            if distance <= step {
                self.destination = None;
                goal
            } else {
                translate(at, dx * step / distance, dy * step / distance)
            }
        } else {
            return at;
        };

        // Only the hull touches the water. The sail can overhang the shore.
        let hull = point(at.x.get() - 6., at.y.get() + 2.);
        let size = Size {
            width: px(12.),
            height: px(4.),
        };
        let delta = Origin {
            x: next.x - at.x,
            y: next.y - at.y,
        };
        let Some(motion) = coast.move_and_slide(hull, size, delta, terrain::land) else {
            self.destination = None;
            return at;
        };
        let center = point(motion.origin.x.get() + 6., motion.origin.y.get() - 2.);
        if let Some(goal) = &mut self.destination {
            if motion.hit_x.is_some() {
                goal.x = center.x;
            }
            if motion.hit_y.is_some() {
                goal.y = center.y;
            }
        }
        center
    }
}

struct Chart {
    grid: Tilemap,
    coast: Tilemap,
    voyage: Option<Voyage>,
    atlas: SpriteAtlas,
    center: Origin,
    target: Origin,
    zoom: f32,
    detail: bool,
}

impl Chart {
    fn camera(&self) -> Camera2D {
        Camera2D::default().centered_at(self.center).zoom(self.zoom)
    }
}

impl Game for Chart {
    type Action = Action;
    type Event = &'static str;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        let tap = cx.input.pressed_at(Action::Go, self.camera());
        if let Some(voyage) = &mut self.voyage {
            if cx.input.pressed(Action::Leave)
                || tap.is_some_and(|p| {
                    (p.x - self.target.x).get().abs() <= TILE * 0.5
                        && (p.y - self.target.y).get().abs() <= TILE * 0.5
                })
            {
                self.voyage = None;
                cx.emit(EXPLORE);
            } else if let Some(p) = tap {
                voyage.destination = Some(translate(p, 0., 0.));
            }
        } else if let Some((x, y)) = tap.and_then(|p| self.grid.cell_at(p)) {
            let middle = |i: u32| px((i as f32 + 0.5) * TILE - EDGE);
            self.target = Origin {
                x: middle(x),
                y: middle(y),
            };
            if terrain::details(x, y) == Some(BOAT) {
                self.voyage = Some(Voyage {
                    berth: (x, y),
                    destination: None,
                });
                cx.emit(SAIL);
            }
        }
        if cx.input.pressed(Action::Zoom) {
            self.detail = !self.detail;
        }
        let blend = 1. - (-10. * dt).exp();
        let goal = if self.detail { 4. } else { 2. };
        self.zoom += (goal - self.zoom) * blend;

        let axis = |negative, positive| {
            f32::from(i8::from(cx.input.held(positive)) - i8::from(cx.input.held(negative)))
        };
        let dx = axis(Action::West, Action::East);
        let dy = axis(Action::North, Action::South);
        self.target = if let Some(voyage) = &mut self.voyage {
            voyage.sail(self.coast, self.target, dx, dy, dt)
        } else {
            let step = 420. * dt / self.zoom;
            translate(self.target, dx * step, dy * step)
        };
        self.center.x += (self.target.x - self.center.x) * blend;
        self.center.y += (self.target.y - self.center.y) * blend;
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        cx.with_camera(self.camera(), |world| {
            world.tilemap(self.grid, &self.atlas, |col, row| {
                Some(terrain::cell(col, row))
            })?;
            world.tilemap(self.grid, &self.atlas, |x, y| {
                if self.voyage.as_ref().is_some_and(|v| v.berth == (x, y)) {
                    return None;
                }
                terrain::details(x, y)
            })?;
            if self.voyage.is_some() {
                let side = px(TILE);
                return world.sprite(
                    point(self.target.x.get() - 8., self.target.y.get() - 8.),
                    Size {
                        width: side,
                        height: side,
                    },
                    self.atlas.frame(BOAT)?,
                );
            }
            world.fill_circle(self.target, px(5.), rgb(0x15384d))?;
            world.fill_circle(self.target, px(4.), rgb(0xfff8e3))?;
            world.fill_circle(self.target, px(2.75), rgb(0xf05c34))
        })
    }
}
