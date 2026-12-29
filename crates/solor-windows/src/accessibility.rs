//! UI Automation provider and event-loop delivery for a single HWND.

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::{Adapter, HWND, LPARAM, LRESULT, WPARAM};
use anyhow::Result;
use solor::platform::{Presentation, WindowHandler};
use solor_accesskit::Translator;
use std::{
    cell::{Cell, RefCell},
    sync::mpsc::{self, Receiver, Sender},
    task::Waker,
};

struct Actions {
    send: Sender<ActionRequest>,
    wake: Waker,
}

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        if self.send.send(request).is_ok() {
            self.wake.wake_by_ref();
        }
    }
}

pub(super) struct Provider {
    adapter: RefCell<Adapter>,
    active: Cell<bool>,
    wake: Waker,
    actions: Receiver<ActionRequest>,
    title: Cell<Option<String>>,
}

impl ActivationHandler for &Provider {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // WM_GETOBJECT can re-enter during layout. Publish after the view is available.
        self.active.set(true);
        self.wake.wake_by_ref();
        None
    }
}

impl Provider {
    pub(super) fn new(
        hwnd: windows_sys::Win32::Foundation::HWND,
        title: &str,
        wake: &Waker,
    ) -> Self {
        let (send, actions) = mpsc::channel();
        let handler = Actions {
            send,
            wake: wake.clone(),
        };
        Self {
            adapter: RefCell::new(Adapter::new(HWND(hwnd), false, handler)),
            active: Cell::new(false),
            wake: wake.clone(),
            actions,
            title: Cell::new(Some(title.to_owned())),
        }
    }

    pub(super) fn object(mut self: &Self, wp: usize, lp: isize) -> Option<isize> {
        let result =
            self.adapter
                .borrow_mut()
                .handle_wm_getobject(WPARAM(wp), LPARAM(lp), &mut self)?;
        // Converting the result and raising events can both trigger nested WM_GETOBJECT.
        let result: LRESULT = result.into();
        Some(result.0)
    }

    pub(super) fn focus(&self, focused: bool) {
        let events = self.adapter.borrow_mut().update_window_focus_state(focused);
        if let Some(events) = events {
            events.raise();
        }
    }

    pub(super) fn set_title(&self, title: &str) {
        self.title.set(Some(title.to_owned()));
        if self.active.get() {
            self.wake.wake_by_ref();
        }
    }

    fn publish(&self, update: TreeUpdate) {
        let events = self.adapter.borrow_mut().update_if_active(|| update);
        if let Some(events) = events {
            events.raise();
        }
    }
}

#[derive(Default)]
pub(super) struct Tree {
    translator: Option<Box<Translator>>,
    scale: Option<f64>,
}

impl Tree {
    pub(super) fn dispatch<T: Presentation>(
        &self,
        window: &super::Window,
        handler: &mut dyn WindowHandler<T>,
    ) -> Result<bool> {
        let (Some(translator), Some(provider)) = (&self.translator, window.native.accessibility())
        else {
            return Ok(false);
        };
        let mut redraw = false;
        for request in provider.actions.try_iter() {
            if window.open.get()
                && window.native.can_present()
                && !window.blocked()
                && let Some((id, action)) = translator.translate_action(&request)
            {
                redraw |= handler.dispatch_semantic_action(id, action)?;
            }
        }
        Ok(redraw)
    }

    pub(super) fn sync<T: Presentation>(
        &mut self,
        provider: &Provider,
        handler: &mut dyn WindowHandler<T>,
        scale: Option<f64>,
    ) -> Result<()> {
        let Some(scale) = scale.or(self.scale) else {
            return Ok(());
        };
        let scale_changed = self.scale.replace(scale) != Some(scale);
        if !provider.active.get() {
            return Ok(());
        }
        let initial = self.translator.is_none() || scale_changed;
        let translator = self.translator.get_or_insert_with(Default::default);
        let renamed = provider
            .title
            .take()
            .is_some_and(|title| translator.set_title(Some(title)));
        if initial {
            if let Some(tree) = handler.semantic_tree()? {
                provider.publish(translator.build_initial(tree, scale));
            }
        } else {
            if let Some(diff) = handler.take_semantic_updates()? {
                provider.publish(translator.build_incremental(diff, scale));
            }
            if renamed && let Some(update) = translator.build_root_title_update(scale) {
                provider.publish(update);
            }
        }
        Ok(())
    }
}
