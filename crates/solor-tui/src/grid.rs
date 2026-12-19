mod damage;

use crate::{
    COL, CellStyle, ColorMode, ROW, TerminalArea,
    cell_canvas::{CellRow, Op},
    kitty::{Graphics, Picture},
};
use damage::Repair;
use smol_str::SmolStr;
use solor::{
    Draw, Fill, ImageAsset, ImageCache, Ink, Rgba, Transform2D, ViewFrame,
    layout::{Origin, Size},
    raster::{Clip, RasterScale},
    style::{FontStyle, UnderlineStyle},
    text::{CellTextStyle, GlyphSpan, InkRun, Line},
};
use std::{
    io::{self, Write},
    ops::Range,
    sync::Arc,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Rect {
    pub x: usize,
    pub y: usize,
    pub right: usize,
    pub bottom: usize,
}

fn edge(value: f32, unit: f32) -> usize {
    (value / unit).round() as usize
}

fn text_row(origin: f32, line: &Line) -> f32 {
    ((origin + line.top) / ROW).round()
}

// Visual lines are ordered by top. Keep rows signed until clipping so lines
// above the viewport do not land on row zero.
fn line_at_row(lines: &[Line], origin: f32, row: usize) -> usize {
    lines.partition_point(|line| text_row(origin, line) < row as f32)
}

fn visible_lines<'a>(
    lines: &'a [Line],
    span: Option<&GlyphSpan>,
    origin: f32,
    clip: Rect,
) -> &'a [Line] {
    if let Some(span) = span {
        return lines
            .get(span.line)
            .filter(|line| (clip.y as f32..clip.bottom as f32).contains(&text_row(origin, line)))
            .map_or(&[], std::slice::from_ref);
    }
    let start = line_at_row(lines, origin, clip.y);
    let end = line_at_row(lines, origin, clip.bottom);
    &lines[start..end]
}

