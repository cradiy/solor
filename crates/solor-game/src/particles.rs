use anyhow::{Result, ensure};
use solor::layout::Origin;
use std::{collections::VecDeque, time::Duration};

/// A particle sampled at the display time of a game frame.
pub struct Particle<'a, T> {
    /// World position including velocity and acceleration.
    pub position: Origin,
    /// Elapsed fraction of this particle's lifetime.
    pub progress: f32,
    /// Application data supplied at emission.
    pub data: &'a T,
}

struct Spawn<T> {
    origin: Origin,
    velocity: Origin,
    born: f64,
    lifetime: f64,
    data: T,
}

/// A bounded set of independently timed particles under constant acceleration.
pub struct ParticleSystem<T> {
    spawns: VecDeque<Spawn<T>>,
    capacity: usize,
    acceleration: Origin,
    previous: f64,
    now: f64,
    next_expiry: f64,
}

impl<T> ParticleSystem<T> {
    /// Reserves space for a positive number of particles.
    pub fn new(capacity: usize) -> Result<Self> {
        ensure!(capacity > 0, "particle capacity must be positive");
        let mut spawns = VecDeque::new();
        spawns.try_reserve_exact(capacity)?;
        Ok(Self {
            spawns,
            capacity,
            acceleration: Origin::default(),
            previous: 0.,
            now: 0.,
            next_expiry: f64::INFINITY,
        })
    }

    /// Sets the acceleration in world pixels per second squared. Defaults to zero.
    pub fn with_acceleration(mut self, acceleration: Origin) -> Self {
        self.acceleration = acceleration;
        self
    }

    /// Emits at the current simulation time with velocity in world pixels per second.
    /// A full system reclaims expired particles first, then replaces its oldest
    /// live particle if needed. Zero lifetimes are ignored.
    pub fn emit(&mut self, origin: Origin, velocity: Origin, lifetime: Duration, data: T) {
        if lifetime.is_zero() {
            return;
        }
        if self.spawns.len() == self.capacity {
            self.retire(self.now);
            if self.spawns.len() == self.capacity {
                self.spawns.pop_front();
            }
        }
        let lifetime = lifetime.as_secs_f64();
        self.next_expiry = self.next_expiry.min(self.now + lifetime);
        self.spawns.push_back(Spawn {
            origin,
            velocity,
            born: self.now,
            lifetime,
            data,
        });
    }

    /// Advances one simulation step, retaining the previous pose for interpolation.
    pub fn advance(&mut self, delta_seconds: f32) {
        if !delta_seconds.is_finite() || delta_seconds <= 0. {
            return;
        }
        self.previous = self.now;
        self.now += f64::from(delta_seconds);
        self.retire(self.previous);
    }

    fn retire(&mut self, time: f64) {
        if time < self.next_expiry {
            return;
        }
        self.next_expiry = f64::INFINITY;
        self.spawns.retain(|s| {
            let end = s.born + s.lifetime;
            if end <= time {
                return false;
            }
            self.next_expiry = self.next_expiry.min(end);
            true
        });
    }

    /// Samples in emission order using [`DrawContext::interpolation`](crate::DrawContext::interpolation).
    /// Pass `1.0` for the current simulation state.
    pub fn particles(&self, interpolation: f32) -> impl Iterator<Item = Particle<'_, T>> {
        let t = f64::from(interpolation.clamp(0., 1.));
        let time = self.previous + (self.now - self.previous) * t;
        self.spawns.iter().filter_map(move |s| {
            if !(s.born..s.born + s.lifetime).contains(&time) {
                return None;
            }
            let age = time - s.born;
            let seconds = age as f32;
            let half_t2 = 0.5 * seconds * seconds;
            Some(Particle {
                position: Origin {
                    x: s.origin.x + s.velocity.x * seconds + self.acceleration.x * half_t2,
                    y: s.origin.y + s.velocity.y * seconds + self.acceleration.y * half_t2,
                },
                progress: (age / s.lifetime) as f32,
                data: &s.data,
            })
        })
    }

    /// Releases all particle data while keeping the reserved storage.
    pub fn clear(&mut self) {
        self.spawns.clear();
        self.previous = 0.;
        self.now = 0.;
        self.next_expiry = f64::INFINITY;
    }
}
