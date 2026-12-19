use anyhow::{Result, ensure};
use base64::{display::Base64Display, engine::general_purpose::STANDARD};
use solor::clipboard::{ClipboardRead, PlatformClipboard};
use std::{
    cell::{Cell, RefCell},
    future::ready,
    io::{self, Write},
};

#[derive(Default)]
pub(super) struct TerminalClipboard {
    text: RefCell<Option<String>>,
    pending: Cell<bool>,
}

impl PlatformClipboard for TerminalClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        self.text.replace(Some(text));
        self.pending.set(true);
        Ok(())
    }

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let text = self.text.borrow();
        if let (Some(limit), Some(value)) = (max_bytes, text.as_ref()) {
            ensure!(value.len() <= limit, "clipboard text exceeds {limit} bytes");
        }
        Ok(Box::pin(ready(Ok(text.clone()))))
    }
}

impl TerminalClipboard {
    pub fn pending(&self) -> bool {
        self.pending.get()
    }

    pub fn flush(&self, out: &mut impl Write) -> io::Result<()> {
        if self.pending.get()
            && let Some(text) = self.text.borrow().as_ref()
        {
            let data = Base64Display::new(text.as_bytes(), &STANDARD);
            write!(out, "\x1b]52;c;{data}\x1b\\")?;
            out.flush()?;
            self.pending.set(false);
        }
        Ok(())
    }
}
