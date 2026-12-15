use super::Tilemap;
use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
};
use std::ops::Range;

/// Result of sweeping an axis-aligned rectangle against solid cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileMotion {
    /// Final top-left corner in world coordinates.
    pub origin: Origin,
    /// Column and row of the cell that stopped horizontal motion.
    pub hit_x: Option<(u32, u32)>,
    /// Column and row of the cell that stopped vertical motion.
    pub hit_y: Option<(u32, u32)>,
}

impl Tilemap {
    /// Moves a rectangle by a world-space displacement and slides along solid cells.
    /// Outside the grid is empty. A direct hit on an isolated corner stops both axes.
    ///
    /// Returns `None` if the rectangle starts inside a solid cell, has nonpositive
    /// dimensions or the motion is not finite. Touching an edge is a valid start.
    pub fn move_and_slide(
        self,
        origin: Origin,
        size: Size,
        delta: Origin,
        mut solid: impl FnMut(u32, u32) -> bool,
    ) -> Option<TileMotion> {
        let mut x = Sweep::new(
            self.origin.x,
            self.tile.width,
            self.columns,
            origin.x,
            size.width,
            delta.x,
        )?;
        let mut y = Sweep::new(
            self.origin.y,
            self.tile.height,
            self.rows,
            origin.y,
            size.height,
            delta.y,
        )?;
        if !x.reaches_grid() || !y.reaches_grid() {
            return Some(TileMotion {
                origin: Origin {
                    x: x.finish(),
                    y: y.finish(),
                },
                hit_x: None,
                hit_y: None,
            });
        }
        let columns = x.initial_span();
        if !columns.is_empty()
            && y.initial_span()
                .any(|row| columns.clone().any(|col| solid(col, row)))
        {
            return None;
        }

        // Visit only the strips entered by the two leading edges, in time order.
        loop {
            let t = x.time.min(y.time);
            if t > 1. {
                break;
            }
            let cross_x = x.time == t;
            let cross_y = y.time == t;
            let col = x.cell as u32;
            let row = y.cell as u32;
            if cross_x && let Some(r) = y.span_at(&x).find(|&r| solid(col, r)) {
                x.hit = Some((col, r));
            }
            if cross_y && let Some(c) = x.span_at(&y).find(|&c| solid(c, row)) {
                y.hit = Some((c, row));
            }
            // A face takes precedence over the diagonal cell at a wall seam.
            if cross_x && cross_y && x.hit.is_none() && y.hit.is_none() && solid(col, row) {
                x.hit = Some((col, row));
                y.hit = Some((col, row));
            }
            if cross_x {
                x.advance();
            }
            if cross_y {
                y.advance();
            }
        }
        Some(TileMotion {
            origin: Origin {
                x: x.finish(),
                y: y.finish(),
            },
            hit_x: x.hit,
            hit_y: y.hit,
        })
    }
}

struct Sweep {
    base: f64,
    step: f64,
    count: u32,
    start: f64,
    extent: f64,
    delta: f64,
    cell: i64,
    time: f64,
    hit: Option<(u32, u32)>,
}

impl Sweep {
    fn new(
        base: Pixels,
        step: Pixels,
        count: u32,
        start: Pixels,
        extent: Pixels,
        delta: Pixels,
    ) -> Option<Self> {
        if !base.get().is_finite() || !extent.is_extent() || extent == px(0.) {
            return None;
        }
        // Sweep to the representable endpoint that the next step will receive.
        let end = start.checked_add(delta)?;
        let mut axis = Self {
            base: base.into(),
            step: step.into(),
            count,
            start: start.into(),
            extent: extent.into(),
            delta: f64::from(end) - f64::from(start),
            cell: 0,
            time: f64::INFINITY,
            hit: None,
        };
        if axis.delta != 0. {
            let covered = axis.initial_span();
            axis.cell = if axis.delta > 0. {
                i64::from(covered.end)
            } else {
                i64::from(covered.start) - 1
            };
            axis.schedule();
        }
        Some(axis)
    }

    fn reaches_grid(&self) -> bool {
        self.count > 0
            && self.start + self.delta.max(0.) + self.extent >= self.base
            && self.start + self.delta.min(0.) <= self.base + f64::from(self.count) * self.step
    }

    fn initial_span(&self) -> Range<u32> {
        self.span(self.start - self.base, 1.)
    }

    fn span_at(&self, crossing: &Self) -> Range<u32> {
        if self.hit.is_some() || self.time == crossing.time {
            return self.span(self.contact() - self.base, 1.);
        }
        // Keep the crossing time as a fraction until conversion to cell indices.
        // Rounding time first can turn a tangent into a tiny positive overlap.
        let distance = (crossing.contact() - crossing.start).abs();
        let speed = crossing.delta.abs();
        self.span(
            (self.start - self.base) * speed + self.delta * distance,
            speed,
        )
    }

    fn span(&self, numerator: f64, denominator: f64) -> Range<u32> {
        let step = self.step * denominator;
        let first = (numerator / step).floor() as u32;
        let end = ((numerator + self.extent * denominator) / step).ceil() as u32;
        first.min(self.count)..end.min(self.count)
    }

    fn contact(&self) -> f64 {
        let edge = self.base + self.cell as f64 * self.step;
        if self.delta > 0. {
            edge - self.extent
        } else {
            edge + self.step
        }
    }

    fn schedule(&mut self) {
        self.time = if (0..i64::from(self.count)).contains(&self.cell) {
            (self.contact() - self.start) / self.delta
        } else {
            f64::INFINITY
        };
    }

    fn advance(&mut self) {
        if self.hit.is_some() {
            self.time = f64::INFINITY;
        } else {
            self.cell += if self.delta > 0. { 1 } else { -1 };
            self.schedule();
        }
    }

    fn finish(&self) -> Pixels {
        if self.hit.is_none() {
            return px((self.start + self.delta) as f32);
        }
        // Round toward free space so the next step can start flush with a wall.
        let at = self.contact();
        let rounded = at as f32;
        px(if self.delta > 0. && f64::from(rounded) > at {
            rounded.next_down()
        } else if self.delta < 0. && f64::from(rounded) < at {
            rounded.next_up()
        } else {
            rounded
        })
    }
}
