//! Jump for stars with Space or a primary pointer press.
use anyhow::Result;
use solor::{
    ImageAsset, ImageFill, ImageSampling, Render, SharedString, Styled, Ui, component, div, image,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::PointerButton,
    px,
    raster::Clip,
    rgb, rgba,
    style::PointerEvents,
    text,
};
use solor_game::{
    Camera2D, DrawContext, Game, Hitbox, ParticleSystem, SpriteAnimation, SpriteAtlas,
    UpdateContext, WorldDrawContext, game,
};
use solor_platform::{WindowOptions, run_window};
use std::{f32::consts::TAU, time::Duration};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 180.;
const CAMERA: Camera2D = Camera2D::fit(px(WIDTH), px(HEIGHT));
const RUNNER_X: f32 = 68.;
const RUNNER_Y: f32 = 132.;
const STAR_Y: f32 = 91.;
const JUMP_TIME: f32 = 0.8;
const MOTE_GRAVITY: f32 = 290.;

fn main() -> Result<()> {
    run_window(
        WindowOptions::new("Moonbound").size(px(960.), px(540.)),
        Ui::new(),
        view()?,
    )
}

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn size(width: f32, height: f32) -> Size {
    Size {
        width: px(width),
        height: px(height),
    }
}

fn view() -> Result<impl Render> {
    let sprites = ImageAsset::from_bytes(include_bytes!("sprites.png"))?;
    let atlas = SpriteAtlas::grid(sprites.clone(), 6, 3)?.with_sampling(ImageSampling::Nearest);
    let icon = atlas.frame(9)?;
    let runner = Runner::new(&atlas, &sprites)?;
    Ok(component(move |cx| {
        let score = cx.signal(SharedString::from("000"));
        div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(rgb(0x171734))
            .text_color(rgb(0xfff6db))
            .child(
                game(runner)
                    .w_full()
                    .h_full()
                    .tick_rate(120)
                    .auto_focus()
                    .bind(Key::Space, Action::Jump)
                    .bind(PointerButton::Primary, Action::Tap)
                    .on_event(move |stars, cx| cx.set(score, format!("{stars:03}").into())),
            )
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .left(px(22.))
                    .right(px(22.))
                    .flex_row()
                    .items_center()
                    .font_weight(700)
                    .text_size(px(21.))
                    .pointer_events(PointerEvents::None)
                    .child(text("Moonbound").flex_1())
                    .child(image(icon).size(px(34.)))
                    .child(text(score)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(12.))
                    .w_full()
                    .items_center()
                    .pointer_events(PointerEvents::None)
                    .child(
                        text("Space or tap to jump")
                            .font_weight(600)
                            .text_size(px(15.)),
                    ),
            )
    }))
}

#[derive(PartialEq, Eq)]
enum Action {
    Jump,
    Tap,
}

enum Mote {
    Glint,
    Dust,
}

struct Runner {
    sky: ImageFill,
    pines: ImageFill,
    road: ImageFill,
    run: SpriteAnimation,
    jump: SpriteAnimation,
    star: SpriteAnimation,
    burst: SpriteAnimation,
    glint: ImageFill,
    motes: ParticleSystem<Mote>,
    distance: f32,
    stride: f32,
    air: f32,
    previous_y: f32,
    star_x: f32,
    picked: bool,
    stars: u32,
}

impl Runner {
    fn new(atlas: &SpriteAtlas, sprites: &ImageAsset) -> Result<Self> {
        fn layer(bytes: &[u8]) -> Result<ImageFill> {
            Ok(ImageFill::from(ImageAsset::from_bytes(bytes)?)
                .with_sampling(ImageSampling::Nearest))
        }
        Ok(Self {
            sky: layer(include_bytes!("sky.png"))?,
            pines: layer(include_bytes!("pines.png"))?,
            road: layer(include_bytes!("road.png"))?,
            run: atlas.animation(0..6, 14)?,
            jump: atlas.animation(6..9, 4)?.once(),
            star: atlas.animation([9, 10, 11, 10], 9)?,
            burst: atlas.animation(12..18, 16)?.once(),
            glint: sprites
                .region(Clip {
                    left: 100,
                    top: 37,
                    right: 105,
                    bottom: 42,
                })?
                .with_sampling(ImageSampling::Nearest),
            motes: ParticleSystem::new(24)?.with_acceleration(point(0., MOTE_GRAVITY)),
            distance: 0.,
            stride: 0.,
            air: JUMP_TIME,
            previous_y: RUNNER_Y,
            star_x: 272.,
            picked: false,
            stars: 0,
        })
    }

