use anyhow::{Result, ensure};
use base64::{display::Base64Display, engine::general_purpose::STANDARD};
use solor::clipboard::{ClipboardRead, PlatformClipboard};
use std::{
    cell::{Cell, RefCell},
    future::ready,
    io::{self, Write},
    rc::Rc,
};

#[derive(Default)]
struct TerminalClipboard {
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

pub(super) struct TerminalClipboards {
    passthrough: crate::Passthrough,
    clipboard: Rc<TerminalClipboard>,
    primary: Rc<TerminalClipboard>,
}

impl TerminalClipboards {
    pub fn attach(ui: &mut solor::Ui, passthrough: crate::Passthrough) -> Self {
        let clipboard = Rc::new(TerminalClipboard::default());
        let primary = Rc::new(TerminalClipboard::default());
        if !ui.clipboard().is_available() {
            ui.set_clipboard(clipboard.clone());
        }
        if !ui.primary_selection().is_available() {
            ui.set_primary_selection(primary.clone());
        }
        Self {
            clipboard,
            primary,
            passthrough,
        }
    }

    pub fn pending(&self) -> bool {
        self.clipboard.pending.get() || self.primary.pending.get()
    }

    pub fn take_pending(&self) -> (Option<String>, Option<String>) {
        let take = |selection: &TerminalClipboard| {
            if selection.pending.replace(false) {
                selection.text.borrow().clone()
            } else {
                None
            }
        };
        (take(&self.clipboard), take(&self.primary))
    }

    pub fn flush(&self, out: &mut impl Write) -> io::Result<()> {
        for (target, selection) in [('c', &self.clipboard), ('p', &self.primary)] {
            if selection.pending.get()
                && let Some(text) = selection.text.borrow().as_ref()
            {
                let data = Base64Display::new(text.as_bytes(), &STANDARD);
                let mut sequence = self.passthrough.begin(out)?;
                write!(sequence, "]52;{target};{data}")?;
                sequence.end()?;
                out.flush()?;
                selection.pending.set(false);
            }
        }
        Ok(())
    }
}
