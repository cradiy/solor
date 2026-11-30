use std::{
    collections::BTreeMap,
    future::poll_fn,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Condvar, Mutex},
    task::{Poll, Waker},
    thread,
    time::Duration,
};
use web_time::Instant;

type TimerKey = (Instant, u64);

struct TimerQueue {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    pending: BTreeMap<TimerKey, Waker>,
    next_id: u64,
    started: bool,
}

static TIMERS: TimerQueue = TimerQueue {
    state: Mutex::new(State {
        pending: BTreeMap::new(),
        next_id: 0,
        started: false,
    }),
    changed: Condvar::new(),
};

/// Waits for a monotonic duration measured from the future's first poll.
///
/// On native hosts, pending timers share a thread independent of the UI and
/// blocking workers. The caller's executor resumes the future after a wake.
/// Dropping the future removes a pending timer. An already dispatched wake can
/// race with cancellation. Returns an error if the deadline is out of range or
/// the timer thread cannot start.
pub async fn sleep(duration: Duration) -> io::Result<()> {
    let deadline = Instant::now().checked_add(duration).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "timer deadline is out of range",
        )
    })?;
    let mut registration = Registration(None);
    poll_fn(|cx| registration.poll(deadline, cx.waker())).await
}

struct Registration(Option<TimerKey>);

impl Registration {
    fn poll(&mut self, deadline: Instant, waker: &Waker) -> Poll<io::Result<()>> {
        if Instant::now() >= deadline {
            return Poll::Ready(Ok(()));
        }

        // A custom waker may run code when cloned or dropped.
        let waker = waker.clone();
        let mut state = TIMERS.state.lock().expect("timer queue lock");
        if let Some(key) = self.0 {
            let Some(waiter) = state.pending.get_mut(&key) else {
                return Poll::Ready(Ok(()));
            };
            let previous = std::mem::replace(waiter, waker);
            drop(state);
            drop(previous);
            return Poll::Pending;
        }

        if !state.started {
            thread::Builder::new()
                .name("solor-timer".into())
                .spawn(|| TIMERS.run())?;
            state.started = true;
        }
        let key = (deadline, state.next_id);
        state.next_id = state
            .next_id
            .checked_add(1)
            .ok_or_else(|| io::Error::other("timer IDs exhausted"))?;
        let is_earliest = state
            .pending
            .first_key_value()
            .is_none_or(|(first, _)| key < *first);
        state.pending.insert(key, waker);
        self.0 = Some(key);
        drop(state);
        if is_earliest {
            TIMERS.changed.notify_one();
        }
        Poll::Pending
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let Some(key) = self.0 else { return };
        let mut state = TIMERS.state.lock().expect("timer queue lock");
        let is_earliest = state
            .pending
            .first_key_value()
            .is_some_and(|(first, _)| key == *first);
        let removed = state.pending.remove(&key);
        drop(state);
        if is_earliest {
            TIMERS.changed.notify_one();
        }
        drop(removed);
    }
}

impl TimerQueue {
    fn run(&self) {
        let mut state = self.state.lock().expect("timer queue lock");
        loop {
            let Some((&(deadline, _), _)) = state.pending.first_key_value() else {
                state = self.changed.wait(state).expect("timer queue lock");
                continue;
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                (state, _) = self
                    .changed
                    .wait_timeout(state, remaining)
                    .expect("timer queue lock");
                continue;
            }
            let (_, waker) = state.pending.pop_first().expect("earliest timer");
            drop(state);
            if catch_unwind(AssertUnwindSafe(|| waker.wake())).is_err() {
                log::error!("timer waker panicked");
            }
            state = self.state.lock().expect("timer queue lock");
        }
    }
}
