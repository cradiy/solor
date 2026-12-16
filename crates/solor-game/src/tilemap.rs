mod collision;
mod path;
mod ray;

pub use collision::{TileCollision, TileMotion};
pub use path::{PathSearch, PathStatus};

use anyhow::{Result, ensure};
use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
};
use std::ops::Range;

use crate::{SpriteAtlas, WorldDrawContext};

/// Geometry of a rectangular world grid. The game supplies the visible cells at draw time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilemap {
    columns: u32,
    rows: u32,
    tile: Size,
    origin: Origin,
}

impl Tilemap {
    /// Places cell (0, 0) at the world origin. Tile dimensions must be positive.
    pub fn new(columns: u32, rows: u32, tile: Size) -> Result<Self> {
        ensure!(
            [tile.width, tile.height]
                .into_iter()
                .all(|v| v.is_extent() && v > px(0.)),
            "tile dimensions must be finite and positive"
        );
        Ok(Self {
            columns,
            rows,
            tile,
            origin: Origin::default(),
        })
    }

    /// Places the top-left corner of the map at a world position.
    pub fn at(mut self, origin: Origin) -> Self {
        self.origin = origin;
        self
    }

    /// Returns the column and row under a world point, excluding the right and bottom edges.
    pub fn cell_at(self, point: Origin) -> Option<(u32, u32)> {
        let index = |value: Pixels, start: Pixels, step: Pixels, count: u32| {
            let n = (f64::from(value) - f64::from(start)) / f64::from(step);
            (0.0..f64::from(count)).contains(&n).then_some(n as u32)
        };
        Some((
            index(point.x, self.origin.x, self.tile.width, self.columns)?,
            index(point.y, self.origin.y, self.tile.height, self.rows)?,
        ))
    }
}

struct Axis {
    cells: Range<u32>,
    start: f64,
    step: f64,
}

impl Axis {
    fn new(
        origin: Pixels,
        tile: Pixels,
        count: u32,
        center: Pixels,
        scale: f32,
        offset: Pixels,
        extent: Pixels,
    ) -> Self {
        // Keep the camera-relative calculation precise even far from cell zero.
        let step = f64::from(tile) * f64::from(scale);
        let start =
            (f64::from(origin) - f64::from(center)) * f64::from(scale) + f64::from(extent) * 0.5;
        let first = (-start / step).floor() as u32;
        let end = ((f64::from(extent) - start) / step).ceil() as u32;
        Self {
            cells: first..end.min(count),
            start: f64::from(offset) + start,
            step,
        }
    }

    fn edge(&self, index: u32) -> Pixels {
        px((self.start + f64::from(index) * self.step) as f32)
    }
}

impl WorldDrawContext<'_, '_> {
    /// Queries visible cells in row order. Return an atlas frame index or `None` for a gap.
    pub fn tilemap(
        &mut self,
        map: Tilemap,
        atlas: &SpriteAtlas,
        mut tile: impl FnMut(u32, u32) -> Option<usize>,
    ) -> Result<()> {
        let view = self.view;
        let x = Axis::new(
            map.origin.x,
            map.tile.width,
            map.columns,
            view.center.x,
            view.scale,
            view.offset.x,
            view.size.width,
        );
        let y = Axis::new(
            map.origin.y,
            map.tile.height,
            map.rows,
            view.center.y,
            view.scale,
            view.offset.y,
            view.size.height,
        );
        if x.cells.is_empty() {
            return Ok(());
        }
        for row in y.cells.clone() {
            let top = y.edge(row);
            let height = y.edge(row + 1) - top;
            for col in x.cells.clone() {
                let Some(index) = tile(col, row) else {
                    continue;
                };
                let left = x.edge(col);
                self.paint.paint_tile(
                    Origin { x: left, y: top },
                    Size {
                        width: x.edge(col + 1) - left,
                        height,
                    },
                    &atlas.frame(index)?,
                )?;
            }
        }
        Ok(())
    }
}
