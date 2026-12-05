//! Selects the window system and rendering backend for mounted Solor views.
use anyhow::Result;
use solor::{Assets, Render, Ui};
use solor_io::{FileHandle, LocationHandle};

mod audio_outputs;
mod file_export;
mod logging;
mod resources;
mod sharing;

pub use audio_outputs::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};
pub use file_export::{export_file, pick_save_file};
pub use logging::init_logging;
pub use resources::{observe_memory_trim, observe_thermal_state, thermal_state};
pub use sharing::{
    IncomingShares, ReceivedShare, ShareOptions, incoming_shares, open_file_with_system, share,
};
#[cfg(target_os = "android")]
#[doc(hidden)]
pub use solor_android as __android;
pub use solor_macros::main;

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
        PermissionStatus, jni, permission_status, request_permissions, with_activity,
    };
}

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    path = "unsupported.rs"
)]
mod system;

pub use solor::platform::{
    AppLifecycle, AudioOutput, AudioOutputKind, AudioOutputState, FileFilter, FilePickerOptions,
    GpuMemoryPolicy, HapticFeedback, InsetHandling, MemoryTrimLevel, PendingContentSize, Renderer,
    ResizeEdge, ScreenOrientation, SurfaceRect, SystemBarAppearance, SystemBarStyle, ThermalState,
    WindowBackground, WindowContentSize, WindowControl, WindowHandle, WindowInsets, WindowOptions,
    WindowState, WindowSubscription,
};
#[cfg(target_os = "linux")]
pub use solor_linux::{ApplicationSender, WaylandWindowExt, layer_shell, popup, session_lock};
#[cfg(target_os = "macos")]
pub use solor_macos::ApplicationSender;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use solor_web::{WebView, register_web_font};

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
/// Android reports the state of the Solor Activity. Other hosts return an
/// unsupported error.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    #[cfg(target_os = "android")]
    {
        solor_android::app_lifecycle()
    }
    #[cfg(not(target_os = "android"))]
    {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Receives subsequent application foreground and background transitions.
///
/// The callback runs on the UI thread, including when drawing has stopped.
/// Keep the subscription for as long as the callback is needed.
pub fn observe_app_lifecycle(
    listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    #[cfg(target_os = "android")]
    {
        solor_android::observe_app_lifecycle(listener)
    }
    #[cfg(not(target_os = "android"))]
    {
        drop(listener);
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
    }
}

/// Opens an absolute HTTP or HTTPS URL with the system handler on desktop and
/// Android, or in a new tab on Web. On Web, first poll during user activation.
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
    #[cfg(not(target_os = "android"))]
    _unavailable: std::convert::Infallible,
}

impl UrlRequests {
    /// Waits for the next URL in delivery order. Returns `None` when the window closes.
    pub async fn next(&mut self) -> Option<String> {
        #[cfg(target_os = "android")]
        {
            self.inner.next().await
        }
        #[cfg(not(target_os = "android"))]
        match self._unavailable {}
    }
}

/// Opens the URL request reader from a UI task. One reader may be active per window.
///
/// Android delivers deep links through this reader. Other platforms return an
/// unsupported error.
pub fn open_url_requests() -> Result<UrlRequests> {
    #[cfg(target_os = "android")]
    {
        Ok(UrlRequests {
            inner: solor_android::open_url_requests()?,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "URL open requests are unavailable on this platform",
        )
        .into())
    }
}

/// Opens the system file picker from a UI task. Cancelling returns `None`.
pub async fn pick_path(options: FilePickerOptions) -> Result<Option<std::path::PathBuf>> {
    Ok(system::select_files(options, false).await?.pop())
}

/// Opens the system file picker for multiple files or directories. Cancelling returns an empty list.
pub async fn pick_paths(options: FilePickerOptions) -> Result<Vec<std::path::PathBuf>> {
    system::select_files(options, true).await
}

/// Chooses one file as a handle. Cancelling returns `None`.
pub async fn pick_file(options: FilePickerOptions) -> Result<Option<FileHandle>> {
    Ok(select_file_handles(options, false).await?.pop())
}

/// Chooses an existing file for in-place editing. Cancelling returns `None`.
///
/// On Web, first poll during user activation. The browser must support
/// writable file selection and grant write access. A later save can still fail.
/// On Android, poll on the UI thread. The selected document needs a write
/// grant and provider support for in-place writes.
pub async fn pick_file_for_edit(options: FilePickerOptions) -> Result<Option<FileHandle>> {
    anyhow::ensure!(!options.directories, "editing requires a file picker");
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        let filters = options
            .filters
            .into_iter()
            .map(|filter| (filter.name, filter.extensions))
            .collect::<Vec<_>>();
        solor_io::web::pick_file_for_edit(&filters).await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_file_for_edit(options).await
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        pick_file(options).await
    }
}

/// Chooses files as handles. Cancelling returns an empty list.
pub async fn pick_files(options: FilePickerOptions) -> Result<Vec<FileHandle>> {
    select_file_handles(options, true).await
}

