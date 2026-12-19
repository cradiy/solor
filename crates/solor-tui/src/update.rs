use crossterm::{
    queue,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
};
use std::io::{self, Write};

/// Starts on the first byte so unchanged frames leave the terminal idle.
pub(super) struct Update<'a, W: Write> {
    out: &'a mut W,
    sync: bool,
    started: bool,
}

impl<'a, W: Write> Update<'a, W> {
    pub fn new(out: &'a mut W, sync: bool) -> Self {
        Self {
            out,
            sync,
            started: false,
        }
    }

    pub fn finish(&mut self) -> io::Result<()> {
        if self.started {
            if self.sync {
                queue!(self.out, EndSynchronizedUpdate)?;
            }
            self.started = false;
            self.out.flush()?;
        }
        Ok(())
    }
}

impl<W: Write> Write for Update<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.started && !bytes.is_empty() {
            self.started = true;
            if self.sync {
                queue!(self.out, BeginSynchronizedUpdate)?;
            }
        }
        self.out.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<W: Write> Drop for Update<'_, W> {
    fn drop(&mut self) {
        if self.sync && self.started {
            let _ = self.finish();
        }
    }
}
