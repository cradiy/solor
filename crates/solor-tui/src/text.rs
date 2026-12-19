use crate::{COL, ROW};
use solor::{
    layout::{self, Origin},
    px,
    raster::{Clip, RasterScale},
    style::{TextAlign, TextOverflow, WhiteSpace},
    text::{
        Glyph, Line, Paragraph, PlatformText, PlatformTextLayout, PlatformTextRaster,
        PlatformTextRequest, TextMaskSink, TextMaskSource, VerticalAlign,
    },
};
use std::{io, ops::Range};
use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(super) struct CellText;

impl TextMaskSource for CellText {
    fn rasterize(
        &self,
        _: Origin,
        _: RasterScale,
        _: Clip,
        _: &mut TextMaskSink<'_>,
    ) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl PlatformText for CellText {
    fn cell_size(&self) -> Option<layout::Size> {
        Some(layout::Size {
            width: px(COL),
            height: px(ROW),
        })
    }

    fn layout(&self, req: PlatformTextRequest<'_>) -> layout::Result<PlatformTextLayout> {
        let width = req.width.map(|w| (w.get() / COL).floor() * COL);
        let limit = width.unwrap_or(f32::INFINITY);
        let wrap =
            width.is_some() && matches!(req.white_space, WhiteSpace::Normal | WhiteSpace::PreWrap);
        let clamp = req.line_clamp.map_or(usize::MAX, |v| v.get());
        let defer = !req.editable
            && req.white_space == WhiteSpace::Pre
            && req.overflow == TextOverflow::Clip
            && req.text.contains('\n');
        let mut lines = Vec::new();
        let mut offset = 0;
        let mut clipped = false;
        let mut paragraphs = req.text.split('\n');
        let mut index = 0;
        let mut suffix = &[][..];
        if let Some(previous) = req.previous
            && matches!(req.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap)
            && req.overflow == TextOverflow::Clip
            && req.line_clamp.is_none()
            && matches!(req.alignment, TextAlign::Start | TextAlign::Left)
        {
            // Wrapping and tab stops restart at each hard break. Keep every
            // visual row belonging to an unchanged prefix or suffix line.
            let mut old = previous.text.split('\n');
            while let (Some(a), Some(b)) = (old.clone().next(), paragraphs.clone().next())
                && a == b
            {
                old.next();
                paragraphs.next();
                offset += b.len() + 1;
                index += 1;
            }
            let mut end = previous.lines.last().map_or(0, |line| line.source_line + 1);
            while let (Some(a), Some(b)) = (old.next_back(), paragraphs.clone().next_back())
                && a == b
            {
                paragraphs.next_back();
                end -= 1;
            }
            let prefix = previous
                .lines
                .partition_point(|line| line.source_line < index);
            lines.extend_from_slice(&previous.lines[..prefix]);
            suffix = &previous.lines[previous
                .lines
                .partition_point(|line| line.source_line < end)..];
        }
        'paragraphs: for paragraph in paragraphs {
            let source_line = index;
            index += 1;
            let new_line = |row: usize| Line {
                source_line,
                source_start: offset,
                top: row as f32 * ROW,
                baseline: (row as f32 + 0.8) * ROW,
                height: ROW,
                width: 0.,
                glyphs: Vec::new(),
            };
            if lines.len() == clamp {
                clipped = true;
                break;
            }
            let mut line = new_line(lines.len());
            if defer {
                if !paragraph.is_empty() {
                    line.width = row_width(paragraph);
                    let mut run = glyph(0..paragraph.len(), 0., line.width);
                    run.id = ROW_RUN;
                    line.glyphs = vec![run];
                }
                lines.push(line);
                offset += paragraph.len() + 1;
                continue;
            }
            let mut breaks = linebreaks(paragraph).peekable();
            let mut split = 0;
            for (start, cluster) in paragraph.grapheme_indices(true) {
                if wrap {
                    while let Some((at, _)) = breaks.next_if(|&(at, _)| at <= start) {
                        if at == start {
                            split = line.glyphs.len();
                        }
                    }
                }
                let mut advance = cluster_width(cluster, line.width);
                if wrap && line.width + advance > limit && !line.glyphs.is_empty() {
                    if cluster == " " && !paragraph[..start].ends_with(' ') {
                        // A hanging separator still needs its source range for caret movement.
                        advance = 0.;
                    } else {
                        let mut next = new_line(lines.len() + 1);
                        if split != 0 && split < line.glyphs.len() {
                            next.glyphs = line.glyphs.split_off(split);
                            line.width = next.glyphs[0].x;
                            reposition(&mut next, 0, 0.);
                        }
                        if req.white_space == WhiteSpace::Normal
                            && let Some(last) = line.glyphs.last_mut()
                            && &paragraph[last.start..last.end] == " "
                        {
                            line.width = last.x;
                            last.width = 0.;
                        }
                        lines.push(line);
                        if lines.len() == clamp {
                            clipped = true;
                            break 'paragraphs;
                        }
                        line = next;
                        split = 0;
                        advance = cluster_width(cluster, line.width);
                    }
                }
                line.glyphs
                    .push(glyph(start..start + cluster.len(), line.width, advance));
                line.width += advance;
            }
            lines.push(line);
            offset += paragraph.len() + 1;
        }
        if let Some(first) = suffix.first() {
            lines.reserve(suffix.len());
            for mut line in suffix.iter().cloned() {
                line.source_line = index + (line.source_line - first.source_line);
                line.source_start = offset + (line.source_start - first.source_start);
                line.top = lines.len() as f32 * ROW;
                line.baseline = (lines.len() as f32 + 0.8) * ROW;
                lines.push(line);
            }
        }
        let count = lines.len();
        for (i, line) in lines.iter_mut().enumerate() {
            let clamped = clipped && i + 1 == count && req.overflow == TextOverflow::Ellipsis;
            if req.overflow != TextOverflow::Clip && (line.width > limit || clamped) {
                elide(line, req.overflow, limit);
            }
            let extra = (width.unwrap_or(line.width) - line.width).max(0.);
            let shift = match req.alignment {
                TextAlign::Right | TextAlign::End => extra,
                TextAlign::Center => (extra / (2. * COL)).floor() * COL,
                _ => 0.,
            };
            if shift > 0. {
                for glyph in &mut line.glyphs {
                    glyph.x += shift;
                }
            }
        }
        Ok(PlatformTextLayout {
            lines,
            raster: PlatformTextRaster::new(Self),
        })
    }
}

