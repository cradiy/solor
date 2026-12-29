use super::*;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRegisteredRawInputDevices, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE,
    RAWINPUTHEADER, RID_INPUT, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};

const GENERIC_DESKTOP: u16 = 1;
const MOUSE: u16 = 2;

fn registration() -> io::Result<Option<RAWINPUTDEVICE>> {
    let mut count = 0;
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    // SAFETY: Query the required count first. A concurrent registration may make
    // the buffer too small, in which case Win32 returns an error.
    unsafe {
        if GetRegisteredRawInputDevices(null_mut(), &mut count, size) == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if count == 0 {
            return Ok(None);
        }
        let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
        let read = GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, size);
        if read == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(devices
            .into_iter()
            .take(read as usize)
            .find(|d| d.usUsagePage == GENERIC_DESKTOP && matches!(d.usUsage, 0 | MOUSE)))
    }
}

fn register(hwnd: HWND) -> io::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: GENERIC_DESKTOP,
        usUsage: MOUSE,
        dwFlags: if hwnd.is_null() { RIDEV_REMOVE } else { 0 },
        hwndTarget: hwnd,
    };
    // SAFETY: The device descriptor is copied during this call. A null target
    // unregisters only the mouse usage owned by the window thread.
    if unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn clip(hwnd: HWND) -> io::Result<()> {
    // SAFETY: The HWND has focus on this thread. Win32 copies the one-pixel
    // confinement rectangle, which is released on focus loss or destruction.
    unsafe {
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        let mut p = POINT::default();
        if GetClientRect(hwnd, &mut rect) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
            || GetCursorPos(&mut p) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if rect.right <= 0 || rect.bottom <= 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let x = p.x.clamp(origin.x, origin.x + rect.right - 1);
        let y = p.y.clamp(origin.y, origin.y + rect.bottom - 1);
        if ClipCursor(&RECT {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        }) == 0
        {
            return Err(io::Error::last_os_error());
        }
        SetCursor(null_mut());
    }
    Ok(())
}

impl NativeWindow {
    pub(crate) fn pointer_locked(&self) -> bool {
        self.messages.locked.get()
    }

    pub(crate) fn request_lock(&self, want: bool) -> io::Result<()> {
        self.messages.want_lock.set(want);
        if let Err(e) = self.sync_lock() {
            self.messages.want_lock.set(false);
            return Err(e);
        }
        Ok(())
    }

    pub(crate) fn sync_lock(&self) -> io::Result<()> {
        let m = &self.messages;
        // SAFETY: Read focus on the thread that created the live HWND.
        if !m.want_lock.get()
            || !self.can_present()
            || unsafe { GetFocus() } != self.hwnd
            || !self.foreground()
        {
            m.unlock(self.hwnd);
            return Ok(());
        }
        if !m.locked.get() {
            if registration()?.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "raw mouse input is already registered by this process",
                ));
            }
            register(self.hwnd)?;
            if let Err(e) = clip(self.hwnd) {
                register(null_mut())?;
                return Err(e);
            }
            m.locked.set(true);
            m.cancel_touchpad();
            self.enqueue(Event::PointerLock(true));
        } else if let Err(e) = clip(self.hwnd) {
            m.unlock(self.hwnd);
            return Err(e);
        }
        Ok(())
    }
}

impl Messages {
    pub(super) fn unlock(&self, hwnd: HWND) {
        if !self.locked.take() {
            return;
        }
        // SAFETY: Balance the active window's ClipCursor call before relinquishing focus.
        unsafe {
            ClipCursor(null());
        }
        self.input.restore_cursor();
        let result = registration().and_then(|current| {
            if current.is_some_and(|d| d.usUsage == MOUSE && d.hwndTarget == hwnd && d.dwFlags == 0)
            {
                register(null_mut())?;
            }
            Ok(())
        });
        if let Err(e) = result {
            log::error!("Failed to release raw mouse input: {e}");
        }
        self.queue.borrow_mut().push_back(Event::PointerLock(false));
    }

    pub(super) fn raw_mouse(&self, lp: LPARAM) {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        // SAFETY: WM_INPUT lends the HRAWINPUT for this call. The fixed buffer
        // fits a mouse packet. Check the byte count and tag before reading the union.
        let mouse = unsafe {
            let read = GetRawInputData(
                lp as _,
                RID_INPUT,
                (&raw mut raw).cast(),
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if read != size_of::<RAWINPUT>() as u32 || raw.header.dwType != RIM_TYPEMOUSE {
                return;
            }
            raw.data.mouse
        };
        if mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 && (mouse.lLastX != 0 || mouse.lLastY != 0) {
            self.queue
                .borrow_mut()
                .push_back(Event::Relative([mouse.lLastX.into(), mouse.lLastY.into()]));
        }
    }
}
