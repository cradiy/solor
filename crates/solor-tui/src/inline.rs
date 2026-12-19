use crate::{TerminalArea, WindowSize};
use crossterm::{cursor, queue, terminal};
use std::io::{self, Write};

pub(super) struct Inline {
    height: u16,
    pub area: Option<TerminalArea>,
}

impl Inline {
    pub fn new(height: u16) -> Self {
        Self { height, area: None }
    }

    pub fn reserve(
        &mut self,
        out: &mut impl Write,
        size: &WindowSize,
        caret_row: u16,
    ) -> io::Result<()> {
        if size.columns == 0 || size.rows == 0 {
            return Ok(());
        }
        out.flush()?;
        let (column, row) = cursor::position()?;
        let top = if self.area.is_some() {
            // A resize can move the entire view when the terminal reflows history.
            row.saturating_sub(caret_row)
        } else if column != 0 {
            out.write_all(b"\r\n")?;
            row.saturating_add(1).min(size.rows - 1)
        } else {
            row
        };
        let height = self.height.min(size.rows);
        queue!(out, cursor::MoveTo(0, top))?;
        for _ in 1..height {
            out.write_all(b"\r\n")?;
        }
        let top = top.min(size.rows - height);
        self.area = Some(TerminalArea::new(0, top, size.columns, height));
        Ok(())
    }

    pub fn clear(&self, out: &mut impl Write) -> io::Result<()> {
        if let Some(area) = self.area {
            for row in area.row..area.row + area.rows {
                queue!(
                    out,
                    cursor::MoveTo(0, row),
                    terminal::Clear(terminal::ClearType::CurrentLine)
                )?;
            }
            queue!(out, cursor::MoveTo(0, area.row))?;
        }
        Ok(())
    }
}
