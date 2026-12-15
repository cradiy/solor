//! Jump for stars with Space or a primary pointer press.
use anyhow::Result;
use solor::{
    ImageAsset, ImageFill, ImageSampling, Render, SharedString, Styled, Ui, component, div, image,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::PointerButton,
    px, rgb,
    style::PointerEvents,
    text,
};
use solor_game::{DrawContext, Game, SpriteAnimation, SpriteAtlas, UpdateContext, game};
use solor_platform::{WindowOptions, run_window};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 180.;
const RUNNER_X: f32 = 68.;
const RUNNER_Y: f32 = 132.;
const STAR_Y: f32 = 91.;
const JUMP_TIME: f32 = 0.8;

fn main() -> Result<()> {
    run_window(
        WindowOptions::new("Moonbound").size(px(960.), px(540.)),
        Ui::new(),
        view()?,
    )
}

fn view() -> Result<impl Render> {
    let atlas = SpriteAtlas::grid(ImageAsset::from_bytes(include_bytes!("sprites.png"))?, 6, 3)?
        .with_sampling(ImageSampling::Nearest);
    let icon = atlas.frame(9)?;
    let runner = Runner::new(&atlas)?;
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
                    .bind(Key::Space, Jump)
                    .bind(PointerButton::Primary, Jump)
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
struct Jump;

struct Runner {
    sky: ImageFill,
    pines: ImageFill,
    road: ImageFill,
    run: SpriteAnimation,
    jump: SpriteAnimation,
    star: SpriteAnimation,
    burst: SpriteAnimation,
    distance: f32,
    stride: f32,
    air: f32,
    previous_y: f32,
    star_x: f32,
    picked: bool,
    stars: u32,
}

impl Runner {
    fn new(atlas: &SpriteAtlas) -> Result<Self> {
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
            distance: 0.,
            stride: 0.,
            air: JUMP_TIME,
            previous_y: RUNNER_Y,
            star_x: 272.,
            picked: false,
            stars: 0,
        })
    }

    fn y(&self) -> f32 {
        let t = self.air / JUMP_TIME;
        RUNNER_Y - 4. * 52. * t * (1. - t)
    }
}

impl Game for Runner {
    type Action = Jump;
    type Event = u32;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let dt = cx.delta_seconds();
        self.previous_y = self.y();
        if cx.input.pressed(Jump) && self.air >= JUMP_TIME {
            self.air = 0.;
            self.jump.restart();
        }
        if self.air < JUMP_TIME {
            self.air = (self.air + dt).min(JUMP_TIME);
            self.jump.advance(dt);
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
        } else if (self.star_x - RUNNER_X).abs() < 15. && (self.y() - STAR_Y).abs() < 18. {
            self.picked = true;
            self.burst.restart();
            self.stars += 1;
            cx.emit(self.stars);
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let t = cx.interpolation();
        let remaining = self.stride * (1. - t);
        let distance = self.distance - remaining;
        let y = self.previous_y + (self.y() - self.previous_y) * t;
        let w = cx.size.width.get();
        let h = cx.size.height.get();
        let scale = (w / WIDTH).min(h / HEIGHT);
        let left = (w - WIDTH * scale) * 0.5;
        let top = (h - HEIGHT * scale) * 0.5;
        let point = |x, y| Origin {
            x: px(left + x * scale),
            y: px(top + y * scale),
        };
        let size = |width, height| Size {
            width: px(width * scale),
            height: px(height * scale),
        };

        cx.sprite(point(0., 0.), size(WIDTH, HEIGHT), &self.sky)?;
        for (layer, top, height, travel) in [
            (&self.pines, 84., 64., distance * 0.25),
            (&self.road, 136., 44., distance),
        ] {
            let shift = travel.rem_euclid(WIDTH);
            for x in [-shift, WIDTH - shift] {
                cx.sprite(point(x, top), size(WIDTH, height), layer)?;
            }
        }
        if !self.picked || !self.burst.is_finished() {
            let pickup = if self.picked { &self.burst } else { &self.star };
            cx.sprite(
                point(self.star_x + remaining - 16., STAR_Y - 16.),
                size(32., 32.),
                pickup.frame(),
            )?;
        }
        let pose = if self.air < JUMP_TIME {
            &self.jump
        } else {
            &self.run
        };
        cx.sprite(point(RUNNER_X - 16., y - 16.), size(32., 32.), pose.frame())?;

        if left > 0. {
            for x in [0., w - left] {
                cx.fill_rect(
                    Origin {
                        x: px(x),
                        y: px(0.),
                    },
                    Size {
                        width: px(left),
                        height: px(h),
                    },
                    rgb(0x171734),
                )?;
            }
        }
        Ok(())
    }
}
