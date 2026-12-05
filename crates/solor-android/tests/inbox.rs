//! Ordered Android request delivery across listener and window lifecycle changes.

#[path = "../src/inbox.rs"]
mod inbox;

use futures::{channel::oneshot, executor::block_on};
use inbox::{Inbox, Reader};
use std::{
    cell::Cell,
    future::{pending, ready},
    pin::pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

struct WindowLife {
    open: Cell<bool>,
    requests: Inbox<&'static str>,
}

impl WindowLife {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            open: Cell::new(true),
            requests: Inbox::default(),
        })
    }

    fn reader(self: &Rc<Self>) -> anyhow::Result<Reader<&'static str>> {
        Reader::open(self, |window| &window.requests, "reader already open")
    }
}

#[test]
fn queues_requests_before_reading_and_preserves_order_across_reader_changes() {
    let window = WindowLife::new();
    let (finish, work) = oneshot::channel();
    window.requests.push(async move { work.await.unwrap() });
    window.requests.push(ready("second"));
    {
        let mut reader = window.reader().unwrap();
        assert!(window.reader().is_err());
        let mut next = pin!(reader.next());
        assert_eq!(
            next.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            Poll::Pending
        );
    }
    finish.send("first").unwrap();
    let mut reader = window.reader().unwrap();
    assert_eq!(block_on(reader.next()), Some("first"));
    assert_eq!(block_on(reader.next()), Some("second"));
}

#[test]
fn arrival_and_retirement_wake_a_waiting_reader() {
    struct Notified(AtomicBool);
    impl Wake for Notified {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    let window = WindowLife::new();
    let mut reader = window.reader().unwrap();
    let mut next = pin!(reader.next());
    let notified = Arc::new(Notified(AtomicBool::new(false)));
    let waker = Waker::from(notified.clone());
    let mut context = Context::from_waker(&waker);
    assert_eq!(next.as_mut().poll(&mut context), Poll::Pending);

    window.requests.push(pending());
    assert!(notified.0.load(Ordering::Relaxed));
    assert_eq!(next.as_mut().poll(&mut context), Poll::Pending);
    notified.0.store(false, Ordering::Relaxed);

    window.open.set(false);
    window.requests.close();
    assert!(notified.0.load(Ordering::Relaxed));
    assert_eq!(next.as_mut().poll(&mut context), Poll::Ready(None));
}
