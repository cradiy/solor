use crate::{Instant, layout::Origin};
use std::time::Duration;

const SAMPLE_WINDOW: Duration = Duration::from_millis(120);
const STALE_AFTER: Duration = Duration::from_millis(100);
const MIN_INTERVAL: Duration = Duration::from_millis(2);

/// Estimates one contact's velocity from a short history of positions.
#[derive(Clone, Copy, Debug)]
pub struct PointerVelocityTracker {
    samples: [(Origin, Instant); 4],
    len: usize,
}

impl PointerVelocityTracker {
    /// Starts tracking at pointer down.
    pub fn new(position: Origin, at: Instant) -> Self {
        Self {
            samples: [(position, at); 4],
            len: 1,
        }
    }

    /// Records a movement in the same coordinate space as the initial press.
    pub fn record(&mut self, position: Origin, at: Instant) {
        // Coalesce bursts without evicting the last usable time interval.
        if self.len > 1 && at.saturating_duration_since(self.samples[self.len - 2].1) < MIN_INTERVAL
        {
            self.samples[self.len - 1] = (position, at);
            return;
        }
        if self.len == self.samples.len() {
            self.samples.copy_within(1.., 0);
        } else {
            self.len += 1;
        }
        self.samples[self.len - 1] = (position, at);
    }

    /// Returns `[x, y]` in logical pixels per second, or zero when samples are
    /// too close in time or motion has stopped for more than 100 ms.
    pub fn velocity(&self, now: Instant) -> [f32; 2] {
        let (last, end) = self.samples[self.len - 1];
        if now.saturating_duration_since(end) > STALE_AFTER {
            return [0.; 2];
        }
        for &(first, start) in &self.samples[..self.len - 1] {
            let elapsed = end.saturating_duration_since(start);
            if (MIN_INTERVAL..=SAMPLE_WINDOW).contains(&elapsed) {
                let dt = elapsed.as_secs_f32();
                return [(last.x - first.x).get() / dt, (last.y - first.y).get() / dt];
            }
        }
        [0.; 2]
    }
}
