use crate::{BrowserResult, Listener, WindowLife};
use solor::platform::{WindowState, WindowSubscription};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use wasm_bindgen::closure::Closure;
use web_sys::{Document, Event, EventTarget};

type Callback = RefCell<Box<dyn FnMut(WindowState)>>;

pub(super) struct State {
    value: Cell<WindowState>,
    listeners: RefCell<Vec<Weak<Callback>>>,
}

impl State {
    pub(super) fn new(document: &Document) -> Self {
        Self {
            value: Cell::new(current(document)),
            listeners: RefCell::default(),
        }
    }

    pub(super) fn get(&self) -> WindowState {
        self.value.get()
    }

    pub(super) fn observe(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        let callback = Rc::new(RefCell::new(listener));
        let mut listeners = self.listeners.borrow_mut();
        listeners.retain(|entry| entry.strong_count() != 0);
        listeners.push(Rc::downgrade(&callback));
        WindowSubscription::new(move || drop(callback))
    }

    fn refresh(&self, document: &Document) {
        let next = current(document);
        if self.value.replace(next) == next {
            return;
        }
        let pending = {
            let mut listeners = self.listeners.borrow_mut();
            listeners.retain(|entry| entry.strong_count() != 0);
            listeners.clone()
        };
        for callback in pending {
            // An observer may remove another subscription before its turn.
            if let Some(callback) = callback.upgrade()
                && let Ok(mut callback) = callback.try_borrow_mut()
            {
                callback(self.get());
            }
        }
    }
}

fn current(document: &Document) -> WindowState {
    WindowState {
        active: !document.hidden() && document.has_focus().unwrap_or(false),
        maximized: false,
        fullscreen: document.fullscreen_element().is_some(),
    }
}

pub(super) fn listen(
    document: &Document,
    life: &Rc<WindowLife>,
    listeners: &mut Vec<Listener>,
) -> BrowserResult<()> {
    let window: &EventTarget = life.window.as_ref();
    let target: &EventTarget = document.as_ref();
    for (target, name) in [
        (window, "focus"),
        (window, "blur"),
        (target, "visibilitychange"),
        (target, "fullscreenchange"),
    ] {
        let life = Rc::downgrade(life);
        let document = document.clone();
        let callback = Closure::new(move |_: Event| {
            if let Some(life) = life.upgrade()
                && life.open.get()
            {
                life.state.refresh(&document);
            }
        });
        listeners.push(Listener::new(target, name, callback)?);
    }
    Ok(())
}
