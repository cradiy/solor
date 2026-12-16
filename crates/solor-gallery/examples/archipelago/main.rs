//! Pan the chart or tap a boat to sail along the coast.
mod terrain;
mod voyage;

use anyhow::Result;
use solor::{
    Render, ScrollAxis, Styled, Ui, component, div,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::PointerButton,
    px, rgb, rgba,
    style::PointerEvents,
    text,
};
use solor_game::{
    Camera2D, DrawContext, Game, GameClock, GameInput, SpriteAtlas, Tilemap, UpdateContext, game,
};
use solor_platform::{WindowOptions, run_window};
use std::time::Duration;
use terrain::{BOAT, SUBDIVISIONS};
use voyage::Voyage;

const EXPLORE: &str = "Tap a boat to sail   ·   Drag to pan   ·   Scroll or pinch to zoom";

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
        zoom_target: 2.,
        zoom_anchor: None,
        dragging: false,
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
                    .bind_scroll(ScrollAxis::Vertical, Action::Zoom)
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

fn translate(at: Origin, dx: f32, dy: f32) -> Origin {
    let limit = EDGE - TILE * 0.5;
    point(
        (at.x.get() + dx).clamp(-limit, limit),
        (at.y.get() + dy).clamp(-limit, limit),
    )
}

struct Anchor {
    world: Origin,
    offset: Origin,
}

impl Anchor {
    fn center(&self, zoom: f32) -> Origin {
        translate(
            self.world,
            -self.offset.x.get() / zoom,
            -self.offset.y.get() / zoom,
        )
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
    zoom_target: f32,
    zoom_anchor: Option<Anchor>,
    dragging: bool,
}

impl Chart {
    fn camera(&self) -> Camera2D {
        Camera2D::default().centered_at(self.center).zoom(self.zoom)
    }

    fn anchor(&self, size: Size, from: Origin, to: Origin) -> Anchor {
        let offset = |p: Origin| Origin {
            x: p.x - size.width * 0.5,
            y: p.y - size.height * 0.5,
        };
        let start = offset(from);
        Anchor {
            world: point(
                self.center.x.get() + start.x.get() / self.zoom,
                self.center.y.get() + start.y.get() / self.zoom,
            ),
            offset: offset(to),
        }
    }

    fn gesture(&mut self, input: &GameInput<Action>, size: Size) -> Option<Origin> {
        // Only live contacts form a pinch. Use the last release to finish a drag or tap.
        let mut contacts = input.pointers(Action::Go).filter(|p| !p.released);
        let Some(first) = contacts
            .next()
            .or_else(|| input.pointers(Action::Go).next_back())
        else {
            self.dragging = false;
            return None;
        };
        let mut from = first.previous;
        let mut to = first.position;
        let mut zoom = self.zoom;
        if let Some(second) = contacts.next() {
            let middle = |a: Origin, b: Origin| Origin {
                x: (a.x + b.x) * 0.5,
                y: (a.y + b.y) * 0.5,
            };
            let span = |a: Origin, b: Origin| (a.x - b.x).get().hypot((a.y - b.y).get());
            let previous = span(from, second.previous);
            if previous > 1. {
                zoom = (zoom * span(to, second.position) / previous).clamp(1., 6.);
            }
            from = middle(from, second.previous);
            to = middle(to, second.position);
        } else if !self.dragging || first.pressed {
            self.dragging = false;
            if first.max_distance() < px(5.) {
                return if first.released {
                    first.world_position(self.camera())
                } else {
                    None
                };
            }
            from = first.start;
        }

        self.center = self.anchor(size, from, to).center(zoom);
        self.zoom_anchor = None;
        self.zoom = zoom;
        self.zoom_target = zoom;
        self.dragging = true;
        if self.voyage.is_none() {
            self.target = self.center;
        }
        None
    }

    fn update_zoom(&mut self, input: &GameInput<Action>, dt: f32, navigating: bool) {
        if input.pressed(Action::Zoom) {
            self.zoom_anchor = None;
            self.zoom_target = if self.zoom_target < 3. { 4. } else { 2. };
        } else if navigating {
            self.zoom_anchor = None;
        } else if !self.dragging
            && let Some(scroll) = input.scroll(Action::Zoom)
        {
            let pos = scroll.pointer.content_position();
            let factor = (-scroll.delta.y.get() * 0.0045).exp();
            self.zoom_target = (self.zoom_target * factor).clamp(1., 6.);
            self.zoom_anchor = Some(self.anchor(scroll.pointer.content_size(), pos, pos));
        }
        if self.zoom == self.zoom_target {
            self.zoom_anchor = None;
            return;
        }
        let speed = if self.zoom_anchor.is_some() { 20. } else { 10. };
        self.zoom += (self.zoom_target - self.zoom) * (1. - (-speed * dt).exp());
        if (self.zoom_target - self.zoom).abs() < 0.0001 {
            self.zoom = self.zoom_target;
        }
        if let Some(anchor) = &self.zoom_anchor {
            self.center = anchor.center(self.zoom);
            if self.voyage.is_none() {
                self.target = self.center;
            }
        }
    }
}

impl Game for Chart {
    type Action = Action;
    type Event = &'static str;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        let hint = self.voyage.as_ref().map(Voyage::hint);
        let tap = self.gesture(cx.input, cx.size);
        if let Some(voyage) = &mut self.voyage {
            if cx.input.pressed(Action::Leave)
                || tap.is_some_and(|p| {
                    (p.x - self.target.x).get().abs() <= TILE * 0.5
                        && (p.y - self.target.y).get().abs() <= TILE * 0.5
                })
            {
                self.voyage = None;
            } else if let Some(p) = tap {
                voyage.plot(self.coast, self.target, p);
            }
        } else if let Some((x, y)) = tap.and_then(|p| self.grid.cell_at(p)) {
            let middle = |i: u32| px((i as f32 + 0.5) * TILE - EDGE);
            self.target = Origin {
                x: middle(x),
                y: middle(y),
            };
            if terrain::details(x, y) == Some(BOAT) {
                self.voyage = Some(Voyage::new((x, y)));
            }
        }
        let blend = 1. - (-10. * dt).exp();
        let axis = |negative, positive| {
            f32::from(i8::from(cx.input.held(positive)) - i8::from(cx.input.held(negative)))
        };
        let dx = axis(Action::West, Action::East);
        let dy = axis(Action::North, Action::South);
        self.update_zoom(cx.input, dt, tap.is_some() || dx != 0. || dy != 0.);
        self.target = if let Some(voyage) = &mut self.voyage {
            voyage.sail(self.coast, self.target, dx, dy, dt)
        } else {
            let step = 420. * dt / self.zoom;
            translate(self.target, dx * step, dy * step)
        };
        let next_hint = self.voyage.as_ref().map(Voyage::hint);
        if hint != next_hint {
            cx.emit(next_hint.unwrap_or(EXPLORE));
        }
        if !self.dragging && self.zoom_anchor.is_none() {
            self.center.x += (self.target.x - self.center.x) * blend;
            self.center.y += (self.target.y - self.center.y) * blend;
        }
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
            if let Some(voyage) = &self.voyage {
                voyage.draw(world, self.target)?;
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
