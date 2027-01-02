//! Selects the window system and rendering backend for mounted Solor views.
use anyhow::Result;
use solor::{Assets, Render, Ui};

mod audio_outputs;
mod file_export;
mod file_picker;
mod logging;
#[cfg(feature = "notifications")]
mod notifications;
#[cfg(feature = "notifications")]
pub use notifications::{
    Notification, NotificationAction, NotificationCapabilities, NotificationCenter,
    NotificationCloseReason, NotificationEvent, NotificationOptions, NotificationPermission,
    NotificationScenario, NotificationSelection, NotificationSnooze,
};
mod resources;
mod sharing;
#[cfg(target_os = "macos")]
pub use solor_macos::MacWindowExt;
#[cfg(all(feature = "notifications", target_os = "windows"))]
pub use solor_windows::WindowsNotificationRegistration;
#[cfg(target_os = "windows")]
pub use solor_windows::{WindowsBackdrop, WindowsWindowExt};
#[cfg(feature = "tray")]
mod tray;
#[cfg(feature = "tray")]
pub use tray::{TrayEvent, TrayHandle, TrayOptions};

pub use audio_outputs::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};
pub use file_export::{export_file, pick_save_file};
pub use file_picker::{
    pick_directories, pick_directory, pick_directory_for_edit, pick_file, pick_file_for_edit,
    pick_files,
};
pub use logging::init_logging;
pub use resources::{observe_memory_trim, observe_thermal_state, resource_dir, thermal_state};
pub use sharing::{
    IncomingShares, ReceivedShare, ShareOptions, incoming_shares, open_file_with_system, share,
};
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use solor_android as __android;
pub use solor_macros::main;
#[cfg(all(
    feature = "tui",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub use solor_tui::{self as tui, GraphicsProtocol, Tui, run_tui};

/// Supplies missing system clipboard providers before mounting a windowless UI.
/// Wayland also supplies the primary selection and requires compositor data-control
/// support. Without a local desktop provider, the terminal host handles copies.
#[cfg(feature = "system-clipboard")]
pub fn attach_system_clipboard(ui: &mut Ui) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
        use solor_linux::WaylandClipboard;
        use std::rc::Rc;
        if !ui.clipboard().is_available() {
            ui.set_clipboard(Rc::new(WaylandClipboard::Regular));
        }
        if !ui.primary_selection().is_available() {
            ui.set_primary_selection(Rc::new(WaylandClipboard::Primary));
        }
    }
    #[cfg(target_os = "macos")]
    if !ui.clipboard().is_available() {
        ui.set_clipboard(std::rc::Rc::new(solor_macos::MacClipboard));
    }
    #[cfg(target_os = "ios")]
    if !ui.clipboard().is_available() {
        ui.set_clipboard(std::rc::Rc::new(solor_ios::IosClipboard));
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios")))]
    let _ = ui;
}

/// Bluetooth LE scanning and GATT connections.
#[cfg(all(target_os = "android", feature = "bluetooth-le"))]
pub use solor_android::bluetooth;

/// USB host devices and connections.
#[cfg(all(target_os = "android", feature = "usb-host"))]
pub use solor_android::usb;

/// Access to application-owned Android APIs and callbacks.
#[cfg(target_os = "android")]
pub mod android {
    pub use solor_android::{
        AppIconApply, NativeView, PermissionStatus, available_app_icons, current_app_icon, jni,
        native_view, on_save_state, permission_status, request_permissions, set_app_icon,
        take_saved_state, with_activity,
    };
}

/// Access to application-owned iOS and iPadOS APIs and callbacks.
#[cfg(target_os = "ios")]
pub mod ios {
    pub use solor_ios::{NativeView, native_view, on_save_state, take_saved_state};
}

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", target_os = "windows")),
    path = "unsupported.rs"
)]
mod system;

