//! Mounts Solor UI on the Android main Looper and presents it to a SurfaceView.
#![cfg(target_os = "android")]

mod accessibility;
mod accessibility_model;
mod app_icon;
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
#[cfg(feature = "gpu")]
mod gpu;
mod ime;
mod ime_edit;
mod inbox;
#[cfg(feature = "sharing")]
mod incoming_share;
mod java_resource;
#[cfg(feature = "system-controls")]
mod media_notification;
mod mouse;
mod native_view;
#[cfg(feature = "notifications")]
mod notifications;
#[cfg(feature = "notifications")]
pub use notifications::NotificationCenter;
mod permissions;
mod resource_state;
mod saved_state;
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
    Render, Ui, ViewFrame,
    layout::Size,
    platform::{
        FrameStats, GpuMemoryPolicy, HapticFeedback, InsetHandling, PlatformWindow, Presentation,
        Renderer, ScreenOrientation, SystemBarAppearance, ViewRenderer, WindowHandle, WindowInsets,
        WindowOptions, WindowState, WindowSubscription,
    },
    raster::RasterScale,
};
use solor_render_cpu::CpuRenderer;
type AndroidWindow = solor::platform::UiWindow<AndroidRenderer>;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use window_state::{LifecycleState, PresentationState};

pub use app_icon::{AppIconApply, available_app_icons, current_app_icon, set_app_icon};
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
pub use native_view::{NativeView, native_view};
pub use permissions::{PermissionStatus, permission_status, request_permissions};
pub use saved_state::{on_save_state, take_saved_state};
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

pub(crate) struct AndroidPresentation;

pub(crate) enum AndroidFrame {
    Ready { animate: bool, submitted: bool },
    Retry,
    Skipped { animate: bool },
}

impl Presentation for AndroidPresentation {
    type Frame<'a> = AndroidFrame;
}

enum Backend {
    Cpu {
        renderer: Box<CpuRenderer>,
        surface: Option<surface::Surface>,
        needs_present: bool,
    },
    #[cfg(feature = "gpu")]
    Gpu(Box<gpu::GpuPresenter>),
}

pub(crate) struct AndroidRenderer {
    backend: Backend,
    surface_size: Size,
    #[cfg(feature = "video")]
    video: video_layers::VideoLayerSync,
}

impl AndroidRenderer {
    pub(crate) fn has_surface(&self) -> bool {
        match &self.backend {
            Backend::Cpu { surface, .. } => surface.is_some(),
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.has_surface(),
        }
    }

    pub(crate) fn attach_surface(&mut self, native: surface::Surface) -> Result<()> {
        match &mut self.backend {
            Backend::Cpu {
                surface,
                needs_present,
                ..
            } => {
                *surface = Some(native);
                *needs_present = true;
                Ok(())
            }
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.attach_surface(native),
        }
    }

    pub(crate) fn detach_surface(&mut self) {
        match &mut self.backend {
            Backend::Cpu {
                surface,
                needs_present,
                ..
            } => {
                *surface = None;
                *needs_present = false;
            }
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.detach_surface(),
        }
    }
}

impl ViewRenderer for AndroidRenderer {
    type Target = AndroidPresentation;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        match &self.backend {
            Backend::Cpu { renderer, .. } => renderer.has_svg_raster(raster, mask),
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu
                .fills
                .try_borrow()
                .is_ok_and(|r| r.has_svg_raster(raster, mask)),
        }
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        _viewport: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<AndroidFrame> {
        #[cfg(feature = "video")]
        let mut frame = frame;
        #[cfg(feature = "video")]
        {
            let mode = match &self.backend {
                Backend::Cpu { .. } => video_layers::CutoutMode::CpuUnderlay,
                #[cfg(feature = "gpu")]
                Backend::Gpu(gpu) => {
                    if gpu.supports_underlay_cutout() {
                        video_layers::CutoutMode::GpuDestinationOut
                    } else {
                        video_layers::CutoutMode::ReadbackOnly
                    }
                }
            };
            self.video.prepare(&mut frame, _viewport, scale, mode)?;
        }
        // The keyboard changes the layout viewport without resizing the swapchain.
        let size = self.surface_size;
        match &mut self.backend {
            Backend::Cpu {
                renderer,
                surface,
                needs_present,
            } => {
                let animate = frame.requests_animation_frame();
                let raster = renderer.render(frame, size, scale, reset || *needs_present)?;
                let Some(surface) = surface.as_ref() else {
                    return Ok(AndroidFrame::Skipped { animate });
                };
                let submitted = *needs_present || !raster.damage.is_empty();
                if submitted && !surface.submit(&raster)? {
                    return Ok(AndroidFrame::Retry);
                }
                *needs_present = false;
                Ok(AndroidFrame::Ready { animate, submitted })
            }
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.render(frame, size, scale, reset),
        }
    }

