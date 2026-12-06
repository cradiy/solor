//! Plain-text access to a window's system clipboard.
use anyhow::{Context as _, Result, ensure};
use std::{
    cell::RefCell,
    future::{Future, ready},
    pin::Pin,
    rc::Rc,
};

/// A pending clipboard transfer. An empty selection or a non-text offer yields `None`.
pub type ClipboardRead = Pin<Box<dyn Future<Output = Result<Option<String>>>>>;

/// Completion of a clipboard write already requested from the host.
pub type ClipboardWrite = Pin<Box<dyn Future<Output = Result<()>>>>;

/// Window-system access to the current clipboard selection.
pub trait PlatformClipboard {
    /// Offers UTF-8 text synchronously to other applications when supported.
    fn write_text(&self, _text: String) -> Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "synchronous clipboard writes are unavailable; use write_text_async",
        )
        .into())
    }
    /// Requests a write before returning its completion future.
    fn write_text_async(&self, text: String) -> Result<ClipboardWrite> {
        self.write_text(text)?;
        Ok(Box::pin(ready(Ok(()))))
    }
    /// Starts reading the current text offer. Stop accumulating bytes if the given limit is exceeded.
    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead>;
}

/// A handle that can be captured before the UI is attached to its host.
#[derive(Clone, Default)]
pub struct Clipboard(Rc<RefCell<ClipboardState>>);

#[derive(Clone)]
struct ClipboardState {
    platform: Option<Rc<dyn PlatformClipboard>>,
    text_limit: Option<usize>,
}

impl Default for ClipboardState {
    fn default() -> Self {
        Self {
            platform: None,
            text_limit: Some(16 * 1024 * 1024),
        }
    }
}

impl Clipboard {
    /// Sets the maximum UTF-8 byte length for new reads and writes on this UI.
    /// The default is 16 MiB. Pass `None` for unlimited text.
    pub fn set_text_limit(&self, max_bytes: Option<usize>) {
        self.0.borrow_mut().text_limit = max_bytes;
    }

    /// Offers text synchronously on hosts that support it. Use
    /// [`Self::write_text_async`] for desktop and Web.
    pub fn write_text(&self, text: impl Into<String>) -> Result<()> {
        let text = text.into();
        self.write_target(&text)?.write_text(text)
    }

    /// Requests a write immediately and returns its completion. On Web, call
    /// during the user event before moving the future into a foreground task.
    pub fn write_text_async(&self, text: impl Into<String>) -> ClipboardWrite {
        let text = text.into();
        match self
            .write_target(&text)
            .and_then(|platform| platform.write_text_async(text))
        {
            Ok(transfer) => transfer,
            Err(error) => Box::pin(ready(Err(error))),
        }
    }

    fn write_target(&self, text: &str) -> Result<Rc<dyn PlatformClipboard>> {
        let state = self.0.borrow().clone();
        if let Some(limit) = state.text_limit {
            ensure!(text.len() <= limit, "clipboard text exceeds {limit} bytes");
        }
        state.platform.context("clipboard unavailable")
    }

    /// Requests the current text offer immediately. On Web, call during the
    /// user event before moving the returned future into a foreground task.
    pub fn read_text(&self) -> impl Future<Output = Result<Option<String>>> + use<> {
        let state = self.0.borrow().clone();
        let transfer = state
            .platform
            .context("clipboard unavailable")
            .and_then(|clipboard| clipboard.read_text(state.text_limit));
        async move { transfer?.await }
    }
}

impl crate::Ui {
    /// Returns the clipboard for this UI.
    pub fn clipboard(&self) -> Clipboard {
        self.tasks.clipboard.clone()
    }

    /// Connects the clipboard handle to its window-system implementation.
    pub fn set_clipboard(&mut self, clipboard: Rc<dyn PlatformClipboard>) {
        self.tasks.clipboard.0.borrow_mut().platform = Some(clipboard);
    }
}
