use super::*;

/// Desktop Window Manager material behind the window contents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowsBackdrop {
    /// Let Windows choose the backdrop.
    #[default]
    Auto,
    /// Disable the system backdrop.
    None,
    /// Main window material.
    Mica,
    /// Tabbed window material.
    MicaAlt,
    /// Transient window material.
    Acrylic,
}

/// Native interop, appearance and raw mouse input for Win32 windows.
pub trait WindowsWindowExt {
    /// Borrows the Win32 handle on the UI thread. Returns None for closed or
    /// non-Win32 windows. Callers must not destroy the HWND or retain it after the callback.
    fn with_window_handle<R>(
        &self,
        f: impl FnOnce(raw_window_handle::WindowHandle<'_>) -> R,
    ) -> Option<R>;

    /// Requests a system backdrop on Windows 11 22H2 or later. Use a transparent
    /// window and leave the desired areas unpainted. System settings can suppress effects.
    fn set_system_backdrop(&self, backdrop: WindowsBackdrop) -> Result<()>;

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
    fn with_window_handle<R>(
        &self,
        f: impl FnOnce(raw_window_handle::WindowHandle<'_>) -> R,
    ) -> Option<R> {
        self.with_platform_window::<Window, _>(|w| w.native.window_handle().map(f))?
    }

    fn set_system_backdrop(&self, backdrop: WindowsBackdrop) -> Result<()> {
        self.with_platform_window::<Window, _>(|w| w.native.set_system_backdrop(backdrop))
            .context("expected an open Win32 window")?
    }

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