    fn trim_idle(&mut self) {
        match &mut self.backend {
            Backend::Cpu { renderer, .. } => renderer.trim_idle(),
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.trim_idle(),
        }
    }

    fn trim_hidden(&mut self) {
        match &mut self.backend {
            Backend::Cpu { renderer, .. } => renderer.trim_hidden(),
            #[cfg(feature = "gpu")]
            Backend::Gpu(gpu) => gpu.trim_hidden(),
        }
    }
}

struct Session {
    ui: Option<AndroidWindow>,
    life: Rc<WindowLife>,
    pending_surface: Option<(surface::Surface, Size)>,
    ime_geometry_ready: bool,
    scale: RasterScale,
    animation_origin: Option<i64>,
    mouse: mouse::Mouse,
    pointer_icon: cursor::PointerIcon,
    file_drop: file_drop::FileDrop,
    accessibility: accessibility::Accessibility,
    back_enabled: bool,
}

impl Session {
    fn has_surface(&self) -> bool {
        self.pending_surface.is_some()
            || self
                .ui
                .as_ref()
                .is_some_and(|ui| ui.renderer().has_surface())
    }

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
        self.ime_geometry_ready = false;
        let size = Size {
            width: solor::px(width as f32 / density),
            height: solor::px(height as f32 / density),
        };
        self.scale = RasterScale(f64::from(density));
        if let Some(ui) = &mut self.ui {
            self.pending_surface = None;
            ui.renderer_mut().surface_size = size;
            ui.renderer_mut().attach_surface(surface)?;
        } else {
            self.pending_surface = Some((surface, size));
        }
        self.life.schedule.reset_deadline();
        Ok(())
    }

    fn detach_surface(&mut self) {
        self.pending_surface = None;
        self.ime_geometry_ready = false;
        if let Some(ui) = &mut self.ui {
            ui.renderer_mut().detach_surface();
        }
    }
}

struct WindowLife {
    pub(crate) schedule: solor::platform::FrameSchedule,
    rendered: Cell<u64>,
    submitted: Cell<u64>,
    text_shaper: std::cell::OnceCell<solor::TextShaper>,
    #[cfg(feature = "gpu")]
    gpu_hooks: std::cell::OnceCell<std::rc::Weak<solor_render_gpu::GpuRenderHooks>>,
    open: Cell<bool>,
    state: PresentationState,
    lifecycle: LifecycleState,
    resources: resource_state::ResourceState,
    saved_state: saved_state::Providers,
    native_views: native_view::Slots,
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
    #[cfg(feature = "notifications")]
    notifications: notifications::Channels,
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
        self.native_views.borrow_mut().clear();
        #[cfg(feature = "audio-routing")]
        self.audio_output_listeners.clear();
        #[cfg(feature = "bluetooth-le")]
        self.bluetooth.close();
        #[cfg(feature = "usb-host")]
        self.usb.close();
        #[cfg(feature = "sharing")]
        self.shares.close();
        self.urls.close();
        #[cfg(feature = "notifications")]
        self.notifications.close();
        true
    }
}

impl PlatformWindow for WindowLife {
    fn frame_schedule(&self) -> Option<&solor::platform::FrameSchedule> {
        Some(&self.schedule)
    }

