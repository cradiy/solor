use std::{
    cell::{Cell, RefCell},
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
    // An owner's visibility can mask a child's own request.
    wants_visible: Cell<bool>,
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
            wants_visible: Cell::new(true),
        })
    }
}

impl Window {
    pub(super) fn belongs_to(&self, app: &super::WindowsApplication) -> bool {
        self.ownership.app.ptr_eq(&app.0)
    }

    pub(super) fn application(&self) -> Option<Rc<Runtime>> {
        self.ownership.app.upgrade()
    }

    pub(super) fn parent(&self) -> Option<&WindowHandle> {
        self.ownership.parent.as_ref()
    }

    fn popup_child(&self) -> Option<Rc<Self>> {
        self.ownership
            .children
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .find(|w| w.popup.is_some() && w.is_open())
    }

    pub(super) fn reposition_child(&self) {
        if let Some(child) = self.popup_child()
            && let Some(popup) = &child.popup
            && child.position_popup(popup, popup.size.get()).is_err()
        {
            child.close();
        }
    }

    pub(super) fn attach_owner(self: &Rc<Self>) -> Result<()> {
        let Some(parent) = &self.ownership.parent else {
            return Ok(());
        };
        parent
            .with_platform_window::<Window, _>(|owner| {
                self.native.set_owner(Some(&owner.native))?;
                if self.popup.is_some()
                    && let Some(previous) = owner.popup_child()
                {
                    previous.close();
                }
                owner
                    .ownership
                    .children
                    .borrow_mut()
                    .push(Rc::downgrade(self));
                Ok(())
            })
            .context("parent closed during window creation")?
    }

    fn wants_mapping(&self) -> bool {
        self.ownership.wants_visible.get()
            && self.ownership.parent.as_ref().is_none_or(|parent| {
                parent.with_platform_window::<Window, _>(|owner| owner.native.mapped())
                    != Some(false)
            })
    }

    pub(super) fn request_visibility(&self, visible: bool) {
        if self.ownership.wants_visible.replace(visible) != visible {
            self.sync_visibility();
            self.waker.wake_by_ref();
        }
    }

    fn sync_visibility(&self) {
        // Initial presentation still needs the mounted handler and content size.
        if self.native.awaiting_first_show() {
            return;
        }
        let visible = self.wants_mapping();
        if self.native.mapped() == visible {
            return;
        }
        if visible {
            self.map();
        } else {
            self.native.hide();
            if self.ownership.modal
                && let Some(parent) = &self.ownership.parent
            {
                parent.with_platform_window::<Window, _>(|owner| {
                    if !owner.blocked() {
                        owner.native.set_enabled(true);
                    }
                });
            }
        }
        let children = self.ownership.children.borrow().clone();
        for child in children.iter().filter_map(Weak::upgrade) {
            child.sync_visibility();
        }
    }

    pub(super) fn try_show(&self) -> Result<bool> {
        if !self.wants_mapping() || !self.native.sync_content(&self.waker)? {
            return Ok(false);
        }
        self.native.sync_fullscreen()?;
        self.map();
        Ok(true)
    }

    fn map(&self) {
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
    }

    pub(super) fn active_dialog(&self) -> Option<Rc<Self>> {
        self.ownership
            .children
            .borrow()
            .iter()
            .rev()
            .filter_map(Weak::upgrade)
            .find(|w| w.ownership.modal && w.is_open() && w.native.mapped())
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
        super::lifecycle::visibility_changed();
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
            if child.ownership.modal || child.popup.is_some() {
                restore_focus |= child.close_tree();
            } else if child.native.mapped() {
                child.native.reveal_if_hidden();
            } else {
                child.sync_visibility();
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
                if self.ownership.modal && self.native.mapped() && !owner.blocked() {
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