pub use solor::platform::{
    AnchorBounds, AppLifecycle, AppMenu, AppMenuAction, AppMenuItem, AppMenuPresentation,
    AppMenuRole, AppMenuSubmenu, AppMenuToggle, ApplicationSender, AudioOutput, AudioOutputKind,
    AudioOutputState, BackdropCapabilities, BackdropFallback, BackdropMaterial, BackdropRegion,
    BevelProfile, ColorScheme, DisplayInfo, DragSourceWindowPolicy, FileFilter, FilePickerOptions,
    FramePacing, FrameRates, FrameStats, FrameTiming, GpuMemoryPolicy, HapticFeedback,
    InsetHandling, JumpList, JumpListTask, MemoryTrimLevel, PendingContentSize, PickerOptions,
    PopupAdjustment, PopupAnchor, PopupOptions, Renderer, ResizeEdge, ScreenOrientation,
    SubmissionTiming, SurfaceRect, SystemBarAppearance, SystemBarStyle, SystemDragEnd,
    SystemDragEvent, SystemDragId, SystemDragOptions, SystemDragResponse, SystemDragSession,
    TaskbarOverlay, TaskbarProgress, ThermalState, ThumbnailButton, TitleBarControls,
    WindowBackground, WindowContentSize, WindowControl, WindowHandle, WindowInsets, WindowOptions,
    WindowPlacement, WindowState, WindowSubscription,
};
#[cfg(target_os = "linux")]
pub use solor_linux::{
    WaylandExtension, WaylandSurface, WaylandWindowExt, layer_shell, popup, session_lock,
};
#[cfg(feature = "gpu")]
pub use solor_render_gpu::{
    GpuAdapter, GpuCacheBudget, GpuCacheStats, GpuCanvasFrame, GpuFrame, GpuPaintExt,
    GpuRequirements, GpuStage, GpuTextureStats, GpuTiming, GpuWindowExt, WindowGpuContext,
    cached_gpu_canvas, gpu_canvas,
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use solor_web::{WebView, query_local_font_families, register_web_font};

/// Registers an embedded font before creating a UI and returns its first family.
/// On Web, also loads a regular face into the document for browser fallbacks.
pub async fn register_font(
    fonts: &mut solor::text::Fonts,
    bytes: Vec<u8>,
) -> Result<solor::SharedString> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        fonts
            .add_font_with_host(bytes, async |family, bytes| {
                solor_web::register_web_font(family, bytes)
                    .await
                    .map_err(|error| anyhow::anyhow!("register browser font: {error:?}"))
            })
            .await
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        Ok(fonts.add_font(bytes)?)
    }
}

/// Lists sorted, deduplicated font family names available from the host platform.
///
/// On Web, queries the browser's Local Font Access API (`window.queryLocalFonts()`, which may
/// require a user gesture and permission grant) and merges families registered in `document.fonts`.
/// On desktop and Android, enumerates the host's installed system fonts via [`solor::text::Fonts::system`].
/// To read families already loaded in an active [`solor::TextShaper`] without re-scanning system fonts,
/// prefer [`solor::TextShaper::font_families`].
pub async fn system_font_families() -> Result<Vec<solor::SharedString>> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::query_local_font_families().await
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android"
    ))]
    {
        Ok(solor::text::Fonts::system()
            .families()
            .into_iter()
            .map(solor::SharedString::from)
            .collect())
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "system font enumeration is unavailable on this target",
        )
        .into())
    }
}

