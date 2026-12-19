use crate::{Cell, Output, TuiView, cols, rows};
use anyhow::{Result, bail, ensure};
use solor::{Instant, layout::Size, platform::WindowHandler, raster::RasterScale};
use std::ops::Range;

/// A borrowed native grid. Positions are zero-based and count physical columns.
pub struct CellFrame<'a> {
    width: u16,
    cells: &'a [Cell],
    changes: &'a [Range<usize>],
    /// Focused text input's caret, clamped to the grid.
    pub caret: Option<(u16, u16)>,
    /// Whether the host should schedule a frame tick.
    pub animate: bool,
    /// Pending copy for the host when the UI uses the default clipboard.
    pub clipboard: Option<String>,
    /// Pending primary selection when the UI uses the default selection backend.
    pub primary_selection: Option<String>,
}

impl<'a> CellFrame<'a> {
    /// Every row of the current view, including unchanged rows.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &'a [Cell]> {
        self.cells.chunks_exact(usize::from(self.width))
    }

    /// Contiguous updates as (column, row, cells). The first frame, a resize or
    /// invalidation covers every row. Each update includes whole graphemes.
    pub fn changes(&self) -> impl ExactSizeIterator<Item = (u16, u16, &'a [Cell])> + '_ {
        let width = usize::from(self.width);
        self.changes.iter().map(move |range| {
            (
                (range.start % width) as u16,
                (range.start / width) as u16,
                &self.cells[range.clone()],
            )
        })
    }
}

impl TuiView {
    /// Presents the native character grid to a caller-owned backend. The host
    /// handles cursor appearance, terminal modes and output. Call
    /// [`Self::invalidate`] if a backend loses its contents or fails to present.
    /// Images and full-view Kitty canvas output require [`Self::draw_sized`].
    pub fn draw_cells(&mut self, columns: u16, lines: u16) -> Result<CellFrame<'_>> {
        ensure!(columns > 0 && lines > 0, "empty terminal viewport");
        let Output::Cells(grid, _) = &mut self.output else {
            bail!("cell output requires a native terminal grid");
        };
        let size = Size {
            width: cols(columns),
            height: rows(lines),
        };
        let start = Instant::now();
        let reset = std::mem::replace(&mut self.reset, true) || self.changes.is_none();
        self.life.redraw.set(false);
        let frame = self.window.frame(size, RasterScale::ONE)?;
        let animate = frame.requests_animation_frame();
        let caret = super::caret_position(&frame, self.cell, columns, lines);
        let changes = self.changes.get_or_insert_default();
        let cells = grid.render_cells(frame, columns, lines, reset, changes)?;
        self.window.frame_submitted()?;
        self.area = None;
        self.reset = false;
        self.clock.submitted(start, animate);
        let (clipboard, primary_selection) = self.clipboard.take_pending();
        Ok(CellFrame {
            width: columns,
            cells,
            changes,
            caret,
            animate,
            clipboard,
            primary_selection,
        })
    }
}
