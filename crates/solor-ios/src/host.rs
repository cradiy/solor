//! Decoupled scene host handle storage allowing re-entrant UIKit presenter and window-life lookups
//! while the foreground UI runtime (`IosRuntime`) is mutably borrowed during `poll_tasks` or input.
use std::cell::RefCell;

/// Separates mutable UI runtime state (`R`) from cloneable scene host handles (`H`) so foreground
/// tasks and UIKit delegate callbacks can read `H` while `with_runtime` holds `&mut R`.
pub(crate) struct HostSlot<R, H> {
    runtime: RefCell<Option<R>>,
    host: RefCell<Option<H>>,
}

impl<R, H> HostSlot<R, H> {
    /// Creates an empty slot before a `UIWindowScene` connects.
    pub(crate) const fn new() -> Self {
        Self {
            runtime: RefCell::new(None),
            host: RefCell::new(None),
        }
    }

    /// Installs the active scene runtime and its shared host handles.
    pub(crate) fn install(&self, runtime: R, host: H) {
        *self.host.borrow_mut() = Some(host);
        *self.runtime.borrow_mut() = Some(runtime);
    }

    /// Tears down the active scene runtime and clears its host handles.
    ///
    /// Clears `host` after dropping `runtime` (or immediately if `runtime` is not borrowed) so
    /// re-entrant queries fail closed once disconnected.
    pub(crate) fn clear(&self) {
        let prev_runtime = self
            .runtime
            .try_borrow_mut()
            .ok()
            .and_then(|mut guard| guard.take());
        *self.host.borrow_mut() = None;
        drop(prev_runtime);
    }

    /// Mutably accesses the runtime when mounted and not already borrowed on the call stack.
    pub(crate) fn with_runtime<T>(&self, f: impl FnOnce(&mut R) -> T) -> Option<T> {
        if let Ok(mut guard) = self.runtime.try_borrow_mut()
            && let Some(runtime) = guard.as_mut()
        {
            Some(f(runtime))
        } else {
            None
        }
    }

    /// Returns `true` while `with_runtime` is currently holding a mutable borrow on this thread.
    pub(crate) fn is_runtime_borrowed(&self) -> bool {
        self.runtime.try_borrow_mut().is_err()
    }
}

impl<R, H: Clone> HostSlot<R, H> {
    /// Clones the active host handles without borrowing `runtime`, succeeding re-entrantly inside
    /// `with_runtime` (such as during `UiWindow::poll_tasks`, input dispatch, or UIKit queries).
    pub(crate) fn host(&self) -> Option<H> {
        self.host.borrow().clone()
    }
}

#[cfg(test)]
#[path = "../tests/unit/host.rs"]
mod tests;
