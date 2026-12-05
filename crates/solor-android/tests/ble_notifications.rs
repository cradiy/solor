//! BLE notification delivery, overflow and connection shutdown.

#[path = "../src/bluetooth/notifications.rs"]
mod notifications;

use futures::executor::block_on;
use notifications::{BleNotification, BleNotifications, Queue};
use std::{
    num::NonZeroUsize,
    pin::pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

#[test]
fn overflow_preserves_buffered_values_and_reports_the_loss_once() {
    let queue = Rc::new(Queue::new(NonZeroUsize::new(2).unwrap()));
    let mut reader = BleNotifications(queue.clone());
    for value in 1..=4 {
        queue.push(BleNotification {
            characteristic: 7,
            value: vec![value],
        });
    }
    assert!(!queue.is_open());
    assert_eq!(block_on(reader.next()).unwrap().unwrap().value, [1]);
    assert_eq!(block_on(reader.next()).unwrap().unwrap().value, [2]);
    assert!(block_on(reader.next()).unwrap().is_err());
    assert!(block_on(reader.next()).is_none());
}

#[test]
fn disconnect_wakes_a_reader_without_pending_values() {
    struct Notified(AtomicBool);
    impl Wake for Notified {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    let queue = Rc::new(Queue::new(NonZeroUsize::MIN));
    let mut reader = BleNotifications(queue.clone());
    let mut future = pin!(reader.next());
    let notified = Arc::new(Notified(AtomicBool::new(false)));
    let waker = Waker::from(notified.clone());
    let mut context = Context::from_waker(&waker);
    assert!(future.as_mut().poll(&mut context).is_pending());
    queue.close();
    assert!(notified.0.load(Ordering::Relaxed));
    assert!(matches!(
        future.as_mut().poll(&mut context),
        Poll::Ready(None)
    ));
}
