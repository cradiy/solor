use crate::{
    COL, ROW,
    kitty::{Graphics, Picture},
};
use smol_str::SmolStr;
use solor::{
    Draw, Fill, ImageAsset, ImageCache, Ink, Rgba, Transform2D, ViewFrame,
    layout::{Origin, Size},
    raster::{Clip, RasterScale},
};
use std::io::{self, Write};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Rect {
    pub x: usize,
    pub y: usize,
    pub right: usize,
    pub bottom: usize,
}

fn edge(value: f32, unit: f32) -> usize {
    (value / unit).round() as usize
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

#[derive(Default, Clone, PartialEq)]
struct Cell {
    text: SmolStr,
    fg: Option<Rgba>,
    bg: Option<Rgba>,
    tail: bool,
}

fn blend(top: Rgba, bottom: Option<Rgba>) -> Rgba {
    let Some(bg) = bottom.filter(|_| top.alpha != 255) else {
        return top;
    };
    let a = u32::from(top.alpha);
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
    width: usize,
    cells: Vec<Cell>,
    previous: Vec<Cell>,
    pictures: Vec<Picture>,
    graphics: Graphics,
    cache: ImageCache,
    cursor: Option<(usize, usize)>,
}

impl Grid {
    pub fn present(
        &mut self,
        out: &mut impl Write,
        frame: &ViewFrame,
        cols: u16,
        rows: u16,
        kitty: bool,
        reset: bool,
    ) -> anyhow::Result<()> {
        let width = usize::from(cols);
        let height = usize::from(rows);
        let len = width * height;
        let reset = reset || width != self.width || len != self.previous.len();
        self.width = width;
        self.cells.clear();
        self.cells.try_reserve(len)?;
        self.cells.resize(len, Cell::default());
        let viewport = Rect {
            x: 0,
            y: 0,
            right: width,
            bottom: height,
        };
        self.pictures.clear();
        self.draw(frame.draws(), viewport, Transform2D::IDENTITY, kitty)?;
        let cursor = frame
            .caret_bounds()
            .map(|caret| {
                (
                    edge(caret.origin.x.get(), COL),
                    edge(caret.origin.y.get(), ROW),
                )
            })
            .filter(|&(x, y)| x < width && y < height);
        // Repaint blank cells on resize too. Erasing the display can evict Kitty images.
        let mut end = None;
        let mut style = None;
        for (i, cell) in self.cells.iter().enumerate() {
            if cell.tail || (!reset && self.previous[i] == *cell) {
                continue;
            }
            if end != Some(i) || i % width == 0 {
                write!(out, "\x1b[{};{}H", i / width + 1, i % width + 1)?;
            }
            if style != Some((cell.fg, cell.bg)) {
                out.write_all(b"\x1b[0")?;
                for (kind, c) in [(38, cell.fg), (48, cell.bg)] {
                    if let Some(c) = c {
                        write!(out, ";{kind};2;{};{};{}", c.red, c.green, c.blue)?;
                    }
                }
                out.write_all(b"m")?;
                style = Some((cell.fg, cell.bg));
            }
            out.write_all(if cell.text.is_empty() {
                b" "
            } else {
                cell.text.as_bytes()
            })?;
            end = Some(i + 1);
        }
        if style.is_some() {
            out.write_all(b"\x1b[0m")?;
        }
        let changed = self.graphics.sync(out, &mut self.pictures, reset)?;
        if reset || changed || self.cursor != cursor || end.is_some() {
            if let Some((x, y)) = cursor {
                write!(out, "\x1b[{};{}H\x1b[?25h", y + 1, x + 1)?;
            } else if self.cursor.is_some() || reset {
                out.write_all(b"\x1b[?25l")?;
            }
        }
        out.flush()?;
        self.cursor = cursor;
        std::mem::swap(&mut self.cells, &mut self.previous);
        Ok(())
    }

    pub fn clear_images(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.graphics.sync(out, &mut Vec::new(), false)?;
        out.flush()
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
                bg: self.cells[j].bg,
                ..Default::default()
            };
        }
    }

    fn put(&mut self, i: usize, width: usize, text: &str, color: Rgba) {
        if color.alpha == 0 {
            return;
        }
        for j in i..i + width {
            self.erase(j);
        }
        let cell = &mut self.cells[i];
        cell.text = SmolStr::new(text);
        cell.fg = Some(blend(color, cell.bg));
        for tail in &mut self.cells[i + 1..i + width] {
            tail.tail = true;
        }
    }

    fn draw(
        &mut self,
        draws: &[Draw],
        bounds: Rect,
        transform: Transform2D,
        kitty: bool,
    ) -> anyhow::Result<()> {
        for draw in draws {
            let mut clip = bounds;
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
            if clip.empty() {
                continue;
            }
            match draw {
                Draw::Group {
                    draws,
                    alpha,
                    transform: t,
                    ..
                } if *alpha > 0 => {
                    self.draw(draws, clip, transform.concat(t.unwrap_or_default()), kitty)?
                }
                Draw::Bloom { content, .. }
                | Draw::ProgressiveBlur { content, .. }
                | Draw::Pixelate { content, .. } => self.draw(content, clip, transform, kitty)?,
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
                    size,
                    ..
                } => {
                    let o = transform.map_point(*origin);
                    for (n, line) in paragraph.lines.iter().enumerate() {
                        let row = ((o.y.get() + line.top) / ROW).round();
                        if row < 0. {
                            continue;
                        }
                        let y = row as usize;
                        if y < clip.y
                            || y >= clip.bottom
                            || span.as_ref().is_some_and(|s| s.line != n)
                        {
                            continue;
                        }
                        let range = span
                            .as_ref()
                            .map_or(0..line.glyphs.len(), |s| s.glyphs.clone());
                        for g in &line.glyphs[range] {
                            let x = ((o.x.get() + g.x) / COL).round() as isize;
                            let w = edge(g.width, COL);
                            if w == 0 || x < clip.x as isize || x as usize + w > clip.right {
                                continue;
                            }
                            let src = &paragraph.text
                                [line.source_start + g.start..line.source_start + g.end];
                            let text = if src.is_empty() {
                                "…"
                            } else if src == "\t" {
                                "    ".get(..w).unwrap_or(" ")
                            } else if src.chars().any(char::is_control)
                                || src.chars().all(char::is_whitespace)
                            {
                                " "
                            } else {
                                src
                            };
                            let fg = if let Ink::Solid(c) = color {
                                *c
                            } else if let Ink::Gradient(gd) = color {
                                gd.sample_at(g.x, line.top, *size)?
                            } else {
                                continue;
                            };
                            self.put(y * self.width + x as usize, w, text, fg);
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
                                (true, _, true, _) => "┌",
                                (true, _, _, true) => "┐",
                                (_, true, true, _) => "└",
                                (_, true, _, true) => "┘",
                                (true, _, _, _) | (_, true, _, _) => "─",
                                _ => "│",
                            };
                            self.put(y * self.width + x, 1, ch, *c);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fill(&mut self, r: Rect, mut color: impl FnMut(usize, usize) -> Rgba) {
        for y in r.y..r.bottom {
            for x in r.x..r.right {
                let c = color(x, y);
                if c.alpha == 0 {
                    continue;
                }
                let i = y * self.width + x;
                if c.alpha == 255 && (!self.cells[i].text.is_empty() || self.cells[i].tail) {
                    self.erase(i);
                }
                let cell = &mut self.cells[i];
                cell.bg = Some(blend(c, cell.bg));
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
