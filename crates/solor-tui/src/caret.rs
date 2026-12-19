use crossterm::cursor::SetCursorStyle;
use std::io::{self, Write};

/// Terminal cursor in zero-based cells. The default follows the focused text input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    position: Option<(u16, u16)>,
    shape: Option<SetCursorStyle>,
    hidden: bool,
}

impl Cursor {
    /// Anchors the cursor at a column and row, clamped to the current viewport.
    pub fn at(column: u16, row: u16) -> Self {
        Self {
            position: Some((column, row)),
            ..Self::default()
        }
    }

    /// Uses a steady block.
    pub fn block(mut self) -> Self {
        self.shape = Some(SetCursorStyle::SteadyBlock);
        self
    }

    /// Uses a steady vertical bar.
    pub fn bar(mut self) -> Self {
        self.shape = Some(SetCursorStyle::SteadyBar);
        self
    }

    /// Uses a steady underline.
    pub fn underline(mut self) -> Self {
        self.shape = Some(SetCursorStyle::SteadyUnderScore);
        self
    }

    /// Hides the cursor while keeping its position as the terminal IME anchor.
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
}

#[derive(Default)]
pub(super) struct Caret {
    pub requested: Cursor,
    pub viewport: Option<(u16, u16)>,
    pub automatic: Option<(u16, u16)>,
    sent: Cursor,
}

impl Caret {
    pub fn present(&mut self, out: &mut impl Write, changed: bool, reset: bool) -> io::Result<()> {
        let Some((columns, rows)) = self.viewport else {
            return Ok(());
        };
        let mut next = self.requested;
        next.position = next
            .position
            .or(self.automatic)
            .map(|(x, y)| (x.min(columns - 1), y.min(rows - 1)));
        next.hidden |= next.position.is_none();
        if !changed && !reset && next == self.sent {
            return Ok(());
        }
        if next.shape != self.sent.shape || (reset && next.shape.is_some()) {
            write!(
                out,
                "{}",
                next.shape.unwrap_or(SetCursorStyle::DefaultUserShape)
            )?;
        }
        if (changed || reset || next.position != self.sent.position)
            && let Some((x, y)) = next.position
        {
            write!(out, "\x1b[{};{}H", y + 1, x + 1)?;
        }
        if reset || next.hidden != self.sent.hidden {
            out.write_all(if next.hidden {
                b"\x1b[?25l"
            } else {
                b"\x1b[?25h"
            })?;
        }
        out.flush()?;
        self.sent = next;
        Ok(())
    }

    pub fn restore(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.sent.shape.is_some() {
            write!(out, "{}", SetCursorStyle::DefaultUserShape)?;
            self.sent.shape = None;
        }
        Ok(())
    }
}
