//! Cross the floating islands, light the flag and bring the stars to the gate.
mod art;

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
use solor_game::{
    Camera2D, DrawContext, Game, GamePointer, ParticleSystem, PlatformerConfig,
    PlatformerController, PlatformerInput, SpriteAnimation, SpriteAtlas, TileCollision, Tilemap,
    UpdateContext, game,
};
use solor_platform::{WindowOptions, run_window};
use std::{f32::consts::TAU, time::Duration};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 180.;
const CAMERA: Camera2D = Camera2D::fit(px(WIDTH), px(HEIGHT));
const COLUMNS: u32 = 66;
const FLAG: f32 = 424.;
const GATE: f32 = 1016.;
const STARS: [(f32, f32); 10] = [
    (80., 82.),
    (136., 88.),
    (200., 66.),
    (296., 80.),
    (360., 36.),
    (488., 82.),
    (548., 66.),
    (656., 64.),
    (764., 66.),
    (906., 72.),
];

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn size(w: f32, h: f32) -> Size {
    Size {
        width: px(w),
        height: px(h),
    }
}

fn camera_left(player_x: f32) -> f32 {
    // Match the player's speed gradually over three tiles at either end of the trail.
    const HALF: f32 = 24.;
    let ramp = |distance: f32| (distance + HALF).max(0.).powi(2) / (4. * HALF);
    let travel = COLUMNS as f32 * 16. - WIDTH;
    let target = player_x - 108.;
    if target < HALF {
        ramp(target)
    } else if target > travel - HALF {
        travel - ramp(travel - target)
    } else {
        target
    }
}

fn terrain(x: u32, y: u32) -> Option<usize> {
    if matches!(
        (x, y),
        (4..=5, 6) | (11..=13, 5) | (17..=20, 6) | (33..=35, 5) | (39..=42, 5) | (46..=48, 5)
    ) {
        return Some(art::PLANK);
    }
    let top = match x {
        0..=6 | 58..=65 => 9,
        9..=14 | 23..=29 | 45..=49 => 8,
        32..=36 | 52..=55 => 7,
        _ => return None,
    };
    match y.cmp(&top) {
        std::cmp::Ordering::Greater => Some(art::ROCK),
        std::cmp::Ordering::Equal => Some(art::GRASS),
        std::cmp::Ordering::Less if y + 1 == top && x.is_multiple_of(3) => Some(art::MEADOW),
        _ => None,
    }
}

fn collision(x: u32, y: u32) -> TileCollision {
    match terrain(x, y) {
        Some(art::GRASS | art::ROCK) => TileCollision::Solid,
        Some(art::PLANK) => TileCollision::OneWay,
        _ => TileCollision::Empty,
    }
}