impl Rect {
    fn intersect(self, other: Self) -> Self {
        Self {
            x: self.x.max(other.x),
            y: self.y.max(other.y),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn clipped(self, draw: &Draw) -> Self {
        let mut clip = self;
        if let Some(c) = draw.content_clip() {
            if let Some(x) = &c.x {
                clip.x = clip.x.max(edge(x.start.get(), COL));
                clip.right = clip.right.min(edge(x.end.get(), COL));
            }
            if let Some(y) = &c.y {
                clip.y = clip.y.max(edge(y.start.get(), ROW));
                clip.bottom = clip.bottom.min(edge(y.end.get(), ROW));
            }
        }
        clip
    }

    fn bounds(origin: Origin, size: Size) -> Self {
        Self {
            x: edge(origin.x.get(), COL),
            y: edge(origin.y.get(), ROW),
            right: edge((origin.x + size.width).get(), COL),
            bottom: edge((origin.y + size.height).get(), ROW),
        }
    }

    fn empty(self) -> bool {
        self.x >= self.right || self.y >= self.bottom
    }
}

impl CellStyle {
    fn write(self, out: &mut impl Write) -> std::io::Result<()> {
        if self.bold {
            out.write_all(b";1")?;
        }
        if self.italic {
            out.write_all(b";3")?;
        }
        match self.underline {
            Some(UnderlineStyle::Solid) => out.write_all(b";4")?,
            Some(UnderlineStyle::Wavy) => out.write_all(b";4:3")?,
            _ => {}
        }
        if self.strike {
            out.write_all(b";9")?;
        }
        Ok(())
    }
}

fn ink_at(runs: &[InkRun], byte: usize) -> Option<&Ink> {
    runs.get(runs.partition_point(|run| run.range.end <= byte))
        .filter(|run| run.range.start <= byte)
        .map(|run| &run.ink)
}

fn sample_ink(ink: &Ink, x: f32, y: f32, size: Size) -> anyhow::Result<Option<Rgba>> {
    Ok(match ink {
        Ink::Solid(c) => Some(*c),
        Ink::Gradient(g) => Some(g.sample_at(x, y, size)?),
        _ => None,
    })
}

fn glyph_style(
    style: Option<&CellTextStyle>,
    byte: usize,
    color: &Ink,
    x: f32,
    y: f32,
    size: Size,
) -> anyhow::Result<Option<CellStyle>> {
    let sample = |ink: &Ink| sample_ink(ink, x, y, size);
    let Some(style) = style else {
        return Ok(sample(color)?.map(|fg| CellStyle {
            fg: Some(fg),
            ..Default::default()
        }));
    };
    let runs = style.runs.as_deref();
    let font = runs
        .and_then(|r| {
            r.fonts
                .get(r.fonts.partition_point(|run| run.range.end <= byte))
        })
        .filter(|run| run.range.start <= byte);
    let ink = runs
        .and_then(|r| ink_at(&r.foregrounds, byte))
        .unwrap_or(color);
    let Some(fg) = sample(ink)? else {
        return Ok(None);
    };
    let mut attrs = CellStyle {
        fg: Some(fg),
        bold: font.and_then(|f| f.weight).unwrap_or(style.weight) >= 600,
        italic: font.and_then(|f| f.style).unwrap_or(style.slant) != FontStyle::Normal,
        strike: style.strikethrough
            || runs
                .and_then(|r| ink_at(&r.strikethroughs, byte))
                .is_some_and(|ink| !matches!(ink, Ink::Solid(c) if c.alpha == 0)),
        ..Default::default()
    };
    let underline = runs
        .and_then(|r| ink_at(&r.underlines, byte))
        .map(|ink| (UnderlineStyle::Solid, Some(ink)))
        .or_else(|| {
            style
                .underline
                .as_ref()
                .map(|(kind, ink)| (*kind, ink.as_ref()))
        });
    if let Some((kind, ink)) = underline {
        let color = ink.map(sample).transpose()?.flatten();
        if color.is_none_or(|c| c.alpha != 0) {
            attrs.underline = Some(kind);
            attrs.underline_color = color;
        }
    }
    Ok(Some(attrs))
}

struct CellWriter<'a, W> {
    out: &'a mut W,
    area: TerminalArea,
    fullscreen: bool,
    style: Option<CellStyle>,
    color: ColorMode,
}

/// One physical terminal column, including the continuation of a wide grapheme.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    style: CellStyle,
    text: SmolStr,
    link: Option<Arc<SmolStr>>,
    tail: bool,
}

impl Cell {
    /// A grapheme, a space for a blank cell, or an empty string for a continuation.
    pub fn text(&self) -> &str {
        if self.text.is_empty() && !self.tail {
            " "
        } else {
            &self.text
        }
    }

    /// Hyperlink target of this column, including wide glyph continuations.
    pub fn link(&self) -> Option<&str> {
        self.link.as_deref().map(SmolStr::as_str)
    }

    /// Whether the grapheme starts in a preceding column.
    pub fn is_continuation(&self) -> bool {
        self.tail
    }

    /// Colors and text attributes after compositing.
    pub fn style(&self) -> CellStyle {
        self.style
    }
}

trait Target {
    fn span(&mut self, start: usize, width: usize, cells: &[Cell]) -> io::Result<()>;
    fn scroll(&mut self, repair: &Repair, height: usize) -> io::Result<bool>;
}

impl Target for Vec<Range<usize>> {
    fn span(&mut self, start: usize, _: usize, cells: &[Cell]) -> io::Result<()> {
        self.push(start..start + cells.len());
        Ok(())
    }

    fn scroll(&mut self, _: &Repair, _: usize) -> io::Result<bool> {
        Ok(false)
    }
}

