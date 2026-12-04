use solor::platform::{WindowListeners, WindowState, WindowSubscription};
use std::cell::Cell;

#[derive(Default)]
pub(super) struct PresentationState {
    current: Cell<WindowState>,
    reported: Cell<WindowState>,
    listeners: WindowListeners<WindowState>,
}

impl PresentationState {
    pub(super) fn set_active(&self, active: bool) -> bool {
        self.update(WindowState {
            active,
            ..self.get()
        })
    }

    pub(super) fn set_fullscreen(&self, fullscreen: bool) -> bool {
        self.update(WindowState {
            fullscreen,
            ..self.get()
        })
    }

    fn update(&self, state: WindowState) -> bool {
        self.current.replace(state) != state
    }

    pub(super) fn get(&self) -> WindowState {
        self.current.get()
    }

    pub(super) fn observe(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.listeners.observe(listener)
    }

    pub(super) fn publish(&self) {
        let state = self.get();
        if self.reported.replace(state) != state {
            self.listeners.notify(state);
        }
    }

    pub(super) fn clear(&self) {
        self.listeners.clear();
    }
}
