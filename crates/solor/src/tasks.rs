//! Cooperative foreground work owned by the component that starts it.

mod blocking;

use crate::{
    Context, Ui,
    state::{Runtime, Signal, SignalVec},
};
use anyhow::{Context as _, Result};
use async_task::{Runnable, Task};
use slotmap::{DefaultKey, SlotMap};
use std::{
    cell::{Cell, OnceCell, RefCell},
    future::Future,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    task::Waker,
};

// Only the foreground pump shares the state allocation. Synchronous contexts
// keep their exclusive borrow, including references returned by Context::read.
type SharedState = Rc<RefCell<Runtime<()>>>;

pub(super) struct UiState(SharedState);

impl Default for UiState {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Runtime::new(()))))
    }
}

impl UiState {
    pub(super) fn get_mut(&mut self) -> &mut Runtime<()> {
        Rc::get_mut(&mut self.0)
            .expect("exclusive between task polls")
            .get_mut()
    }
}

impl std::ops::Deref for UiState {
    type Target = RefCell<Runtime<()>>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

type ActiveState = RefCell<Option<SharedState>>;

struct PollGuard<'a>(&'a ActiveState);

impl Drop for PollGuard<'_> {
    fn drop(&mut self) {
        self.0.take();
    }
}

/// Signal access between await points of a foreground task.
pub struct AsyncContext {
    state: Weak<ActiveState>,
}

impl AsyncContext {
    /// Borrows the signal's current value for the duration of the closure.
    pub fn read<T: 'static, R>(&self, signal: Signal<T>, read: impl FnOnce(&T) -> R) -> Result<R> {
        let state = self.active_state()?;
        Ok(read(state.try_borrow()?.read(signal)?))
    }

    /// Publishes a value to a live signal and queues its subscribers on change.
    pub fn set<T: PartialEq + 'static>(&self, signal: Signal<T>, value: T) -> Result<()> {
        self.active_state()?.try_borrow_mut()?.set(signal, value)?;
        Ok(())
    }

    /// Edits the current value in place and queues subscribers for the next flush.
    pub fn update_in_place<T: 'static, R>(
        &self,
        signal: Signal<T>,
        edit: impl FnOnce(&mut T) -> R,
    ) -> Result<R> {
        Ok(self
            .active_state()?
            .try_borrow_mut()?
            .update_in_place(signal, edit)?)
    }

    fn active_state(&self) -> Result<SharedState> {
        let state = self.state.upgrade().context("UI has closed")?;
        state
            .try_borrow()?
            .clone()
            .context("outside foreground task dispatch")
    }

    /// Borrows the ordered item handles of a signal vector for the duration of the closure.
    pub fn items<T: 'static, R>(
        &self,
        rows: SignalVec<T>,
        read: impl FnOnce(&[Signal<T>]) -> R,
    ) -> Result<R> {
        let state = self.active_state()?;
        Ok(read(state.try_borrow()?.read(rows.order)?.as_slice()))
    }

    /// Replaces a half-open range of a signal vector and publishes the new order once.
    pub fn splice<T: 'static>(
        &self,
        rows: SignalVec<T>,
        range: std::ops::Range<usize>,
        values: impl IntoIterator<Item = T>,
    ) -> Result<()> {
        let state = self.active_state()?;
        let mut state = state.try_borrow_mut()?;
        rows.splice_in(range, values, &mut state)
    }

    /// Appends a batch to the current end of a signal vector and publishes the new order once.
    pub fn extend<T: 'static>(
        &self,
        rows: SignalVec<T>,
        values: impl IntoIterator<Item = T>,
    ) -> Result<()> {
        let state = self.active_state()?;
        let mut state = state.try_borrow_mut()?;
        let end = state.read(rows.order)?.len();
        rows.splice_in(end..end, values, &mut state)
    }
}

type Handles = Rc<RefCell<SlotMap<DefaultKey, Task<()>>>>;

#[derive(Default)]
pub(super) struct TaskScope(OnceCell<Handles>);

struct Ready {
    sender: mpsc::Sender<Runnable>,
    pending: AtomicBool,
    host: Mutex<Option<Waker>>,
}

