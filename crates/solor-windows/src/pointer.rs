use super::*;

/// Raw mouse input for Win32 windows.
pub trait WindowsWindowExt {
    /// Confines and hides the cursor while focused. Fails if another raw mouse registration is active.
    fn set_pointer_lock(&self, locked: bool) -> Result<()>;
    /// Whether this window currently holds the cursor lock.
    fn is_pointer_locked(&self) -> bool;
    /// Observes activation and loss of the lock, including focus changes.
    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription;
    /// Receives unaccelerated relative mouse counts while locked.
    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription;
}

impl WindowsWindowExt for WindowHandle {
    fn set_pointer_lock(&self, locked: bool) -> Result<()> {
        self.with_platform_window::<Window, _>(|w| {
            w.native.request_lock(locked)?;
            w.waker.wake_by_ref();
            Ok(())
        })
        .context("expected an open Win32 window")?
    }
    fn is_pointer_locked(&self) -> bool {
        self.with_platform_window::<Window, _>(|w| w.native.pointer_locked())
            .unwrap_or(false)
    }
    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription {
        self.with_platform_window::<Window, _>(|w| w.lock_listeners.observe(Box::new(listener)))
            .unwrap_or_default()
    }
    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription {
        self.with_platform_window::<Window, _>(|w| w.relative_listeners.observe(Box::new(listener)))
            .unwrap_or_default()
    }
}
