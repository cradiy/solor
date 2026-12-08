//! Text access to a window's system clipboard.
#[cfg(feature = "rich-clipboard")]
mod rich;
use crate::text::StyledText;
use anyhow::{Context as _, Result, ensure};
#[cfg(feature = "rich-clipboard")]
pub(crate) use rich::GradientData;
#[cfg(feature = "rich-clipboard")]
pub use rich::STYLED_TEXT_MIME;
use std::{
    cell::RefCell,
    future::{Future, ready},
    pin::Pin,
    rc::Rc,
};

/// A pending clipboard transfer. An empty selection or a non-text offer yields `None`.
pub type ClipboardRead = Pin<Box<dyn Future<Output = Result<Option<String>>>>>;

/// The preferred representation offered by the selection owner.
pub enum ClipboardText {
    /// Text to insert using the destination's typing style.
    Plain(String),
    /// Text with its own formatting.
    Styled(StyledText),
}

/// A pending plain or styled text transfer.
pub type StyledClipboardRead = Pin<Box<dyn Future<Output = Result<Option<ClipboardText>>>>>;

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
    /// Offers a fragment together with its plain-text representation.
    fn write_styled(&self, text: StyledText, _max_bytes: Option<usize>) -> Result<ClipboardWrite> {
        self.write_text_async(text.text().to_owned())
    }
    /// Reads the richest available text representation from the current selection.
    fn read_styled(&self, max_bytes: Option<usize>) -> Result<StyledClipboardRead> {
        let read = self.read_text(max_bytes)?;
        Ok(Box::pin(async move {
            Ok(read.await?.map(ClipboardText::Plain))
        }))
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

    /// Offers styled and plain text to other applications.
    pub fn write_styled(&self, text: StyledText) -> ClipboardWrite {
        let limit = self.0.borrow().text_limit;
        match self
            .write_target(text.text())
            .and_then(|p| p.write_styled(text, limit))
        {
            Ok(write) => write,
            Err(e) => Box::pin(ready(Err(e))),
        }
    }

    /// Requests styled text when offered by the clipboard owner.
    pub fn read_styled(&self) -> StyledClipboardRead {
        let state = self.0.borrow().clone();
        match state
            .platform
            .context("clipboard unavailable")
            .and_then(|p| p.read_styled(state.text_limit))
        {
            Ok(read) => read,
            Err(e) => Box::pin(ready(Err(e))),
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
