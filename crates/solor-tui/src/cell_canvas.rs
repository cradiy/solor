use crate::{COL, ROW, cols, rows};
use anyhow::Result;
use smol_str::SmolStr;
use solor::{
    Div, Ink, PaintContext, Rgba, div,
    layout::{Origin, Size},
    pointer::PointerEvent,
    px,
    style::UnderlineStyle,
};
use std::{ops::Range, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

/// Styling for a run of terminal cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellStyle {
    /// Inherits the canvas text color when omitted.
    pub fg: Option<Rgba>,
    /// Preserves the existing background when omitted.
    pub bg: Option<Rgba>,
    /// Use the terminal's bold face.
    pub bold: bool,
    /// Use the terminal's italic face.
    pub italic: bool,
    /// Straight or wavy underline.
    pub underline: Option<UnderlineStyle>,
    /// Defaults to the foreground.
    pub underline_color: Option<Rgba>,
    /// Strike through the run.
    pub strike: bool,
}

#[derive(PartialEq)]
pub(super) enum Op {
    Fill(Range<u16>, Rgba),
    Text(u16, SmolStr, CellStyle, Option<Arc<SmolStr>>),
}

#[derive(PartialEq)]
pub(super) struct CellRow {
    pub ink: Rc<Ink>,
    pub ops: Vec<Op>,
}

/// Records ordered writes in zero-based content-local cells.
pub struct CellCanvas {
    columns: u16,
    rows: u16,
    lines: Vec<Vec<Op>>,
}

impl CellCanvas {
    /// Content width in terminal columns.
    pub fn columns(&self) -> u16 {
        self.columns
    }

    /// Content height in terminal rows.
    pub fn rows(&self) -> u16 {
        self.rows
    }

    fn line(&mut self, row: u16) -> &mut Vec<Op> {
        let y = usize::from(row);
        if self.lines.len() <= y {
            self.lines.resize_with(y + 1, Vec::new);
        }
        &mut self.lines[y]
    }

    /// Fills a rectangle clipped to the canvas. Opaque fills erase covered glyphs.
    pub fn fill(&mut self, columns: Range<u16>, rows: Range<u16>, color: Rgba) {
        let columns = columns.start..columns.end.min(self.columns);
        if columns.is_empty() || color.alpha == 0 {
            return;
        }
        for row in rows.start..rows.end.min(self.rows) {
            self.line(row).push(Op::Fill(columns.clone(), color));
        }
    }

    /// Writes one line without wrapping. Tab stops start at the canvas's left edge.
    pub fn put(&mut self, column: u16, row: u16, text: &str) {
        self.put_styled(column, row, text, CellStyle::default());
    }

    /// Writes styled text, clipping at the right edge without splitting graphemes.
    pub fn put_styled(&mut self, column: u16, row: u16, text: &str, style: CellStyle) {
        self.put_run(column, row, text, style, None);
    }

    /// Associates the visible text with an OSC 8 URI. The terminal handles activation.
    pub fn put_link(
        &mut self,
        column: u16,
        row: u16,
        text: &str,
        uri: &str,
        style: CellStyle,
    ) -> Result<()> {
        anyhow::ensure!(
            !uri.is_empty() && !uri.chars().any(char::is_control),
            "invalid terminal hyperlink target"
        );
        self.put_run(column, row, text, style, Some(Arc::new(SmolStr::new(uri))));
        Ok(())
    }

    fn put_run(
        &mut self,
        column: u16,
        row: u16,
        text: &str,
        style: CellStyle,
        link: Option<Arc<SmolStr>>,
    ) {
        if column >= self.columns || row >= self.rows || text.is_empty() {
            return;
        }
        // Each cluster occupies at least one cell. Avoid retaining an offscreen line tail.
        let limit = usize::from(self.columns - column);
        let text = if text.len() > limit {
            let end = text
                .grapheme_indices(true)
                .nth(limit)
                .map_or(text.len(), |(i, _)| i);
            &text[..end]
        } else {
            text
        };
        self.line(row)
            .push(Op::Text(column, SmolStr::new(text), style, link));
    }
}

/// Maps a pointer event on a cell canvas to its local column and row.
pub fn pointer_cell(event: &PointerEvent) -> Option<(u16, u16)> {
    let at = event.content_position();
    let size = event.content_size();
    (at.x >= px(0.) && at.y >= px(0.) && at.x < size.width && at.y < size.height)
        .then(|| ((at.x.get() / COL) as u16, (at.y.get() / ROW) as u16))
}

/// A native terminal grid inside an ordinary Solor container. Signal reads in
/// the callback track paint dependencies. Use with cell or mixed Kitty output.
pub fn cell_canvas(
    draw: impl Fn(&mut CellCanvas, &PaintContext<'_>) -> Result<()> + 'static,
) -> Div {
    div().paint(move |cx| {
        let bounds = cx.view_bounds();
        let extent = |start: f32, size: f32, unit: f32| {
            (((start + size) / unit).round() - (start / unit).round()) as u16
        };
        let columns = extent(bounds.origin.x.get(), cx.size.width.get(), COL);
        let mut canvas = CellCanvas {
            columns,
            rows: extent(bounds.origin.y.get(), cx.size.height.get(), ROW),
            lines: Vec::new(),
        };
        draw(&mut canvas, cx)?;
        let ink = Rc::new(cx.text_color()?);
        for (row, ops) in (0..canvas.rows).zip(canvas.lines) {
            if !ops.is_empty() {
                cx.draw_host(
                    Origin {
                        x: px(0.),
                        y: rows(row),
                    },
                    Size {
                        width: cols(columns),
                        height: rows(1),
                    },
                    CellRow {
                        ink: ink.clone(),
                        ops,
                    },
                )?;
            }
        }
        Ok(())
    })
}
