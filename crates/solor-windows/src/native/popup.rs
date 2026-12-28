use super::*;
use solor::platform::{
    PopupOptions,
    popup_geometry::{InputRegion, place},
};

impl NativeWindow {
    pub(crate) fn set_popup_region(&self, region: InputRegion) {
        self.messages.popup_region.replace(Some(region));
    }

    pub(crate) fn active_popup_branch(&self) -> bool {
        // SAFETY: Query only the current thread's active window and its native owner chain.
        unsafe {
            let mut current = GetActiveWindow();
            while !current.is_null() {
                if current == self.hwnd {
                    return true;
                }
                current = GetWindow(current, GW_OWNER);
            }
        }
        false
    }

    pub(crate) fn place_popup(&self, parent: &Self, options: &PopupOptions) -> Result<()> {
        // SAFETY: Both HWNDs are live on this thread. Win32 writes to local output
        // structures only. SetWindowPos may dispatch messages synchronously.
        unsafe {
            let mut origin = POINT::default();
            let mut rect = RECT::default();
            if ClientToScreen(parent.hwnd, &mut origin) == 0
                || GetClientRect(parent.hwnd, &mut rect) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            let scale = f64::from(GetDpiForWindow(parent.hwnd)) / 96.;
            let parent_size = Size {
                width: px((f64::from(rect.right) / scale) as f32),
                height: px((f64::from(rect.bottom) / scale) as f32),
            };
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let anchor = options.anchor_rect;
            let point = POINT {
                x: (f64::from(origin.x) + f64::from(anchor.origin.x) * scale).round() as i32,
                y: (f64::from(origin.y) + f64::from(anchor.origin.y) * scale).round() as i32,
            };
            if GetMonitorInfoW(
                MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            let area = monitor.rcWork;
            let (x, y, w, h) = place(
                options,
                parent_size,
                [
                    f64::from(area.left - origin.x) / scale,
                    f64::from(area.top - origin.y) / scale,
                    f64::from(area.right - origin.x) / scale,
                    f64::from(area.bottom - origin.y) / scale,
                ],
            )?;
            let width = (w * scale).round();
            let height = (h * scale).round();
            ensure!(
                width <= i32::MAX as f64 && height <= i32::MAX as f64,
                "popup exceeds native size limits"
            );
            if SetWindowPos(
                self.hwnd,
                null_mut(),
                (f64::from(origin.x) + x * scale).round() as i32,
                (f64::from(origin.y) + y * scale).round() as i32,
                width as i32,
                height as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        Ok(())
    }
}