impl<W: Write> Target for CellWriter<'_, W> {
    fn span(&mut self, start: usize, width: usize, cells: &[Cell]) -> io::Result<()> {
        let out = &mut *self.out;
        self.area.move_to(out, start % width, start / width)?;
        let mut active_link = None;
        for cell in cells {
            if cell.tail {
                continue;
            }
            let mut style = cell.style;
            if self.color == ColorMode::Monochrome {
                style.fg = None;
                style.bg = None;
                style.underline_color = None;
            }
            if self.style != Some(style) {
                out.write_all(b"\x1b[0")?;
                style.write(out)?;
                for (kind, c) in [(38, style.fg), (48, style.bg), (58, style.underline_color)] {
                    if let Some(c) = c {
                        self.color.write(out, kind, c)?;
                    }
                }
                out.write_all(b"m")?;
                self.style = Some(style);
            }
            if cell.link() != active_link {
                active_link = cell.link();
                write!(out, "\x1b]8;;{}\x1b\\", active_link.unwrap_or_default())?;
            }
            out.write_all(cell.text().as_bytes())?;
        }
        if active_link.is_some() {
            out.write_all(b"\x1b]8;;\x1b\\")?;
        }
        Ok(())
    }

    fn scroll(&mut self, repair: &Repair, height: usize) -> io::Result<bool> {
        if !self.fullscreen {
            return Ok(false);
        }
        repair.scroll(self.out, height)?;
        Ok(true)
    }
}

fn blend(top: Rgba, bottom: Option<Rgba>) -> Rgba {
    let Some(bg) = bottom.filter(|_| top.alpha != 255) else {
        return top;
    };
    let a = u32::from(top.alpha);
    if bg.alpha != 255 {
        let front = a * 255;
        let back = u32::from(bg.alpha) * (255 - a);
        let sum = front + back;
        if sum == 0 {
            return bg;
        }
        let mix =
            |c: u8, b: u8| ((u32::from(c) * front + u32::from(b) * back + sum / 2) / sum) as u8;
        return Rgba::new(
            mix(top.red, bg.red),
            mix(top.green, bg.green),
            mix(top.blue, bg.blue),
            ((sum + 127) / 255) as u8,
        );
    }
    let mix = |c: u8, b: u8| ((u32::from(c) * a + u32::from(b) * (255 - a) + 127) / 255) as u8;
    Rgba::new(
        mix(top.red, bg.red),
        mix(top.green, bg.green),
        mix(top.blue, bg.blue),
        255,
    )
}

#[derive(Default)]
pub(super) struct Grid {
    metrics: crate::CellMetrics,
    border_glyphs: [&'static str; 6],
    color: ColorMode,
    native_scroll: bool,
    width: usize,
    target: Rect,
    base: usize,
    draws: Vec<Draw>,
    cells: Vec<Cell>,
    previous: Vec<Cell>,
    pictures: Vec<Picture>,
    graphics: Graphics,
    cache: ImageCache,
}

impl Grid {
    pub fn new(
        native_scroll: bool,
        metrics: crate::CellMetrics,
        color: ColorMode,
        passthrough: crate::Passthrough,
    ) -> Self {
        Self {
            metrics,
            border_glyphs: [
                ("┌", "+"),
                ("┐", "+"),
                ("└", "+"),
                ("┘", "+"),
                ("─", "-"),
                ("│", "|"),
            ]
            .map(|(ch, fallback)| {
                if metrics.advance(ch, 0) == 1 {
                    ch
                } else {
                    fallback
                }
            }),
            color,
            native_scroll,
            graphics: Graphics::new(passthrough),
            ..Self::default()
        }
    }

    pub fn present(
        &mut self,
        out: &mut impl Write,
        frame: ViewFrame,
        area: TerminalArea,
        fullscreen: bool,
        kitty: bool,
        reset: bool,
    ) -> anyhow::Result<bool> {
        let mut writer = CellWriter {
            out,
            area,
            fullscreen,
            style: None,
            color: self.color,
        };
        let reset = self.render(&mut writer, frame, area.columns, area.rows, kitty, reset)?;
        let text_changed = writer.style.is_some();
        if text_changed {
            writer.out.write_all(b"\x1b[0m")?;
        }
        let pictures_changed = self.graphics.sync(out, &mut self.pictures, area, reset)?;
        Ok(reset || pictures_changed || text_changed)
    }