fn main() -> Result<()> {
    run_window(
        WindowOptions::new("Skytrail").size(px(960.), px(540.)),
        Ui::new(),
        view()?,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Left,
    Right,
    Jump,
    Drop,
    Restart,
    Steer,
}

const TOUCH_ACTIONS: [Action; 3] = [Action::Steer, Action::Jump, Action::Drop];

fn touch_action(pointer: &GamePointer) -> Option<Action> {
    let point = pointer.world_position(CAMERA)?;
    Some(if point.x < px(WIDTH * 0.5) {
        Action::Steer
    } else if point.y > px(HEIGHT * 0.8) {
        Action::Drop
    } else {
        Action::Jump
    })
}

fn steering_axis(point: Origin) -> f32 {
    const DEAD_ZONE: f32 = 4.;
    const FULL_SPEED: f32 = 24.;
    let offset = point.x.get() - WIDTH * 0.25;
    let strength = (offset.abs() - DEAD_ZONE) / (FULL_SPEED - DEAD_ZONE);
    offset.signum() * strength.clamp(0., 1.)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Progress {
    collected: [bool; STARS.len()],
    checkpoint: bool,
    finished: bool,
}

impl Progress {
    fn score(self) -> SharedString {
        let count = self.collected.iter().filter(|&&v| v).count();
        format!("{count} / {}", STARS.len()).into()
    }

    fn title(self) -> &'static str {
        if self.finished {
            "Trail complete!   ·   R to replay"
        } else if self.checkpoint {
            "Skytrail   /   High pass"
        } else {
            "Skytrail   /   Sundown"
        }
    }
}

fn view() -> Result<impl Render> {
    let sprites = SpriteAtlas::grid(
        ImageAsset::from_bytes(include_bytes!("../moonbound/sprites.png"))?,
        6,
        3,
    )?
    .with_sampling(ImageSampling::Nearest);
    let icon = sprites.frame(9)?;
    let level = Skytrail::new(&sprites)?;
    Ok(component(move |cx| {
        let score = cx.signal(level.progress.score());
        let title = cx.signal(SharedString::from(level.progress.title()));
        let mut viewport = game(level);
        for action in TOUCH_ACTIONS {
            viewport = viewport.bind_pointer_when(PointerButton::Primary, action, move |p| {
                touch_action(p) == Some(action)
            });
        }
        div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(rgb(0x191736))
            .text_color(rgb(0xfff5d4))
            .child(
                viewport
                    .w_full()
                    .h_full()
                    .tick_rate(120)
                    .auto_focus()
                    .bind(Key::ArrowLeft, Action::Left)
                    .bind(Key::A, Action::Left)
                    .bind(Key::ArrowRight, Action::Right)
                    .bind(Key::D, Action::Right)
                    .bind(Key::ArrowUp, Action::Jump)
                    .bind(Key::W, Action::Jump)
                    .bind(Key::Space, Action::Jump)
                    .bind(Key::ArrowDown, Action::Drop)
                    .bind(Key::S, Action::Drop)
                    .bind(Key::R, Action::Restart)
                    .on_event(move |progress, cx| {
                        cx.set(score, progress.score())?;
                        cx.set(title, progress.title().into())
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(20.))
                    .right(px(20.))
                    .flex_row()
                    .items_center()
                    .font_weight(700)
                    .text_size(px(20.))
                    .pointer_events(PointerEvents::None)
                    .child(text(title).flex_1())
                    .child(image(icon).size(px(32.)))
                    .child(text(score)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(10.))
                    .w_full()
                    .items_center()
                    .pointer_events(PointerEvents::None)
                    .child(
                        text("A D   Move       Space   Jump       S   Drop       R   Restart")
                            .text_size(px(14.))
                            .font_weight(600)
                            .bg(rgb(0x211837))
                            .rounded_full()
                            .px(px(14.))
                            .py(px(4.)),
                    ),
            )
    }))
}

struct Skytrail {
    grid: Tilemap,
    atlas: SpriteAtlas,
    courier: SpriteAtlas,
    sky: ImageFill,
    pines: ImageFill,
    star: SpriteAnimation,
    sparks: ParticleSystem<()>,
    start: PlatformerController,
    checkpoint: PlatformerController,
    player: PlatformerController,
    progress: Progress,
    left: bool,
    phase: f32,
}

impl Skytrail {
    fn new(sprites: &SpriteAtlas) -> Result<Self> {
        let spawn = |x: f32, y: f32| {
            PlatformerController::new(
                point(x - 6., y - 14.),
                size(12., 14.),
                PlatformerConfig::default(),
            )
        };
        let start = spawn(32., 144.)?;
        let layer = |bytes: &[u8]| -> Result<_> {
            Ok(ImageFill::from(ImageAsset::from_bytes(bytes)?)
                .with_sampling(ImageSampling::Nearest))
        };
        Ok(Self {
            grid: Tilemap::new(COLUMNS, 12, size(16., 16.))?,
            atlas: art::terrain()?,
            courier: art::courier()?,
            sky: layer(include_bytes!("../moonbound/sky.png"))?,
            pines: layer(include_bytes!("../moonbound/pines.png"))?,
            star: sprites.animation([9, 10, 11, 10], 8)?,
            sparks: ParticleSystem::new(48)?.with_acceleration(point(0., 220.)),
            player: start.clone(),
            start,
            checkpoint: spawn(FLAG, 128.)?,
            progress: Progress::default(),
            left: false,
            phase: 0.,
        })
    }

    fn burst(&mut self, x: f32, y: f32) {
        for i in 0..14 {
            let (s, c) = (TAU * i as f32 / 14.).sin_cos();
            let speed = if i % 2 == 0 { 68. } else { 42. };
            self.sparks.emit(
                point(x, y),
                point(c * speed, s * speed - 34.),
                Duration::from_millis(470),
                (),
            );
        }
    }

    fn tick(&mut self, dt: f32, input: PlatformerInput) {
        self.sparks.advance(dt);
        self.star.advance(dt);
        self.phase = (self.phase + dt).fract();
        if self.progress.finished {
            return;
        }
        let moved = self.player.step(self.grid, dt, input, collision);
        let p = self.player.origin();
        let (x, y) = (p.x.get() + 6., p.y.get() + 7.);
        if moved.is_none() || y > HEIGHT + 8. || x < 0. || x > COLUMNS as f32 * 16. {
            self.player.clone_from(if self.progress.checkpoint {
                &self.checkpoint
            } else {
                &self.start
            });
            self.left = false;
            return;
        }
        if input.horizontal != 0. {
            self.left = input.horizontal < 0.;
        }
        for (i, (sx, sy)) in STARS.into_iter().enumerate() {
            if !self.progress.collected[i] && (sx - x).hypot(sy - y) < 15. {
                self.progress.collected[i] = true;
                self.burst(sx, sy);
            }
        }
        if !self.progress.checkpoint && (x - FLAG).abs() < 12. && y > 96. {
            self.progress.checkpoint = true;
            self.burst(FLAG, 102.);
        }
        if (x - GATE).abs() < 12. && self.player.grounded() {
            self.progress.finished = true;
            self.burst(GATE, 120.);
        }
    }
}

impl Game for Skytrail {
    type Action = Action;
    type Event = Progress;

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        let keys = cx.input;
        let previous = self.progress;
        let replay = previous.finished
            && TOUCH_ACTIONS
                .into_iter()
                .any(|action| keys.pointers(action).any(|p| p.pressed));
        if keys.pressed(Action::Restart) || replay {
            self.progress = Progress::default();
            self.player.clone_from(&self.start);
            self.sparks.clear();
            self.left = false;
            if previous != self.progress {
                cx.emit(self.progress);
            }
            return;
        }
        let mut intent = PlatformerInput {
            horizontal: keys.axis(Action::Left, Action::Right),
            jump_pressed: keys.pressed(Action::Jump),
            jump_held: keys.held(Action::Jump),
            drop_through: keys.pressed(Action::Drop),
        };
        if let Some(p) = keys
            .pointers(Action::Steer)
            .rev()
            .filter(|p| !p.released)
            .find_map(|p| p.world_position_unclipped(CAMERA))
        {
            intent.horizontal = steering_axis(p);
        }
        self.tick(cx.delta_seconds(), intent);
        if previous != self.progress {
            cx.emit(self.progress);
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        let t = cx.interpolation();
        let p = if self.progress.finished {
            self.player.origin()
        } else {
            self.player.interpolated_origin(t)
        };
        let scroll = camera_left(p.x.get());
        let camera = CAMERA.centered_at(point(scroll + WIDTH / 2., HEIGHT / 2.));
        cx.with_camera(CAMERA, |world| {
            world.sprite(point(0., 0.), size(WIDTH, HEIGHT), &self.sky)?;
            let shift = (scroll * 0.25).rem_euclid(WIDTH);
            for x in [-shift, WIDTH - shift] {
                world.sprite(point(x, 111.), size(WIDTH, 69.), &self.pines)?;
            }
            Ok(())
        })?;
        cx.with_camera(camera, |world| {
            world.tilemap(self.grid, &self.atlas, terrain)?;
            let flag = if self.progress.checkpoint {
                art::LIT_FLAG
            } else {
                art::FLAG
            };
            world.sprite(
                point(FLAG - 6., 96.),
                size(32., 32.),
                self.atlas.frame(flag)?,
            )?;
            world.sprite(
                point(GATE - 20., 104.),
                size(40., 40.),
                self.atlas.frame(art::GATE)?,
            )?;
            for (i, (x, y)) in STARS.into_iter().enumerate() {
                if !self.progress.collected[i]
                    && (scroll - 12.0..=scroll + WIDTH + 12.).contains(&x)
                {
                    let bob = (self.phase * TAU + i as f32).sin() * 1.5;
                    world.sprite(
                        point(x - 12., y + bob - 12.),
                        size(24., 24.),
                        self.star.frame(),
                    )?;
                }
            }
            for spark in self.sparks.particles(t) {
                let side = 3. * (1. - spark.progress);
                world.fill_rect(spark.position, size(side, side), rgb(0xfff597))?;
            }
            let pose = if self.progress.finished {
                0
            } else if !self.player.grounded() {
                2
            } else {
                usize::from(self.player.velocity().x != px(0.) && (self.phase * 7.).fract() < 0.5)
            };
            let cat = self.courier.frame(3 * usize::from(self.left) + pose)?;
            world.sprite(point(p.x.get() - 4., p.y.get() - 6.), size(20., 20.), cat)
        })
    }
}
