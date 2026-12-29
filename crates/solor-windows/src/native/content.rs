use super::*;
use solor::platform::{PendingContentSize, WindowContentSize};

enum Source {
    Known(DeviceSize),
    Pending(PendingContentSize),
}

pub(super) struct ContentFit {
    source: Source,
    fraction: f32,
    budget: Option<u64>,
}

impl ContentFit {
    pub(super) fn new(options: &WindowOptions<'_>) -> Result<Option<Box<Self>>> {
        let source = match options.content_pixels {
            None => return Ok(None),
            Some(WindowContentSize::Known(size)) => {
                ensure!(
                    size.width > 0 && size.height > 0,
                    "empty window content size"
                );
                Source::Known(size)
            }
            Some(WindowContentSize::Pending(size)) => Source::Pending(size.clone()),
        };
        Ok(Some(Box::new(Self {
            source,
            fraction: options.content_bounds_fraction,
            budget: options.cpu_pixel_budget,
        })))
    }

    fn fitted(
        &self,
        pixels: DeviceSize,
        available: DeviceSize,
        min: DeviceSize,
        max: DeviceSize,
    ) -> Result<DeviceSize> {
        ensure!(
            min.width <= max.width && min.height <= max.height,
            "incompatible window size bounds"
        );
        let limit =
            |extent: u32, max: u32| px((extent as f32 * self.fraction).floor().min(max as f32));
        let bounds = Size {
            width: limit(available.width, max.width),
            height: limit(available.height, max.height),
        };
        let fit = pixels.fit_within(bounds, RasterScale::ONE);
        let at = |factor: f32| DeviceSize {
            width: ((fit.width.get() * factor).round() as u32).max(min.width),
            height: ((fit.height.get() * factor).round() as u32).max(min.height),
        };
        let natural = at(1.);
        let Some(budget) = self.budget else {
            return Ok(natural);
        };
        let fits = |size: DeviceSize| u64::from(size.width) * u64::from(size.height) <= budget;
        if fits(natural) {
            return Ok(natural);
        }
        ensure!(
            fits(min),
            "minimum window size exceeds the CPU pixel budget"
        );
        let extent = natural.width.max(natural.height);
        let (mut low, mut high) = (0, extent);
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if fits(at(mid as f32 / extent as f32)) {
                low = mid;
            } else {
                high = mid;
            }
        }
        Ok(at(low as f32 / extent as f32))
    }
}

impl NativeWindow {
    pub(crate) fn sync_content(&self, waker: &Waker) -> Result<bool> {
        let Some(content) = &self.content else {
            return Ok(true);
        };
        if self.mapped() && (!self.messages.refit.get() || self.fullscreen() || self.minimized()) {
            return Ok(true);
        }
        self.messages.refit.set(false);
        let pixels = match &content.source {
            Source::Known(size) => *size,
            Source::Pending(pending) => {
                let Some(size) = pending.poll(waker) else {
                    return Ok(false);
                };
                size
            }
        };
        let hwnd = self.hwnd;
        let work = frame::monitor_info(hwnd)?.rcWork;
        let mut rect = RECT::default();
        // SAFETY: The window belongs to this UI thread. All queries are synchronous
        // and GetWindowRect writes to a complete RECT.
        let (dpi, ex) = unsafe {
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            (
                GetDpiForWindow(hwnd),
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            )
        };
        let style = if self.client_decorations() {
            WS_POPUP
        } else {
            self.decorated_style
        };
        let scale = RasterScale(f64::from(dpi) / 96.);
        let min = scale.buffer_size(self.messages.min.unwrap_or_default())?;
        let max = self
            .messages
            .max
            .map(|size| scale.buffer_size(size))
            .transpose()?
            .unwrap_or(DeviceSize {
                width: u32::MAX,
                height: u32::MAX,
            });
        let menu = self.has_menu_bar();
        let chrome = outer_pixels(
            DeviceSize {
                width: 0,
                height: 0,
            },
            dpi,
            style,
            ex,
            menu,
        )?;
        let available = DeviceSize {
            width: (work.right - work.left - chrome.x).max(1) as u32,
            height: (work.bottom - work.top - chrome.y).max(1) as u32,
        };
        let size = content.fitted(pixels, available, min, max)?;
        let outer = outer_pixels(size, dpi, style, ex, menu)?;
        let position = |current: i32, start: i32, end: i32, extent: i32| {
            let last = end.saturating_sub(extent).max(start);
            if self.mapped() {
                current.clamp(start, last)
            } else {
                start + (last - start) / 2
            }
        };
        let x = position(rect.left, work.left, work.right, outer.x);
        let y = position(rect.top, work.top, work.bottom, outer.y);
        if (x, y, outer.x, outer.y)
            != (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
            )
        {
            // SAFETY: No borrow of the event queue crosses synchronous resize messages.
            if unsafe {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    x,
                    y,
                    outer.x,
                    outer.y,
                    // The fitted size already includes the application's bounds.
                    // Default caption tracking limits can enlarge small content.
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
                )
            } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        Ok(true)
    }
}