impl Ready {
    fn notify(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let waker = self.host.lock().expect("task waker lock").clone();
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

type LiveTasks = RefCell<SlotMap<DefaultKey, Waker>>;

struct Entry {
    owner: Weak<RefCell<SlotMap<DefaultKey, Task<()>>>>,
    slot: DefaultKey,
    polled: bool,
    cancelled: bool,
}

/// Handle to a foreground task started by [`Context::spawn`].
///
/// Dropping the handle leaves the task bound to the component or element scope
/// that spawned it, cancelling the task when that owner unmounts. Call
/// [`Self::detach`] when a task started from an event handler must outlive the
/// element that triggered it, or [`Self::cancel`] to abort it early.
pub struct TaskHandle {
    entry: Rc<RefCell<Entry>>,
    app: Weak<RefCell<SlotMap<DefaultKey, Task<()>>>>,
}

impl TaskHandle {
    /// Moves the task into the UI's application scope so it continues running
    /// after its spawning element or view unmounts, until completion or UI close.
    pub fn detach(self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let mut entry = self.entry.borrow_mut();
        let Some(owner) = entry.owner.upgrade() else {
            return;
        };
        if Rc::ptr_eq(&owner, &app) {
            return;
        }
        if let Some(task) = owner.borrow_mut().remove(entry.slot) {
            entry.slot = app.borrow_mut().insert(task);
            entry.owner = Rc::downgrade(&app);
        }
    }

    /// Cancels the task immediately if it has not already finished.
    pub fn cancel(self) {
        let task = {
            let mut entry = self.entry.borrow_mut();
            entry.cancelled = true;
            entry
                .owner
                .upgrade()
                .and_then(|owner| owner.borrow_mut().remove(entry.slot))
        };
        drop(task);
    }
}

// The future owns this entry from creation through completion or cancellation,
// including cancellation before its first poll.
struct Registration {
    live: Weak<LiveTasks>,
    id: DefaultKey,
    entry: Rc<RefCell<Entry>>,
    shutting_down: Weak<Cell<bool>>,
}

impl Registration {
    fn mark_polled(&self) {
        self.entry.borrow_mut().polled = true;
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let is_shutting_down = self.shutting_down.upgrade().is_none_or(|flag| flag.get());
        if let Some(live) = self.live.upgrade() {
            live.borrow_mut().remove(self.id);
        }
        let (owner, slot, unpolled_unmount) = {
            let entry = self.entry.borrow();
            let owner = entry.owner.upgrade();
            let unpolled_unmount =
                !entry.polled && !entry.cancelled && !is_shutting_down && owner.is_none();
            (owner, entry.slot, unpolled_unmount)
        };
        if let Some(owner) = owner
            && let Some(handle) = owner.borrow_mut().remove(slot)
        {
            handle.detach();
        }
        if unpolled_unmount {
            log::warn!(
                "foreground task cancelled before its first poll when its owning element unmounted; call `.detach()` if it should outlive the element"
            );
        }
    }
}

struct Driver {
    state: Rc<ActiveState>,
    live: Rc<LiveTasks>,
    shutting_down: Rc<Cell<bool>>,
    ready: Arc<Ready>,
    receiver: mpsc::Receiver<Runnable>,
    error: Rc<RefCell<Option<anyhow::Error>>>,
}

impl Driver {
    fn new(host: Option<Waker>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            state: Default::default(),
            live: Default::default(),
            shutting_down: Rc::new(Cell::new(false)),
            ready: Arc::new(Ready {
                sender,
                pending: AtomicBool::new(false),
                host: Mutex::new(host),
            }),
            receiver,
            error: Default::default(),
        }
    }

    fn spawn<F: Future<Output = Result<()>> + 'static>(
        &self,
        handles: &Handles,
        app: &Handles,
        start: impl FnOnce(AsyncContext) -> F + 'static,
    ) -> TaskHandle {
        let mut live = self.live.borrow_mut();
        let id = live.insert(Waker::noop().clone());
        let mut handle_entry = None;
        handles.borrow_mut().insert_with_key(|slot| {
            let entry = Rc::new(RefCell::new(Entry {
                owner: Rc::downgrade(handles),
                slot,
                polled: false,
                cancelled: false,
            }));
            handle_entry = Some(entry.clone());
            let registration = Registration {
                live: Rc::downgrade(&self.live),
                id,
                entry,
                shutting_down: Rc::downgrade(&self.shutting_down),
            };
            let errors = self.error.clone();
            let cx = AsyncContext {
                state: Rc::downgrade(&self.state),
            };
            let ready = self.ready.clone();
            let (runnable, handle) = async_task::spawn_local(
                async move {
                    let _registration = registration;
                    _registration.mark_polled();
                    if let Err(error) = start(cx).await {
                        let mut first = errors.borrow_mut();
                        if first.is_some() {
                            log::error!("additional foreground task failed: {error:#}");
                        } else {
                            *first = Some(error);
                        }
                    }
                },
                move |runnable| {
                    ready
                        .sender
                        .send(runnable)
                        .expect("live foreground receiver");
                    ready.notify();
                },
            );
            live[id] = runnable.waker();
            runnable.schedule();
            handle
        });
        TaskHandle {
            entry: handle_entry.expect("spawned task entry"),
            app: Rc::downgrade(app),
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.shutting_down.set(true);
        self.ready.host.lock().expect("task waker lock").take();
        // A remote wake may already own the scheduled runnable and be about
        // to send it. Keep receiving until every local future has been dropped
        // on this thread. Dropping a runnable cancels it without polling.
        for waker in self.live.borrow().values() {
            waker.wake_by_ref();
        }
        while !self.live.borrow().is_empty() {
            drop(self.receiver.recv().expect("live foreground sender"));
        }
    }
}

type UiCompletion = Box<dyn FnOnce(&mut Ui) -> Result<()>>;
pub(super) type FontScaler = Box<dyn Fn(crate::Pixels) -> crate::Pixels>;

#[derive(Default)]
pub(super) struct Tasks {
    pub(super) font_scaler: Option<Signal<FontScaler>>,
    pub(super) frame_timings: crate::platform::WindowListeners<crate::platform::FrameTiming>,
    pub(super) clipboard: crate::clipboard::Clipboard,
    pub(super) primary_selection: OnceCell<crate::clipboard::Clipboard>,
    pub(super) completions: OnceCell<Rc<RefCell<Vec<UiCompletion>>>>,
    driver: OnceCell<Box<Driver>>,
    pub(crate) app: TaskScope,
    pub(crate) host: Option<Waker>,
}

impl Context<'_> {
    /// Starts a future on the UI thread and returns its [`TaskHandle`].
    ///
    /// By default, a component or event task is cancelled when its owning element
    /// unmounts, while application tasks live until the UI closes. Call
    /// [`TaskHandle::detach`] when work triggered by an unmounting element (such
    /// as a modal confirm button or menu item) must outlive it, or
    /// [`TaskHandle::cancel`] to abort it early. Awaiting releases the UI thread;
    /// each poll must finish promptly.
    pub fn spawn<F: Future<Output = Result<()>> + 'static>(
        &mut self,
        start: impl FnOnce(AsyncContext) -> F + 'static,
    ) -> TaskHandle {
        let scope = self
            .owned
            .as_deref()
            .map_or(&self.tasks.app, |owner| &owner.tasks);
        self.tasks.spawn_in(scope, start)
    }
}

