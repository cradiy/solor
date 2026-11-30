//! Timer wakeups and registration lifetime without a UI or executor.

use solor::sleep;
use std::{
    future::Future,
    pin::pin,
    sync::{Arc, mpsc},
    task::{Context, Poll, Wake, Waker},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(5);
const LONG_DELAY: Duration = Duration::from_secs(60);

struct Notify(mpsc::Sender<Instant>);

impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(Instant::now());
    }
}

#[test]
fn an_earlier_deadline_wakes_without_a_ui() -> anyhow::Result<()> {
    let (late, late_wakes) = mpsc::channel();
    let late_waker = Waker::from(Arc::new(Notify(late)));
    let mut late = pin!(sleep(LONG_DELAY));
    assert!(
        late.as_mut()
            .poll(&mut Context::from_waker(&late_waker))
            .is_pending()
    );

    let (early, early_wakes) = mpsc::channel();
    let early_waker = Waker::from(Arc::new(Notify(early)));
    let mut early_cx = Context::from_waker(&early_waker);
    let delay = Duration::from_millis(50);
    let mut early = pin!(sleep(delay));
    let start = Instant::now();
    assert!(early.as_mut().poll(&mut early_cx).is_pending());
    assert!(early_wakes.recv_timeout(WAIT)?.duration_since(start) >= delay);
    assert!(matches!(
        early.as_mut().poll(&mut early_cx),
        Poll::Ready(Ok(()))
    ));
    assert_eq!(late_wakes.try_recv(), Err(mpsc::TryRecvError::Empty));
    Ok(())
}

#[test]
fn dropping_a_pending_timer_releases_its_waker() {
    let (notify, wakes) = mpsc::channel();
    let observer = Arc::new(Notify(notify));
    let registration = Arc::downgrade(&observer);
    let waker = Waker::from(observer);
    let mut timer = Box::pin(sleep(LONG_DELAY));
    assert!(
        timer
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending()
    );
    drop(waker);
    assert!(registration.upgrade().is_some());
    drop(timer);
    assert!(registration.upgrade().is_none());
    assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn repolling_replaces_the_registered_waker() {
    let (notify, _) = mpsc::channel();
    let first = Arc::new(Notify(notify));
    let first_registration = Arc::downgrade(&first);
    let first_waker = Waker::from(first);
    let (notify, _) = mpsc::channel();
    let second = Arc::new(Notify(notify));
    let second_registration = Arc::downgrade(&second);
    let second_waker = Waker::from(second);
    let mut timer = Box::pin(sleep(LONG_DELAY));
    assert!(
        timer
            .as_mut()
            .poll(&mut Context::from_waker(&first_waker))
            .is_pending()
    );
    drop(first_waker);
    assert!(first_registration.upgrade().is_some());
    assert!(
        timer
            .as_mut()
            .poll(&mut Context::from_waker(&second_waker))
            .is_pending()
    );
    drop(second_waker);
    assert!(first_registration.upgrade().is_none());
    assert!(second_registration.upgrade().is_some());
    drop(timer);
    assert!(second_registration.upgrade().is_none());
}
