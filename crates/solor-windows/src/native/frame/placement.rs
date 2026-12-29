use super::*;
use solor::{
    layout::Origin,
    platform::{DisplayInfo, WindowPlacement},
};

impl NativeWindow {
    fn normal_placement(&self) -> io::Result<WINDOWPLACEMENT> {
        if self.messages.popup_region.borrow().is_some() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        match self.messages.restore.get() {
            Some(saved) => Ok(saved.placement),
            None => native_placement(self.hwnd),
        }
    }

    fn chrome(&self, display: &DisplayInfo) -> io::Result<POINT> {
        if self.messages.custom_frame.get() {
            return Ok(POINT::default());
        }
        let dpi = (display.scale_factor * 96.).round() as u32;
        // SAFETY: Read only the live window's extended style on its owning thread.
        let ex = unsafe { GetWindowLongW(self.hwnd, GWL_EXSTYLE) } as u32;
        outer_pixels(
            DeviceSize {
                width: 0,
                height: 0,
            },
            dpi,
            self.decorated_style,
            ex,
            self.messages.menu.borrow().is_some(),
        )
        .map_err(io::Error::other)
    }

    pub(crate) fn placement(&self) -> io::Result<WindowPlacement> {
        let placement = self.normal_placement()?;
        let rect = placement.rcNormalPosition;
        let display = self.display()?;
        let chrome = self.chrome(&display)?;
        let (position, size) = logical_bounds(&display, rect, chrome);
        Ok(WindowPlacement {
            display_id: display.id,
            position,
            size,
            maximized: self.pending_maximized.get().unwrap_or(
                placement.showCmd == SW_SHOWMAXIMIZED as u32
                    || (self.minimized() && placement.flags & WPF_RESTORETOMAXIMIZED != 0),
            ),
            fullscreen: self
                .messages
                .pending_fullscreen
                .get()
                .unwrap_or_else(|| self.fullscreen()),
        })
    }

    pub(crate) fn set_placement(&self, next: &WindowPlacement) -> io::Result<()> {
        if self.content.is_some() || (next.maximized && self.decorated_style & WS_MAXIMIZEBOX == 0)
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut placement = self.normal_placement()?;
        let current = self.display()?;
        let moving = current.id != next.display_id;
        let display = if moving {
            display::displays()?
                .into_iter()
                .find(|d| d.id == next.display_id)
                .ok_or(io::ErrorKind::NotFound)?
        } else {
            current
        };
        let bounds = display.bounds;
        let size = bounded_size(next.size, self.messages.min, self.messages.max)
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        if next.size.width <= px(0.) || next.size.height <= px(0.) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        placement.rcNormalPosition = workspace_rect(
            &display,
            next.position,
            size,
            self.chrome(&display)?,
            moving,
        )?;
        placement.flags &= !WPF_SETMINPOSITION;
        if let Some(mut saved) = self.messages.restore.get() {
            if next.fullscreen && moving {
                if !self.can_present() {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                fit_rect(
                    self.hwnd,
                    RECT {
                        left: bounds.left as i32,
                        top: bounds.top as i32,
                        right: bounds.right as i32,
                        bottom: bounds.bottom as i32,
                    },
                )?;
            }
            placement.showCmd = if next.maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNOACTIVATE
            } as u32;
            saved.placement = placement;
            self.messages.restore.set(Some(saved));
        } else {
            placement.showCmd = if !self.visible() {
                SW_HIDE
            } else if self.minimized() {
                SW_SHOWMINNOACTIVE
            } else if next.maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNOACTIVATE
            } as u32;
            if moving && next.maximized && self.can_present() && self.state().maximized {
                // Windows keeps an already maximized window on its current monitor.
                self.apply_placement(&WINDOWPLACEMENT {
                    showCmd: SW_SHOWNOACTIVATE as u32,
                    ..placement
                })?;
            }
            self.apply_placement(&placement)?;
        }
        self.set_maximized(next.maximized);
        self.request_fullscreen(next.fullscreen);
        Ok(())
    }

    pub(super) fn apply_placement(&self, placement: &WINDOWPLACEMENT) -> io::Result<()> {
        // WM_DPICHANGED can arrive synchronously. The requested bounds already
        // include the destination scale, so don't apply the suggested resize too.
        let previous = self.messages.placing.replace(true);
        // SAFETY: The UI thread owns this HWND and the sized placement is copied synchronously.
        let ok = unsafe { SetWindowPlacement(self.hwnd, placement) };
        self.messages.placing.set(previous);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

// For non-tool windows WINDOWPLACEMENT expresses the work area's origin
// as the monitor origin, even when the taskbar occupies the top or left.
fn logical_bounds(display: &DisplayInfo, rect: RECT, chrome: POINT) -> (Origin, Size) {
    let logical = |n: i64| px((n as f64 / display.scale_factor) as f32);
    (
        Origin {
            x: logical(i64::from(rect.left) - display.bounds.left),
            y: logical(i64::from(rect.top) - display.bounds.top),
        },
        Size {
            width: logical(i64::from(rect.right) - i64::from(rect.left) - i64::from(chrome.x)),
            height: logical(i64::from(rect.bottom) - i64::from(rect.top) - i64::from(chrome.y)),
        },
    )
}

fn workspace_rect(
    display: &DisplayInfo,
    position: Origin,
    size: Size,
    chrome: POINT,
    moving: bool,
) -> io::Result<RECT> {
    let invalid = io::ErrorKind::InvalidInput;
    let pixels = RasterScale(display.scale_factor)
        .buffer_size(size)
        .map_err(|_| invalid)?;

    let axis = |base: i64, available: i64, offset: solor::Pixels, extent: u32, inset: i32| {
        let offset = (f64::from(offset) * display.scale_factor).round();
        if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&offset) {
            return None;
        }
        let length = i32::try_from(extent).ok()?.checked_add(inset)?;
        let mut offset = offset as i64;
        // A saved offset may be outside a smaller destination display.
        if moving || offset >= available || offset + i64::from(length) <= 0 {
            offset = offset.clamp(0, (available - i64::from(length)).max(0));
        }
        let start = i32::try_from(base + offset).ok()?;
        Some((start, start.checked_add(length)?))
    };
    let bounds = display.bounds;
    let work = display.work_area;
    let (left, right) = axis(
        bounds.left,
        work.right - work.left,
        position.x,
        pixels.width,
        chrome.x,
    )
    .ok_or(invalid)?;
    let (top, bottom) = axis(
        bounds.top,
        work.bottom - work.top,
        position.y,
        pixels.height,
        chrome.y,
    )
    .ok_or(invalid)?;
    Ok(RECT {
        left,
        top,
        right,
        bottom,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/placement.rs"]
mod tests;