impl Tasks {
    pub(super) fn spawn_in<F: Future<Output = Result<()>> + 'static>(
        &self,
        scope: &TaskScope,
        start: impl FnOnce(AsyncContext) -> F + 'static,
    ) -> TaskHandle {
        let driver = self
            .driver
            .get_or_init(|| Box::new(Driver::new(self.host.clone())));
        let app = self.app.0.get_or_init(Default::default);
        let handles = scope.0.get_or_init(Default::default);
        driver.spawn(handles, app, start)
    }
}

impl Ui {
    /// Polls ready foreground tasks for one event-loop turn. The waker must
    /// interrupt the host's wait when work arrives. Task errors reach the host here.
    pub fn poll_tasks(&mut self, waker: &Waker) -> Result<()> {
        if self
            .tasks
            .host
            .as_ref()
            .is_none_or(|host| !host.will_wake(waker))
        {
            self.tasks.host = Some(waker.clone());
            if let Some(driver) = self.tasks.driver.get() {
                *driver.ready.host.lock().expect("task waker lock") = Some(waker.clone());
            }
        }
        let Some(driver) = self.tasks.driver.get() else {
            return Ok(());
        };
        if !driver.ready.pending.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        driver.state.replace(Some(self.state.0.clone()));
        let _guard = PollGuard(&driver.state);
        // A task that wakes itself goes to the next host turn, behind ready input.
        const POLLS_PER_TURN: usize = 32;
        let batch: smallvec::SmallVec<[Runnable; POLLS_PER_TURN]> =
            driver.receiver.try_iter().take(POLLS_PER_TURN).collect();
        if batch.len() == POLLS_PER_TURN {
            driver.ready.notify();
        }
        for runnable in batch {
            runnable.run();
        }
        drop(_guard);
        let mut error = driver.error.borrow_mut().take();
        if let Some(completions) = self.tasks.completions.get() {
            let pending = completions.take();
            for complete in pending {
                if let Err(err) = complete(self) {
                    if error.is_some() {
                        log::error!("additional foreground task failed: {err:#}");
                    } else {
                        error = Some(err);
                    }
                }
            }
        }
        error.map_or(Ok(()), Err)
    }
}
