use solor::platform::{WindowListeners, WindowState, WindowSubscription};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct Activation {
    current: Cell<bool>,
    reported: Cell<bool>,
    listeners: WindowListeners<WindowState>,
}

impl Activation {
    pub(super) fn get(&self) -> bool {
        self.current.get()
    }

    pub(super) fn set(&self, active: bool) -> bool {
        self.current.replace(active) != active
    }

    pub(super) fn state(&self) -> WindowState {
        WindowState {
            active: self.get(),
            ..WindowState::default()
        }
    }

    pub(super) fn observe(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    pub(super) fn publish(&self) {
        let state = self.state();
        if self.reported.replace(state.active) != state.active {
            self.listeners.notify(state);
        }
    }

    pub(super) fn clear(&self) {
        self.listeners.clear();
    }
}
