//! Window-scoped access to a window's system clipboard.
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

/// One MIME representation of a clipboard item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardData {
    /// MIME type identifying this representation.
    pub mime: String,
    /// Bytes in the declared format.
    pub bytes: bytes::Bytes,
}

impl ClipboardData {
    /// Creates an application-defined representation.
    pub fn new(mime: impl Into<String>, bytes: impl Into<bytes::Bytes>) -> Self {
        Self {
            mime: mime.into(),
            bytes: bytes.into(),
        }
    }

    /// Creates the plain UTF-8 representation of the same item.
    pub fn text(text: impl Into<String>) -> Self {
        Self::new("text/plain", text.into())
    }
}

/// A transfer of the highest-priority available representation.
pub type ClipboardDataRead = Pin<Box<dyn Future<Output = Result<Option<ClipboardData>>>>>;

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
    /// Publishes alternative representations of one item. Text-only hosts use its plain text.
    fn write_data(&self, item: Vec<ClipboardData>) -> Result<ClipboardWrite> {
        let text = item
            .iter()
            .find(|d| d.mime == "text/plain")
            .context("clipboard host requires a plain text representation")?;
        self.write_text_async(std::str::from_utf8(&text.bytes)?.to_owned())
    }

    /// Starts transferring the first available format in caller preference order.
    fn read_data(&self, formats: &[&str], limit: Option<usize>) -> Result<ClipboardDataRead> {
        if !formats.contains(&"text/plain") {
            return Ok(Box::pin(ready(Ok(None))));
        }
        let read = self.read_text(limit)?;
        Ok(Box::pin(
            async move { Ok(read.await?.map(ClipboardData::text)) },
        ))
    }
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
    /// Returns whether a clipboard provider is attached to this UI.
    pub fn is_available(&self) -> bool {
        self.0.borrow().platform.is_some()
    }

    /// Publishes several representations of one item in a single clipboard write.
    pub fn write_data(&self, item: impl IntoIterator<Item = ClipboardData>) -> ClipboardWrite {
        let state = self.0.borrow().clone();
        let start = || {
            let item: Vec<_> = item.into_iter().collect();
            ensure!(!item.is_empty(), "empty clipboard item");
            for (i, data) in item.iter().enumerate() {
                ensure!(
                    data.mime.contains('/') && data.mime.bytes().all(|b| b.is_ascii_graphic()),
                    "invalid clipboard MIME type"
                );
                ensure!(
                    !item[..i].iter().any(|d| d.mime == data.mime),
                    "duplicate clipboard format"
                );
                ensure!(
                    state.text_limit.is_none_or(|n| data.bytes.len() <= n),
                    "clipboard representation exceeds the byte limit"
                );
                if data.mime == "text/plain" {
                    std::str::from_utf8(&data.bytes)?;
                }
            }
            state
                .platform
                .context("clipboard unavailable")?
                .write_data(item)
        };
        start().unwrap_or_else(|e| Box::pin(ready(Err(e))))
    }

    /// Reads the first offered MIME type in preference order. Only its bytes are requested.
    pub fn read_data(&self, formats: &[&str]) -> ClipboardDataRead {
        let state = self.0.borrow().clone();
        state
            .platform
            .context("clipboard unavailable")
            .and_then(|p| p.read_data(formats, state.text_limit))
            .unwrap_or_else(|e| Box::pin(ready(Err(e))))
    }

    /// Sets the maximum byte length per representation for new reads and writes on this UI.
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

    /// Returns a handle to the primary selection, even before a host is attached.
    pub fn primary_selection(&self) -> Clipboard {
        self.tasks
            .primary_selection
            .get_or_init(Default::default)
            .clone()
    }

    /// Supplies the primary selection independently of the copy/paste clipboard.
    pub fn set_primary_selection(&mut self, selection: Rc<dyn PlatformClipboard>) {
        self.primary_selection().0.borrow_mut().platform = Some(selection);
    }
}
