use crate::{COL, ROW};
use solor::{
    layout::{self, Origin},
    px,
    raster::{Clip, RasterScale},
    style::{TextAlign, TextOverflow, WhiteSpace},
    text::{
        Glyph, Line, PlatformText, PlatformTextLayout, PlatformTextRaster, PlatformTextRequest,
        TextMaskSink, TextMaskSource, VerticalAlign,
    },
};
use std::io;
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
        let wrap = matches!(req.white_space, WhiteSpace::Normal | WhiteSpace::PreWrap);
        let width = req.width.map(|w| (w.get() / COL).floor() * COL);
        let limit = width.unwrap_or(f32::INFINITY);
        let clamp = req.line_clamp.map_or(usize::MAX, |v| v.get());
        let mut lines = Vec::new();
        let mut offset = 0;
        let mut clipped = false;
        'paragraphs: for (index, paragraph) in req.text.split('\n').enumerate() {
            let new_line = |row: usize| Line {
                source_line: index,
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
            for (start, cluster) in paragraph.grapheme_indices(true) {
                let cells = if cluster == "\t" {
                    4 - ((line.width / COL) as usize % 4)
                } else {
                    cluster.width().clamp(1, 2)
                };
                let advance = cells as f32 * COL;
                if line.width + advance > limit && wrap && !line.glyphs.is_empty() {
                    lines.push(line);
                    if lines.len() == clamp {
                        clipped = true;
                        break 'paragraphs;
                    }
                    line = new_line(lines.len());
                }
                line.glyphs.push(Glyph {
                    start,
                    end: start + cluster.len(),
                    face: 0,
                    rtl: false,
                    font_size: px(ROW),
                    vertical_align: VerticalAlign::Baseline,
                    id: 0,
                    x: line.width,
                    y: 0.,
                    width: advance,
                    x_offset: 0.,
                    y_offset: 0.,
                });
                line.width += advance;
            }
            lines.push(line);
            offset += paragraph.len() + 1;
        }
        let count = lines.len();
        for (i, line) in lines.iter_mut().enumerate() {
            if req.overflow == TextOverflow::Ellipsis
                && (line.width > limit || (clipped && i + 1 == count))
                && limit >= COL
            {
                let mut mark = None;
                while line.width + COL > limit {
                    let Some(last) = line.glyphs.pop() else { break };
                    line.width -= last.width;
                    mark = Some(last);
                }
                if let Some(mut glyph) = mark.or_else(|| {
                    line.glyphs.last().cloned().map(|mut g| {
                        g.start = g.end;
                        g
                    })
                }) {
                    glyph.end = glyph.start;
                    glyph.width = COL;
                    glyph.x = line.width;
                    line.glyphs.push(glyph);
                    line.width += COL;
                }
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
