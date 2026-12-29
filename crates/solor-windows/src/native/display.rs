use super::*;
use solor::platform::{DisplayInfo, WindowListeners, WindowSubscription};

thread_local! {
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn changed() {
    CHANGED.set(true);
}

pub(crate) struct Watcher {
    hwnd: HWND,
    snapshot: RefCell<Vec<DisplayInfo>>,
    listeners: WindowListeners<Vec<DisplayInfo>>,
}

impl Watcher {
    pub(crate) fn new() -> io::Result<Self> {
        let snapshot = RefCell::new(displays()?);
        // SAFETY: This hidden top-level window receives display broadcasts even
        // when only a tray item is open. The UI loop owns it until teardown.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            hwnd,
            snapshot,
            listeners: Default::default(),
        })
    }

    pub(crate) fn observe(
        &self,
        listener: impl FnMut(Vec<DisplayInfo>) + 'static,
    ) -> WindowSubscription {
        self.listeners.observe(Box::new(listener))
    }

    pub(crate) fn dispatch(&self) {
        if !CHANGED.take() {
            return;
        }
        match displays() {
            Ok(current) if current != *self.snapshot.borrow() => {
                self.snapshot.replace(current.clone());
                self.listeners.notify(current);
            }
            Err(error) => log::warn!("Failed to refresh displays: {error}"),
            _ => {}
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: Only this UI-thread owner destroys the broadcast window.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

pub(crate) fn displays() -> io::Result<Vec<DisplayInfo>> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        // SAFETY: EnumDisplayMonitors calls this synchronously with the exclusive
        // vector pointer below. No monitor handle escapes the enumeration function.
        unsafe { (&mut *(data as *mut Vec<HMONITOR>)).push(monitor) };
        1
    }
    let mut monitors = Vec::<HMONITOR>::new();
    // SAFETY: The local vector outlives the synchronous callback sequence.
    if unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            (&raw mut monitors) as LPARAM,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut result = monitors
        .into_iter()
        .map(info)
        .collect::<io::Result<Vec<_>>>()?;
    result.sort_by(|a, b| b.primary.cmp(&a.primary).then_with(|| a.id.cmp(&b.id)));
    Ok(result)
}

fn text(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

fn monitor_info(monitor: HMONITOR) -> io::Result<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: The extended structure starts with MONITORINFO and reports its full size.
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

fn refresh_rate(info: &MONITORINFOEXW) -> Option<u32> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: The query borrows a terminated device name and one sized output.
    let ok =
        unsafe { EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) };
    (ok != 0 && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

fn info(monitor: HMONITOR) -> io::Result<DisplayInfo> {
    let info = monitor_info(monitor)?;
    let (mut dpi, mut vertical) = (0, 0);
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: All output buffers are owned by this call, and szDevice came from GetMonitorInfoW.
    unsafe {
        windows_core::HRESULT(GetDpiForMonitor(
            monitor,
            MDT_EFFECTIVE_DPI,
            &mut dpi,
            &mut vertical,
        ))
        .ok()?;
        EnumDisplayDevicesW(
            info.szDevice.as_ptr(),
            0,
            &mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        );
    }
    let label = |wide: &[u16]| {
        if wide[0] == 0 {
            text(&info.szDevice)
        } else {
            text(wide)
        }
    };
    let clip = |rect: RECT| Clip {
        left: rect.left.into(),
        top: rect.top.into(),
        right: rect.right.into(),
        bottom: rect.bottom.into(),
    };
    Ok(DisplayInfo {
        id: label(&device.DeviceID),
        name: label(&device.DeviceString),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        bounds: clip(info.monitorInfo.rcMonitor),
        work_area: clip(info.monitorInfo.rcWork),
        scale_factor: f64::from(dpi) / 96.,
        refresh_rate_hz: refresh_rate(&info),
    })
}

impl NativeWindow {
    pub(crate) fn display(&self) -> io::Result<DisplayInfo> {
        // SAFETY: The live window and its nearest monitor are queried on the UI thread.
        info(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) })
    }

    pub(crate) fn refresh_interval(&self) -> Duration {
        if let Some((_, interval)) = self.messages.refresh.get() {
            return interval;
        }
        // SAFETY: The HWND is live on this thread. The cached handle is used only for equality.
        let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        let hz = monitor_info(monitor)
            .ok()
            .as_ref()
            .and_then(refresh_rate)
            .unwrap_or(60);
        let interval = Duration::from_secs_f64(1. / f64::from(hz));
        self.messages.refresh.set(Some((monitor, interval)));
        interval
    }
}
