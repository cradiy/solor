use anyhow::Result;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    future::poll_fn,
    num::NonZeroUsize,
    rc::Rc,
    task::{Poll, Waker},
};

/// One characteristic value sent by a subscribed peripheral.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BleNotification {
    /// The characteristic's connection-local identifier.
    pub characteristic: i32,
    /// The complete value supplied by the peripheral.
    pub value: Vec<u8>,
}

#[derive(Clone, Copy)]
enum End {
    Closed,
    Overflow,
}

pub(super) struct Queue {
    capacity: NonZeroUsize,
    pending: RefCell<VecDeque<BleNotification>>,
    end: Cell<Option<End>>,
    waker: RefCell<Option<Waker>>,
}

impl Queue {
    pub(super) fn new(capacity: NonZeroUsize) -> Self {
        Self {
            capacity,
            pending: RefCell::default(),
            end: Cell::new(None),
            waker: RefCell::default(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.end.get().is_none()
    }

    pub(super) fn push(&self, value: BleNotification) {
        if !self.is_open() {
            return;
        }
        let mut pending = self.pending.borrow_mut();
        if pending.len() == self.capacity.get() {
            self.end.set(Some(End::Overflow));
        } else {
            pending.push_back(value);
        }
        drop(pending);
        self.wake();
    }

    pub(super) fn close(&self) {
        if self.is_open() {
            self.end.set(Some(End::Closed));
            self.wake();
        }
    }

    fn wake(&self) {
        let waker = self.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// A reader for characteristic notifications and indications from one connection.
pub struct BleNotifications(pub(super) Rc<Queue>);

impl BleNotifications {
    /// Returns the next value, or `None` when the connection closes.
    /// An overflow ends the reader with an error after the already buffered values.
    pub async fn next(&mut self) -> Option<Result<BleNotification>> {
        poll_fn(|cx| {
            if let Some(value) = self.0.pending.borrow_mut().pop_front() {
                return Poll::Ready(Some(Ok(value)));
            }
            match self.0.end.get() {
                Some(End::Overflow) => {
                    self.0.end.set(Some(End::Closed));
                    Poll::Ready(Some(Err(anyhow::anyhow!(
                        "BLE notification buffer overflowed"
                    ))))
                }
                Some(End::Closed) => Poll::Ready(None),
                None => {
                    self.0.waker.replace(Some(cx.waker().clone()));
                    Poll::Pending
                }
            }
        })
        .await
    }
}