// A display-only row keeps its byte range and advance until it enters the viewport.
const ROW_RUN: u16 = 1;

fn row_width(text: &str) -> f32 {
    if text.is_ascii() && !text.as_bytes().contains(&b'\t') {
        return text.len() as f32 * COL;
    }
    row_clusters(text).fold(0., |x, cluster| x + cluster_width(cluster, x))
}

fn row_clusters(mut row: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        // Rows exclude LF. An ASCII pair always has a boundary between the
        // bytes, but a following non-ASCII mark can extend the first cell.
        let bytes = row.as_bytes();
        let len = if bytes.first()?.is_ascii() && bytes.get(1).is_none_or(u8::is_ascii) {
            1
        } else {
            row.graphemes(true).next()?.len()
        };
        let (cluster, rest) = row.split_at(len);
        row = rest;
        Some(cluster)
    })
}

pub(super) fn row_cells<'a>(
    paragraph: &'a Paragraph,
    line: &'a Line,
    range: Range<usize>,
) -> impl Iterator<Item = (Range<usize>, f32, f32)> + 'a {
    let (glyphs, text, x) = match &line.glyphs[range] {
        [run] if paragraph.platform_raster.is_some() && run.id == ROW_RUN => {
            let text = &paragraph.text[line.source_start..line.source_start + run.end];
            (&[][..], text, run.x)
        }
        glyphs => (glyphs, "", 0.),
    };
    let mut start = line.source_start;
    let mut advance = 0.;
    glyphs
        .iter()
        .map(move |g| {
            (
                line.source_start + g.start..line.source_start + g.end,
                g.x,
                g.width,
            )
        })
        .chain(row_clusters(text).map(move |cluster| {
            let width = cluster_width(cluster, advance);
            let end = start + cluster.len();
            let cell = (start..end, x + advance, width);
            advance += width;
            start = end;
            cell
        }))
}

fn cluster_width(cluster: &str, x: f32) -> f32 {
    let cells = if cluster == "\t" {
        4 - (x / COL) as usize % 4
    } else if cluster.len() == 1 {
        1
    } else {
        cluster.width().clamp(1, 2)
    };
    cells as f32 * COL
}

fn glyph(range: Range<usize>, x: f32, width: f32) -> Glyph {
    Glyph {
        start: range.start,
        end: range.end,
        face: 0,
        rtl: false,
        font_size: px(ROW),
        vertical_align: VerticalAlign::Baseline,
        id: 0,
        x,
        y: 0.,
        width,
        x_offset: 0.,
        y_offset: 0.,
    }
}

fn elide(line: &mut Line, mode: TextOverflow, limit: f32) {
    if limit < COL {
        line.glyphs.clear();
        line.width = 0.;
        return;
    }
    let glyphs = &mut line.glyphs;
    let (mut left, mut right) = (0, glyphs.len());
    let (mut prefix, mut suffix) = (0., 0.);
    while left < right {
        let from_right = mode == TextOverflow::EllipsisStart
            || (mode == TextOverflow::EllipsisMiddle && suffix < prefix);
        let advance = if from_right {
            glyphs[right - 1].width
        } else {
            glyphs[left].width
        };
        if prefix + suffix + advance + COL > limit {
            break;
        }
        if from_right {
            right -= 1;
            suffix += advance;
        } else {
            left += 1;
            prefix += advance;
        }
    }
    let boundary = glyphs[..left]
        .last()
        .map_or_else(|| glyphs.first().map_or(0, |g| g.start), |g| g.end);
    glyphs.splice(left..right, [glyph(boundary..boundary, prefix, COL)]);
    reposition(line, left + 1, prefix + COL);
}

fn reposition(line: &mut Line, start: usize, x: f32) {
    line.width = x;
    for g in &mut line.glyphs[start..] {
        g.x = line.width;
        line.width += g.width;
    }
}
