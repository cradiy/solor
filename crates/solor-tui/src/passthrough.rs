use std::io::{self, Write};

/// Route clipboard writes and graphics commands to the outer terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Passthrough {
    /// Write directly to the connected terminal.
    #[default]
    Direct,
    /// Requires tmux to permit passthrough.
    Tmux,
    /// Split long commands into short GNU Screen DCS packets.
    Screen,
}

// Only the framing contains ESC. The bodies are printable controls and Base64 data.
pub(super) struct Sequence<'a, W> {
    out: &'a mut W,
    mode: Passthrough,
    remaining: usize,
}

impl Passthrough {
    pub(super) fn begin<W: Write>(self, out: &mut W) -> io::Result<Sequence<'_, W>> {
        out.write_all(match self {
            Self::Direct => b"\x1b",
            Self::Tmux => b"\x1bPtmux;\x1b\x1b",
            Self::Screen => b"\x1bP\x1b",
        })?;
        Ok(Sequence {
            out,
            mode: self,
            remaining: SCREEN_PACKET - 1,
        })
    }
}

const SCREEN_PACKET: usize = 240;

impl<W: Write> Sequence<'_, W> {
    pub fn end(self) -> io::Result<()> {
        self.out.write_all(match self.mode {
            Passthrough::Direct => b"\x1b\\",
            Passthrough::Tmux => b"\x1b\x1b\\\x1b\\",
            // Send ESC and backslash separately so Screen never sees an inner ST.
            Passthrough::Screen => b"\x1b\\\x1bP\x1b\x1b\\\x1bP\\\x1b\\",
        })
    }
}

impl<W: Write> Write for Sequence<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.mode != Passthrough::Screen || bytes.is_empty() {
            return self.out.write(bytes);
        }
        if self.remaining == 0 {
            self.out.write_all(b"\x1b\\\x1bP")?;
            self.remaining = SCREEN_PACKET;
        }
        let n = self.out.write(&bytes[..bytes.len().min(self.remaining)])?;
        self.remaining -= n;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
