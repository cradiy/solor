use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use anyhow::{Context, Result, ensure};
use solor::platform::{PlatformWindow, WindowHandle, WindowOptions};

use super::{Runtime, Window};

pub(super) struct Ownership {
    app: Weak<Runtime>,
    parent: Option<WindowHandle>,
    modal: bool,
    children: RefCell<Vec<Weak<Window>>>,
}

impl Ownership {
    pub(super) fn new(app: &Weak<Runtime>, options: &WindowOptions<'_>) -> Result<Self> {
        ensure!(
            !options.modal || options.parent.is_some(),
            "a modal window requires a parent"
        );
        if let Some(parent) = options.parent {
            ensure!(
                parent.with_platform_window::<Window, _>(|w| app.ptr_eq(&w.ownership.app))
                    == Some(true),
                "parent must be an open window in this application"
            );
        }
        Ok(Self {
            app: app.clone(),
            parent: options.parent.cloned(),
            modal: options.modal,
            children: RefCell::default(),
        })
    }
}

impl Window {
    pub(super) fn attach_owner(self: &Rc<Self>) -> Result<()> {
        let Some(parent) = &self.ownership.parent else {
            return Ok(());
        };
        parent
            .with_platform_window::<Window, _>(|owner| {
                self.native.set_owner(Some(&owner.native))?;
                owner
                    .ownership
                    .children
                    .borrow_mut()
                    .push(Rc::downgrade(self));
                Ok(())
            })
            .context("parent closed during window creation")?
    }

    pub(super) fn try_show(&self) -> Result<bool> {
        if !self.native.sync_content(&self.waker)? {
            return Ok(false);
        }
        self.native.sync_fullscreen()?;
        if self.ownership.modal
            && let Some(parent) = &self.ownership.parent
        {
            parent.with_platform_window::<Window, _>(|owner| {
                if !owner.blocked() {
                    owner.native.set_enabled(false);
                }
            });
        }
        self.native.show();
        if self.blocked() {
            self.activate();
        }
        Ok(true)
    }

    pub(super) fn active_dialog(&self) -> Option<Rc<Self>> {
        self.ownership
            .children
            .borrow()
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|w| w.ownership.modal && w.is_open() && w.native.shown())
    }

    pub(super) fn blocked(&self) -> bool {
        self.active_dialog().is_some()
    }

    pub(super) fn restore_owners(&self) {
        if let Some(parent) = &self.ownership.parent {
            parent.with_platform_window::<Window, _>(|owner| {
                owner.restore_owners();
                owner.native.restore_if_minimized();
            });
        }
    }

    pub(super) fn close_tree(&self) -> bool {
        if !self.open.replace(false) {
            return false;
        }
        let mut restore_focus = self.ownership.modal && self.native.foreground();
        // Win32 destroys owned HWNDs with their owner. Solor owns each HWND
        // until its own drop target is revoked and its window is torn down.
        for child in self
            .ownership
            .children
            .take()
            .into_iter()
            .filter_map(|w| w.upgrade())
        {
            child.native.detach_owner();
            if child.ownership.modal {
                restore_focus |= child.close_tree();
            } else if child.native.shown() {
                child.native.reveal_if_hidden();
            }
        }
        if let Some(parent) = &self.ownership.parent {
            parent.with_platform_window::<Window, _>(|owner| {
                let mut children = owner.ownership.children.borrow_mut();
                let Some(index) = children.iter().position(|w| std::ptr::eq(w.as_ptr(), self))
                else {
                    return;
                };
                children.remove(index);
                drop(children);
                if self.ownership.modal && self.native.shown() && !owner.blocked() {
                    owner.native.set_enabled(true);
                }
                self.native.detach_owner();
                if self.ownership.modal && restore_focus {
                    owner.activate();
                }
            });
        }
        self.waker.wake_by_ref();
        restore_focus
    }
}
