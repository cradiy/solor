//! Mounts Solor UI on the Android main Looper and presents it to a SurfaceView.
#![cfg(target_os = "android")]

mod accessibility;
mod accessibility_model;
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio-routing")]
mod audio_outputs;
#[cfg(feature = "bluetooth-le")]
pub mod bluetooth;
mod bridge;
mod cursor;
mod documents;
mod file_drop;
mod ime;
mod ime_edit;
mod inbox;
#[cfg(feature = "sharing")]
mod incoming_share;
mod java_resource;
#[cfg(feature = "system-controls")]
mod media_notification;
mod mouse;
mod permissions;
mod resource_state;
mod services;
#[cfg(feature = "sharing")]
mod sharing;
mod surface;
mod url_requests;
#[cfg(feature = "usb-host")]
pub mod usb;
#[cfg(feature = "video")]
mod video_layers;
mod window_state;

use anyhow::{Context, Result, ensure};
use solor::{
    Render, Ui,
    layout::Size,
    platform::{
        HapticFeedback, InsetHandling, PlatformWindow, ScreenOrientation, SystemBarAppearance,
        WindowHandle, WindowInsets, WindowOptions, WindowState, WindowSubscription,
    },
    raster::RasterScale,
};
use solor_render_cpu::CpuRenderer;
#[cfg(not(feature = "video"))]
use solor_render_cpu::CpuWindow as AndroidWindow;
#[cfg(feature = "video")]
type AndroidWindow = solor::platform::UiWindow<video_layers::Renderer>;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use window_state::{LifecycleState, PresentationState};

#[cfg(feature = "audio")]
pub use audio::SystemAudioBackend;
#[cfg(feature = "video")]
pub use audio::SystemVideoBackend;
#[cfg(feature = "audio-routing")]
pub use audio_outputs::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};
pub use bridge::{initialize, jni};
pub use documents::{pick_directory, pick_file_for_edit, pick_files, pick_save_file};
#[cfg(feature = "sharing")]
pub use incoming_share::{IncomingShares, ReceivedShare, incoming_shares};
#[cfg(feature = "system-controls")]
pub use media_notification::MediaNotification;
pub use permissions::{PermissionStatus, permission_status, request_permissions};
pub use services::{
    app_lifecycle, observe_app_lifecycle, observe_memory_trim, observe_thermal_state, open_url,
    thermal_state, with_activity,
};
#[cfg(feature = "sharing")]
pub use sharing::{open_file_with_system, share};
pub use url_requests::{UrlRequests, open_url_requests};

