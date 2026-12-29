//! Native calls stay on the window thread. Only the event handle crosses threads.
#![allow(unsafe_code)]

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, VecDeque},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    rc::{Rc, Weak},
    sync::Arc,
    task::{Wake, Waker},
    time::Duration,
};

use anyhow::{Result, ensure};
use solor::{
    Instant, ResizeEdge,
    layout::Size,
    platform::{WindowBackground, WindowControl, WindowEvent, WindowOptions, WindowState},
    pointer::{PinchPhase, PointerInput},
    px,
    raster::{Clip, DeviceSize, RasterFrame, RasterScale},
    style::Cursor,
    text::{CaretBounds, TextInputEvent},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow},
            Gdi::*,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateEventW, SetEvent},
        },
        UI::{
            HiDpi::*,
            Input::{
                Ime::{ISC_SHOWUICOMPOSITIONWINDOW, ImmAssociateContextEx},
                KeyboardAndMouse::*,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use crate::{ime::Ime, input::Input};
use windows::Win32::System::SystemServices::MK_LBUTTON;

mod appearance;
use appearance::Appearance;
mod content;
mod drag;
mod frame;
mod icon;
mod lock;
mod menu;
mod popup;
mod taskbar;
mod touchpad;
#[cfg(feature = "tray")]
mod tray;
#[cfg(feature = "tray")]
pub use tray::StatusNotifier;

const CLASS: *const u16 = w!("Solor.Window");

/// Returns the font family Windows uses for desktop icon titles.
pub fn system_ui_font() -> Option<String> {
    let mut font = LOGFONTW::default();
    // SAFETY: SPI_GETICONTITLELOGFONT writes one LOGFONTW into the supplied buffer.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETICONTITLELOGFONT,
            size_of::<LOGFONTW>() as u32,
            (&raw mut font).cast(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let name = font.lfFaceName.split(|&unit| unit == 0).next()?;
    String::from_utf16(name)
        .ok()
        .filter(|name| !name.is_empty())
}

struct Signal(OwnedHandle);

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // SAFETY: The Arc owns this auto-reset event throughout the call.
        unsafe {
            SetEvent(self.0.as_raw_handle());
        }
    }
}

pub(super) struct Pump {
    signal: Arc<Signal>,
    previous: DPI_AWARENESS_CONTEXT,
}

impl Pump {
    pub(super) fn new() -> io::Result<Self> {
        // SAFETY: No borrowed class data escapes registration. The window procedure
        // and the UTF-16 class name have static lifetime. The event is uniquely owned.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hIcon: icon::class_icon(instance),
                lpszClassName: CLASS,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(io::Error::last_os_error());
            }
            let handle = CreateEventW(null(), 0, 0, null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let signal = Arc::new(Signal(OwnedHandle::from_raw_handle(handle)));
            let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if previous.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { signal, previous })
        }
    }

    pub(super) fn waker(&self) -> Waker {
        self.signal.clone().into()
    }

    pub(super) fn dispatch(&self) -> bool {
        let mut msg = MSG::default();
        // SAFETY: Only dispatch complete messages removed from this thread's queue.
        unsafe {
            for _ in 0..64 {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT {
                    return false;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                // Start a native move before its release, and finish a drag before the next press.
                if matches!(
                    msg.message,
                    WM_POINTERDOWN
                        | WM_POINTERUP
                        | WM_LBUTTONDOWN
                        | WM_LBUTTONUP
                        | WM_LBUTTONDBLCLK
                        | WM_NCLBUTTONDOWN
                        | WM_NCLBUTTONDBLCLK
                ) || (msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize)
                {
                    break;
                }
                if (msg.message == WM_POINTERUPDATE
                    || (msg.message == WM_MOUSEMOVE && msg.wParam & MK_LBUTTON.0 as usize != 0))
                    && PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE) != 0
                    && matches!(msg.message, WM_LBUTTONUP | WM_POINTERUP)
                {
                    break;
                }
            }
        }
        true
    }

    pub(super) fn wait(&self, deadline: Option<Instant>) -> io::Result<()> {
        let timeout = deadline.map_or(u32::MAX, |at| {
            at.saturating_duration_since(Instant::now())
                .as_nanos()
                .div_ceil(1_000_000)
                .min(u128::from(u32::MAX - 1)) as u32
        });
        let handle = self.signal.0.as_raw_handle();
        // SAFETY: The wait borrows one live event and returns before its owner drops.
        if unsafe {
            MsgWaitForMultipleObjectsEx(1, &handle, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        } == WAIT_FAILED
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Pump {
    fn drop(&mut self) {
        // SAFETY: The pump is thread-affine and outlives its windows.
        unsafe {
            SetThreadDpiAwarenessContext(self.previous);
        }
    }
}

pub(super) enum Event {
    BeginDrag(solor::pointer::PointerId),
    Relative([f64; 2]),
    PointerLock(bool),
    RenderError(anyhow::Error),
    ThumbnailAction(String),
    MenuAction(String),
    Input(WindowEvent),
    DoubleClick(WindowEvent),
    Ime(u64, TextInputEvent),
    Files(solor::NodeId, Vec<std::path::PathBuf>),
    Close,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<HWND, Weak<Messages>>> = RefCell::default();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mapping {
    Initial,
    Mapped,
    Hidden,
}

#[derive(Clone, Copy)]
pub(super) enum Repaint {
    Full,
    Region(Clip),
}

struct Messages {
    accessibility: Option<crate::accessibility::Provider>,
    mapping: Cell<Mapping>,
    taskbar: taskbar::Taskbar,
    menu: RefCell<Option<menu::Menu>>,
    menu_attached: Cell<bool>,
    view: OnceCell<Weak<RefCell<dyn super::Mounted>>>,
    popup_region: RefCell<Option<solor::platform::popup_geometry::InputRegion>>,
    no_activate: bool,
    geometry_changed: Cell<bool>,
    refresh: Cell<Option<(HMONITOR, Duration)>>,
    custom_frame: Cell<bool>,
    moving: Cell<bool>,
    queue: RefCell<VecDeque<Event>>,
    repaint: Cell<Option<Repaint>>,
    appearance_dirty: Cell<bool>,
    restore: Cell<Option<frame::Restore>>,
    pending_fullscreen: Cell<Option<bool>>,
    refit: Cell<bool>,
    input: Input,
    touchpad: OnceCell<touchpad::Touchpad>,
    locked: Cell<bool>,
    want_lock: Cell<bool>,
    ime: Ime,
    min: Option<Size>,
    max: Option<Size>,
}

impl Messages {
    fn redraw_during_move(&self) {
        if !self.moving.get() {
            return;
        }
        let Some(view) = self.view.get().and_then(Weak::upgrade) else {
            return;
        };
        let Ok(mut view) = view.try_borrow_mut() else {
            return;
        };
        // Keep failures on the outer event loop, including panics at the FFI boundary.
        let waker = view.window().waker.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| view.update(&waker)));
        if let Err(error) =
            result.unwrap_or_else(|_| Err(anyhow::anyhow!("window resize panicked")))
        {
            self.moving.set(false);
            self.queue
                .borrow_mut()
                .push_front(Event::RenderError(error));
        }
    }

    fn window_control_at(&self, hwnd: HWND, lp: LPARAM) -> Option<WindowControl> {
        let view = self.view.get()?.upgrade()?;
        // A synchronous frame change can re-enter hit testing during view dispatch.
        let view = view.try_borrow().ok()?;
        view.window_control_at(Input::position(hwnd, lp, true)?)
    }
}

pub(super) struct NativeWindow {
    pub(super) hwnd: HWND,
    icon: Cell<Option<icon::Icon>>,
    pub(super) background: WindowBackground,
    bgra: Cell<Vec<[u8; 4]>>,
    pub(super) appearance: Cell<Appearance>,
    messages: Rc<Messages>,
    decorated_style: u32,
    content: Option<Box<content::ContentFit>>,
    start_minimized: Cell<bool>,
    pending_maximized: Cell<Option<bool>>,
}

fn initial_size(options: &WindowOptions<'_>) -> Result<Size> {
    // Fixed windows can skip WM_GETMINMAXINFO.
    let size = options.size;
    let min = options.min_size.unwrap_or_default();
    let max = options.max_size.unwrap_or(Size {
        width: px(f32::MAX),
        height: px(f32::MAX),
    });
    let valid = |s: Size| s.width.is_extent() && s.height.is_extent();
    ensure!(
        valid(size)
            && valid(min)
            && valid(max)
            && min.width <= max.width
            && min.height <= max.height,
        "invalid window size or bounds"
    );
    Ok(Size {
        width: size.width.max(min.width).min(max.width),
        height: size.height.max(min.height).min(max.height),
    })
}

fn decorated_style(options: &WindowOptions<'_>) -> u32 {
    let mut style = WS_OVERLAPPEDWINDOW;
    if !options.resizable
        || options.content_pixels.is_some()
        || (options.min_size.is_some() && options.min_size == options.max_size)
    {
        style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    }
    if options.modal {
        style &= !WS_MINIMIZEBOX;
    }
    style
}

fn wide_string(value: &str) -> io::Result<Vec<u16>> {
    if value.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(value.encode_utf16().chain([0]).collect())
}

fn outer_size(size: Size, dpi: u32, style: u32, ex: u32, menu: bool) -> Result<POINT> {
    let pixels = RasterScale(f64::from(dpi) / 96.).buffer_size(size)?;
    outer_pixels(pixels, dpi, style, ex, menu)
}

fn outer_pixels(pixels: DeviceSize, dpi: u32, style: u32, ex: u32, menu: bool) -> Result<POINT> {
    let mut rect = RECT {
        right: pixels.width.try_into()?,
        bottom: pixels.height.try_into()?,
        ..Default::default()
    };
    // SAFETY: Win32 writes only the supplied rectangle.
    if unsafe { AdjustWindowRectExForDpi(&mut rect, style, menu.into(), ex, dpi) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(POINT {
        x: rect
            .right
            .checked_sub(rect.left)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
        y: rect
            .bottom
            .checked_sub(rect.top)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?,
    })
}

impl NativeWindow {
    pub(super) fn new(
        options: &WindowOptions<'_>,
        direct_composition: bool,
        role: &crate::Role,
        wake: &Waker,
    ) -> Result<Self> {
        let title = wide_string(options.title)?;
        let taskbar = taskbar::Taskbar::new(options.skip_taskbar)?;
        let initial = initial_size(options)?;
        let content = content::ContentFit::new(options)?;
        let popup = match role {
            crate::Role::Window => None,
            crate::Role::Popup(p) => Some((p.options.grab, p.options.input_transparent)),
            crate::Role::DragIcon => Some((false, true)),
        };
        let decorated_style = if popup.is_some() {
            WS_POPUP
        } else {
            decorated_style(options)
        };
        let custom = !options.native_decorations;
        // Keep the native system menu and Snap styles. WM_NCCALCSIZE gives
        // the entire frame to the client when it draws its own decorations.
        let sizing_style = if custom { WS_POPUP } else { decorated_style };
        let mut ex = if options.always_on_top {
            WS_EX_TOPMOST
        } else {
            0
        };
        let no_activate = popup.is_some_and(|(grab, _)| !grab);
        if popup.is_some() {
            ex |= WS_EX_TOOLWINDOW;
        }
        if matches!(role, crate::Role::DragIcon) {
            ex |= WS_EX_TRANSPARENT;
        }
        if no_activate {
            ex |= WS_EX_NOACTIVATE;
        }
        if direct_composition {
            ex |= WS_EX_NOREDIRECTIONBITMAP;
        }
        // SAFETY: The class is registered by the pump. Creation copies the title;
        // no pointer to Rust state is passed through the native message queue.
        unsafe {
            let size = outer_size(initial, GetDpiForSystem(), sizing_style, ex, false)?;
            let hwnd = CreateWindowExW(
                ex,
                CLASS,
                title.as_ptr(),
                decorated_style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                size.x,
                size.y,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            ImmAssociateContextEx(hwnd, null_mut(), 0);
            let messages = Rc::new(Messages {
                accessibility: (!matches!(role, crate::Role::DragIcon))
                    .then(|| crate::accessibility::Provider::new(hwnd, options.title, wake)),
                mapping: Cell::new(Mapping::Initial),
                taskbar,
                menu: RefCell::default(),
                menu_attached: Cell::default(),
                view: OnceCell::new(),
                popup_region: RefCell::new(popup.map(|(_, transparent)| {
                    if transparent {
                        solor::platform::popup_geometry::InputRegion::Rects(Vec::new())
                    } else {
                        Default::default()
                    }
                })),
                no_activate,
                geometry_changed: Cell::default(),
                refresh: Cell::default(),
                custom_frame: Cell::new(custom),
                moving: Cell::new(false),
                queue: RefCell::default(),
                repaint: Cell::new(Some(Repaint::Full)),
                appearance_dirty: Cell::new(true),
                restore: Cell::default(),
                pending_fullscreen: Cell::default(),
                refit: Cell::new(false),
                input: Input::default(),
                touchpad: OnceCell::new(),
                locked: Cell::default(),
                want_lock: Cell::default(),
                ime: Ime::default(),
                min: options.min_size,
                max: options.max_size,
            });
            WINDOWS.with_borrow_mut(|all| all.insert(hwnd, Rc::downgrade(&messages)));
            if !matches!(popup, Some((_, true))) {
                match touchpad::Touchpad::new(hwnd, &messages, wake) {
                    Ok(pad) => _ = messages.touchpad.set(pad),
                    Err(error) => log::warn!("Could not enable touchpad gestures: {error}"),
                }
            }
            let window = Self {
                hwnd,
                icon: Cell::default(),
                background: options.background,
                bgra: Cell::default(),
                appearance: Cell::default(),
                messages,
                decorated_style,
                content,
                start_minimized: Cell::new(false),
                pending_maximized: Cell::new(None),
            };
            if options.icon.is_some() {
                window.set_icon(options.icon)?;
            }
            if !direct_composition && options.background == WindowBackground::Transparent {
                window.enable_gdi_alpha()?;
            }
            window.refresh_appearance();
            window.sync_corners();
            if window.content.is_some() {
                return Ok(window);
            }
            let actual = outer_size(initial, GetDpiForWindow(hwnd), sizing_style, ex, false)?;
            if SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                actual.x,
                actual.y,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            Ok(window)
        }
    }

    pub(super) fn accessibility(&self) -> Option<&crate::accessibility::Provider> {
        self.messages.accessibility.as_ref()
    }

    pub(super) fn attach_view(&self, view: Weak<RefCell<dyn super::Mounted>>) {
        let _ = self.messages.view.set(view);
    }

    pub(super) fn window_handle(&self) -> Option<raw_window_handle::WindowHandle<'_>> {
        let hwnd = std::num::NonZeroIsize::new(self.hwnd as isize)?;
        let raw = raw_window_handle::Win32WindowHandle::new(hwnd);
        // SAFETY: NativeWindow owns the HWND on this thread until Drop. The
        // borrowed handle cannot outlive this reference, even on logical close.
        Some(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }

    pub(super) fn refresh_interval(&self) -> Duration {
        if let Some((_, interval)) = self.messages.refresh.get() {
            return interval;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: Both buffers include their sizes. GetMonitorInfoW supplies
        // the terminated display name for the current monitor.
        let (monitor, hz) = unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let hz = if GetMonitorInfoW(monitor, &mut info.monitorInfo) != 0
                && EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode)
                    != 0
                && mode.dmDisplayFrequency > 1
            {
                mode.dmDisplayFrequency
            } else {
                60
            };
            (monitor, hz)
        };
        let interval = Duration::from_secs_f64(1. / f64::from(hz));
        self.messages.refresh.set(Some((monitor, interval)));
        interval
    }

    pub(super) fn pending(&self) -> bool {
        !self.messages.queue.borrow().is_empty()
            || self.messages.appearance_dirty.get()
            || ((self.messages.repaint.get().is_some()
                || self.messages.pending_fullscreen.get().is_some())
                && self.can_present())
    }

    pub(super) fn enqueue(&self, event: Event) {
        if matches!(event, Event::BeginDrag(_)) {
            self.messages.queue.borrow_mut().push_front(event);
        } else {
            self.messages.queue.borrow_mut().push_back(event);
        }
    }

    pub(super) fn next_event(&self) -> Option<Event> {
        self.messages.queue.borrow_mut().pop_front()
    }

    pub(super) fn take_repaint(&self) -> Option<Repaint> {
        self.messages.repaint.take()
    }

    pub(super) fn cursor(&self, cursor: Cursor) {
        self.messages.input.cursor(cursor, self.pointer_locked());
    }

    pub(super) fn ime_session(&self, session: Option<u64>) -> Option<u64> {
        self.messages.ime.sync(self.hwnd, session)
    }

    pub(super) fn ime_caret(&self, bounds: Option<CaretBounds>) {
        self.messages.ime.caret(self.hwnd, bounds);
    }

    pub(super) fn awaiting_first_show(&self) -> bool {
        self.messages.mapping.get() == Mapping::Initial
    }

    pub(super) fn mapped(&self) -> bool {
        self.messages.mapping.get() == Mapping::Mapped
    }

    pub(super) fn geometry_changed(&self) -> bool {
        self.messages.geometry_changed.take()
    }

    pub(super) fn show(&self) {
        if self.messages.mapping.replace(Mapping::Mapped) == Mapping::Hidden {
            self.reveal_if_hidden();
            // A quick hide/show can retain the button without a second TaskbarButtonCreated.
            if let Err(error) = self.messages.taskbar.restore(self.hwnd) {
                log::error!("Failed to restore taskbar button: {error}");
            }
            return;
        }
        let command = if self.messages.no_activate {
            SW_SHOWNOACTIVATE
        } else if self.start_minimized.take() {
            SW_SHOWMINNOACTIVE
        } else if !self.fullscreen() && self.pending_maximized.take() == Some(true) {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOWNORMAL
        };
        self.show_as(command);
    }

    pub(super) fn hide(&self) {
        self.messages.mapping.set(Mapping::Hidden);
        self.show_as(SW_HIDE);
    }

    fn show_as(&self, command: SHOW_WINDOW_CMD) {
        // SAFETY: The UI thread owns this live HWND. No queue borrow spans
        // the synchronous size and focus messages dispatched by ShowWindow.
        unsafe { ShowWindow(self.hwnd, command) };
    }

    pub(super) fn minimize(&self) {
        if self.awaiting_first_show() {
            self.start_minimized.set(true);
        } else if self.can_present() {
            self.show_as(SW_MINIMIZE);
        }
    }

    pub(super) fn set_maximized(&self, maximized: bool) {
        self.pending_maximized.set(Some(maximized));
        self.sync_maximized();
    }

    pub(super) fn sync_maximized(&self) {
        let Some(maximized) = self.pending_maximized.get() else {
            return;
        };
        // ShowWindow would restore a minimized window or reveal a hidden owned window.
        if self.fullscreen() || !self.can_present() {
            return;
        }
        self.pending_maximized.set(None);
        if self.state().maximized != maximized {
            self.show_as(if maximized { SW_MAXIMIZE } else { SW_RESTORE });
        }
    }

    pub(super) fn set_owner(&self, parent: Option<&Self>) -> io::Result<()> {
        let owner = parent.map_or(null_mut(), |w| w.hwnd);
        // SAFETY: These are live top-level windows on the same UI thread.
        // GWLP_HWNDPARENT changes ownership without converting to WS_CHILD.
        unsafe {
            SetLastError(ERROR_SUCCESS);
            if SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, owner as _) == 0
                && GetLastError() != ERROR_SUCCESS
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub(super) fn detach_owner(&self) {
        if let Err(error) = self.set_owner(None) {
            log::error!("Failed to detach owned window: {error}");
        }
    }

    fn visible(&self) -> bool {
        // SAFETY: Only queries the owned handle.
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }

    pub(super) fn can_present(&self) -> bool {
        // Windows hides owned windows when their owner is minimized, without
        // marking the owned windows themselves as iconic.
        self.visible() && !self.minimized()
    }

    pub(super) fn reveal_if_hidden(&self) {
        if !self.visible() {
            self.show_as(SW_SHOWNA);
        }
    }

    pub(super) fn foreground(&self) -> bool {
        // SAFETY: Only compare the current foreground handle with the live HWND.
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    pub(super) fn set_enabled(&self, enabled: bool) {
        // SAFETY: EnableWindow can dispatch focus and capture loss synchronously.
        // No event queue or child list borrow is held across the call.
        unsafe { EnableWindow(self.hwnd, enabled.into()) };
        if !enabled {
            self.messages.cancel_touchpad();
            // Discard undispatched gestures as a unit, but finish a pinch
            // whose Start already reached the view.
            let mut pending_start = false;
            let mut queue = self.messages.queue.borrow_mut();
            queue.retain(|event| match event {
                Event::Input(WindowEvent::Pointer(PointerInput::Pinch { phase, .. })) => {
                    match phase {
                        PinchPhase::Start => {
                            pending_start = true;
                            false
                        }
                        PinchPhase::Update => false,
                        PinchPhase::End | PinchPhase::Cancel => !std::mem::take(&mut pending_start),
                    }
                }
                Event::Input(WindowEvent::Pointer(PointerInput::Cancel(id))) => {
                    *id != crate::input::MOUSE
                }
                Event::PointerLock(false)
                | Event::Input(
                    WindowEvent::KeyboardFocus(false)
                    | WindowEvent::FileDropHover { hovered: false, .. },
                ) => true,
                _ => false,
            });
            queue.push_back(Event::Input(WindowEvent::Pointer(PointerInput::Cancel(
                crate::input::MOUSE,
            ))));
        }
    }

    pub(super) fn restore_if_minimized(&self) {
        if self.minimized() {
            self.show_as(SW_RESTORE);
        }
    }

    pub(super) fn activate(&self) {
        self.restore_if_minimized();
        // SAFETY: The window is live and owned by this thread.
        unsafe { SetForegroundWindow(self.hwnd) };
    }

    pub(super) fn set_title(&self, title: &str) -> io::Result<()> {
        let wide = wide_string(title)?;
        // SAFETY: The terminated string lives until the synchronous call returns.
        if unsafe { SetWindowTextW(self.hwnd, wide.as_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if let Some(provider) = self.accessibility() {
            provider.set_title(title);
        }
        Ok(())
    }

    fn minimized(&self) -> bool {
        // SAFETY: This only queries the owned handle.
        unsafe { IsIconic(self.hwnd) != 0 }
    }

    pub(super) fn client_decorations(&self) -> bool {
        !self.fullscreen() && self.messages.custom_frame.get()
    }

    pub(super) fn state(&self) -> WindowState {
        // SAFETY: These only query the current thread and its window.
        unsafe {
            WindowState {
                active: GetActiveWindow() == self.hwnd,
                maximized: !self.fullscreen() && IsZoomed(self.hwnd) != 0,
                fullscreen: self.fullscreen(),
            }
        }
    }

    pub(super) fn resizable(&self) -> bool {
        self.decorated_style & WS_THICKFRAME != 0
    }

    pub(super) fn control_enabled(&self, control: WindowControl) -> bool {
        match control {
            WindowControl::Minimize => self.decorated_style & WS_MINIMIZEBOX != 0,
            WindowControl::ToggleMaximize => self.decorated_style & WS_MAXIMIZEBOX != 0,
            WindowControl::Resize(_) => self.resizable(),
            _ => true,
        }
    }

    pub(super) fn control(&self, control: WindowControl) {
        if !self.control_enabled(control) {
            return;
        }
        let hwnd = self.hwnd;
        // SAFETY: The system may re-enter the procedure. No message queue
        // borrow is held across these calls, including the modal sizing loop.
        unsafe {
            match control {
                WindowControl::Minimize => self.minimize(),
                _ if self.fullscreen() => {}
                WindowControl::ToggleMaximize => self.set_maximized(!self.state().maximized),
                WindowControl::ToggleDecorations => {
                    let custom = !self.messages.custom_frame.get();
                    self.messages.custom_frame.set(custom);
                    self.sync_corners();
                    if let Err(error) = self.sync_menu_bar() {
                        log::error!("Failed to update window menu: {error}");
                    }
                    if let Err(error) = frame::refresh(hwnd) {
                        log::error!("Failed to update window decorations: {error}");
                    }
                    self.messages.refit.set(true);
                }
                WindowControl::Drag | WindowControl::Resize(_) => {
                    let hit = match control {
                        WindowControl::Resize(edge) => match edge {
                            ResizeEdge::Top => HTTOP,
                            ResizeEdge::TopRight => HTTOPRIGHT,
                            ResizeEdge::Right => HTRIGHT,
                            ResizeEdge::BottomRight => HTBOTTOMRIGHT,
                            ResizeEdge::Bottom => HTBOTTOM,
                            ResizeEdge::BottomLeft => HTBOTTOMLEFT,
                            ResizeEdge::Left => HTLEFT,
                            ResizeEdge::TopLeft => HTTOPLEFT,
                        },
                        WindowControl::Drag => HTCAPTION,
                        _ => return,
                    };
                    // A quick click may already have released capture while pumping messages.
                    if GetCapture() != hwnd {
                        return;
                    }
                    ReleaseCapture();
                    // The application already dispatched the press. Enter the
                    // native move loop without routing it back through Input.
                    DefWindowProcW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        hit as usize,
                        GetMessagePos() as isize,
                    );
                }
                _ => {}
            }
        }
    }

    pub(super) fn dimensions(&self) -> Result<Option<(Size, RasterScale)>> {
        let mut rect = RECT::default();
        // SAFETY: The destination is a writable rectangle and HWND is live.
        unsafe {
            if GetClientRect(self.hwnd, &mut rect) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            if rect.right <= 0 || rect.bottom <= 0 {
                return Ok(None);
            }
            let scale = RasterScale(f64::from(GetDpiForWindow(self.hwnd)) / 96.);
            let size = Size {
                width: px((f64::from(rect.right) / scale.0) as f32),
                height: px((f64::from(rect.bottom) / scale.0) as f32),
            };
            Ok(Some((size, scale)))
        }
    }

    fn enable_gdi_alpha(&self) -> Result<()> {
        // A region outside the client area enables DWM alpha composition without blurring the desktop.
        // SAFETY: DWM borrows the region for the call. We own and release it on both paths.
        unsafe {
            let region = CreateRectRgn(-1, -1, 0, 0);
            ensure!(
                !region.is_null(),
                "cannot create the window composition region"
            );
            let settings = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: 1,
                hRgnBlur: region,
                ..Default::default()
            };
            let result = DwmEnableBlurBehindWindow(self.hwnd, &settings);
            DeleteObject(region);
            windows_core::HRESULT(result).ok()?;
        }
        Ok(())
    }

    pub(super) fn present(
        &self,
        mut frame: RasterFrame<'_>,
        expected: DeviceSize,
        repaint: Option<Repaint>,
    ) -> Result<bool> {
        frame.validate(expected)?;
        let canvas = Clip::canvas(expected);
        let rects = match repaint {
            Some(Repaint::Full) => std::slice::from_ref(&canvas),
            Some(Repaint::Region(region)) => {
                frame.damage.include(region.intersect(canvas));
                frame.damage.rects()
            }
            None => frame.damage.rects(),
        };
        if rects.is_empty() || canvas.empty() {
            return Ok(false);
        }
        ensure!(
            expected.width.max(expected.height) <= i32::MAX as u32,
            "frame dimensions exceed GDI coordinate range"
        );
        let pixels = frame.rgba.as_chunks::<4>().0;
        let stride = expected.width as usize;
        let transparent = self.background == WindowBackground::Transparent;
        let mut header = BITMAPV4HEADER {
            bV4Size: size_of::<BITMAPV4HEADER>() as u32,
            bV4Planes: 1,
            bV4BitCount: 32,
            ..Default::default()
        };
        if !transparent {
            header.bV4V4Compression = BI_BITFIELDS;
            header.bV4RedMask = 0xff;
            header.bV4GreenMask = 0xff00;
            header.bV4BlueMask = 0xff0000;
        }
        // SAFETY: This thread owns the HWND and releases the DC after all synchronous uploads.
        let dc = unsafe { GetDC(self.hwnd) };
        ensure!(!dc.is_null(), "cannot acquire the window device context");
        let mut upload = |x, y, width: usize, data: &[[u8; 4]]| {
            let row_pixels = if transparent { width } else { stride };
            header.bV4Width = row_pixels as i32;
            let rows = (data.len() / row_pixels) as u32;
            header.bV4Height = -(rows as i32);
            // SAFETY: The DIB describes whole source rows. Only opaque frames
            // retain their original stride, so their source starts at x.
            // Frame validation bounds the rectangle within the borrowed pixels.
            unsafe {
                SetDIBitsToDevice(
                    dc,
                    x,
                    y,
                    width as u32,
                    rows,
                    if transparent { 0 } else { x },
                    0,
                    0,
                    rows,
                    data.as_ptr().cast(),
                    (&raw const header).cast(),
                    DIB_RGB_COLORS,
                ) != 0
            }
        };
        let ok = if transparent {
            let mut strip = self.bgra.take();
            let uploaded = bgra_regions(rects).all(|rect| {
                let left = rect.left as usize;
                let width = (rect.right - rect.left) as usize;
                let top = rect.top as usize;
                let bottom = rect.bottom as usize;
                // GDI's bitfield conversion drops alpha. Pack only the damaged
                // columns into a reusable strip of premultiplied BGRA pixels.
                const STRIP_PIXELS: usize = 64 * 1024;
                let rows = (STRIP_PIXELS / width).max(1);
                strip.clear();
                strip.reserve_exact(width * rows.min(bottom - top));
                (top..bottom).step_by(rows).all(|y| {
                    strip.clear();
                    for row in y..(y + rows).min(bottom) {
                        let start = row * stride + left;
                        strip.extend(
                            pixels[start..start + width]
                                .iter()
                                .map(|&[r, g, b, a]| [b, g, r, a]),
                        );
                    }
                    upload(left as i32, y as i32, width, &strip)
                })
            });
            self.bgra.set(strip);
            uploaded
        } else {
            rects.iter().all(|rect| {
                upload(
                    rect.left as i32,
                    rect.top as i32,
                    (rect.right - rect.left) as usize,
                    &pixels[rect.top as usize * stride..rect.bottom as usize * stride],
                )
            })
        };
        // SAFETY: This is the DC acquired above on the same thread.
        unsafe {
            ReleaseDC(self.hwnd, dc);
        }
        ensure!(ok, "GDI failed to present the window");
        Ok(true)
    }
}

fn bgra_regions(rects: &[Clip]) -> impl Iterator<Item = Clip> {
    // Packing a small gap into a BGRA strip can cost less than a separate GDI upload.
    const GAP_PIXELS: i64 = 16 * 1024;
    let area = |r: Clip| (r.right - r.left) * (r.bottom - r.top);
    let mut remaining = rects.iter().copied().peekable();
    std::iter::from_fn(move || {
        let mut rect = remaining.next()?;
        while let Some(&next) = remaining.peek() {
            let merged = rect.union(next);
            if area(merged) - area(rect) - area(next) > GAP_PIXELS {
                break;
            }
            rect = merged;
            remaining.next();
        }
        Some(rect)
    })
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        if let Some(pad) = self.messages.touchpad.get() {
            pad.detach(self.hwnd);
        }
        self.messages.unlock(self.hwnd);
        WINDOWS.with_borrow_mut(|all| all.remove(&self.hwnd));
        self.release_menu();
        // SAFETY: Exactly one owner destroys the HWND on its creating thread.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let messages = WINDOWS.with_borrow(|all| all.get(&hwnd).and_then(Weak::upgrade));
    #[cfg(feature = "tray")]
    if messages.is_none() && tray::dispatch(hwnd, msg, wp, lp) {
        return 0;
    }
    // SAFETY: Win32 supplies the matching live HWND and message-specific
    // arguments. Pointer-valued parameters are used only during this call.
    unsafe {
        if let Some(m) = messages {
            if matches!(msg, WM_SHOWWINDOW | WM_SIZE | WM_WINDOWPOSCHANGED) {
                crate::lifecycle::visibility_changed();
            }
            if matches!(
                msg,
                WM_MOVE | WM_SIZE | WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE
            ) {
                m.geometry_changed.set(true);
                if let Some((monitor, _)) = m.refresh.get()
                    && (matches!(msg, WM_DISPLAYCHANGE | WM_SETTINGCHANGE)
                        || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor)
                {
                    m.refresh.set(None);
                }
            }
            if matches!(msg, WM_SIZE | WM_DPICHANGED | WM_SETTINGCHANGE) {
                m.input.invalidate_wheel_step();
            }
            if msg == WM_KILLFOCUS
                || (msg == WM_SHOWWINDOW && wp == 0)
                || (msg == WM_SIZE && wp == SIZE_MINIMIZED as usize)
            {
                m.unlock(hwnd);
                m.cancel_touchpad();
            }
            let send_ime =
                |session, event| m.queue.borrow_mut().push_back(Event::Ime(session, event));
            match msg {
                DM_POINTERHITTEST if m.mapping.get() == Mapping::Mapped && !m.locked.get() => {
                    if let Some(pad) = m.touchpad.get() {
                        pad.contact(wp as u16 as u32);
                    }
                }
                WM_CANCELMODE => m.cancel_touchpad(),
                WM_GETOBJECT => {
                    if let Some(result) = m
                        .accessibility
                        .as_ref()
                        .and_then(|provider| provider.object(wp, lp))
                    {
                        return result;
                    }
                }
                _ if msg == m.taskbar.created_message => {
                    if let Err(error) = m.taskbar.created(hwnd) {
                        log::error!("Failed to configure taskbar button: {error}");
                    }
                    return 0;
                }
                WM_SETCURSOR if m.locked.get() => {
                    SetCursor(null_mut());
                    return 1;
                }
                WM_INPUT if m.locked.get() => m.raw_mouse(lp),
                WM_MENUCOMMAND => {
                    if m.mapping.get() == Mapping::Mapped
                        && IsWindowEnabled(hwnd) != 0
                        && let Some(menu) = m.menu.borrow().as_ref()
                        && let Some(id) = menu.action(lp as HMENU, wp)
                    {
                        m.queue.borrow_mut().push_back(Event::MenuAction(id));
                    }
                    return 0;
                }
                WM_COMMAND if (wp >> 16) as u32 == windows::Win32::UI::Shell::THBN_CLICKED => {
                    if m.mapping.get() == Mapping::Mapped
                        && IsWindowEnabled(hwnd) != 0
                        && let Some(id) = m.taskbar.action(wp as u16)
                    {
                        m.queue.borrow_mut().push_back(Event::ThumbnailAction(id));
                    }
                    return 0;
                }
                WM_NCCALCSIZE if m.custom_frame.get() => {
                    if m.restore.get().is_none() && IsZoomed(hwnd) != 0 && lp != 0 {
                        // Windows extends a maximized frame beyond the work area.
                        // Both forms of WM_NCCALCSIZE start with the proposed RECT.
                        let rect = lp as *mut RECT;
                        let outer = *rect;
                        let result = DefWindowProcW(hwnd, msg, wp, lp);
                        (*rect).top = outer.top + (outer.bottom - (*rect).bottom);
                        return result;
                    }
                    return 0;
                }
                WM_NCMOUSEMOVE..=WM_NCMBUTTONDBLCLK if !m.custom_frame.get() => {}
                WM_NCRBUTTONUP if wp as u32 == HTCAPTION && m.restore.get().is_none() => {
                    frame::show_system_menu(hwnd, lp);
                    return 0;
                }
                WM_NCHITTEST if m.popup_region.borrow().is_some() => {
                    let point = Input::position(hwnd, lp, true);
                    return if m
                        .popup_region
                        .borrow()
                        .as_ref()
                        .is_some_and(|r| point.is_some_and(|p| r.contains(p)))
                    {
                        HTCLIENT as _
                    } else {
                        HTTRANSPARENT as _
                    };
                }
                WM_ACTIVATEAPP
                    if wp == 0 && !m.no_activate && m.popup_region.borrow().is_some() =>
                {
                    m.queue.borrow_mut().push_back(Event::Close);
                }
                WM_KEYDOWN
                    if wp == VK_ESCAPE as usize
                        && !m.no_activate
                        && m.popup_region.borrow().is_some()
                        && !m.ime.composing() =>
                {
                    m.queue.borrow_mut().push_back(Event::Close);
                    return 0;
                }
                WM_NCHITTEST if m.custom_frame.get() && m.restore.get().is_none() => {
                    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                    if style & WS_THICKFRAME != 0
                        && let Some(hit) = frame::resize_hit(hwnd, lp)
                    {
                        return hit as _;
                    }
                    return match m.window_control_at(hwnd, lp) {
                        Some(WindowControl::Drag) => HTCAPTION,
                        Some(WindowControl::ToggleMaximize) if style & WS_MAXIMIZEBOX != 0 => {
                            HTMAXBUTTON
                        }
                        _ => HTCLIENT,
                    } as _;
                }
                WM_IME_SETCONTEXT => {
                    return DefWindowProcW(
                        hwnd,
                        msg,
                        wp,
                        lp & !(ISC_SHOWUICOMPOSITIONWINDOW as isize),
                    );
                }
                WM_IME_STARTCOMPOSITION => {
                    m.ime.start(hwnd);
                    return 0;
                }
                WM_IME_COMPOSITION => {
                    m.ime.composition(hwnd, lp as u32, send_ime);
                    return 0;
                }
                WM_IME_ENDCOMPOSITION => {
                    m.ime.end(send_ime);
                    return 0;
                }
                WM_CLOSE => {
                    m.queue.borrow_mut().push_back(Event::Close);
                    return 0;
                }
                WM_PAINT => {
                    let mut rect = RECT::default();
                    if GetUpdateRect(hwnd, &mut rect, 0) != 0 {
                        ValidateRect(hwnd, &rect);
                        let region = Clip {
                            left: rect.left.into(),
                            top: rect.top.into(),
                            right: rect.right.into(),
                            bottom: rect.bottom.into(),
                        };
                        m.repaint.set(Some(match m.repaint.get() {
                            Some(Repaint::Full) => Repaint::Full,
                            Some(Repaint::Region(old)) => Repaint::Region(old.union(region)),
                            None => Repaint::Region(region),
                        }));
                    }
                    m.redraw_during_move();
                    return 0;
                }
                WM_SIZE => m.repaint.set(Some(Repaint::Full)),
                WM_SHOWWINDOW if wp != 0 => {
                    // DefWindowProc would reopen a dialog hidden by the app
                    // while its owner was minimized.
                    if lp == SW_PARENTOPENING as isize && m.mapping.get() != Mapping::Mapped {
                        return 0;
                    }
                    m.repaint.set(Some(Repaint::Full));
                }
                WM_ENTERSIZEMOVE => m.moving.set(true),
                WM_EXITSIZEMOVE => {
                    m.moving.set(false);
                    m.refit.set(true);
                    m.repaint.set(Some(Repaint::Full));
                }
                WM_SETTINGCHANGE
                | WM_THEMECHANGED
                | WM_SYSCOLORCHANGE
                | WM_DWMCOLORIZATIONCOLORCHANGED => {
                    m.appearance_dirty.set(true);
                    if msg == WM_SETTINGCHANGE {
                        m.refit.set(true);
                    }
                }
                WM_DPICHANGED | WM_DISPLAYCHANGE if m.restore.get().is_some() => {
                    if m.pending_fullscreen.get().is_none() {
                        m.pending_fullscreen.set(Some(true));
                    }
                    m.repaint.set(Some(Repaint::Full));
                    return 0;
                }
                WM_DISPLAYCHANGE => m.refit.set(true),
                WM_DPICHANGED if lp != 0 => {
                    m.refit.set(true);
                    let rect = *(lp as *const RECT);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        rect.left,
                        rect.top,
                        rect.right - rect.left,
                        rect.bottom - rect.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    m.repaint.set(Some(Repaint::Full));
                    return 0;
                }
                WM_GETMINMAXINFO if lp != 0 && m.restore.get().is_none() => {
                    let dpi = GetDpiForWindow(hwnd);
                    let style = if m.custom_frame.get() {
                        WS_POPUP
                    } else {
                        GetWindowLongW(hwnd, GWL_STYLE) as u32
                    };
                    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                    let menu = !GetMenu(hwnd).is_null();
                    let limits = lp as *mut MINMAXINFO;
                    if let Some(min) = m.min
                        && let Ok(p) = outer_size(min, dpi, style, ex, menu)
                    {
                        (*limits).ptMinTrackSize = p;
                    }
                    if let Some(max) = m.max
                        && let Ok(p) = outer_size(max, dpi, style, ex, menu)
                    {
                        (*limits).ptMaxTrackSize = p;
                    }
                    return 0;
                }
                _ => {
                    // CS_DBLCLKS replaces the second press, including on ordinary controls.
                    let press = match msg {
                        WM_LBUTTONDBLCLK => WM_LBUTTONDOWN,
                        WM_RBUTTONDBLCLK => WM_RBUTTONDOWN,
                        WM_MBUTTONDBLCLK => WM_MBUTTONDOWN,
                        WM_XBUTTONDBLCLK => WM_XBUTTONDOWN,
                        _ => msg,
                    };
                    if let Some(result) = m.input.message(hwnd, press, wp, lp, |event| {
                        m.queue.borrow_mut().push_back(
                            if matches!(msg, WM_LBUTTONDBLCLK | WM_NCLBUTTONDBLCLK) {
                                Event::DoubleClick(event)
                            } else {
                                Event::Input(event)
                            },
                        );
                    }) {
                        return result;
                    }
                }
            }
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