async fn select_file_handles(
    options: FilePickerOptions,
    multiple: bool,
) -> Result<Vec<FileHandle>> {
    anyhow::ensure!(!options.directories, "file handles require a file picker");
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        let accept = options
            .filters
            .into_iter()
            .flat_map(|filter| filter.extensions)
            .map(|extension| format!(".{extension}"))
            .collect::<Vec<_>>()
            .join(",");
        solor_io::web::pick_files(multiple, &accept).await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_files(options, multiple).await
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Ok(system::select_files(options, multiple)
            .await?
            .into_iter()
            .map(FileHandle::from_path)
            .collect())
    }
}

/// Chooses one directory. Cancelling returns `None`.
/// On Web, first poll during user activation. The handle is read-only.
/// On Android, poll on the UI thread to select a read-only document tree.
pub async fn pick_directory(mut options: FilePickerOptions) -> Result<Option<LocationHandle>> {
    options.directories = true;
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        solor_io::web::pick_directory().await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_directory(options, false).await
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Ok(pick_path(options)
            .await?
            .map(|path| LocationHandle::from_path(path, solor_io::IoExecutor::default())))
    }
}

/// Chooses a directory for in-place editing. Cancelling returns `None`.
///
/// On Web, first poll during user activation and grant read/write access in the
/// browser picker. A subsequent operation can still fail if permission changes.
/// On Android, poll on the UI thread. The document tree needs a write grant.
pub async fn pick_directory_for_edit(
    mut options: FilePickerOptions,
) -> Result<Option<LocationHandle>> {
    options.directories = true;
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        solor_io::web::pick_directory_for_edit().await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_directory(options, true).await
    }
    #[cfg(not(any(
        target_os = "android",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        pick_directory(options).await
    }
}

fn default_renderer() -> Renderer {
    if cfg!(all(
        feature = "gpu",
        target_arch = "wasm32",
        target_os = "unknown"
    )) {
        return Renderer::Gpu;
    }
    #[cfg(all(
        feature = "gpu",
        not(all(target_arch = "wasm32", target_os = "unknown"))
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

impl Application {
    /// Sets the callback invoked when an individual window closes due to an error.
    /// The event loop also returns its first window error when it exits normally.
    pub fn on_window_error(
        &self,
        handler: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> Result<()> {
        self.windows.on_window_error(handler)
    }

    /// Delivers messages on the UI thread. Each sender keeps the application running.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn channel<T: Send + 'static>(
        &self,
        capacity: usize,
        mut receive: impl FnMut(&Application, T) + 'static,
    ) -> Result<ApplicationSender<T>> {
        let app = self.clone();
        self.windows
            .channel(capacity, move |_, msg| receive(&app, msg))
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

    /// Opens an XDG popup, replacing the previous child of the same parent.
    /// Open a grabbing popup from its parent's pointer button, touch press/release or key press callback.
    #[cfg(target_os = "linux")]
    pub fn open_popup<R: Render>(
        &self,
        options: popup::PopupOptions,
        ui: Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<WindowHandle> {
        system::open_popup(
            self.renderer,
            &self.windows,
            options,
            configured_ui(ui, &self.assets),
            root,
        )
    }

    /// Requests a new logical size for a mapped popup, keeping its anchor and edge adjustments.
    /// Requires xdg-shell v3. The compositor determines the final placement and size.
    #[cfg(target_os = "linux")]
    pub fn resize_popup(&self, popup: &WindowHandle, size: solor::layout::Size) -> Result<()> {
        self.windows.resize_popup(popup, size)
    }

    /// Sets the popup's input rectangles in surface-local logical pixels.
    /// `None` accepts the entire surface and an empty slice passes all input through.
    #[cfg(target_os = "linux")]
    pub fn set_popup_input_region(
        &self,
        popup: &WindowHandle,
        rects: Option<&[SurfaceRect]>,
    ) -> Result<()> {
        self.windows.set_popup_input_region(popup, rects)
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

    /// Sets the allocation preference used when the first GPU window opens.
    /// This applies to desktop GPU renderers.
    #[must_use]
    pub fn with_gpu_memory_policy(mut self, policy: GpuMemoryPolicy) -> Self {
        self.host.set_gpu_memory_policy(policy);
        self
    }

    /// Supplies the shared resource pack for all windows and layer surfaces on this host.
    pub fn with_assets(mut self, source: impl Into<Assets>) -> Self {
        self.assets = Some(source.into());
        self
    }

    /// Calls the setup function once, then runs the windows together on the calling thread
    /// until all windows, application channels and session locks close.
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
            solor_web::run_web_with_options(
                options.renderer(options.renderer.unwrap_or(self.renderer)),
                configured_ui(ui, &self.assets),
                root,
            )
            .map_err(|error| anyhow::anyhow!("mounting the browser view: {error:?}"))
        }
        #[cfg(target_os = "android")]
        {
            anyhow::ensure!(
                options.parent.is_none() && !options.modal,
                "Android windows cannot have a native parent or be modal"
            );
            anyhow::ensure!(
                options.renderer.unwrap_or(self.renderer) == Renderer::Cpu,
                "the Android host currently supports the CPU renderer"
            );
            solor_android::run_window(options, configured_ui(ui, &self.assets), root)
        }
        #[cfg(not(any(
            target_os = "android",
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