/// Installs a Rust logger that writes to Android logcat with the `Solor` tag.
pub fn init_logging(level: log::LevelFilter) -> Result<(), log::SetLoggerError> {
    let config = android_logger::Config::default()
        .with_max_level(level)
        .with_tag("Solor")
        .format(|writer, record| write!(writer, "{}: {}", record.target(), record.args()));
    log::set_boxed_logger(Box::new(android_logger::AndroidLogger::new(config)))?;
    log::set_max_level(level);
    Ok(())
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")]
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

struct Session {
    ui: Option<AndroidWindow>,
    life: Rc<WindowLife>,
    surface: Option<surface::Surface>,
    needs_present: bool,
    ime_geometry_ready: bool,
    size: Size,
    scale: RasterScale,
    animation_origin: Option<i64>,
    mouse: mouse::Mouse,
    pointer_icon: cursor::PointerIcon,
    file_drop: file_drop::FileDrop,
    accessibility: accessibility::Accessibility,
    back_overlay_active: bool,
}

impl Session {
    fn attach(
        &mut self,
        surface: surface::Surface,
        width: i32,
        height: i32,
        density: f32,
    ) -> Result<()> {
        ensure!(
            width > 0 && height > 0 && density.is_finite() && density > 0.0,
            "invalid Android surface extent or density"
        );
        self.surface = Some(surface);
        self.needs_present = true;
        self.ime_geometry_ready = false;
        self.size = Size {
            width: solor::px(width as f32 / density),
            height: solor::px(height as f32 / density),
        };
        self.scale = RasterScale(f64::from(density));
        Ok(())
    }
}

struct WindowLife {
    open: Cell<bool>,
    state: PresentationState,
    lifecycle: LifecycleState,
    resources: resource_state::ResourceState,
    #[cfg(feature = "audio-routing")]
    audio_output_listeners: solor::platform::WindowListeners<()>,
    #[cfg(feature = "bluetooth-le")]
    bluetooth: bluetooth::Requests,
    #[cfg(feature = "usb-host")]
    usb: usb::Session,
    close_guard: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    pending_a11y_title: RefCell<Option<String>>,
    wake: Arc<bridge::WakeHost>,
    #[cfg(feature = "sharing")]
    shares: inbox::Inbox<Result<ReceivedShare>>,
    urls: inbox::Inbox<String>,
}

impl WindowLife {
    fn is_active(&self) -> bool {
        self.state.get().active
    }

    fn retire(&self) -> bool {
        if !self.open.replace(false) {
            return false;
        }
        self.state.clear();
        self.lifecycle.clear();
        self.resources.clear();
        #[cfg(feature = "audio-routing")]
        self.audio_output_listeners.clear();
        #[cfg(feature = "bluetooth-le")]
        self.bluetooth.close();
        #[cfg(feature = "usb-host")]
        self.usb.close();
        #[cfg(feature = "sharing")]
        self.shares.close();
        self.urls.close();
        true
    }
}

impl PlatformWindow for WindowLife {
    fn is_open(&self) -> bool {
        self.open.get()
    }
    fn state(&self) -> Option<WindowState> {
        self.is_open().then(|| self.state.get())
    }
    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.state.observe(listener)
    }
    fn insets(&self) -> Option<WindowInsets> {
        self.is_open().then(|| self.state.insets()).flatten()
    }
    fn observe_insets(&self, listener: Box<dyn FnMut(WindowInsets)>) -> WindowSubscription {
        self.state.observe_insets(listener)
    }
    fn prefers_reduced_motion(&self) -> bool {
        self.is_open() && self.state.prefers_reduced_motion()
    }
    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.state.observe_reduced_motion(listener)
    }
    fn color_scheme(&self) -> Option<solor::platform::ColorScheme> {
        self.state.color_scheme()
    }
    fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<solor::platform::ColorScheme>)>,
    ) -> WindowSubscription {
        self.state.observe_color_scheme(listener)
    }
    fn accent_color(&self) -> Option<solor::Rgba> {
        self.state.accent_color()
    }
    fn observe_accent_color(
        &self,
        listener: Box<dyn FnMut(Option<solor::Rgba>)>,
    ) -> WindowSubscription {
        self.state.observe_accent_color(listener)
    }
    fn set_title(&self, title: &str) -> std::io::Result<()> {
        *self.pending_a11y_title.borrow_mut() = Some(title.to_owned());
        self.wake.title(title).map_err(std::io::Error::other)
    }
    fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        self.wake.fullscreen(fullscreen)
    }
    fn set_system_bar_appearance(&self, appearance: SystemBarAppearance) -> std::io::Result<()> {
        self.wake.system_bar_appearance(appearance)
    }
    fn set_screen_orientation(&self, orientation: ScreenOrientation) -> std::io::Result<()> {
        self.wake.screen_orientation(orientation)
    }
    fn perform_haptic_feedback(&self, feedback: HapticFeedback) -> bool {
        self.is_open()
            && self.is_active()
            && self.wake.haptic_feedback(feedback).unwrap_or_else(|error| {
                log::warn!("{error:#}");
                false
            })
    }
    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        self.close_guard.replace(Some(handler));
        if let Err(error) = self
            .wake
            .with_view("register Android Back handling", |env, view| {
                env.call_method(view, "enableCloseGuard", "()V", &[])?;
                Ok(())
            })
        {
            log::error!("{error:#}");
        }
    }
    fn close(&self) {
        if self.retire() {
            self.wake.request();
        }
    }
}

/// Mounts the single rooted view for the current Android Activity.
pub fn run_window<R: Render>(
    options: WindowOptions<'_>,
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<()> {
    let life = SESSION.with_borrow(|session| {
        let session = session
            .as_ref()
            .context("Android window creation requires an active Solor Activity")?;
        ensure!(
            session.ui.is_none(),
            "one Solor window is supported per Android Activity"
        );
        Ok::<_, anyhow::Error>(session.life.clone())
    })?;
    if options.inset_handling == InsetHandling::Application {
        life.wake.use_application_insets()?;
        if let Some(insets) = life.state.insets() {
            life.state.set_insets(WindowInsets {
                consumed: Default::default(),
                ..insets
            });
            life.state.publish();
        }
    }
    life.wake
        .title(options.title)
        .context("setting Android Activity title")?;
    *life.pending_a11y_title.borrow_mut() = Some(options.title.to_owned());
    ui.set_clipboard(Rc::new(services::ActivityClipboard(Rc::downgrade(&life))));
    let platform: Rc<dyn PlatformWindow> = life.clone();
    let renderer = CpuRenderer::new(options.background, options.cpu_pixel_budget);
    #[cfg(feature = "video")]
    let renderer = video_layers::Renderer::new(renderer, life.wake.clone());
    let view = AndroidWindow::with_renderer(
        ui,
        root(WindowHandle::new(Rc::downgrade(&platform))),
        renderer,
    )?;
    SESSION.with_borrow_mut(|session| {
        let session = session
            .as_mut()
            .context("Solor Activity was closed during window setup")?;
        ensure!(
            session.ui.is_none(),
            "one Solor window is supported per Android Activity"
        );
        session.ui = Some(view);
        Ok(())
    })
}

fn elapsed(origin: &mut Option<i64>, time: i64) -> Duration {
    Duration::from_nanos(time.saturating_sub(*origin.get_or_insert(time)).max(0) as u64)
}