    fn frame_stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            sampled_at: solor::Instant::now(),
            rendered: self.rendered.get(),
            submitted: self.submitted.get(),
            presented: None,
        })
    }

    fn request_redraw(&self) {
        self.wake.request();
    }

    #[cfg(feature = "gpu")]
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.gpu_hooks.get()?.upgrade()?)
    }

    fn text_shaper(&self) -> Option<solor::TextShaper> {
        self.text_shaper.get().cloned()
    }

    fn attach_text_shaper(&self, shaper: solor::TextShaper) {
        let _ = self.text_shaper.set(shaper);
    }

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
    fn animation_scale(&self) -> f32 {
        self.state.animation_scale()
    }
    fn observe_animation_scale(&self, listener: Box<dyn FnMut(f32)>) -> WindowSubscription {
        self.state.observe_animation_scale(listener)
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
    fn set_soft_keyboard_visible(&self, visible: bool) -> std::io::Result<()> {
        self.wake.set_soft_keyboard_visible(visible)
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
        self.wake.request();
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
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<()> {
    mount_window(
        options,
        ui,
        root,
        #[cfg(feature = "gpu")]
        None,
    )
}

/// Mounts the Activity with Vulkan requirements retained across device recovery.
#[cfg(feature = "gpu")]
pub fn run_with_gpu_requirements<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    requirements: Option<solor_render_gpu::GpuRequirements>,
) -> Result<()> {
    mount_window(options, ui, root, requirements)
}

fn mount_window<R: Render>(
    options: WindowOptions<'_>,
    mut ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    #[cfg(feature = "gpu")] requirements: Option<solor_render_gpu::GpuRequirements>,
) -> Result<()> {
    let (life, pending_surface) = SESSION.with_borrow_mut(|session| {
        let session = session
            .as_mut()
            .context("Android window creation requires an active Solor Activity")?;
        ensure!(
            session.ui.is_none(),
            "one Solor window is supported per Android Activity"
        );
        Ok::<_, anyhow::Error>((session.life.clone(), session.pending_surface.take()))
    })?;
    let (pending_surface, surface_size) = pending_surface.unzip();
    let surface_size = surface_size.unwrap_or_default();
    life.schedule.set(options.frame_pacing);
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
    let host = life.wake.clone();
    ui.set_font_scaler(move |size| host.scaled_font_size(size))?;
    let _ = life.text_shaper.set(ui.text_shaper());
    let platform: Rc<dyn PlatformWindow> = life.clone();
    let requested = options.renderer.unwrap_or(if cfg!(feature = "gpu") {
        Renderer::Gpu
    } else {
        Renderer::Cpu
    });
    let cpu_renderer = || {
        Box::new(
            CpuRenderer::new(options.background, options.cpu_pixel_budget).with_half_pixel_text(),
        )
    };
    let backend = match requested {
        Renderer::Gpu => {
            #[cfg(feature = "gpu")]
            {
                let require_gpu = requirements.as_ref().is_some_and(|r| r.requires_gpu());
                let prefer_transparent = cfg!(feature = "video");
                if let Some(surface) = pending_surface {
                    let window = WindowHandle::new(Rc::downgrade(&platform));
                    let hooks =
                        solor_render_gpu::GpuRenderHooks::new(move || window.request_redraw());
                    match gpu::GpuPresenter::new(
                        std::task::Waker::from(life.wake.clone()),
                        hooks.clone(),
                        surface,
                        options.background,
                        prefer_transparent,
                        GpuMemoryPolicy::MemoryUsage,
                        requirements,
                    ) {
                        Ok(presenter) => {
                            life.gpu_hooks.get_or_init(|| Rc::downgrade(&hooks));
                            Backend::Gpu(Box::new(presenter))
                        }
                        Err((error, surface)) if require_gpu => {
                            SESSION.with_borrow_mut(|session| {
                                if let Some(session) = session {
                                    session.pending_surface = Some((surface, surface_size));
                                }
                            });
                            return Err(error);
                        }
                        Err((error, surface)) => {
                            log::warn!(
                                "Android GPU initialization failed, falling back to CPU renderer: {error:#}"
                            );
                            Backend::Cpu {
                                renderer: cpu_renderer(),
                                surface: Some(surface),
                                needs_present: true,
                            }
                        }
                    }
                } else {
                    ensure!(!require_gpu, "required GPU has no active Android surface");
                    log::warn!(
                        "Android GPU requested without an active Surface; falling back to CPU renderer"
                    );
                    Backend::Cpu {
                        renderer: cpu_renderer(),
                        surface: None,
                        needs_present: true,
                    }
                }
            }
            #[cfg(not(feature = "gpu"))]
            {
                let _ = pending_surface;
                let _ = GpuMemoryPolicy::MemoryUsage;
                anyhow::bail!(
                    "GPU rendering requires enabling the `gpu` feature on `solor-android`"
                );
            }
        }
        Renderer::Cpu => Backend::Cpu {
            renderer: cpu_renderer(),
            surface: pending_surface,
            needs_present: true,
        },
    };
    let renderer = AndroidRenderer {
        backend,
        surface_size,
        #[cfg(feature = "video")]
        video: video_layers::VideoLayerSync::new(life.wake.clone()),
    };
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
