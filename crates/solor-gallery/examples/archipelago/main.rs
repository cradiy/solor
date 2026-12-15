//! Explore a procedural tilemap with the arrow keys or tap a destination.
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
    let map = Chart {
        grid: Tilemap::new(
            SIDE,
            SIDE,
            Size {
                width: px(TILE),
                height: px(TILE),
            },
        )?
        .at(point(-EDGE, -EDGE)),
        atlas: terrain::atlas()?,
        center: Origin::default(),
        target: Origin::default(),
        zoom: 2.,
        detail: false,
    };
    Ok(component(move |_| {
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
                    .bind(PointerButton::Primary, Action::Go),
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
                    .child(
                        text("Tap to travel   ·   Arrows to pan   ·   Space to zoom")
                            .text_size(px(13.))
                            .text_color(rgb(0xc5ece8)),
                    ),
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
}

struct Chart {
    grid: Tilemap,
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
    type Event = ();

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        if let Some(point) = cx.input.pressed_at(Action::Go, self.camera())
            && let Some((x, y)) = self.grid.cell_at(point)
        {
            let middle = |i: u32| px((i as f32 + 0.5) * TILE - EDGE);
            self.target = Origin {
                x: middle(x),
                y: middle(y),
            };
        }
        if cx.input.pressed(Action::Zoom) {
            self.detail = !self.detail;
        }
        let blend = 1. - (-10. * dt).exp();
        let goal = if self.detail { 4. } else { 2. };
        self.zoom += (goal - self.zoom) * blend;

        let pan = |position: solor::Pixels, negative, positive| {
            let direction = i8::from(cx.input.held(positive)) - i8::from(cx.input.held(negative));
            let limit = EDGE - TILE * 0.5;
            let next = position.get() + f32::from(direction) * 420. * dt / self.zoom;
            px(next.clamp(-limit, limit))
        };
        self.target.x = pan(self.target.x, Action::West, Action::East);
        self.target.y = pan(self.target.y, Action::North, Action::South);
        self.center.x += (self.target.x - self.center.x) * blend;
        self.center.y += (self.target.y - self.center.y) * blend;
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        cx.with_camera(self.camera(), |world| {
            world.tilemap(self.grid, &self.atlas, |col, row| {
                Some(terrain::cell(col, row))
            })?;
            world.tilemap(self.grid, &self.atlas, terrain::details)?;
            world.fill_circle(self.target, px(5.), rgb(0x15384d))?;
            world.fill_circle(self.target, px(4.), rgb(0xfff8e3))?;
            world.fill_circle(self.target, px(2.75), rgb(0xf05c34))
        })
    }
}
