use crate::{TileCollision, TileMotion, Tilemap};
use anyhow::{Result, ensure};
use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
};
use std::time::Duration;

/// Motion tuning in world pixels and seconds. Positive Y points down.
#[derive(Clone, Copy, Debug)]
pub struct PlatformerConfig {
    /// Maximum horizontal speed in pixels per second.
    pub run_speed: Pixels,
    /// Horizontal acceleration and braking in pixels per second squared.
    pub acceleration: Pixels,
    /// Downward acceleration in pixels per second squared.
    pub gravity: Pixels,
    /// Maximum downward speed in pixels per second.
    pub fall_speed: Pixels,
    /// Initial upward speed in pixels per second.
    pub jump_speed: Pixels,
    /// Upward speed cap after releasing jump. Set equal to jump speed for fixed jumps.
    pub short_jump_speed: Pixels,
    /// Time after leaving a ledge during which a jump can still start.
    pub coyote_time: Duration,
    /// How long an early jump press can wait for landing.
    pub jump_buffer: Duration,
}

impl Default for PlatformerConfig {
    fn default() -> Self {
        Self {
            run_speed: px(128.),
            acceleration: px(1024.),
            gravity: px(768.),
            fall_speed: px(480.),
            jump_speed: px(304.),
            short_jump_speed: px(180.),
            coyote_time: Duration::from_millis(90),
            jump_buffer: Duration::from_millis(110),
        }
    }
}

/// Player intent for a single simulation step, independent of the input device.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlatformerInput {
    /// Horizontal axis from -1 (left) to 1 (right).
    pub horizontal: f32,
    /// A new jump press this step.
    pub jump_pressed: bool,
    /// Whether the jump button remains down.
    pub jump_held: bool,
    /// Request a drop through the current one-way platform instead of jumping.
    pub drop_through: bool,
}

/// A kinematic character with an axis-aligned body on a static tilemap.
#[derive(Clone, Debug)]
pub struct PlatformerController {
    config: PlatformerConfig,
    size: Size,
    previous: Origin,
    origin: Origin,
    velocity: Origin,
    grounded: bool,
    grace: f32,
    buffered: f32,
}

impl PlatformerController {
    /// Spawns a stationary character at the top-left corner of its collision box.
    pub fn new(origin: Origin, size: Size, config: PlatformerConfig) -> Result<Self> {
        ensure!(
            origin.x.get().is_finite() && origin.y.get().is_finite(),
            "invalid spawn point"
        );
        ensure!(
            [
                size.width,
                size.height,
                config.run_speed,
                config.acceleration,
                config.gravity,
                config.fall_speed,
                config.jump_speed,
                config.short_jump_speed
            ]
            .into_iter()
            .all(|v| v.is_extent() && v > px(0.))
                && config.short_jump_speed <= config.jump_speed,
            "invalid character size or platformer motion settings"
        );
        Ok(Self {
            config,
            size,
            previous: origin,
            origin,
            velocity: Origin::default(),
            grounded: false,
            grace: 0.,
            buffered: 0.,
        })
    }

    /// Current top-left corner in world coordinates.
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// Current velocity in world pixels per second.
    pub fn velocity(&self) -> Origin {
        self.velocity
    }

    /// Whether the last step ended standing on a blocking face.
    pub fn grounded(&self) -> bool {
        self.grounded
    }

    /// Cancels an early jump waiting for landing, leaving current motion intact.
    pub fn clear_buffered_jump(&mut self) {
        self.buffered = 0.;
    }

    /// Top-left corner for drawing with [`DrawContext::interpolation`](crate::DrawContext::interpolation).
    pub fn interpolated_origin(&self, fraction: f32) -> Origin {
        let t = fraction.clamp(0., 1.);
        Origin {
            x: self.previous.x + (self.origin.x - self.previous.x) * t,
            y: self.previous.y + (self.origin.y - self.previous.y) * t,
        }
    }

    /// Advances one fixed step. Returns the swept contacts, or `None` without
    /// changing the character if the step is invalid or starts inside solid terrain.
    pub fn step<C: Into<TileCollision>>(
        &mut self,
        map: Tilemap,
        delta_seconds: f32,
        input: PlatformerInput,
        mut cell: impl FnMut(u32, u32) -> C,
    ) -> Option<TileMotion> {
        let dt = delta_seconds;
        if !dt.is_finite() || dt <= 0. || !input.horizontal.is_finite() {
            return None;
        }
        let cfg = self.config;
        let target = cfg.run_speed * input.horizontal.clamp(-1., 1.);
        let change = cfg.acceleration.get() * dt;
        let vx = self.velocity.x + px((target - self.velocity.x).get().clamp(-change, change));
        let mut vy = self.velocity.y;
        let floor = if vy == px(0.) && (input.jump_pressed || input.drop_through) {
            support(map, self.origin, self.size, &mut cell)
        } else {
            None
        };
        let drop_row = floor
            .filter(|&(x, y)| input.drop_through && cell(x, y).into() == TileCollision::OneWay)
            .map(|(_, y)| y);
        let jumping = drop_row.is_none()
            && (input.jump_pressed || self.buffered > 0.)
            && (self.grounded || self.grace > 0. || floor.is_some());
        if jumping {
            vy = cfg.jump_speed * -1.;
        }
        if !input.jump_held {
            vy = vy.max(cfg.short_jump_speed * -1.);
        }
        let next_vy = (vy + cfg.gravity * dt).min(cfg.fall_speed);
        let delta = Origin {
            x: vx * dt,
            y: (vy + next_vy) * (0.5 * dt),
        };
        let motion = map.move_and_slide(self.origin, self.size, delta, |x, y| {
            match cell(x, y).into() {
                TileCollision::OneWay if Some(y) == drop_row => TileCollision::Empty,
                other => other,
            }
        })?;

        // The sweep can meet the floor at time zero and slide off its far edge.
        let grounded = delta.y > px(0.)
            && motion.hit_y.is_some()
            && (motion.origin.x == self.origin.x
                || support(map, motion.origin, self.size, &mut cell).is_some());
        self.grace = if jumping || drop_row.is_some() || grounded {
            0.
        } else if self.grounded {
            cfg.coyote_time.as_secs_f32()
        } else {
            (self.grace - dt).max(0.)
        };
        self.buffered = if jumping || drop_row.is_some() {
            0.
        } else if input.jump_pressed {
            (cfg.jump_buffer.as_secs_f32() - dt).max(0.)
        } else {
            (self.buffered - dt).max(0.)
        };
        self.velocity = Origin {
            x: if motion.hit_x.is_some() { px(0.) } else { vx },
            y: if motion.hit_y.is_some() {
                px(0.)
            } else {
                next_vy
            },
        };
        self.grounded = grounded;
        self.previous = self.origin;
        self.origin = motion.origin;
        Some(motion)
    }
}

fn support<C: Into<TileCollision>>(
    map: Tilemap,
    origin: Origin,
    size: Size,
    cell: &mut impl FnMut(u32, u32) -> C,
) -> Option<(u32, u32)> {
    // Contact positions are rounded towards free space by the tile sweep.
    let y = origin.y.get();
    map.move_and_slide(
        origin,
        size,
        Origin {
            x: px(0.),
            y: px(y.next_up() - y),
        },
        cell,
    )?
    .hit_y
}
