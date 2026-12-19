use super::{ROW, Rect, line_at_row, text_row, visible_lines};
use smallvec::{SmallVec, smallvec};
use solor::{Draw, Fill, raster::same_draw, text::Line};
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

    pub fn between(old: &[Draw], new: &[Draw], viewport: Rect) -> SmallVec<[Self; 2]> {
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
        // Every band spans whole rows so replacing either half of a wide
        // glyph also repairs its neighbour.
        let mut bands = SmallVec::<[Self; 2]>::new();
        let mut add = |rect: Rect| {
            if rect.empty() {
                return;
            }
            if let Some(last) = bands.last_mut()
                && rect.y <= last.rows.bottom
                && rect.bottom >= last.rows.y
            {
                last.rows.y = last.rows.y.min(rect.y);
                last.rows.bottom = last.rows.bottom.max(rect.bottom);
            } else {
                bands.push(Self::full(Rect {
                    y: rect.y,
                    bottom: rect.bottom,
                    ..viewport
                }));
            }
        };
        if before.len() == after.len() {
            for (from, to) in before.iter().zip(after) {
                if before.len() > 1 && same_draw(from, to) {
                    continue;
                }
                let a = coverage(from, viewport);
                let b = coverage(to, viewport);
                if !a.empty() && !b.empty() {
                    let rows = Rect {
                        y: a.y.min(b.y),
                        bottom: a.bottom.max(b.bottom),
                        ..viewport
                    };
                    if before.len() == 1
                        && let Some(shift) = text_shift(from, to, rows)
                        && new[..prefix]
                            .iter()
                            .chain(&new[new.len() - suffix..])
                            .all(|draw| uniform_rows(draw, rows))
                    {
                        return smallvec![Self { rows, shift }];
                    }
                    if rows.bottom > rows.y + 1
                        && let Some(changed) = edited_rows(from, to, rows)
                    {
                        add(changed);
                        continue;
                    }
                }
                add(a);
                add(b);
            }
        } else {
            for draw in before.iter().chain(after) {
                add(coverage(draw, viewport));
            }
        }
        // Replaying a band visits the command list again. Merge small gaps
        // when a pass would visit more commands than the cells it skips.
        bands.sort_unstable_by_key(|band| band.rows.y);
        bands.dedup_by(|next, previous| {
            let gap = next.rows.y.saturating_sub(previous.rows.bottom);
            if gap * viewport.right > new.len() {
                return false;
            }
            previous.rows.bottom = previous.rows.bottom.max(next.rows.bottom);
            true
        });
        let height: usize = bands
            .iter()
            .map(|band| band.rows.bottom - band.rows.y)
            .sum();
        if height * 4 >= viewport.bottom * 3 {
            smallvec![Self::full(viewport)]
        } else {
            bands
        }
    }
}

// A new paragraph can move every subsequent byte offset without changing the
// cells on those rows. Inline styles, however, are indexed by absolute byte.
fn edited_rows(from: &Draw, to: &Draw, mut rows: Rect) -> Option<Rect> {
    let (
        Draw::Text {
            paragraph: old,
            origin,
            span: None,
            cell_style,
            ..
        },
        Draw::Text {
            paragraph: new,
            origin: at,
            ..
        },
    ) = (from, to)
    else {
        return None;
    };
    if origin != at || old.platform_raster.is_none() || new.platform_raster.is_none() {
        return None;
    }
    let mut updated = from.clone();
    if let Draw::Text { paragraph, .. } = &mut updated {
        paragraph.clone_from(new);
    }
    if !same_draw(&updated, to) {
        return None;
    }
    let y = origin.y.get();
    let before = visible_lines(&old.lines, None, y, rows);
    let after = visible_lines(&new.lines, None, y, rows);
    if before.len() != after.len() {
        return None;
    }
    let styled = cell_style.as_ref().is_some_and(|s| s.runs.is_some());
    let mut changed = before.iter().zip(after).filter(|(a, b)| {
        a.top != b.top
            || (styled && a.source_start != b.source_start)
            || line_text(&old.text, a) != line_text(&new.text, b)
            || (!std::sync::Arc::ptr_eq(&a.glyphs, &b.glyphs) && a.glyphs != b.glyphs)
    });
    if let Some((a, b)) = changed.next() {
        rows.y = text_row(y, a).min(text_row(y, b)) as usize;
        let (a, b) = changed.next_back().unwrap_or((a, b));
        rows.bottom = text_row(y, a).max(text_row(y, b)) as usize + 1;
    } else {
        rows.bottom = rows.y;
    }
    Some(rows)
}

fn line_text<'a>(text: &'a str, line: &Line) -> &'a str {
    match (line.glyphs.first(), line.glyphs.last()) {
        (Some(first), Some(last)) => {
            &text[line.source_start + first.start..line.source_start + last.end]
        }
        _ => "",
    }
}

pub(super) fn group_bounds(draws: &[Draw], clip: Rect) -> Rect {
    draws
        .iter()
        .map(|draw| coverage(draw, clip))
        .filter(|r| !r.empty())
        .reduce(|a, b| Rect {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .unwrap_or_default()
}

fn coverage(draw: &Draw, viewport: Rect) -> Rect {
    let clip = viewport.clipped(draw);
    if clip.empty() {
        return clip;
    }
    match draw {
        Draw::Group {
            draws,
            transform: None,
            ..
        } => group_bounds(draws, clip),
        Draw::Host { origin, size, .. }
        | Draw::Fill { origin, size, .. }
        | Draw::Border { origin, size, .. } => clip.intersect(Rect::bounds(*origin, *size)),
        Draw::Text {
            origin,
            paragraph,
            span,
            ..
        } => {
            let y = origin.y.get();
            let lines = visible_lines(&paragraph.lines, span.as_ref(), y, clip);
            match (lines.first(), lines.last()) {
                (Some(first), Some(last)) => Rect {
                    y: text_row(y, first) as usize,
                    bottom: text_row(y, last) as usize + 1,
                    ..clip
                },
                _ => Rect {
                    bottom: clip.y,
                    ..clip
                },
            }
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
    // Check both viewports: rounding across zero can move a half-cell line
    // by an extra row when it enters or leaves the screen.
    let (old, new) = (old.y.get(), new.y.get());
    let lines = &paragraph.lines;
    let start = line_at_row(lines, old.max(new), rows.y);
    let end = line_at_row(lines, old.min(new), rows.bottom);
    lines[start..end]
        .iter()
        .all(|line| text_row(new, line) - text_row(old, line) == delta)
        .then_some(delta as isize)
}
