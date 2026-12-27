use super::*;

#[derive(Clone, Copy)]
pub(super) struct Restore {
    frame: u32,
    placement: WINDOWPLACEMENT,
}

impl NativeWindow {
    pub(crate) fn fullscreen(&self) -> bool {
        self.messages.restore.get().is_some()
    }

    pub(crate) fn request_fullscreen(&self, fullscreen: bool) -> bool {
        let pending = &self.messages.pending_fullscreen;
        if pending.get().unwrap_or_else(|| self.fullscreen()) == fullscreen {
            return false;
        }
        pending.set(Some(fullscreen));
        true
    }

    pub(crate) fn sync_fullscreen(&self) -> io::Result<()> {
        let pending = &self.messages.pending_fullscreen;
        // Never save a minimized placement or unminimize a background window.
        if pending.get().is_none() || self.minimized() {
            return Ok(());
        }
        let hwnd = self.hwnd;
        let restore = &self.messages.restore;
        if pending.take() == Some(true) {
            if self.fullscreen() {
                return fit(hwnd);
            }
            let mut placement = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            // SAFETY: The live HWND belongs to this thread. The placement is sized
            // for this ABI and copied before the call returns.
            if unsafe { GetWindowPlacement(hwnd, &mut placement) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let frame = set_frame(hwnd, WS_POPUP)?;
            restore.set(Some(Restore { frame, placement }));
            if let Err(error) = fit(hwnd) {
                self.restore_frame()?;
                return Err(error);
            }
        } else {
            self.restore_frame()?;
        }
        self.sync_corners();
        self.messages.repaint.set(true);
        Ok(())
    }

    fn restore_frame(&self) -> io::Result<()> {
        let Some(saved) = self.messages.restore.get() else {
            return Ok(());
        };
        set_frame(self.hwnd, saved.frame)?;
        self.messages.restore.set(None);
        self.messages.refit.set(true);
        // SAFETY: This placement came from the same window. Reapply it in
        // workspace coordinates, then refresh the restored non-client area.
        if unsafe { SetWindowPlacement(self.hwnd, &saved.placement) } == 0 {
            return Err(io::Error::last_os_error());
        }
        refresh(self.hwnd)
    }
}

pub(super) fn refresh(hwnd: HWND) -> io::Result<()> {
    // SAFETY: Recalculate the live window's frame without changing its bounds.
    if unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn set_frame(hwnd: HWND, frame: u32) -> io::Result<u32> {
    const MASK: u32 = WS_OVERLAPPEDWINDOW | WS_POPUP;
    // SAFETY: Only frame style bits are replaced on the UI thread. Visibility
    // may have changed since the application requested fullscreen during setup.
    unsafe {
        let old = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetLastError(ERROR_SUCCESS);
        if SetWindowLongW(hwnd, GWL_STYLE, ((old & !MASK) | frame) as i32) == 0
            && GetLastError() != ERROR_SUCCESS
        {
            return Err(io::Error::last_os_error());
        }
        Ok(old & MASK)
    }
}

pub(super) fn monitor_info(hwnd: HWND) -> io::Result<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The monitor is queried for this live HWND and the output buffer
    // is a complete MONITORINFO. Positioning borrows no window state.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(info)
}

fn fit(hwnd: HWND) -> io::Result<()> {
    let r = monitor_info(hwnd)?.rcMonitor;
    // SAFETY: Position the live HWND on its owning thread.
    unsafe {
        if SetWindowPos(
            hwnd,
            null_mut(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
