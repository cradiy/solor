use super::*;

#[derive(Clone, Copy)]
pub(super) struct Restore {
    frame: u32,
    placement: WINDOWPLACEMENT,
}

pub(super) fn show_system_menu(hwnd: HWND, position: LPARAM) {
    // SAFETY: Called on the owning thread for a live caption. The system owns
    // the menu and no view or queue borrow spans its nested message loop.
    unsafe {
        let menu = GetSystemMenu(hwnd, 0);
        if menu.is_null() {
            return;
        }
        // TrackPopupMenu bypasses the state update performed for Alt+Space.
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let maximized = IsZoomed(hwnd) != 0;
        for (id, enabled) in [
            (SC_RESTORE, maximized),
            (SC_MOVE, !maximized),
            (SC_SIZE, !maximized && style & WS_THICKFRAME != 0),
            (SC_MINIMIZE, style & WS_MINIMIZEBOX != 0),
            (SC_MAXIMIZE, !maximized && style & WS_MAXIMIZEBOX != 0),
        ] {
            EnableMenuItem(
                menu,
                id,
                MF_BYCOMMAND | if enabled { MF_ENABLED } else { MF_GRAYED },
            );
        }
        SetMenuDefaultItem(menu, SC_CLOSE, 0);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            position as i16 as i32,
            (position >> 16) as i16 as i32,
            0,
            hwnd,
            null(),
        );
        if command != 0 {
            SendMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, position);
        }
    }
}

pub(super) fn resize_hit(hwnd: HWND, lp: LPARAM) -> Option<u32> {
    let mut rect = RECT::default();
    // SAFETY: The window procedure owns this HWND. All coordinates and
    // metrics are in physical pixels for the window's current monitor.
    let (border_x, border_y) = unsafe {
        if IsZoomed(hwnd) != 0 || GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd);
        let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (
            GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + padding,
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + padding,
        )
    };
    let x = lp as i16 as i32;
    let y = (lp >> 16) as i16 as i32;
    let left = x - rect.left;
    let right = rect.right - 1 - x;
    let top = y - rect.top;
    let bottom = rect.bottom - 1 - y;
    let dx = left.min(right);
    let dy = top.min(bottom);
    if dx < 0 || dy < 0 || (dx >= border_x && dy >= border_y) {
        return None;
    }
    // Extend corner grips along both edges without widening the border.
    Some(if dx < 2 * border_x && dy < 2 * border_y {
        match (left < right, top < bottom) {
            (true, true) => HTTOPLEFT,
            (true, false) => HTBOTTOMLEFT,
            (false, true) => HTTOPRIGHT,
            (false, false) => HTBOTTOMRIGHT,
        }
    } else if dx < border_x {
        if left < right { HTLEFT } else { HTRIGHT }
    } else if top < bottom {
        HTTOP
    } else {
        HTBOTTOM
    })
}

pub(super) fn set_taskbar_button(hwnd: HWND, show: bool) -> io::Result<()> {
    use windows::Win32::{
        Foundation::HWND,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::{ITaskbarList, TaskbarList},
    };

    // SAFETY: The event loop owns the live HWND and initializes OLE on this
    // thread. The shell interface is released before leaving its apartment.
    unsafe {
        let list: ITaskbarList = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        list.HrInit()?;
        if show {
            list.AddTab(HWND(hwnd))?;
        } else {
            list.DeleteTab(HWND(hwnd))?;
        }
    }
    Ok(())
}

impl NativeWindow {
    pub(crate) fn skips_taskbar(&self) -> bool {
        self.messages.taskbar_button_created.get().is_some()
    }

    pub(crate) fn set_skip_taskbar(&self, skip: bool) -> io::Result<()> {
        if self.skips_taskbar() == skip {
            return Ok(());
        }
        let message = if skip {
            // SAFETY: RegisterWindowMessageW reads a static, terminated name.
            let id = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
            if id == 0 {
                return Err(io::Error::last_os_error());
            }
            Some(id)
        } else {
            None
        };
        // Windows supplies no independent button for hidden or owned windows.
        // SAFETY: The owner query only inspects this thread's live HWND.
        let has_button = self.visible() && unsafe { GetWindow(self.hwnd, GW_OWNER) }.is_null();
        let policy = &self.messages.taskbar_button_created;
        let old = policy.replace(message);
        if has_button && let Err(error) = set_taskbar_button(self.hwnd, !skip) {
            policy.set(old);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn is_always_on_top(&self) -> bool {
        // SAFETY: The live HWND belongs to this thread.
        unsafe { GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
    }

    pub(crate) fn set_always_on_top(&self, enabled: bool) -> io::Result<()> {
        if self.is_always_on_top() == enabled {
            return Ok(());
        }
        let level = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        // SAFETY: Only change the live HWND's stacking level on its owning thread.
        // No borrow of the message queue spans the synchronous window messages.
        if unsafe {
            SetWindowPos(
                self.hwnd,
                level,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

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
        if pending.get().is_none() || (self.mapped() && !self.can_present()) {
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
