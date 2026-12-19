use anyhow::{Result, ensure};
use solor::clipboard::{ClipboardRead, ClipboardWrite, PlatformClipboard};
use solor_io::IoExecutor;
use std::{
    future::{Future, ready},
    io::Read,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use wl_clipboard_rs::{copy, paste};

/// Text access from a process without a focused Wayland surface. Requires
/// compositor data-control support. Await writes before reading them back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaylandClipboard {
    /// System copy and paste.
    Regular,
    /// The independently owned primary selection.
    Primary,
}

impl PlatformClipboard for WaylandClipboard {
    fn write_text_async(&self, text: String) -> Result<ClipboardWrite> {
        let target = match self {
            Self::Regular => copy::ClipboardType::Regular,
            Self::Primary => copy::ClipboardType::Primary,
        };
        Ok(start(move || {
            let mut options = copy::Options::new();
            options.clipboard(target);
            options.copy(
                copy::Source::Bytes(text.into_bytes().into_boxed_slice()),
                copy::MimeType::Text,
            )?;
            Ok(())
        }))
    }

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let target = match self {
            Self::Regular => paste::ClipboardType::Regular,
            Self::Primary => paste::ClipboardType::Primary,
        };
        Ok(start(move || {
            let pipe = match paste::get_contents(
                target,
                paste::Seat::Unspecified,
                paste::MimeType::Text,
            ) {
                Ok((pipe, _)) => pipe,
                Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            let limit = max_bytes.unwrap_or(usize::MAX);
            let mut bytes = Vec::new();
            pipe.take((limit as u64).saturating_add(1))
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= limit, "clipboard text exceeds {limit} bytes");
            Ok(Some(String::from_utf8(bytes)?))
        }))
    }
}

// Submit the transfer during the input event, before the host polls its completion.
fn start<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Pin<Box<dyn Future<Output = Result<T>>>> {
    let mut transfer = IoExecutor::default().run(work);
    match transfer
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Pending => transfer,
        Poll::Ready(result) => Box::pin(ready(result)),
    }
}