/// Rasterizes an SVG document into a premultiplied RGBA8 [`solor::ImageAsset`] at `width × height`.
///
/// On Web, renders the SVG through the browser's native SVG engine (supporting `<text>` and
/// browser/web fonts) onto an offscreen canvas without PNG encoding.
/// On desktop and Android, rasterizes the SVG using [`solor::SvgAsset::rasterize`] (`usvg`/`resvg`,
/// which builds without embedded SVG `<text>` shaping).
pub async fn rasterize_svg(svg: &str, width: u32, height: u32) -> Result<solor::ImageAsset> {
    use std::io::{Error, ErrorKind};

    if svg.trim().is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "SVG source must not be empty").into());
    }
    if width == 0 || height == 0 {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "SVG raster dimensions must be positive",
        )
        .into());
    }

    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::rasterize_svg(svg, width, height).await
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android"
    ))]
    {
        solor::SvgAsset::from_bytes(svg.as_bytes())?.rasterize(width, height)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Err(Error::new(
            ErrorKind::Unsupported,
            "SVG rasterization is unavailable on this target",
        )
        .into())
    }
}

/// Runs a single window on desktop or Android, or mounts a view on the browser canvas.
///
/// The browser uses the title and background from `options`. The page controls
/// the size of the canvas. WebGPU initialization completes asynchronously.
pub fn run_window(options: WindowOptions<'_>, ui: Ui, root: impl Render) -> Result<()> {
    run_window_with(options, ui, |_| root)
}

/// Runs a single window and builds the root view with its window handle.
///
/// The handle controls the desktop window, Android view, or browser view
/// that owns the root. See [`run_window`] for browser behavior.
pub fn run_window_with<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<()> {
    current_platform()?.run_window_with(options, ui, root)
}

/// Reads the application's current foreground or background state on the UI thread.
///
/// Windows counts visible, non-minimized application windows on this UI thread,
/// even when covered. Android reports Activity visibility, macOS reports application
/// activation and occlusion, and Web reports document visibility. Keyboard focus
/// is independent. Hosts without lifecycle support return an unsupported error.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    #[cfg(target_os = "windows")]
    {
        solor_windows::app_lifecycle()
    }
    #[cfg(target_os = "android")]
    {
        solor_android::app_lifecycle()
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::app_lifecycle()
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::app_lifecycle()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::app_lifecycle()
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Receives subsequent application foreground and background transitions.
///
/// The callback runs on the UI thread, including when drawing has stopped.
/// Read the initial phase with [`app_lifecycle`].
/// Keep the subscription for as long as the callback is needed.
pub fn observe_app_lifecycle(
    listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "windows")]
    {
        solor_windows::observe_app_lifecycle(listener)
    }
    #[cfg(target_os = "android")]
    {
        solor_android::observe_app_lifecycle(listener)
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::observe_app_lifecycle(listener)
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::observe_app_lifecycle(listener)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::observe_app_lifecycle(listener)
    }
    #[cfg(not(any(
        target_os = "windows",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Replaces the application's Windows Jump List. Other platforms return Unsupported.
/// Tasks persist after exit and launch a new process with the supplied arguments.
pub async fn set_jump_list(list: JumpList) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        solor_windows::set_jump_list(list).await
    }
    #[cfg(not(target_os = "windows"))]
    {
        drop(list);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Reports an opened file to Windows Recent Documents or macOS `NSDocumentController`.
/// Other platforms return Unsupported. Visibility depends on file associations and user settings.
pub async fn add_recent_document(path: impl AsRef<std::path::Path>) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        solor_windows::add_recent_document(path.as_ref()).await
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::add_recent_document(path.as_ref())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        drop(path);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Asks the desktop file manager to select a local file or directory in its parent.
/// Success means the request was dispatched. Linux requires a FileManager1 service.
/// Hosts other than Windows, Linux and macOS return `Unsupported`.
pub async fn reveal_path(path: impl AsRef<std::path::Path>) -> Result<()> {
    system::reveal_path(path.as_ref()).await
}

/// Opens an absolute HTTP or HTTPS URL with the system handler on Linux, macOS,
/// Windows and Android, or in a new tab on Web. On Web, first poll during user activation.
/// Returns an error if the platform rejects the request.
pub async fn open_url(url: &str) -> Result<()> {
    use std::io::{Error, ErrorKind};

    let url = url::Url::parse(url).map_err(|error| Error::new(ErrorKind::InvalidInput, error))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::new(ErrorKind::InvalidInput, "expected an HTTP or HTTPS URL").into());
    }
    system::open_url(url.as_str()).await
}

