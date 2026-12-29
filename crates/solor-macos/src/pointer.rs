//! Native AppKit window interop and relative pointer lock (`MacWindowExt`).

use crate::life::WindowLife;
use anyhow::{Context as _, Result};
use objc2_app_kit::NSCursor;
use objc2_core_graphics::{CGAssociateMouseAndMouseCursorPosition, CGError};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};
use solor::platform::{PlatformWindow as _, WindowHandle, WindowSubscription};
use std::{cell::Cell, ptr::NonNull};

thread_local! {
    static LOCK_OWNER: Cell<usize> = const { Cell::new(0) };
}

/// Native interop and relative pointer input for macOS AppKit windows.
pub trait MacWindowExt {
    /// Borrows the AppKit `NSView` handle on the UI thread. Returns `None` for closed or
    /// non-macOS windows. Callers must not destroy the view or retain it after the callback.
    fn with_window_handle<R>(
        &self,
        f: impl FnOnce(raw_window_handle::WindowHandle<'_>) -> R,
    ) -> Option<R>;

    /// Confines and hides the cursor while this window is key and unblocked.
    /// Returns an error for closed, popup, or non-macOS windows.
    fn set_pointer_lock(&self, locked: bool) -> Result<()>;

    /// Whether this window currently holds the pointer lock.
    fn is_pointer_locked(&self) -> bool;

    /// Observes activation and loss of the pointer lock, including focus changes.
    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription;

    /// Receives relative mouse deltas (`[dx, dy]`) while the pointer lock is active.
    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription;
}

impl MacWindowExt for WindowHandle {
    fn with_window_handle<R>(
        &self,
        f: impl FnOnce(raw_window_handle::WindowHandle<'_>) -> R,
    ) -> Option<R> {
        self.with_platform_window::<WindowLife, _>(|life| {
            if !life.is_open() {
                return None;
            }
            life.with_ns_view(|ns_view| {
                let ptr = NonNull::from(ns_view).cast();
                let raw = RawWindowHandle::AppKit(AppKitWindowHandle::new(ptr));
                #[allow(unsafe_code)]
                // SAFETY: `ns_view` is a live retained `NSView` borrowed synchronously on the main
                // thread for the duration of `f`.
                let handle = unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) };
                f(handle)
            })
        })?
    }

    fn set_pointer_lock(&self, locked: bool) -> Result<()> {
        self.with_platform_window::<WindowLife, _>(|life| life.request_pointer_lock(locked))
            .context("expected an open macOS window")?
    }

    fn is_pointer_locked(&self) -> bool {
        self.with_platform_window::<WindowLife, _>(|life| life.is_pointer_locked())
            .unwrap_or(false)
    }

    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription {
        self.with_platform_window::<WindowLife, _>(|life| {
            life.observe_pointer_lock(Box::new(listener))
        })
        .unwrap_or_default()
    }

    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription {
        self.with_platform_window::<WindowLife, _>(|life| {
            life.observe_relative_pointer(Box::new(listener))
        })
        .unwrap_or_default()
    }
}

/// Process-local CoreGraphics pointer lock lease ensuring balanced cursor hiding and mouse association.
pub(crate) struct PointerLockLease {
    owner: usize,
}

impl PointerLockLease {
    pub(crate) fn acquire(owner: usize) -> std::io::Result<Self> {
        let current = LOCK_OWNER.get();
        if current != 0 && current != owner {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let status = CGAssociateMouseAndMouseCursorPosition(false);
        if status != CGError::Success {
            return Err(std::io::Error::other(format!(
                "CGAssociateMouseAndMouseCursorPosition(false) failed: {status:?}"
            )));
        }
        NSCursor::hide();
        LOCK_OWNER.set(owner);
        Ok(Self { owner })
    }
}

impl Drop for PointerLockLease {
    fn drop(&mut self) {
        if LOCK_OWNER.get() == self.owner {
            LOCK_OWNER.set(0);
            let _ = CGAssociateMouseAndMouseCursorPosition(true);
            NSCursor::unhide();
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/pointer.rs"]
mod tests;
