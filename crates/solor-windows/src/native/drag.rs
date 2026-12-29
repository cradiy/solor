use super::*;
use crate::{Window, file_drop::RegisteredWindow};
use solor::layout::Origin;
use solor::platform::PlatformWindow;
use solor::pointer::{PointerId, PointerSample};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};

impl NativeWindow {
    pub(crate) fn drag_start(&self, sample: Option<PointerSample>) -> Option<(PointerId, POINT)> {
        let input = &self.messages.input;
        let (id, pos) = match sample {
            Some(s) if s.id == crate::input::MOUSE || input.primary_contact(s.id) => {
                (s.id, s.position)
            }
            Some(_) => return None,
            None => (crate::input::MOUSE, input.mouse.get()),
        };
        Some((id, self.screen_point(pos)?))
    }

    pub(crate) fn screen_point(&self, pos: Origin) -> Option<POINT> {
        // SAFETY: The source HWND is live and ClientToScreen only writes the local point.
        unsafe {
            let scale = GetDpiForWindow(self.hwnd) as f32 / 96.;
            let mut point = POINT {
                x: (pos.x.get() * scale).round() as i32,
                y: (pos.y.get() * scale).round() as i32,
            };
            (ClientToScreen(self.hwnd, &mut point) != 0).then_some(point)
        }
    }

    pub(crate) fn drag_target(
        windows: &[RegisteredWindow],
        point: POINT,
    ) -> Option<(Rc<Window>, Origin)> {
        // SAFETY: A foreign HWND is only compared with live windows.
        let hit = unsafe { WindowFromPoint(point) };
        let target = windows.iter().find_map(|entry| {
            let mounted = entry.mounted.borrow();
            let w = mounted.window();
            (w.native.hwnd == hit && w.is_open() && !w.blocked()).then(|| w.clone())
        })?;
        let pos = Input::logical_position(hit, point, true)?;
        let (size, _) = target.native.dimensions().ok()??;
        (pos.x >= px(0.) && pos.y >= px(0.) && pos.x < size.width && pos.y < size.height)
            .then_some((target, pos))
    }

    pub(crate) fn release_mouse(&self) {
        // SAFETY: Release only capture still held by this window on this thread.
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
    }

    pub(crate) fn cloak(&self, hide: bool) -> Result<()> {
        // Keep the source HWND active so Windows continues sending captured pointer events.
        let value = i32::from(hide);
        // SAFETY: DWMWA_CLOAK reads a BOOL synchronously on a live window.
        let hr = unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_CLOAK as u32,
                (&raw const value).cast(),
                size_of::<i32>() as u32,
            )
        };
        windows::core::HRESULT(hr).ok()?;
        Ok(())
    }

    pub(crate) fn move_icon(&self, size: Size, hotspot: Origin, point: POINT) -> Result<()> {
        // SAFETY: All coordinates are copied by value. Moving the nonactivating
        // preview must leave focus and mouse capture with the source HWND.
        unsafe {
            let dpi = GetDpiForWindow(self.hwnd);
            let scale = f64::from(dpi) / 96.;
            ensure!(
                hotspot.x.get().is_finite() && hotspot.y.get().is_finite(),
                "invalid drag hotspot"
            );
            let pixels = outer_size(size, dpi, WS_POPUP, 0, false)?;
            if SetWindowPos(
                self.hwnd,
                null_mut(),
                (f64::from(point.x) - f64::from(hotspot.x) * scale).round() as i32,
                (f64::from(point.y) - f64::from(hotspot.y) * scale).round() as i32,
                pixels.x,
                pixels.y,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        Ok(())
    }
}
