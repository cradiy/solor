use crate::pixels::{blend, blend_solid_span};
use solor::{
    Checkerboard, Rgba,
    raster::{Clip, RasterScale},
};

struct ColumnRun {
    end: i64,
    horizontal: f64,
}

pub(crate) struct CheckerBrush {
    color: Rgba,
    left: f64,
    top: f64,
    cell: f64,
    first_column: i64,
    runs: Vec<ColumnRun>,
}

impl CheckerBrush {
    pub(crate) fn new(
        pattern: Checkerboard,
        left: f64,
        top: f64,
        scale: RasterScale,
        clip: Clip,
    ) -> Self {
        let mut brush = Self {
            color: pattern.color,
            left,
            top,
            cell: f64::from(pattern.cell_size()) * scale.0,
            first_column: clip.left,
            runs: Vec::new(),
        };
        // Reuse equal horizontal filter weights across rows of this clip.
        // Very fine cells have few adjacent pixels to batch.
        if (2..=8192).contains(&(clip.right - clip.left))
            && clip.bottom - clip.top >= 2
            && brush.cell >= 2.0
        {
            let mut previous = brush.integral(clip.left as f64 - left);
            for x in clip.left..clip.right {
                let next = brush.integral((x + 1) as f64 - left);
                let horizontal = next - previous;
                if let Some(run) = brush.runs.last_mut()
                    && run.horizontal == horizontal
                {
                    run.end = x + 1;
                } else {
                    brush.runs.push(ColumnRun {
                        end: x + 1,
                        horizontal,
                    });
                }
                previous = next;
            }
        }
        brush
    }

    // The integral of alternating +1/-1 cells is a triangle wave. Its difference
    // across a device pixel filters even cells smaller than that pixel.
    fn integral(&self, position: f64) -> f64 {
        let period = 2.0 * self.cell;
        let phase = position.rem_euclid(period);
        phase.min(period - phase)
    }

    pub(crate) fn blend_span(&self, pixels: &mut [[u8; 4]], from: i64, row: i64, coverage: u8) {
        let y = row as f64 - self.top;
        let vertical = self.integral(y + 1.) - self.integral(y);
        let coverage_at = |horizontal: f64| {
            (0.5 * (1.0 - horizontal * vertical) * f64::from(coverage)).round() as u8
        };
        let to = from + pixels.len() as i64;
        if pixels.len() > 1
            && from >= self.first_column
            && self.runs.last().is_some_and(|run| to <= run.end)
        {
            let first = self.runs.partition_point(|run| run.end <= from);
            let mut start = 0;
            for run in &self.runs[first..] {
                let end = (run.end.min(to) - from) as usize;
                let covered = coverage_at(run.horizontal);
                if covered != 0 {
                    blend_solid_span(&mut pixels[start..end], self.color, covered);
                }
                if run.end >= to {
                    break;
                }
                start = end;
            }
            return;
        }
        let mut previous = self.integral(from as f64 - self.left);
        for (x, pixel) in (from..).zip(pixels) {
            let next = self.integral((x + 1) as f64 - self.left);
            let covered = coverage_at(next - previous);
            if covered != 0 {
                blend(pixel, self.color, covered);
            }
            previous = next;
        }
    }
}