    pub fn render_cells(
        &mut self,
        frame: ViewFrame,
        cols: u16,
        rows: u16,
        reset: bool,
        changes: &mut Vec<Range<usize>>,
    ) -> anyhow::Result<&[Cell]> {
        changes.clear();
        self.render(changes, frame, cols, rows, false, reset)?;
        Ok(&self.previous)
    }

    fn render(
        &mut self,
        writer: &mut impl Target,
        frame: ViewFrame,
        cols: u16,
        rows: u16,
        kitty: bool,
        reset: bool,
    ) -> anyhow::Result<bool> {
        let width = usize::from(cols);
        let height = usize::from(rows);
        let len = width * height;
        let reset = reset || width != self.width || len != self.previous.len();
        self.width = width;
        let viewport = Rect {
            x: 0,
            y: 0,
            right: width,
            bottom: height,
        };
        let (draws, _) = frame.into_parts();
        let repairs = if reset {
            smallvec::smallvec![Repair::full(viewport)]
        } else {
            Repair::between(&self.draws, &draws, viewport)
        };
        self.pictures.clear();
        for (i, repair) in repairs.iter().enumerate() {
            // Only the first pass reconciles placements across the whole viewport.
            self.repair(writer, &draws, viewport, repair, kitty && i == 0, reset)?;
        }
        if kitty && repairs.is_empty() {
            let empty = Rect {
                bottom: 0,
                ..viewport
            };
            self.draw(&draws, viewport, empty, Transform2D::IDENTITY, true)?;
        }
        self.draws = draws;
        Ok(reset)
    }

    fn repair(
        &mut self,
        writer: &mut impl Target,
        draws: &[Draw],
        viewport: Rect,
        repair: &Repair,
        kitty: bool,
        reset: bool,
    ) -> anyhow::Result<()> {
        let width = self.width;
        let rows = repair.rows;
        let start = rows.y * width;
        let exposed = repair.exposed();
        let count = exposed.bottom.saturating_sub(exposed.y) * width;
        self.target = exposed;
        self.cells.clear();
        self.cells.try_reserve(count)?;
        self.cells.resize(count, Cell::default());
        self.draw(draws, viewport, exposed, Transform2D::IDENTITY, kitty)?;
        // Compare in screen order while the source rows are still in place.
        let fresh = self.cells.as_slice();
        let bottom = rows.bottom * width;
        let parts = if repair.shift < 0 {
            [&self.previous[start + count..bottom], fresh]
        } else if repair.shift > 0 {
            [fresh, &self.previous[start..bottom - count]]
        } else {
            [fresh, &[]]
        };
        let first = exposed.y * width;
        if self.native_scroll
            && repair.shift != 0
            && !self
                .pictures
                .iter()
                .any(|p| !p.rect.intersect(rows).empty())
            && self.worth_scrolling(repair)
            && writer.scroll(repair, viewport.bottom)?
        {
            self.write_cells(writer, [fresh, &[]], first, true)?;
        } else {
            self.write_cells(writer, parts, start, reset)?;
        }
        if count == viewport.bottom * width {
            std::mem::swap(&mut self.cells, &mut self.previous);
        } else {
            if repair.shift < 0 {
                self.previous[start..bottom].rotate_left(count);
            } else if repair.shift > 0 {
                self.previous[start..bottom].rotate_right(count);
            }
            self.previous[first..first + count].swap_with_slice(&mut self.cells);
        }
        Ok(())
    }

