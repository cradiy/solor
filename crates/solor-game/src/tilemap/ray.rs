use super::Tilemap;
use crate::Contact;
use solor::{Pixels, layout::Origin};

impl Tilemap {
    /// Returns the first solid (column, row) and contact along a finite world ray.
    /// Time is relative to the entire segment, including parts outside the grid.
    /// Starting inside hits immediately. Grazing edges and zero-length rays miss.
    pub fn raycast(
        self,
        from: Origin,
        to: Origin,
        mut solid: impl FnMut(u32, u32) -> bool,
    ) -> Option<((u32, u32), Contact)> {
        if from == to {
            return None;
        }
        let mut x = Axis::new(from.x, to.x, self.origin.x, self.tile.width, self.columns)?;
        let mut y = Axis::new(from.y, to.y, self.origin.y, self.tile.height, self.rows)?;
        let mut time = 0_f64.max(x.entry()).max(y.entry());
        if time > 1. {
            return None;
        }
        let mut normal = [x.seek(time)?, y.seek(time)?];
        loop {
            let cell = (x.cell as u32, y.cell as u32);
            if solid(cell.0, cell.1) {
                return Some((
                    cell,
                    Contact {
                        time: time as f32,
                        normal: normal.map(f32::from),
                    },
                ));
            }
            time = x.next.min(y.next);
            if time > 1. {
                return None;
            }
            // At a corner the ray enters only the diagonal neighbor.
            normal = [x.advance(time)?, y.advance(time)?];
        }
    }
}

struct Axis {
    start: f64,
    delta: f64,
    pitch: f64,
    count: i64,
    cell: i64,
    next: f64,
}

impl Axis {
    fn new(from: Pixels, to: Pixels, base: Pixels, pitch: Pixels, count: u32) -> Option<Self> {
        let start = f64::from(from) - f64::from(base);
        let delta = f64::from(to) - f64::from(from);
        if count == 0 || !start.is_finite() || !delta.is_finite() {
            return None;
        }
        Some(Self {
            start,
            delta,
            pitch: pitch.into(),
            count: count.into(),
            cell: 0,
            next: f64::INFINITY,
        })
    }

    fn entry(&self) -> f64 {
        if self.delta == 0. {
            return f64::NEG_INFINITY;
        }
        self.crossing(if self.delta > 0. { 0 } else { self.count })
    }

    // Measure every crossing from the original endpoint to avoid accumulated drift.
    fn crossing(&self, edge: i64) -> f64 {
        (edge as f64 * self.pitch - self.start) / self.delta
    }

    fn seek(&mut self, time: f64) -> Option<i8> {
        let position = (self.start + self.delta * time) / self.pitch;
        self.cell = position.floor() as i64;
        if self.delta == 0. {
            return (position.fract() != 0. && (0..self.count).contains(&self.cell)).then_some(0);
        }

        // Clipping can round the starting point onto either side of a grid line.
        // Compare crossing times to select the cell immediately after entry.
        self.cell = self.cell.clamp(0, self.count - 1);
        let near = self.cell + i64::from(self.delta < 0.);
        let step = self.delta.signum() as i64;
        if self.crossing(near) > time {
            self.cell -= step;
        } else if self.crossing(near + step) <= time {
            self.cell += step;
        }
        if !(0..self.count).contains(&self.cell) {
            return None;
        }
        let near = self.cell + i64::from(self.delta < 0.);
        self.next = self.crossing(near + step);
        Some(if self.crossing(near) == time {
            -step as i8
        } else {
            0
        })
    }

    fn advance(&mut self, time: f64) -> Option<i8> {
        if self.next != time {
            return Some(0);
        }
        let step = self.delta.signum() as i64;
        self.cell += step;
        if !(0..self.count).contains(&self.cell) {
            return None;
        }
        self.next = self.crossing(self.cell + i64::from(step > 0));
        Some(-step as i8)
    }
}