    fn touches_star(&self) -> bool {
        let runner = Hitbox::new(point(RUNNER_X - 8., self.previous_y - 11.), size(16., 22.))
            .moving_by(point(0., self.y() - self.previous_y));
        // Reconstruct the start from the wrapped position so respawning never sweeps the screen.
        let star = Hitbox::new(
            point(self.star_x + self.stride - 7., STAR_Y - 7.),
            size(14., 14.),
        )
        .moving_by(point(-self.stride, 0.));
        runner.contact(star).is_some()
    }

    fn y(&self) -> f32 {
        let t = self.air / JUMP_TIME;
        RUNNER_Y - 4. * 52. * t * (1. - t)
    }

    fn sparkle(&mut self) {
        for i in 0..12 {
            let (sin, cos) = (TAU * i as f32 / 12.).sin_cos();
            let speed = if i % 2 == 0 { 96. } else { 62. };
            self.motes.emit(
                point(self.star_x, STAR_Y),
                point(speed * cos - 45., speed * sin - 55.),
                Duration::from_millis(360 + (i * 73) % 240),
                Mote::Glint,
            );
        }
    }

    fn land(&mut self) {
        for i in 0..7 {
            let lift = 28. + ((i * 17) % 31) as f32;
            self.motes.emit(
                point(RUNNER_X - 5., RUNNER_Y + 14.),
                point(-60. - i as f32 * 17., -lift),
                Duration::from_secs_f32(2. * lift / MOTE_GRAVITY),
                Mote::Dust,
            );
        }
    }

    fn draw_motes(&self, world: &mut WorldDrawContext<'_, '_>, t: f32) -> Result<()> {
        for particle in self.motes.particles(t) {
            let x = particle.position.x.get();
            let y = particle.position.y.get();
            let fade = 1. - particle.progress;
            match particle.data {
                Mote::Glint => {
                    let side = (6. * fade).ceil();
                    world.sprite(
                        point(x - side * 0.5, y - side * 0.5),
                        size(side, side),
                        &self.glint,
                    )?;
                }
                Mote::Dust => {
                    let color = rgba(0xffe4b300 | (fade * 220.) as u32);
                    world.fill_rect(point(x, y), size(1. + 3. * fade, 2.), color)?;
                }
            }
        }
        Ok(())
    }
}

impl Game for Runner {
    type Action = Action;
    type Event = u32;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        self.motes.advance(dt);
        self.previous_y = self.y();
        let jump =
            cx.input.pressed(Action::Jump) || cx.input.pressed_at(Action::Tap, CAMERA).is_some();
        if jump && self.air >= JUMP_TIME {
            self.air = 0.;
            self.jump.restart();
        }
        if self.air < JUMP_TIME {
            self.air = (self.air + dt).min(JUMP_TIME);
            self.jump.advance(dt);
            if self.air == JUMP_TIME {
                self.land();
            }
        } else {
            self.run.advance(dt);
        }
        self.stride = 120. * dt;
        // Four foreground tiles pass per turn of the pine layer.
        self.distance = (self.distance + self.stride) % (4. * WIDTH);
        self.star_x -= self.stride;
        if self.star_x < -16. {
            self.star_x += WIDTH + 32.;
            self.picked = false;
        }
        self.star.advance(dt);
        if self.picked {
            self.burst.advance(dt);
        } else if self.touches_star() {
            self.picked = true;
            self.burst.restart();
            self.sparkle();
            self.stars += 1;
            cx.emit(self.stars);
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let t = cx.interpolation();
        let remaining = self.stride * (1. - t);
        let distance = self.distance - remaining;
        let y = self.previous_y + (self.y() - self.previous_y) * t;
        cx.with_camera(CAMERA, |world| {
            world.sprite(point(0., 0.), size(WIDTH, HEIGHT), &self.sky)?;
            for (layer, top, height, travel) in [
                (&self.pines, 84., 64., distance * 0.25),
                (&self.road, 136., 44., distance),
            ] {
                let shift = travel.rem_euclid(WIDTH);
                for x in [-shift, WIDTH - shift] {
                    world.sprite(point(x, top), size(WIDTH, height), layer)?;
                }
            }
            if !self.picked || !self.burst.is_finished() {
                let pickup = if self.picked { &self.burst } else { &self.star };
                world.sprite(
                    point(self.star_x + remaining - 16., STAR_Y - 16.),
                    size(32., 32.),
                    pickup.frame(),
                )?;
            }
            self.draw_motes(world, t)?;
            let pose = if self.air < JUMP_TIME {
                &self.jump
            } else {
                &self.run
            };
            world.sprite(point(RUNNER_X - 16., y - 16.), size(32., 32.), pose.frame())
        })
    }
}
