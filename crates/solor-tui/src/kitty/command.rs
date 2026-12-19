use base64::{Engine, engine::general_purpose::STANDARD};
use smallvec::SmallVec;
use std::io::{self, Write};

/// Action selected by the Kitty graphics protocol's `a` control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    /// Store an image for future placements.
    Transmit = b't',
    /// Store an image and place it in one operation.
    Display = b'T',
    /// Probe a transfer or query supported controls with `e`.
    Query = b'q',
    /// Place a stored image, including virtual and relative placements.
    Place = b'p',
    /// Remove placements, frames or stored data.
    Delete = b'd',
    /// Upload pixels into an animation frame.
    Frame = b'f',
    /// Select a frame or change playback and timing.
    Animate = b'a',
    /// Copy or blend one animation frame into another.
    Compose = b'c',
}

/// A single control value, encoded as an ASCII letter or a decimal integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    /// A protocol selector, for example `'z'` for zlib.
    Letter(char),
    /// An integer in the range of a signed or unsigned 32-bit control.
    Number(i64),
}

impl From<char> for Value {
    fn from(value: char) -> Self {
        Self::Letter(value)
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::Number(value.into())
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Number(value.into())
    }
}

impl From<Action> for Value {
    fn from(value: Action) -> Self {
        Self::Letter(value as u8 as char)
    }
}

/// A command for a caller-owned terminal stream. Controls use the names from
/// the [Kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/).
#[derive(Clone, Debug)]
pub struct Command {
    action: Action,
    passthrough: crate::Passthrough,
    controls: SmallVec<[(char, Value); 10]>,
}

impl Command {
    /// Starts a command with the protocol defaults for this action.
    pub fn new(action: Action) -> Self {
        Self {
            action,
            passthrough: crate::Passthrough::Direct,
            controls: SmallVec::new(),
        }
    }

    /// Wraps each graphics chunk for the selected multiplexer.
    pub fn passthrough(mut self, mode: crate::Passthrough) -> Self {
        self.passthrough = mode;
        self
    }

    /// Sets or replaces a control. The encoder supplies `a` and `m`.
    pub fn set(mut self, key: char, value: impl Into<Value>) -> Self {
        if let Some((_, old)) = self.controls.iter_mut().find(|(k, _)| *k == key) {
            *old = value.into();
        } else {
            self.controls.push((key, value.into()));
        }
        self
    }

    /// Writes one command, including all its chunks. Supply the bytes before
    /// Base64 encoding, a file or shared memory name for indirect transfers,
    /// or an empty slice for commands without data.
    pub fn write_to(&self, out: &mut impl Write, data: &[u8]) -> io::Result<()> {
        self.encode(out, data, false)
    }

    pub(super) fn encode(
        &self,
        sink: &mut impl Write,
        data: &[u8],
        premultiplied: bool,
    ) -> io::Result<()> {
        let mut indirect = false;
        let mut quiet = None;
        for &(key, value) in &self.controls {
            let valid = match value {
                Value::Letter(c) => c.is_ascii_alphabetic(),
                Value::Number(n) => (i32::MIN as i64..=u32::MAX as i64).contains(&n),
            };
            if !key.is_ascii_alphabetic() || matches!(key, 'a' | 'm') || !valid {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid Kitty graphics control",
                ));
            }
            if key == 'q'
                && let Value::Number(q) = value
            {
                quiet = Some(q);
            }
            if key == 't' {
                indirect = matches!(value, Value::Letter('f' | 't' | 's'));
            }
        }
        let mut out = self.passthrough.begin(sink)?;
        write!(out, "_Ga={}", self.action as u8 as char)?;
        for &(key, value) in &self.controls {
            match value {
                Value::Number(n) => write!(out, ",{key}={n}")?,
                Value::Letter(c) => write!(out, ",{key}={c}")?,
            }
        }
        if data.is_empty() || indirect {
            out.write_all(b";")?;
            if !data.is_empty() {
                out.write_all(STANDARD.encode(data).as_bytes())?;
            }
            return out.end();
        }

        // Direct transfers allow 4096 Base64 bytes per APC.
        let mut raw = [0u8; 3072];
        let mut encoded = [0u8; 4096];
        let mut chunks = data.chunks(raw.len());
        out.write_all(b",")?;
        while let Some(chunk) = chunks.next() {
            let chunk = if premultiplied {
                let pixels = &mut raw[..chunk.len()];
                pixels.copy_from_slice(chunk);
                super::straight_alpha(pixels);
                pixels
            } else {
                chunk
            };
            let len = STANDARD
                .encode_slice(chunk, &mut encoded)
                .map_err(io::Error::other)?;
            let more = chunks.len() > 0;
            write!(out, "m={};", u8::from(more))?;
            out.write_all(&encoded[..len])?;
            out.end()?;
            if !more {
                break;
            }
            out = self.passthrough.begin(sink)?;
            out.write_all(b"_G")?;
            if self.action == Action::Frame {
                out.write_all(b"a=f,")?;
            }
            if let Some(q) = quiet {
                write!(out, "q={q},")?;
            }
        }
        Ok(())
    }
}

/// A terminal response borrowed from a caller-owned input buffer.
#[derive(Clone, Copy, Debug)]
pub struct Reply<'a> {
    controls: &'a str,
    /// `OK` or the error reported by the terminal.
    pub message: &'a str,
}

impl<'a> Reply<'a> {
    /// Parses a complete graphics APC, including its escape prefix and terminator.
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let body = bytes.strip_prefix(b"\x1b_G")?.strip_suffix(b"\x1b\\")?;
        let (controls, message) = std::str::from_utf8(body).ok()?.split_once(';')?;
        if message.is_empty() || message.chars().any(char::is_control) {
            return None;
        }
        for pair in controls.split(',') {
            let (key, value) = pair.split_once('=')?;
            if key.len() != 1
                || !key.as_bytes()[0].is_ascii_alphabetic()
                || !(value.len() == 1 && value.as_bytes()[0].is_ascii_alphabetic()
                    || value.parse::<u32>().is_ok()
                    || value.parse::<i32>().is_ok())
            {
                return None;
            }
        }
        Some(Self { controls, message })
    }

    /// Retrieves an echoed identifier or feature value, independent of key order.
    pub fn get(&self, key: char) -> Option<&'a str> {
        self.controls
            .split(',')
            .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
    }
}