    // Sparse edits can cost less than rewriting every newly exposed cell.
    fn worth_scrolling(&self, repair: &Repair) -> bool {
        let band = &self.previous[repair.rows.y * self.width..repair.rows.bottom * self.width];
        let moved = self.cells.len();
        let retained = (band.len() - moved) / self.width;
        if retained <= repair.shift.unsigned_abs() {
            return false;
        }
        let sample = [0, retained / 2, retained - 1];
        sample
            .into_iter()
            .flat_map(|row| {
                let start = row * self.width;
                band[start..start + self.width]
                    .iter()
                    .zip(&band[start + moved..])
            })
            .filter(|(a, b)| a != b)
            .nth(moved * sample.len() / retained)
            .is_some()
    }

    fn write_cells(
        &self,
        writer: &mut impl Target,
        parts: [&[Cell]; 2],
        mut base: usize,
        reset: bool,
    ) -> io::Result<()> {
        let width = self.width;
        for part in parts {
            for row in part.chunks_exact(width) {
                if reset {
                    writer.span(base, width, row)?;
                } else {
                    let old = &self.previous[base..base + width];
                    let mut x = 0;
                    while x < width {
                        if row[x] == old[x] {
                            x += 1;
                            continue;
                        }
                        // Include the complete new grapheme even if just one column changed.
                        let mut start = x;
                        while row[start].tail {
                            start -= 1;
                        }
                        x += 1;
                        while x < width && (row[x].tail || row[x] != old[x]) {
                            x += 1;
                        }
                        writer.span(base + start, width, &row[start..x])?;
                    }
                }
                base += width;
            }
        }
        Ok(())
    }

    pub fn clear_images(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.graphics.clear(out)
    }

    fn index(&self, x: usize, y: usize) -> usize {
        let r = self.target;
        self.base + (y - r.y) * (r.right - r.x) + (x - r.x)
    }

    // Overwriting either half of a wide grapheme erases the entire character.
    fn erase(&mut self, i: usize) {
        let mut first = i;
        while self.cells[first].tail {
            first -= 1;
        }
        for j in first..self.cells.len() {
            if j > first && !self.cells[j].tail {
                break;
            }
            self.cells[j] = Cell {
                style: CellStyle {
                    bg: self.cells[j].style.bg,
                    ..Default::default()
                },
                ..Default::default()
            };
        }
    }

    fn put(
        &mut self,
        i: usize,
        width: usize,
        text: &str,
        mut attrs: CellStyle,
        link: Option<&Arc<SmolStr>>,
    ) {
        let Some(color) = attrs.fg.filter(|color| color.alpha != 0) else {
            return;
        };
        for j in i..i + width {
            self.erase(j);
        }
        let cell = &mut self.cells[i];
        cell.text = if text.chars().any(char::is_control) || text.chars().all(char::is_whitespace) {
            SmolStr::new_static(" ")
        } else {
            SmolStr::new(text)
        };
        attrs.bg = cell.style.bg;
        attrs.fg = Some(blend(color, attrs.bg));
        attrs.underline_color = attrs.underline_color.map(|c| blend(c, cell.style.bg));
        cell.style = attrs;
        cell.link = link.cloned();
        for tail in &mut self.cells[i + 1..i + width] {
            tail.tail = true;
            tail.link = link.cloned();
        }
    }

