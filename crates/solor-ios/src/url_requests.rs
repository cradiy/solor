//! Incoming deep-link URL delivery from UIKit scene connection and `scene:openURLContexts:`.
use anyhow::Result;
use futures_channel::mpsc;
use futures_core::Stream;
use std::{
    collections::VecDeque,
    future::poll_fn,
    io::{Error, ErrorKind},
    pin::Pin,
    sync::Mutex,
};

const MAX_PENDING_URLS: usize = 64;

struct ActiveSender {
    token: u64,
    tx: mpsc::UnboundedSender<String>,
}

struct UrlBus {
    next_token: u64,
    pending: VecDeque<String>,
    active: Option<ActiveSender>,
}

impl UrlBus {
    const fn new() -> Self {
        Self {
            next_token: 1,
            pending: VecDeque::new(),
            active: None,
        }
    }

    fn push_pending(&mut self, url: String) {
        if self.pending.len() >= MAX_PENDING_URLS {
            self.pending.pop_front();
        }
        self.pending.push_back(url);
    }
}

static URL_BUS: Mutex<UrlBus> = Mutex::new(UrlBus::new());

/// Reads URLs delivered by UIKit (`UISceneDelegate::scene:openURLContexts:`) to the app.
#[derive(Debug)]
pub struct UrlRequests {
    token: u64,
    rx: mpsc::UnboundedReceiver<String>,
}

impl UrlRequests {
    /// Waits for the next delivered URL, returning `None` when the scene disconnects.
    pub async fn next(&mut self) -> Option<String> {
        poll_fn(|cx| Pin::new(&mut self.rx).poll_next(cx)).await
    }
}

impl Drop for UrlRequests {
    fn drop(&mut self) {
        let mut bus = match URL_BUS.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if bus
            .active
            .as_ref()
            .is_some_and(|active| active.token == self.token)
        {
            bus.active = None;
        }
    }
}

/// Opens the single URL request reader on the UI thread, draining any buffered launch URLs.
pub fn open_url_requests() -> Result<UrlRequests> {
    let mut bus = match URL_BUS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(active) = &bus.active {
        if !active.tx.is_closed() {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "only one URL request reader may be active at a time",
            )
            .into());
        }
        bus.active = None;
    }

    let (tx, rx) = mpsc::unbounded();
    while let Some(url) = bus.pending.pop_front() {
        let _ = tx.unbounded_send(url);
    }
    let token = bus.next_token;
    bus.next_token = bus.next_token.wrapping_add(1).max(1);
    bus.active = Some(ActiveSender { token, tx });
    Ok(UrlRequests { token, rx })
}

pub(crate) fn deliver_open_urls(urls: impl IntoIterator<Item = String>) {
    let mut bus = match URL_BUS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    for url in urls {
        if url.is_empty() {
            continue;
        }
        let sent = if let Some(active) = &bus.active {
            active.tx.unbounded_send(url.clone()).is_ok()
        } else {
            false
        };
        if !sent {
            bus.active = None;
            bus.push_pending(url);
        }
    }
}

pub(crate) fn close_url_requests() {
    let mut bus = match URL_BUS.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    bus.active = None;
}

#[cfg(test)]
#[path = "../tests/unit/url_requests.rs"]
mod tests;
