use crate::{CellMetrics, TerminalArea, TuiView, WindowSize};
use crossterm::{cursor, queue, style, terminal};
use std::{
    io::{self, Write},
    sync::mpsc::{self, Receiver, SyncSender, TrySendError},
    thread,
};
use unicode_segmentation::UnicodeSegmentation;

/// A thread-safe sender for the terminal history above an inline view.
#[derive(Clone)]
pub struct InlineOutput {
    tx: SyncSender<String>,
    host: thread::Thread,
}

impl InlineOutput {
    /// Queues a message without blocking. Each message ends on a fresh line.
    /// A full or disconnected queue returns the unsent text.
    pub fn try_send(&self, text: impl Into<String>) -> Result<(), TrySendError<String>> {
        self.tx.try_send(text.into())?;
        self.host.unpark();
        Ok(())
    }
}

pub(super) struct Inbox {
    rx: Receiver<String>,
    capacity: usize,
}

pub(super) fn channel(capacity: usize) -> (InlineOutput, Inbox) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    let host = thread::current();
    (InlineOutput { tx, host }, Inbox { rx, capacity })
}

pub(super) struct Inline {
    height: u16,
    skip_cursor_query: bool,
    metrics: CellMetrics,
    inbox: Option<Inbox>,
    pending: Option<String>,
    pub area: Option<TerminalArea>,
}

impl Inline {
    pub fn take_from(host: &mut crate::Tui) -> Option<Self> {
        Some(Self {
            height: host.inline_rows?,
            skip_cursor_query: host.skip_cursor_query,
            metrics: host.metrics,
            inbox: host.inline_inbox.take(),
            pending: None,
            area: None,
        })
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
        if self.skip_cursor_query {
            return self.reserve_bottom(out, size, caret_row);
        }
        out.flush()?;
        let (column, row) = match cursor::position() {
            Ok(position) => position,
            Err(e) => {
                match e.kind() {
                    io::ErrorKind::TimedOut | io::ErrorKind::Unsupported => {}
                    // Crossterm uses Other for a missing cursor reply on Unix.
                    io::ErrorKind::Other if cfg!(unix) && e.raw_os_error().is_none() => {}
                    _ => return Err(e),
                }
                self.skip_cursor_query = true;
                return self.reserve_bottom(out, size, caret_row);
            }
        };
        let top = if self.area.is_some() {
            // A resize can move the entire view when the terminal reflows history.
            row.saturating_sub(caret_row)
        } else if column != 0 {
            out.write_all(b"\r\n")?;
            row.saturating_add(1).min(size.rows - 1)
        } else {
            row
        };
        queue!(out, cursor::MoveTo(0, top))?;
        self.reserve_from(out, size, top)
    }

    fn reserve_bottom(
        &mut self,
        out: &mut impl Write,
        size: &WindowSize,
        caret_row: u16,
    ) -> io::Result<()> {
        let height = self.height.min(size.rows);
        if let Some(area) = self.area
            && height < size.rows
        {
            // Reflow may have moved the old rows. Clear relative to the parked cursor.
            if caret_row > 0 {
                queue!(out, cursor::MoveUp(caret_row))?;
            }
            for row in 0..area.rows {
                if row > 0 {
                    queue!(out, cursor::MoveDown(1))?;
                }
                queue!(out, terminal::Clear(terminal::ClearType::CurrentLine))?;
            }
        }
        // Scroll only newly claimed lines into the main buffer, preserving shell history.
        let reserved = self.area.map_or(0, |area| area.rows);
        if height > reserved {
            queue!(out, cursor::MoveTo(0, size.rows - 1))?;
            for _ in reserved..height {
                out.write_all(b"\r\n")?;
            }
        }
        self.area = Some(TerminalArea::new(
            0,
            size.rows - height,
            size.columns,
            height,
        ));
        Ok(())
    }

    fn reserve_from(
        &mut self,
        out: &mut impl Write,
        size: &WindowSize,
        top: u16,
    ) -> io::Result<()> {
        let height = self.height.min(size.rows);
        for _ in 1..height {
            out.write_all(b"\r\n")?;
        }
        self.area = Some(TerminalArea::new(
            0,
            top.min(size.rows - height),
            size.columns,
            height,
        ));
        Ok(())
    }

    pub fn has_pending(&mut self) -> bool {
        if self.pending.is_none() {
            self.pending = self
                .inbox
                .as_ref()
                .and_then(|inbox| inbox.rx.try_recv().ok());
        }
        self.pending.is_some()
    }

    pub fn write_pending(
        &mut self,
        out: &mut impl Write,
        size: &WindowSize,
        view: &mut TuiView,
    ) -> io::Result<Option<TerminalArea>> {
        let (Some(inbox), Some(area)) = (&self.inbox, self.area) else {
            return Ok(None);
        };
        if size.columns == 0 || size.rows == 0 {
            return Ok(None);
        }
        // A producer that refills the queue wakes the next event-loop turn.
        let mut messages = self
            .pending
            .take()
            .into_iter()
            .chain(inbox.rx.try_iter().take(inbox.capacity))
            .peekable();
        if messages.peek().is_none() {
            return Ok(None);
        }
        view.clear_images(out)?;
        queue!(out, cursor::Hide, style::ResetColor)?;
        self.clear(out)?;
        let mut top = area.row;
        for message in messages {
            let text = if message.is_empty() { "\n" } else { &message };
            for line in text.lines() {
                let rows = write_line(out, line, self.metrics, usize::from(size.columns))?;
                top = top.saturating_add(rows);
            }
        }
        self.reserve_from(out, size, top)?;
        Ok(self.area)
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

fn write_line(
    out: &mut impl Write,
    line: &str,
    metrics: CellMetrics,
    columns: usize,
) -> io::Result<u16> {
    let mut column = 0;
    let mut rows = 1u16;
    for cluster in line.graphemes(true) {
        let width = if cluster == "\t" {
            1
        } else {
            metrics.advance(cluster, column)
        };
        if column > 0 && column + width > columns {
            out.write_all(b"\r\n")?;
            rows = rows.saturating_add(1);
            column = 0;
        }
        if cluster == "\t" {
            let spaces = metrics.advance(cluster, column).min(columns - column);
            write!(out, "{:spaces$}", "")?;
            column += spaces;
        } else if cluster.chars().any(char::is_control) || width > columns {
            out.write_all(b"?")?;
            column += 1;
        } else {
            out.write_all(cluster.as_bytes())?;
            column += width;
        }
    }
    out.write_all(b"\r\n")?;
    Ok(rows)
}