/// Reads URLs delivered by the system to the current application window.
pub struct UrlRequests {
    #[cfg(target_os = "android")]
    inner: solor_android::UrlRequests,
    #[cfg(target_os = "ios")]
    inner: solor_ios::UrlRequests,
    #[cfg(target_os = "macos")]
    inner: solor_macos::UrlRequests,
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    _unavailable: std::convert::Infallible,
}

impl UrlRequests {
    /// Waits for the next URL in delivery order. Returns `None` when the window closes.
    pub async fn next(&mut self) -> Option<String> {
        #[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
        {
            self.inner.next().await
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
        match self._unavailable {}
    }
}

/// Opens the URL request reader from a UI task. One reader may be active per window.
///
/// Android, iOS and macOS deliver incoming URLs through this reader. Other platforms
/// return an unsupported error.
pub fn open_url_requests() -> Result<UrlRequests> {
    #[cfg(target_os = "android")]
    {
        Ok(UrlRequests {
            inner: solor_android::open_url_requests()?,
        })
    }
    #[cfg(target_os = "ios")]
    {
        Ok(UrlRequests {
            inner: solor_ios::open_url_requests()?,
        })
    }
    #[cfg(target_os = "macos")]
    {
        Ok(UrlRequests {
            inner: solor_macos::open_url_requests()?,
        })
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "URL open requests are unavailable on this platform",
        )
        .into())
    }
}

fn default_renderer() -> Renderer {
    if cfg!(all(
        feature = "gpu",
        any(
            target_os = "android",
            target_os = "ios",
            all(target_arch = "wasm32", target_os = "unknown")
        )
    )) {
        return Renderer::Gpu;
    }
    #[cfg(all(
        feature = "gpu",
        not(any(
            target_os = "android",
            target_os = "ios",
            all(target_arch = "wasm32", target_os = "unknown")
        ))
    ))]
    if std::env::var_os("SOLOR_RENDERER").as_deref() == Some(std::ffi::OsStr::new("gpu")) {
        return Renderer::Gpu;
    }
    Renderer::Cpu
}

/// Hosts application windows with the window system and renderer selected for this target.
pub struct SystemPlatform {
    host: system::Host,
    renderer: Renderer,
    assets: Option<Assets>,
}

/// Selects the platform for this process, including the browser for a Web build.
/// Returns an error on targets without a window implementation.
pub fn current_platform() -> Result<SystemPlatform> {
    Ok(SystemPlatform {
        renderer: default_renderer(),
        host: system::select()?,
        assets: None,
    })
}

/// A cloneable UI-thread handle for opening windows during setup or from event handlers.
/// Keeping a handle does not keep the event loop alive.
#[derive(Clone)]
pub struct Application {
    windows: system::Windows,
    renderer: Renderer,
    assets: Option<Assets>,
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn unsupported_popup<T>() -> Result<T> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "native popups are unavailable on this host",
    )
    .into())
}

