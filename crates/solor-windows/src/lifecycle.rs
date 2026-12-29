use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use solor::platform::{AppLifecycle, PlatformWindow, WindowListeners, WindowSubscription};

use super::Window;

thread_local! {
    static CURRENT: RefCell<Weak<Lifecycle>> = const { RefCell::new(Weak::new()) };
}

#[derive(Default)]
pub(super) struct Lifecycle {
    windows: RefCell<Vec<Weak<Window>>>,
    dirty: Cell<bool>,
    listeners: WindowListeners<AppLifecycle>,
}

impl Lifecycle {
    pub(super) fn start() -> Result<Rc<Self>> {
        let state = Rc::new(Self::default());
        CURRENT.with_borrow_mut(|current| {
            ensure!(
                current.strong_count() == 0,
                "Win32 event loop already running on this thread"
            );
            *current = Rc::downgrade(&state);
            Ok(state)
        })
    }

    fn current() -> Result<Rc<Self>> {
        CURRENT
            .with_borrow(Weak::upgrade)
            .context("no Win32 application on this thread")
    }

    pub(super) fn register(&self, window: &Rc<Window>) {
        self.windows.borrow_mut().push(Rc::downgrade(window));
        self.dirty.set(true);
    }

    fn phase(&self) -> AppLifecycle {
        let mut visible = false;
        self.windows.borrow_mut().retain(|window| {
            let Some(window) = window.upgrade().filter(|w| w.is_open()) else {
                return false;
            };
            visible = visible || window.native.can_present();
            true
        });
        if visible {
            AppLifecycle::Foreground
        } else {
            AppLifecycle::Background
        }
    }

    pub(super) fn dispatch(&self) {
        if self.dirty.take() {
            self.listeners.notify(self.phase());
        }
    }
}

pub(super) fn visibility_changed() {
    if let Some(state) = CURRENT.with_borrow(Weak::upgrade) {
        state.dirty.set(true);
    }
}

/// Reports whether any application window is visible and not minimized on this UI thread.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    Ok(Lifecycle::current()?.phase())
}

/// Coalesces visibility changes across all application windows in one event-loop turn.
pub fn observe_app_lifecycle(
    mut listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    let state = Lifecycle::current()?;
    let mut last = state.phase();
    Ok(state.listeners.observe(Box::new(move |phase| {
        if phase != last {
            last = phase;
            listener(phase);
        }
    })))
}
