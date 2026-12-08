//! Bounded application messages delivered by a platform event loop.
use std::{
    sync::{Arc, mpsc},
    task::Waker,
};

/// Sends messages to a UI-thread callback. Live senders keep a windowless application running.
pub struct ApplicationSender<T>(Arc<Sender<T>>);

struct Sender<T> {
    tx: mpsc::SyncSender<T>,
    // The receiver must see disconnection before the final wake.
    on_disconnect: WakeOnDrop,
}

struct WakeOnDrop(Waker);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        self.0.wake_by_ref();
    }
}

impl<T> Clone for ApplicationSender<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> ApplicationSender<T> {
    /// Queues a message without blocking and wakes the UI thread on success.
    pub fn try_send(&self, message: T) -> Result<(), mpsc::TrySendError<T>> {
        self.0.tx.try_send(message)?;
        self.0.on_disconnect.0.wake_by_ref();
        Ok(())
    }
}

/// Receiver polled by the application event loop.
pub type Inbox<A> = Box<dyn FnMut(&A) -> Poll>;

/// Scheduling decision after draining one batch.
pub enum Poll {
    /// Wait for the next wake.
    Idle,
    /// Schedule another turn.
    More,
    /// Remove the drained receiver.
    Closed,
}

/// Creates a bounded queue for a host event loop.
pub fn channel<A: 'static, T: Send + 'static>(
    capacity: usize,
    wake: Waker,
    mut receive: impl FnMut(&A, T) + 'static,
) -> (ApplicationSender<T>, Inbox<A>) {
    let (tx, rx) = mpsc::sync_channel(capacity);
    let sender = ApplicationSender(Arc::new(Sender {
        tx,
        on_disconnect: WakeOnDrop(wake),
    }));
    let inbox = Box::new(move |app: &A| {
        for _ in 0..64 {
            match rx.try_recv() {
                Ok(message) => receive(app, message),
                Err(mpsc::TryRecvError::Empty) => return Poll::Idle,
                Err(mpsc::TryRecvError::Disconnected) => return Poll::Closed,
            }
        }
        Poll::More
    });
    (sender, inbox)
}