impl Application {
    /// Lists desktop displays on macOS and Windows. Other hosts return `Unsupported`.
    pub fn displays(&self) -> Result<Vec<DisplayInfo>> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        return self.windows.displays();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }

    /// Returns the primary display in the current desktop configuration.
    pub fn primary_display(&self) -> Result<DisplayInfo> {
        self.displays()?
            .into_iter()
            .find(|d| d.primary)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound).into())
    }

    /// Delivers changed display snapshots on the UI thread. Use `displays()` for the initial state.
    pub fn observe_displays(
        &self,
        listener: impl FnMut(Vec<DisplayInfo>) + 'static,
    ) -> Result<WindowSubscription> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        return self.windows.observe_displays(listener);
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = listener;
            Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
        }
    }

    /// Sets the callback invoked when an individual window closes due to an error.
    /// The event loop also returns its first window error when it exits normally.
    pub fn on_window_error(
        &self,
        handler: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> Result<()> {
        self.windows.on_window_error(handler)
    }

    /// Delivers messages on the UI thread. Each sender keeps the application running.
    pub fn channel<T: Send + 'static>(
        &self,
        capacity: usize,
        receive: impl FnMut(&Application, T) + 'static,
    ) -> Result<ApplicationSender<T>> {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        {
            let app = self.clone();
            let mut receive = receive;
            self.windows
                .channel(capacity, move |_, msg| receive(&app, msg))
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (capacity, receive);
            match self.windows {}
        }
    }

    /// Mounts an independent view and opens a window on the current event loop.
    /// Returns an error if the application has exited or window creation fails.
    pub fn open_window(
        &self,
        options: WindowOptions<'_>,
        ui: Ui,
        root: impl Render,
    ) -> Result<WindowHandle> {
        self.open_window_with(options, ui, |_| root)
    }

    /// Builds the root with a handle to its own window, for use in UI callbacks.
    pub fn open_window_with<R: Render>(
        &self,
        options: WindowOptions<'_>,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        system::open_window(
            options.renderer.unwrap_or(self.renderer),
            &self.windows,
            options,
            configured_ui(ui, &self.assets),
            root,
        )
    }

    /// Builds one opaque lock view per output, using the host renderer and shared assets.
    /// The callback receives the Wayland output registry name and this session's lock handle.
    #[cfg(target_os = "linux")]
    pub fn lock_session<R: Render>(
        &self,
        mut build: impl FnMut(u32, &session_lock::SessionLock) -> Result<(Ui, R)> + 'static,
        notify: impl FnMut(session_lock::SessionLockState) + 'static,
    ) -> Result<session_lock::SessionLock> {
        let assets = self.assets.clone();
        system::lock_session(
            self.renderer,
            &self.windows,
            move |output, lock| {
                let (ui, root) = build(output, lock)?;
                Ok((configured_ui(ui, &assets), root))
            },
            notify,
        )
    }

    /// Opens an anchored popup, replacing the previous child of the same parent.
    /// Open a grabbing popup from its parent's pointer button, touch press/release or key press callback.
    /// Returns an unsupported-operation error on hosts without native popup support.
    pub fn open_popup<R: Render>(
        &self,
        options: PopupOptions,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (options, ui, root);
            unsupported_popup()
        }
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        system::open_popup(
            self.renderer,
            &self.windows,
            options,
            configured_ui(ui, &self.assets),
            root,
        )
    }

    /// Requests a new logical size for a mapped popup, keeping its anchor and edge adjustments.
    /// The host determines the final placement and size.
    pub fn resize_popup(&self, popup: &WindowHandle, size: solor::layout::Size) -> Result<()> {
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (popup, size);
            unsupported_popup()
        }
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        self.windows.resize_popup(popup, size)
    }

    /// Sets the popup's input rectangles in surface-local logical pixels.
    /// `None` accepts the entire surface and an empty slice passes all input through.
    pub fn set_popup_input_region(
        &self,
        popup: &WindowHandle,
        rects: Option<&[SurfaceRect]>,
    ) -> Result<()> {
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (popup, rects);
            unsupported_popup()
        }
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        self.windows.set_popup_input_region(popup, rects)
    }

    /// Starts an in-process native cross-window drag session from `source` while its primary
    /// pointer button is pressed.
    /// Returns an unsupported-operation error if the host cannot start a session.
    pub fn start_system_drag<R: Render>(
        &self,
        source: &WindowHandle,
        options: SystemDragOptions,
        icon: Option<(Ui, R)>,
        on_end: impl FnOnce(SystemDragEnd) + 'static,
    ) -> Result<SystemDragSession> {
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = (source, options, icon, on_end);
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "system drag is unavailable on this host",
            )
            .into())
        }
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        system::start_system_drag(
            &self.windows,
            source,
            options,
            icon.map(|(ui, root)| (configured_ui(ui, &self.assets), root)),
            on_end,
        )
    }

    /// Opens a Wayland layer surface alongside the application's other windows.
    /// The returned handle controls this surface from any thread.
    #[cfg(target_os = "linux")]
    pub fn open_layer_surface(
        &self,
        options: layer_shell::LayerShellOptions<'_>,
        ui: Ui,
        root: impl Render,
    ) -> Result<layer_shell::LayerSurfaceHandle> {
        self.open_layer_surface_with(options, ui, |_| root)
    }

    /// Builds the panel with its UI-thread window handle for anchoring native popups.
    #[cfg(target_os = "linux")]
    pub fn open_layer_surface_with<R: Render>(
        &self,
        options: layer_shell::LayerShellOptions<'_>,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<layer_shell::LayerSurfaceHandle> {
        let handle = match options.handle {
            Some(handle) => handle.clone(),
            None => layer_shell::LayerSurfaceHandle::new(true)?,
        };
        let options = layer_shell::LayerShellOptions {
            handle: Some(&handle),
            ..options
        };
        system::open_layer_surface(
            self.renderer,
            &self.windows,
            options,
            configured_ui(ui, &self.assets),
            root,
        )?;
        Ok(handle)
    }
}

