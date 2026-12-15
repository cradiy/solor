use std::time::Duration;

/// Simulation time advanced by elapsed host time, independent of a window.
#[derive(Clone, Debug)]
pub struct GameClock {
    mode: Mode,
}

#[derive(Clone, Debug)]
enum Mode {
    Fixed { hz: u32, max_steps: u32, phase: u32 },
    Variable { max_delta: Duration },
}

/// Updates to run before drawing one host frame.
#[derive(Clone, Copy, Debug)]
pub struct GameFrame {
    /// Number of simulation updates, possibly zero on a fast display.
    pub steps: u32,
    /// Time in seconds for each update.
    pub delta_seconds: f32,
    /// Fraction from the previous pose to the current pose for rendering.
    pub interpolation: f32,
}

impl GameClock {
    /// Runs at a fixed frequency, with at most eight updates per host frame.
    /// Rates below one tick per second are rounded up to one.
    pub fn fixed(hz: u32) -> Self {
        Self {
            mode: Mode::Fixed {
                hz: hz.max(1),
                max_steps: 8,
                phase: 0,
            },
        }
    }

    /// Advances once per nonzero frame interval, capped at `max_delta`.
    pub fn variable(max_delta: Duration) -> Self {
        Self {
            mode: Mode::Variable { max_delta },
        }
    }

    /// Bounds fixed-step catch-up work. Excess whole steps are discarded.
    pub fn max_steps(mut self, limit: u32) -> Self {
        if let Mode::Fixed { max_steps, .. } = &mut self.mode {
            *max_steps = limit.max(1);
        }
        self
    }

    /// Consumes active time, retaining only the fractional tick for the next frame.
    pub fn advance(&mut self, elapsed: Duration) -> GameFrame {
        match &mut self.mode {
            Mode::Fixed {
                hz,
                max_steps,
                phase,
            } => {
                // Accumulate fractions of a tick to avoid rounding 1 / hz to nanoseconds.
                const ONE: u128 = 1_000_000_000;
                let ticks = elapsed.as_nanos() * u128::from(*hz) + u128::from(*phase);
                *phase = (ticks % ONE) as u32;
                GameFrame {
                    steps: (ticks / ONE).min(u128::from(*max_steps)) as u32,
                    delta_seconds: 1.0 / *hz as f32,
                    interpolation: (*phase as f32 / ONE as f32).min(1.0f32.next_down()),
                }
            }
            Mode::Variable { max_delta } => {
                let dt = elapsed.min(*max_delta);
                GameFrame {
                    steps: u32::from(!dt.is_zero()),
                    delta_seconds: dt.as_secs_f32(),
                    interpolation: 1.0,
                }
            }
        }
    }
}
