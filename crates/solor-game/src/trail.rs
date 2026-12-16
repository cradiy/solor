use anyhow::{Result, ensure};
use solor::{Pixels, layout::Origin, px};
use std::{collections::VecDeque, time::Duration};

/// A point emitted along a moving object's path.
#[derive(Clone, Copy, Debug)]
pub struct TrailParticle {
    /// World position at emission.
    pub position: Origin,
    /// Unit direction of travel at emission.
    pub direction: [f32; 2],
    /// Fraction of the lifetime elapsed, from zero at birth to one at expiry.
    pub progress: f32,
}

struct Sample {
    position: Origin,
    direction: [f32; 2],
    born: f64,
}

/// Emits particles at equal distances along successive movement segments.
pub struct ParticleTrail {
    samples: VecDeque<Sample>,
    capacity: usize,
    spacing: f64,
    lifetime: f64,
    elapsed: f64,
    carry: f64,
}

impl ParticleTrail {
    /// Reserves space for the newest `capacity` particles. All arguments must be positive.
    pub fn new(capacity: usize, spacing: Pixels, lifetime: Duration) -> Result<Self> {
        let spacing = f64::from(spacing.get());
        ensure!(spacing.is_finite() && spacing > 0., "invalid trail spacing");
        ensure!(capacity > 0 && !lifetime.is_zero(), "empty particle trail");
        let mut samples = VecDeque::new();
        samples.try_reserve_exact(capacity)?;
        Ok(Self {
            samples,
            capacity,
            spacing,
            lifetime: lifetime.as_secs_f64(),
            elapsed: 0.,
            carry: 0.,
        })
    }

    /// Advances one simulation step, assuming uniform motion from `from` to `to`.
    /// Pass the same point twice to let the trail fade while stationary.
    pub fn advance(&mut self, from: Origin, to: Origin, delta_seconds: f32) {
        if !delta_seconds.is_finite() || delta_seconds <= 0. {
            return;
        }
        let dt = f64::from(delta_seconds);
        self.elapsed += dt;
        while self
            .samples
            .front()
            .is_some_and(|s| self.elapsed - s.born >= self.lifetime)
        {
            self.samples.pop_front();
        }

        let x = f64::from(to.x.get());
        let y = f64::from(to.y.get());
        let dx = x - f64::from(from.x.get());
        let dy = y - f64::from(from.y.get());
        let distance = dx.hypot(dy);
        if !distance.is_finite() || distance == 0. {
            return;
        }
        let total = self.carry + distance;
        if total < self.spacing {
            self.carry = total;
            return;
        }
        // Count back from the end to skip particles that would be overwritten.
        let count = ((total / self.spacing) as usize).min(self.capacity);
        self.carry = total % self.spacing;
        let direction = [(dx / distance) as f32, (dy / distance) as f32];
        for i in (0..count).rev() {
            let fraction = (self.carry + i as f64 * self.spacing) / distance;
            let age = dt * fraction;
            if age >= self.lifetime {
                continue;
            }
            if self.samples.len() == self.capacity {
                self.samples.pop_front();
            }
            self.samples.push_back(Sample {
                position: Origin {
                    x: px((x - dx * fraction) as f32),
                    y: px((y - dy * fraction) as f32),
                },
                direction,
                born: self.elapsed - age,
            });
        }
    }

    /// Visits live particles in emission order without advancing time.
    pub fn particles(&self) -> impl ExactSizeIterator<Item = TrailParticle> + DoubleEndedIterator {
        self.samples.iter().map(|s| TrailParticle {
            position: s.position,
            direction: s.direction,
            progress: ((self.elapsed - s.born) / self.lifetime) as f32,
        })
    }

    /// Discards the path and its partial spacing, keeping the allocation for reuse.
    pub fn clear(&mut self) {
        self.samples.clear();
        self.elapsed = 0.;
        self.carry = 0.;
    }
}
