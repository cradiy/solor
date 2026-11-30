//! Process-wide workers for synchronous application work.

use std::{
    collections::VecDeque,
    future::poll_fn,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, LazyLock, Mutex, Weak},
    task::{Poll, Waker},
    thread,
    time::Duration,
};

#[cfg(feature = "wait-for-capacity")]
static CAPACITY: event_listener::Event = event_listener::Event::new();

const MIN_WORKERS: usize = 2;
const MAX_QUEUED: usize = 64;
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

trait Job: Send + Sync {
    fn run(self: Arc<Self>);
}

type Cleanup = Box<dyn FnOnce() + Send>;

enum Queued {
    Work(Weak<dyn Job>),
    Cleanup(Cleanup),
}

struct Work<F, T> {
    function: Option<F>,
    result: Option<io::Result<T>>,
    waiter: Option<Waker>,
}

impl<F, T> Job for Mutex<Work<F, T>>
where
    F: FnOnce() -> T + Send,
    T: Send,
{
    fn run(self: Arc<Self>) {
        let receiver = Arc::downgrade(&self);
        let function = self
            .lock()
            .expect("blocking task lock")
            .function
            .take()
            .expect("queued once");
        drop(self);

        let result = catch_unwind(AssertUnwindSafe(function))
            .map_err(|_| io::Error::other("blocking task panicked"));
        if let Some(receiver) = receiver.upgrade() {
            let wake = {
                let mut work = receiver.lock().expect("blocking task lock");
                work.result = Some(result);
                work.waiter.take()
            };
            if let Some(waker) = wake {
                waker.wake();
            }
        }
    }
}

struct Pool {
    worker_limit: usize,
    state: Mutex<State>,
    available: Condvar,
}

struct State {
    queue: VecDeque<Weak<dyn Job>>,
    cleanup: VecDeque<Cleanup>,
    workers: usize,
    busy: usize,
}

static POOL: LazyLock<Pool> = LazyLock::new(|| Pool {
    worker_limit: thread::available_parallelism()
        .map_or(MIN_WORKERS, |count| count.get().max(MIN_WORKERS)),
    state: Mutex::new(State {
        queue: VecDeque::new(),
        cleanup: VecDeque::new(),
        workers: 0,
        busy: 0,
    }),
    available: Condvar::new(),
});

impl Pool {
    fn try_submit(&'static self, job: Weak<dyn Job>) -> io::Result<bool> {
        let mut state = self.state.lock().expect("blocking queue lock");
        if state.queue.len() == MAX_QUEUED {
            state.queue.retain(|job| job.strong_count() != 0);
            if state.queue.len() == MAX_QUEUED {
                return Ok(false);
            }
        }
        if state.queue.len() >= state.workers - state.busy && state.workers < self.worker_limit {
            self.start_worker()?;
            state.workers += 1;
        }
        state.queue.push_back(job);
        self.available.notify_one();
        Ok(true)
    }

    fn start_worker(&'static self) -> io::Result<()> {
        thread::Builder::new()
            .name("solor-worker".into())
            .spawn(|| self.worker())?;
        Ok(())
    }

    fn worker(&self) {
        let mut state = self.state.lock().expect("blocking queue lock");
        loop {
            if let Some(next) = state
                .cleanup
                .pop_front()
                .map(Queued::Cleanup)
                .or_else(|| state.queue.pop_front().map(Queued::Work))
            {
                state.busy += 1;
                drop(state);
                match next {
                    Queued::Cleanup(cleanup) => {
                        if catch_unwind(AssertUnwindSafe(cleanup)).is_err() {
                            log::error!("I/O cleanup panicked");
                        }
                    }
                    Queued::Work(next) => {
                        #[cfg(feature = "wait-for-capacity")]
                        {
                            use event_listener::IntoNotification;
                            CAPACITY.notify(1.additional());
                        }
                        if let Some(job) = next.upgrade() {
                            job.run();
                        }
                    }
                }
                state = self.state.lock().expect("blocking queue lock");
                state.busy -= 1;
            } else {
                let (next, timeout) = self
                    .available
                    .wait_timeout_while(state, IDLE_TIMEOUT, |s| {
                        s.queue.is_empty() && s.cleanup.is_empty()
                    })
                    .expect("blocking queue lock");
                state = next;
                if timeout.timed_out() && state.queue.is_empty() && state.cleanup.is_empty() {
                    state.workers -= 1;
                    return;
                }
            }
        }
    }
}

pub(crate) fn dispatch_cleanup(cleanup: Cleanup) {
    let mut state = POOL.state.lock().expect("blocking queue lock");
    if state.workers == state.busy && state.workers < POOL.worker_limit {
        match POOL.start_worker() {
            Ok(()) => state.workers += 1,
            Err(error) if state.workers == 0 => {
                drop(state);
                log::warn!("could not start worker for I/O cleanup: {error}");
                cleanup();
                return;
            }
            Err(_) => {}
        }
    }
    state.cleanup.push_back(cleanup);
    POOL.available.notify_one();
}

/// Runs synchronous work on a shared worker and resumes with its result.
/// The first poll submits the closure. A full queue returns `WouldBlock`.
/// Dropping the future releases unclaimed work. A closure already claimed by
/// a worker can finish after its caller exits.
pub async fn run_blocking<T: Send + 'static>(
    function: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    let work = Work::new(function);
    if !POOL.try_submit(Arc::downgrade(&work) as Weak<dyn Job>)? {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "blocking queue is full",
        ));
    }
    Work::receive(work).await
}

/// Runs synchronous work after waiting for a slot in the shared worker queue.
/// The calling future owns the closure while waiting for admission.
#[cfg(feature = "wait-for-capacity")]
pub async fn run_blocking_when_ready<T: Send + 'static>(
    function: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    let work = Work::new(function);
    let job = Arc::downgrade(&work) as Weak<dyn Job>;
    if !POOL.try_submit(job.clone())? {
        loop {
            let slot = CAPACITY.listen();
            if POOL.try_submit(job.clone())? {
                break;
            }
            slot.await;
        }
    }
    Work::receive(work).await
}

impl<F, T> Work<F, T> {
    fn new(function: F) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            function: Some(function),
            result: None,
            waiter: None,
        }))
    }

    async fn receive(work: Arc<Mutex<Self>>) -> io::Result<T> {
        poll_fn(|cx| {
            let mut work = work.lock().expect("blocking task lock");
            match work.result.take() {
                Some(result) => Poll::Ready(result),
                None => {
                    work.waiter = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}