    fn draw_cell_row(
        &mut self,
        row: &CellRow,
        origin: Origin,
        size: Size,
        clip: Rect,
    ) -> anyhow::Result<()> {
        let clip = clip.intersect(Rect::bounds(origin, size));
        if clip.empty() {
            return Ok(());
        }
        let x = (origin.x.get() / COL).round() as isize;
        let y = clip.y;
        let visible = |start: usize, end: usize| Rect {
            x: (x + start as isize).max(clip.x as isize) as usize,
            right: (x + end as isize).clamp(0, clip.right as isize) as usize,
            y,
            bottom: y + 1,
        };
        for op in &row.ops {
            match op {
                Op::Fill(range, color) => {
                    self.fill(visible(range.start.into(), range.end.into()), |_, _| *color);
                }
                Op::Text(column, text, style, link) => {
                    for span in self.metrics.spans_from(text, (0, (*column).into())) {
                        let columns = span.columns;
                        if x + columns.start as isize >= clip.right as isize {
                            break;
                        }
                        let r = visible(columns.start, columns.end);
                        if r.empty() {
                            continue;
                        }
                        if let Some(bg) = style.bg {
                            self.fill(r, |_, _| bg);
                        }
                        let mut attrs = *style;
                        if attrs.fg.is_none() {
                            attrs.fg = sample_ink(&row.ink, columns.start as f32 * COL, 0., size)?;
                        }
                        let glyph = &text[span.bytes];
                        if glyph == "\t" || r.right - r.x != columns.len() {
                            for col in r.x..r.right {
                                self.put(self.index(col, y), 1, " ", attrs, None);
                            }
                        } else {
                            self.put(
                                self.index(r.x, y),
                                columns.len(),
                                glyph,
                                attrs,
                                link.as_ref(),
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn draw(
        &mut self,
        draws: &[Draw],
        bounds: Rect,
        dirty: Rect,
        transform: Transform2D,
        kitty: bool,
    ) -> anyhow::Result<()> {
        for draw in draws {
            let mut clip = bounds.clipped(draw);
            // Kitty placements are reconciled against the entire viewport.
            if !kitty
                || matches!(
                    draw,
                    Draw::Host { .. }
                        | Draw::Text { .. }
                        | Draw::Border { .. }
                        | Draw::Fill {
                            fill: Fill::Solid(_) | Fill::Gradient(_),
                            ..
                        }
                )
            {
                clip = clip.intersect(dirty);
            }
            if clip.empty() {
                continue;
            }
            match draw {
                Draw::Host {
                    origin,
                    size,
                    primitive,
                    ..
                } => {
                    let row = primitive
                        .downcast_ref::<CellRow>()
                        .ok_or_else(|| anyhow::anyhow!("unsupported terminal host primitive"))?;
                    self.draw_cell_row(row, transform.map_point(*origin), *size, clip)?;
                }
                Draw::Group {
                    draws,
                    alpha,
                    transform: t,
                    ..
                } if *alpha > 0 => {
                    let transform = transform.concat(t.unwrap_or_default());
                    if *alpha == 255 || dirty.empty() {
                        self.draw(draws, clip, dirty, transform, kitty)?;
                    } else {
                        let mut area = dirty.intersect(clip);
                        if transform == Transform2D::IDENTITY {
                            area = damage::group_bounds(draws, area);
                        }
                        self.draw_layer(draws, clip, area, transform, kitty, *alpha)?;
                    }
                }
                Draw::Bloom { content, .. }
                | Draw::ProgressiveBlur { content, .. }
                | Draw::Pixelate { content, .. } => {
                    self.draw(content, clip, dirty, transform, kitty)?
                }
                Draw::Fill {
                    origin, size, fill, ..
                } => {
                    let (o, s) = transform.map_rect(*origin, *size);
                    let r = clip.intersect(Rect::bounds(o, s));
                    if r.empty() {
                        continue;
                    }
                    if !kitty && !matches!(fill, Fill::Solid(_) | Fill::Gradient(_)) {
                        continue;
                    }
                    let Some(fill) = self.cache.resolve_for_paint(fill) else {
                        continue;
                    };
                    match fill.as_ref() {
                        Fill::Image(image) if kitty => {
                            let (delta, fitted) = image.bounds(s)?;
                            let dest = Origin {
                                x: o.x + delta.x,
                                y: o.y + delta.y,
                            };
                            self.image(
                                image.asset().readback()?,
                                image.source_bounds(),
                                dest,
                                fitted,
                                r,
                            );
                        }
                        Fill::Solid(c) => self.fill(r, |_, _| *c),
                        Fill::Gradient(g) => {
                            let mut sample = g.sampler(s)?;
                            self.fill(r, |x, y| {
                                sample(
                                    (x as f32 + 0.5) * COL - o.x.get(),
                                    (y as f32 + 0.5) * ROW - o.y.get(),
                                )
                                .unwrap_or(Rgba::new(0, 0, 0, 0))
                            });
                        }
                        _ => {}
                    }
                }
                Draw::ImageBatch { origin, batch, .. } if kitty => {
                    for (o, s, source) in batch.instances(*origin, RasterScale(1.)) {
                        let (o, s) = transform.map_rect(o, s);
                        self.image(batch.image(), source, o, s, clip);
                    }
                }
                Draw::Text {
                    origin,
                    paragraph,
                    color,
                    span,
                    cell_style,
                    size,
                    ..
                } => {
                    let o = transform.map_point(*origin);
                    for line in visible_lines(&paragraph.lines, span.as_ref(), o.y.get(), clip) {
                        let y = text_row(o.y.get(), line) as usize;
                        let range = span
                            .as_ref()
                            .map_or(0..line.glyphs.len(), |s| s.glyphs.clone());
                        for (bytes, offset, width) in
                            crate::text::row_cells(self.metrics, paragraph, line, range)
                        {
                            let x = ((o.x.get() + offset) / COL).round() as isize;
                            if x >= clip.right as isize && paragraph.platform_raster.is_some() {
                                break;
                            }
                            let w = edge(width, COL);
                            if w == 0
                                || x + w as isize <= clip.x as isize
                                || x >= clip.right as isize
                            {
                                continue;
                            }
                            let src = &paragraph.text[bytes.clone()];
                            let text = if src.is_empty() { "…" } else { src };
                            if let Some(attrs) = glyph_style(
                                cell_style.as_deref(),
                                bytes.start,
                                color,
                                offset,
                                line.top,
                                *size,
                            )? {
                                if src == "\t" {
                                    let left = x.max(clip.x as isize) as usize;
                                    let right = ((x + w as isize) as usize).min(clip.right);
                                    for column in left..right {
                                        self.put(self.index(column, y), 1, " ", attrs, None);
                                    }
                                } else if x >= clip.x as isize && x as usize + w <= clip.right {
                                    self.put(self.index(x as usize, y), w, text, attrs, None);
                                }
                            }
                        }
                    }
                }
                Draw::Border {
                    origin,
                    size,
                    paint,
                    ..
                } => {
                    let (o, s) = transform.map_rect(*origin, *size);
                    let b = Rect::bounds(o, s);
                    let r = b.intersect(clip);
                    let fills = &paint.fills;
                    // Leave room for the label in controls only one or two cells tall.
                    let horizontal = b.bottom >= b.y + 3
                        || (paint.widths.left.get() == 0. && paint.widths.right.get() == 0.);
                    let [tl, tr, bl, br, h, v] = self.border_glyphs;
                    for y in r.y..r.bottom {
                        for x in r.x..r.right {
                            let top = horizontal && y == b.y && paint.widths.top.get() > 0.;
                            let bottom =
                                horizontal && y + 1 == b.bottom && paint.widths.bottom.get() > 0.;
                            let left = x == b.x && paint.widths.left.get() > 0.;
                            let right = x + 1 == b.right && paint.widths.right.get() > 0.;
                            let f = if top {
                                &fills.top
                            } else if bottom {
                                &fills.bottom
                            } else if left {
                                &fills.left
                            } else if right {
                                &fills.right
                            } else {
                                continue;
                            };
                            let Some(Fill::Solid(c)) = f else {
                                continue;
                            };
                            let ch = match (top, bottom, left, right) {
                                (true, _, true, _) => tl,
                                (true, _, _, true) => tr,
                                (_, true, true, _) => bl,
                                (_, true, _, true) => br,
                                (true, _, _, _) | (_, true, _, _) => h,
                                _ => v,
                            };
                            self.put(
                                self.index(x, y),
                                1,
                                ch,
                                CellStyle {
                                    fg: Some(*c),
                                    ..Default::default()
                                },
                                None,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // Isolate overlapping children before applying opacity once. Nested layers
    // occupy the end of the repair buffer and release their slots on return.
    fn draw_layer(
        &mut self,
        draws: &[Draw],
        clip: Rect,
        area: Rect,
        transform: Transform2D,
        kitty: bool,
        alpha: u8,
    ) -> anyhow::Result<()> {
        if area.empty() {
            // Placements are collected even outside the current dirty band.
            if kitty {
                self.draw(draws, clip, area, transform, true)?;
            }
            return Ok(());
        }
        let start = self.cells.len();
        let count = (area.right - area.x) * (area.bottom - area.y);
        self.cells.try_reserve_exact(count)?;
        self.cells.resize(start + count, Cell::default());
        let parent = std::mem::replace(&mut self.target, area);
        let base = std::mem::replace(&mut self.base, start);
        let result = self.draw(draws, clip, area, transform, kitty);
        self.target = parent;
        self.base = base;
        if result.is_ok() {
            let mut src = start;
            for y in area.y..area.bottom {
                let dst = self.index(area.x, y);
                for i in dst..dst + (area.right - area.x) {
                    let cell = std::mem::take(&mut self.cells[src]);
                    self.composite(i, cell, alpha);
                    src += 1;
                }
            }
        }
        self.cells.truncate(start);
        result
    }

    fn composite(&mut self, i: usize, mut src: Cell, alpha: u8) {
        let fade = |mut c: Rgba| {
            c.alpha = ((u16::from(c.alpha) * u16::from(alpha) + 127) / 255) as u8;
            c
        };
        if src.text.is_empty() && !src.tail {
            if let Some(bg) = src.style.bg {
                self.fill_cell(i, fade(bg));
            }
            return;
        }
        let bg = self.cells[i].style.bg;
        self.erase(i);
        let over = |c| blend(fade(c), bg);
        src.style.bg = src.style.bg.map(over).or(bg);
        src.style.fg = src.style.fg.map(over);
        src.style.underline_color = src.style.underline_color.map(over);
        self.cells[i] = src;
    }

    fn fill_cell(&mut self, i: usize, color: Rgba) {
        if color.alpha == 0 {
            return;
        }
        if color.alpha == 255 && (!self.cells[i].text.is_empty() || self.cells[i].tail) {
            self.erase(i);
        }
        let style = &mut self.cells[i].style;
        style.bg = Some(blend(color, style.bg));
        if color.alpha < 255 {
            let tint = |c| blend(color, Some(c));
            style.fg = style.fg.map(tint);
            style.underline_color = style.underline_color.map(tint);
        }
    }

    fn fill(&mut self, r: Rect, mut color: impl FnMut(usize, usize) -> Rgba) {
        for y in r.y..r.bottom {
            for x in r.x..r.right {
                self.fill_cell(self.index(x, y), color(x, y));
            }
        }
    }

    fn image(&mut self, asset: &ImageAsset, source: Clip, origin: Origin, size: Size, clip: Rect) {
        let rect = clip.intersect(Rect::bounds(origin, size));
        if rect.empty() || size.width.get() <= 0. || size.height.get() <= 0. {
            return;
        }
        let crop = |edge: usize, unit: f32, p: f32, w: f32, a: i64, b: i64| {
            let start = (p / unit).round();
            let end = ((p + w) / unit).round();
            let fraction = (edge as f32 - start) / (end - start);
            a + (fraction * (b - a) as f32).round() as i64
        };
        let x = |i| {
            crop(
                i,
                COL,
                origin.x.get(),
                size.width.get(),
                source.left,
                source.right,
            )
        };
        let y = |i| {
            crop(
                i,
                ROW,
                origin.y.get(),
                size.height.get(),
                source.top,
                source.bottom,
            )
        };
        let source = Clip {
            left: x(rect.x),
            right: x(rect.right),
            top: y(rect.y),
            bottom: y(rect.bottom),
        };
        if source.left < source.right && source.top < source.bottom {
            self.pictures.push(Picture {
                asset: asset.clone(),
                source,
                rect,
            });
        }
    }
}
