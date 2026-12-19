use crate::WindowSize;
use std::io::{self, Write};

/// A rectangle in zero-based terminal cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalArea {
    /// Leftmost column.
    pub column: u16,
    /// Top row.
    pub row: u16,
    /// Width in cells.
    pub columns: u16,
    /// Height in cells.
    pub rows: u16,
}

impl TerminalArea {
    /// Starts at (column, row) and spans the given number of columns and rows.
    pub const fn new(column: u16, row: u16, columns: u16, rows: u16) -> Self {
        Self {
            column,
            row,
            columns,
            rows,
        }
    }

    pub(super) fn clipped(self, window: &WindowSize) -> Self {
        Self {
            columns: self.columns.min(window.columns.saturating_sub(self.column)),
            rows: self.rows.min(window.rows.saturating_sub(self.row)),
            ..self
        }
    }

    /// Converts a terminal position into local cells, excluding the right and bottom edges.
    pub fn local(self, column: u16, row: u16) -> Option<(u16, u16)> {
        let x = column.checked_sub(self.column)?;
        let y = row.checked_sub(self.row)?;
        (x < self.columns && y < self.rows).then_some((x, y))
    }

    pub(super) fn move_to(self, out: &mut impl Write, x: usize, y: usize) -> io::Result<()> {
        write!(
            out,
            "\x1b[{};{}H",
            usize::from(self.row) + y + 1,
            usize::from(self.column) + x + 1
        )
    }
}
