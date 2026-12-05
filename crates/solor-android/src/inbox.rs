use super::WindowLife;
use anyhow::{Result, ensure};
use futures::{StreamExt, future::LocalBoxFuture, stream::FuturesOrdered, task::AtomicWaker};
use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    rc::{Rc, Weak},
    task::Poll,
};

pub(super) struct Inbox<T> {
    pending: RefCell<FuturesOrdered<LocalBoxFuture<'static, T>>>,
    ready: AtomicWaker,
    listening: Cell<bool>,
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        Self {
            pending: RefCell::default(),
            ready: AtomicWaker::new(),
            listening: Cell::new(false),
        }
    }
}

impl<T> Inbox<T> {
    pub(super) fn push(&self, entry: impl Future<Output = T> + 'static) {
        self.pending.borrow_mut().push_back(Box::pin(entry));
        self.ready.wake();
    }

    pub(super) fn close(&self) {
        self.pending.borrow_mut().clear();
        self.ready.wake();
    }
}

pub(super) struct Reader<T> {
    window: Weak<WindowLife>,
    inbox: fn(&WindowLife) -> &Inbox<T>,
}

impl<T> Reader<T> {
    pub(super) fn open(
        window: &Rc<WindowLife>,
        inbox: fn(&WindowLife) -> &Inbox<T>,
        busy: &'static str,
    ) -> Result<Self> {
        ensure!(!inbox(window).listening.replace(true), "{busy}");
        Ok(Self {
            window: Rc::downgrade(window),
            inbox,
        })
    }

    pub(super) async fn next(&mut self) -> Option<T> {
        poll_fn(|cx| {
            let Some(window) = self.window.upgrade().filter(|window| window.open.get()) else {
                return Poll::Ready(None);
            };
            let inbox = (self.inbox)(&window);
            inbox.ready.register(cx.waker());
            let mut pending = inbox.pending.borrow_mut();
            if pending.is_empty() {
                Poll::Pending
            } else {
                pending.poll_next_unpin(cx)
            }
        })
        .await
    }
}

impl<T> Drop for Reader<T> {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            let inbox = (self.inbox)(&window);
            inbox.listening.set(false);
            inbox.ready.take();
        }
    }
}
