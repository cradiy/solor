use super::{ROW, Rect, edge};
use solor::{Draw, Fill, raster::same_draw};
use std::io::{self, Write};

pub(super) struct Repair {
    pub rows: Rect,
    // Signed row displacement of the retained text, positive downward.
    pub shift: isize,
}

impl Repair {
    pub fn full(rows: Rect) -> Self {
        Self { rows, shift: 0 }
    }

    pub fn exposed(&self) -> Rect {
        let mut rows = self.rows;
        if self.shift > 0 {
            rows.bottom = rows.y + self.shift.unsigned_abs();
        } else if self.shift < 0 {
            rows.y = rows.bottom - self.shift.unsigned_abs();
        }
        rows
    }

    pub fn scroll(&self, out: &mut impl Write, height: usize) -> io::Result<()> {
        let top = self.rows.y + 1;
        let bottom = self.rows.bottom;
        let command = if self.shift < 0 { 'M' } else { 'L' };
        // Insert/delete affects the cursor row through the bottom margin.
        if bottom < height {
            write!(out, "\x1b[{top};{bottom}r")?;
        }
        let result = write!(
            out,
            "\x1b[{top};1H\x1b[{}{command}",
            self.shift.unsigned_abs()
        );
        if bottom < height {
            out.write_all(b"\x1b[r")?;
        }
        result
    }

    pub fn between(old: &[Draw], new: &[Draw], viewport: Rect) -> Self {
        let prefix = old
            .iter()
            .zip(new)
            .take_while(|(a, b)| same_draw(a, b))
            .count();
        let (before, after) = (&old[prefix..], &new[prefix..]);
        let suffix = before
            .iter()
            .rev()
            .zip(after.iter().rev())
            .take_while(|(a, b)| same_draw(a, b))
            .count();
        let before = &before[..before.len() - suffix];
        let after = &after[..after.len() - suffix];
        // Cover both sides of a wide glyph, including any cells revealed by removal.
        let mut rows = Rect {
            y: viewport.bottom,
            bottom: 0,
            ..viewport
        };
        for draw in before.iter().chain(after) {
            let rect = coverage(draw, viewport);
            if !rect.empty() {
                rows.y = rows.y.min(rect.y);
                rows.bottom = rows.bottom.max(rect.bottom);
            }
        }
        if let ([from], [to]) = (before, after)
            && let Some(shift) = text_shift(from, to, rows)
            && new[..prefix]
                .iter()
                .chain(&new[new.len() - suffix..])
                .all(|draw| uniform_rows(draw, rows))
        {
            return Self { rows, shift };
        }
        // For a near-full repaint, swap buffers instead of copying most rows back.
        if rows.bottom.saturating_sub(rows.y) * 4 >= viewport.bottom * 3 {
            Self::full(viewport)
        } else {
            Self::full(rows)
        }
    }
}

fn coverage(draw: &Draw, viewport: Rect) -> Rect {
    let clip = viewport.clipped(draw);
    if clip.empty() {
        return clip;
    }
    match draw {
        Draw::Fill { origin, size, .. } | Draw::Border { origin, size, .. } => {
            clip.intersect(Rect::bounds(*origin, *size))
        }
        Draw::Text {
            origin,
            paragraph,
            span,
            ..
        } => {
            let mut rows = Rect {
                y: clip.bottom,
                bottom: 0,
                ..clip
            };
            for (n, line) in paragraph.lines.iter().enumerate() {
                if span.as_ref().is_some_and(|s| s.line != n) {
                    continue;
                }
                let y = edge(origin.y.get() + line.top, ROW);
                if (clip.y..clip.bottom).contains(&y) {
                    rows.y = rows.y.min(y);
                    rows.bottom = rows.bottom.max(y + 1);
                }
            }
            rows
        }
        _ => clip,
    }
}

// Reuse composed cells only where all stationary layers look identical on every row.
fn uniform_rows(draw: &Draw, rows: Rect) -> bool {
    let rect = coverage(draw, rows);
    rect.empty()
        || (rect.y == rows.y
            && rect.bottom == rows.bottom
            && matches!(
                draw,
                Draw::Fill {
                    fill: Fill::Solid(_),
                    ..
                }
            ))
}

fn text_shift(from: &Draw, to: &Draw, rows: Rect) -> Option<isize> {
    let (
        Draw::Text {
            origin: old,
            paragraph,
            ..
        },
        Draw::Text { origin: new, .. },
    ) = (from, to)
    else {
        return None;
    };
    let delta = (new.y.get() - old.y.get()) / ROW;
    if delta == 0.
        || delta.fract() != 0.
        || delta.abs() >= rows.bottom.saturating_sub(rows.y) as f32
    {
        return None;
    }
    let mut moved = from.clone();
    if let Draw::Text { origin, .. } = &mut moved {
        origin.y = new.y;
    }
    if !same_draw(&moved, to) {
        return None;
    }
    // Rounding across zero can move a half-cell line by an extra row.
    paragraph
        .lines
        .iter()
        .all(|line| {
            ((new.y.get() + line.top) / ROW).round() - ((old.y.get() + line.top) / ROW).round()
                == delta
        })
        .then_some(delta as isize)
}