fn configured_ui(ui: Ui, assets: &Option<Assets>) -> Ui {
    match assets {
        Some(assets) => ui.with_assets(assets.clone()),
        None => ui,
    }
}

impl SystemPlatform {
    /// Selects the default renderer for this host, overriding `SOLOR_RENDERER`.
    #[must_use]
    pub fn with_renderer(mut self, renderer: Renderer) -> Self {
        self.renderer = renderer;
        self
    }

    /// Configures the GPU device on startup and recovery. Desktop windows share a device.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn with_gpu_requirements(mut self, requirements: GpuRequirements) -> Self {
        self.host.set_gpu_requirements(requirements);
        self
    }

    /// Sets the allocation preference used when the first GPU window opens.
    /// This applies to desktop GPU renderers.
    #[must_use]
    pub fn with_gpu_memory_policy(mut self, policy: GpuMemoryPolicy) -> Self {
        self.host.set_gpu_memory_policy(policy);
        self
    }

    /// Sets the device-pixel budget per Wayland layer surface, popup, session-lock surface or drag icon.
    /// Pass `None` to allow any size supported by the shared-memory transport.
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn with_shell_cpu_pixel_budget(mut self, pixels: impl Into<Option<u64>>) -> Self {
        self.host.set_shell_cpu_pixel_budget(pixels.into());
        self
    }

    /// Supplies the shared resource pack for all windows and layer surfaces on this host.
    pub fn with_assets(mut self, source: impl Into<Assets>) -> Self {
        self.assets = Some(source.into());
        self
    }

    /// Calls the setup function once, then runs the windows together on the calling thread
    /// until all windows, tray items, application channels and session locks close.
    /// Use [`run_window`] or [`run_window_with`] for a single Android or browser view.
    pub fn run(&self, setup: impl FnOnce(Application) -> Result<()>) -> Result<()> {
        self.host.run(|windows| {
            setup(Application {
                windows,
                renderer: self.renderer,
                assets: self.assets.clone(),
            })
        })
    }

    /// Mounts the root and hands input, frame scheduling and presentation to the host.
    /// On desktop this runs the event loop until the window closes. On Web this
    /// returns after mounting the view and starting presentation setup.
    pub fn run_window(&self, options: WindowOptions<'_>, ui: Ui, root: impl Render) -> Result<()> {
        self.run_window_with(options, ui, |_| root)
    }

    /// Builds the root with a handle to the desktop window, Android view, or browser view.
    pub fn run_window_with<R: Render>(
        &self,
        options: WindowOptions<'_>,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<()> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            anyhow::ensure!(
                options.parent.is_none() && !options.modal,
                "Web windows cannot have a native parent or be modal"
            );
            let options = options.renderer(options.renderer.unwrap_or(self.renderer));
            let ui = configured_ui(ui, &self.assets);
            #[cfg(feature = "gpu")]
            let result = solor_web::run_with_gpu_requirements(
                options,
                ui,
                root,
                self.host.gpu_requirements.clone(),
            );
            #[cfg(not(feature = "gpu"))]
            let result = solor_web::run_web_with_options(options, ui, root);
            result.map_err(|error| anyhow::anyhow!("mounting the browser view: {error:?}"))
        }
        #[cfg(target_os = "android")]
        {
            anyhow::ensure!(
                options.parent.is_none() && !options.modal,
                "Android windows cannot have a native parent or be modal"
            );
            let renderer = options.renderer.unwrap_or(self.renderer);
            #[cfg(not(feature = "gpu"))]
            anyhow::ensure!(
                renderer != Renderer::Gpu,
                "GPU rendering requires enabling the `gpu` feature on `solor-platform`"
            );
            let options = options.renderer(renderer);
            let ui = configured_ui(ui, &self.assets);
            #[cfg(feature = "gpu")]
            let result = solor_android::run_with_gpu_requirements(
                options,
                ui,
                root,
                self.host.gpu_requirements.clone(),
            );
            #[cfg(not(feature = "gpu"))]
            let result = solor_android::run_window(options, ui, root);
            result
        }
        #[cfg(target_os = "ios")]
        {
            anyhow::ensure!(
                options.parent.is_none() && !options.modal,
                "iOS windows cannot have a native parent or be modal"
            );
            let renderer = options.renderer.unwrap_or(self.renderer);
            #[cfg(not(feature = "gpu"))]
            anyhow::ensure!(
                renderer != Renderer::Gpu,
                "GPU rendering requires enabling the `gpu` feature on `solor-platform`"
            );
            let options = options.renderer(renderer);
            let mut ui = configured_ui(ui, &self.assets);
            ui.set_system_font_provider(solor_ios::system_ui_font);
            #[cfg(feature = "gpu")]
            let result = solor_ios::run_with_gpu_requirements(
                options,
                ui,
                root,
                self.host.gpu_requirements.clone(),
            );
            #[cfg(not(feature = "gpu"))]
            let result = solor_ios::run_window(options, ui, root);
            result
        }
        #[cfg(not(any(
            target_os = "android",
            target_os = "ios",
            all(target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            self.run(|app| app.open_window_with(options, ui, root).map(drop))
        }
    }

    /// Runs a client-sized popup on the panel thread while the host dispatches its
    /// existing Wayland connection. The factory assigns the surface role before
    /// the first commit. Its return value releases the role on drop.
    #[cfg(target_os = "linux")]
    pub fn run_wayland_popup<R: 'static>(
        &self,
        connection: popup::Connection,
        control: &popup::PopupHandle,
        assign: impl FnOnce(&popup::WlSurface) -> Result<R>,
        ui: Ui,
        root: impl Render,
    ) -> Result<()> {
        self.host.run_popup(
            self.renderer,
            connection,
            control,
            assign,
            configured_ui(ui, &self.assets),
            root,
        )
    }

    /// Mounts a Wayland desktop panel or overlay on the compositor-selected output.
    /// Returns an error if the requested layer-shell protocol is unavailable.
    #[cfg(target_os = "linux")]
    pub fn run_layer_surface(
        &self,
        options: layer_shell::LayerShellOptions<'_>,
        ui: Ui,
        root: impl Render,
    ) -> Result<()> {
        self.run(|app| app.open_layer_surface(options, ui, root).map(drop))
    }
}
