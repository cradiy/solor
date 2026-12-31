//! Window lifecycle and input shared by platform implementations.
mod app_menu;
mod backdrop;
#[doc(hidden)]
pub mod channel;
pub use channel::ApplicationSender;
mod drag;
#[cfg(any(target_os = "linux", target_os = "android", target_os = "windows"))]
#[doc(hidden)]
pub mod evdev;
mod file_picker;
mod jump_list;
mod listeners;
mod mounted;
mod navigation;
mod notifications;
mod popup;
#[doc(hidden)]
pub mod popup_geometry;
mod timing;
pub use timing::{FrameTiming, SubmissionTimer, SubmissionTiming};
mod tray;
pub use app_menu::{
    AppMenu, AppMenuAction, AppMenuItem, AppMenuPresentation, AppMenuRole, AppMenuSubmenu,
    AppMenuToggle,
};
pub use backdrop::{
    BackdropCapabilities, BackdropFallback, BackdropMaterial, BackdropRegion, BevelProfile,
};
pub use drag::{
    DragSourceWindowPolicy, FileDrag, PlatformDragSession, SystemDragEnd, SystemDragEvent,
    SystemDragId, SystemDragOptions, SystemDragResponse, SystemDragSession,
};
pub use file_picker::{FileFilter, FilePickerOptions, PickerOptions};
pub use jump_list::{JumpList, JumpListTask};
#[doc(hidden)]
pub use listeners::WindowListeners;
pub use mounted::{FrameToken, UiWindow, ViewRenderer};
pub use notifications::{
    Notification, NotificationAction, NotificationCapabilities, NotificationCloseReason,
    NotificationEvent, NotificationOptions, NotificationPermission, NotificationScenario,
    NotificationSelection, NotificationSnooze,
};
pub use popup::{PopupAdjustment, PopupAnchor, PopupOptions};
pub use tray::{TrayEvent, TrayOptions};

use crate::{
    Instant, Pixels,
    layout::{Edges, Origin, Size},
    pointer::PointerInput,
    px,
    raster::{DeviceSize, RasterScale},
};
use anyhow::Result;
use std::rc::{Rc, Weak};

/// A rectangle in surface-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceRect {
    /// Top-left corner relative to the surface.
    pub origin: Origin,
    /// Nonnegative width and height.
    pub size: Size,
}

/// Logical geometry for placing a rectangular host view over a mounted anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorBounds {
    /// Full border box, including the part outside a scrolling ancestor.
    pub bounds: SurfaceRect,
    /// Intersection with rectangular ancestor clips, before window clipping.
    pub visible: SurfaceRect,
}

/// The visible portion of a focused editor and its scrollable edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputScrollBounds {
    /// Visible editing bounds in logical window coordinates.
    pub bounds: SurfaceRect,
    /// The left edge clips part of the text.
    pub left: bool,
    /// The right edge clips part of the text.
    pub right: bool,
    /// The upper viewport edge clips part of the text.
    pub above: bool,
    /// The lower viewport edge clips part of the text.
    pub below: bool,
}

impl SurfaceRect {
    /// Creates a rectangle with the given offset and extent in logical pixels.
    pub const fn new(x: Pixels, y: Pixels, width: Pixels, height: Pixels) -> Self {
        Self {
            origin: Origin { x, y },
            size: Size { width, height },
        }
    }

    pub(crate) fn contains(self, p: Origin) -> bool {
        let x = p.x - self.origin.x;
        let y = p.y - self.origin.y;
        x.is_extent() && y.is_extent() && x < self.size.width && y < self.size.height
    }
}

/// A desktop display. Bounds use signed physical pixels in the virtual desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    /// Host-supplied identifier. Recheck it after a display is disconnected.
    pub id: String,
    /// Display label for selectors. Different displays can share a label.
    pub name: String,
    /// Whether this is the primary desktop display.
    pub primary: bool,
    /// Full display rectangle, including reserved space.
    pub bounds: crate::raster::Clip,
    /// Desktop area excluding reserved space such as the taskbar.
    pub work_area: crate::raster::Clip,
    /// Physical pixels per logical pixel.
    pub scale_factor: f64,
    /// Nominal refresh rate when available.
    pub refresh_rate_hz: Option<u32>,
}

/// Restorable top-level layout. Maximizing or entering fullscreen preserves normal bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowPlacement {
    /// Target display identifier from [DisplayInfo].
    pub display_id: String,
    /// Outer frame origin in logical pixels relative to the display's work area.
    pub position: Origin,
    /// Client area in logical pixels, excluding system decorations.
    pub size: Size,
    /// Whether to maximize the window outside fullscreen.
    pub maximized: bool,
    /// Whether the window should cover the entire display.
    pub fullscreen: bool,
}

/// Presentation state confirmed by the host for a top-level window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    /// The window should display its active appearance.
    pub active: bool,
    /// The compositor has maximized the window.
    pub maximized: bool,
    /// The host has entered fullscreen presentation for this window.
    pub fullscreen: bool,
}

/// The host's preferred color scheme for a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorScheme {
    /// Prefer a light palette.
    Light,
    /// Prefer a dark palette.
    Dark,
}

/// The application's foreground or background state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppLifecycle {
    /// The application is in the foreground, including when it lacks input focus.
    Foreground,
    /// The application is in the background.
    Background,
}

/// A system request to release rebuildable allocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryTrimLevel {
    /// The application's UI is hidden. Release resources used only by the UI.
    UiHidden,
    /// The system may reclaim the background process. Reduce rebuildable caches.
    Background,
    /// The system reports memory pressure. Release unused allocations.
    Moderate,
    /// The system reports severe memory pressure. Release nonessential allocations promptly.
    Critical,
}

/// The severity of the system's current thermal constraints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalState {
    /// The system reports no thermal constraints.
    Nominal,
    /// The system reports light thermal constraints.
    Fair,
    /// The system reports moderate or severe thermal constraints.
    Serious,
    /// The system reports critical or higher thermal constraints.
    Critical,
}

/// The hardware kind of a system audio output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioOutputKind {
    /// A built-in speaker or earpiece.
    BuiltIn,
    /// A wired headset or headphones.
    Headphones,
    /// A Bluetooth audio output.
    Bluetooth,
    /// A USB audio output.
    Usb,
    /// An HDMI audio output.
    Hdmi,
    /// Another output exposed by the system.
    Other,
}

/// A device that can receive system audio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioOutput {
    /// Host-provided identifier valid while the route is available.
    pub id: String,
    /// The name displayed by the system.
    pub name: String,
    /// The kind of hardware receiving audio.
    pub kind: AudioOutputKind,
    /// Whether the host currently routes audio to this output.
    pub selected: bool,
}

/// The system's current audio output routes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioOutputState {
    /// Routes currently visible to this application.
    pub outputs: Vec<AudioOutput>,
    /// Whether the host needs Bluetooth authorization to expose all routes.
    pub bluetooth_permission_required: bool,
    /// The last failed transfer reported by the host, if any.
    pub failed_output: Option<String>,
}

/// Host occlusion and avoidance measured from the window edges in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowInsets {
    /// Space occupied by system chrome or display cutouts.
    pub safe_area: Edges,
    /// Space occupied by an on-screen keyboard that meets a window edge.
    pub ime: Edges,
    /// Space already excluded from the drawable viewport by the host.
    pub consumed: Edges,
}

impl WindowInsets {
    /// Additional space content should avoid inside the current viewport.
    pub fn effective(self) -> Edges {
        let Self {
            safe_area,
            ime,
            consumed,
        } = self;
        Edges {
            top: safe_area.top.max(ime.top).saturating_sub(consumed.top),
            right: safe_area
                .right
                .max(ime.right)
                .saturating_sub(consumed.right),
            bottom: safe_area
                .bottom
                .max(ime.bottom)
                .saturating_sub(consumed.bottom),
            left: safe_area.left.max(ime.left).saturating_sub(consumed.left),
        }
    }
}

/// Determines which layer avoids system insets on hosts that support edge-to-edge layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InsetHandling {
    /// Let the host keep the drawable viewport clear of system insets.
    #[default]
    Host,
    /// Draw edge to edge and lay out content using [`WindowInsets`].
    Application,
}

/// Foreground color of system bar icons and text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemBarStyle {
    /// Follow the system light or dark appearance.
    #[default]
    Automatic,
    /// Light foreground for a dark background.
    Light,
    /// Dark foreground for a light background.
    Dark,
}

/// Foreground appearance of a window's status and navigation bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemBarAppearance {
    /// Status bar text and icons.
    pub status: SystemBarStyle,
    /// Navigation buttons or gesture indicator.
    pub navigation: SystemBarStyle,
}

/// Requested screen orientation. The window system can override the request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenOrientation {
    /// Let the system choose the orientation.
    #[default]
    Automatic,
    /// Request the normal portrait orientation.
    Portrait,
    /// Request the normal landscape orientation.
    Landscape,
    /// Request portrait rotated 180 degrees from the normal portrait orientation.
    ReversePortrait,
    /// Request landscape rotated 180 degrees from the normal landscape orientation.
    ReverseLandscape,
    /// Request that the host keep its current orientation.
    Locked,
}

/// Touch feedback for an interaction. The host chooses the effect and respects system settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HapticFeedback {
    /// Moving between discrete choices.
    Selection,
    /// Confirming an interaction.
    Confirm,
    /// Rejecting an interaction.
    Reject,
    /// Recognizing a long press.
    LongPress,
    /// Starting a continuous gesture.
    GestureStart,
    /// Ending a continuous gesture.
    GestureEnd,
}

/// A UI-thread observation that is cancelled when its owner drops it.
#[must_use = "keep the subscription or bind it to a component"]
#[derive(Default)]
pub struct WindowSubscription(Option<Box<dyn FnOnce()>>);

impl WindowSubscription {
    /// Creates a subscription with a host-provided cancellation callback.
    pub fn new(cancel: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(cancel)))
    }

    /// Keeps the observation until the current element unmounts or the owning UI closes.
    pub fn bind_to(self, cx: &mut crate::Context<'_>) {
        if self.0.is_some() {
            cx.signal(self);
        }
    }
}

impl Drop for WindowSubscription {
    fn drop(&mut self) {
        if let Some(cancel) = self.0.take() {
            cancel();
        }
    }
}

/// Worker-thread importer sharing the destination window's rendering device.
#[cfg(target_os = "linux")]
pub trait VideoOutput: Send + Sync {
    /// NV12 modifiers that this device can import.
    fn modifiers(&self) -> &[u64];
    /// Converts one decoder allocation to a drawable texture on this device.
    fn import(
        &self,
        frame: solor_media_core::frame::DmaBufVideoFrame,
    ) -> anyhow::Result<crate::DisplayImage>;
}

/// Worker-thread importer sharing the destination window's Metal rendering device.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub trait VideoOutput: Send + Sync {
    /// Wraps one `IOSurface`-backed decoder frame as a drawable texture on this device.
    fn import(
        &self,
        frame: solor_media_core::frame::IoSurfaceVideoFrame,
    ) -> anyhow::Result<crate::DisplayImage>;
}

/// Called on the UI thread when a window attaches or replaces its native video output.
#[cfg(any(target_os = "windows", target_os = "ios"))]
pub type VideoOutputListener = dyn Fn(std::sync::Arc<dyn VideoOutput>) + Send + Sync;

/// Imports frames submitted to the window's Direct3D command queue.
#[cfg(target_os = "windows")]
pub trait VideoOutput: solor_media_core::frame::Dx12VideoDevice {
    /// Retains the frame's texture independently of the decoder.
    fn import(
        &self,
        frame: &dyn solor_media_core::frame::Dx12VideoFrame,
    ) -> anyhow::Result<crate::DisplayImage>;
}

/// How a window presents its controls when the application draws the title bar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TitleBarControls {
    /// The surface has no window controls.
    #[default]
    None,
    /// The application draws the controls.
    Application,
    /// The host draws controls at the leading edge of the content.
    NativeLeading {
        /// Suggested width to reserve while client decorations are active outside fullscreen.
        inset: Pixels,
    },
}

/// Host-side lifecycle of a window on its event thread.
pub trait PlatformWindow: std::any::Any {
    /// Schedules one frame on the host's normal presentation clock.
    fn request_redraw(&self) {}

    /// Runtime animation scheduling for hosts with adjustable pacing.
    fn frame_schedule(&self) -> Option<&FrameSchedule> {
        None
    }

    /// Shared renderer state for backend-specific window extensions.
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        None
    }

    /// Returns true while the window accepts input and frame requests, including during startup.
    fn is_open(&self) -> bool;
    /// Native video output for this window's rendering device.
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ))]
    fn video_output(&self) -> Option<std::sync::Arc<dyn VideoOutput>> {
        None
    }
    /// Tracks attached or replacement video outputs for as long as the listener is alive.
    #[cfg(any(target_os = "windows", target_os = "ios"))]
    fn observe_video_output(&self, _listener: std::sync::Weak<VideoOutputListener>) {}

    /// Asks the host to activate this window if supported.
    fn activate(&self) {}
    /// Shows or hides the native window while keeping its view mounted.
    fn set_visible(&self, _visible: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Returns the requested [taskbar or Dock policy](WindowOptions::skip_taskbar()), if supported.
    fn skips_taskbar(&self) -> Option<bool> {
        None
    }
    /// Applies the [taskbar or Dock policy](WindowOptions::skip_taskbar()) without hiding the window.
    fn set_skip_taskbar(&self, _skip: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Updates the progress indicator on this window's taskbar button.
    fn set_taskbar_progress(&self, _progress: TaskbarProgress) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Sets or removes the status icon on this window's taskbar button.
    fn set_taskbar_overlay(&self, _overlay: Option<TaskbarOverlay>) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Replaces the actions in this window's taskbar preview.
    fn set_thumbnail_buttons(&self, _buttons: Vec<ThumbnailButton>) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Observes action IDs from this window's thumbnail toolbar.
    fn observe_thumbnail_actions(&self, _listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Returns the display currently hosting this window.
    fn display(&self) -> std::io::Result<DisplayInfo> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Returns the restorable top-level layout.
    fn placement(&self) -> std::io::Result<WindowPlacement> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Applies a normal window rectangle and presentation state.
    fn set_placement(&self, _placement: &WindowPlacement) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests a title update on the host.
    fn set_title(&self, _title: &str) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Replaces the window icon or restores the host default.
    fn set_icon(&self, _icon: Option<&crate::ImageAsset>) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Asks the host to minimize the window.
    fn minimize(&self) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests a maximized or normal window without toggling fullscreen.
    fn set_maximized(&self, _maximized: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests fullscreen presentation on the host.
    fn set_fullscreen(&self, _fullscreen: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Returns the host's current always-on-top state, if available.
    fn is_always_on_top(&self) -> Option<bool> {
        None
    }
    /// Changes whether this window stays above ordinary windows.
    fn set_always_on_top(&self, _enabled: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Sets the foreground appearance of the host's system bars.
    fn set_system_bar_appearance(&self, _appearance: SystemBarAppearance) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests a screen orientation on the host.
    fn set_screen_orientation(&self, _orientation: ScreenOrientation) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests software keyboard visibility without changing editor focus.
    fn set_soft_keyboard_visible(&self, _visible: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Requests system touch feedback. Returns whether the host accepted the request.
    fn perform_haptic_feedback(&self, _feedback: HapticFeedback) -> bool {
        false
    }
    /// Reads the current page identifier from the host location, if any.
    fn current_route(&self) -> std::io::Result<Option<String>> {
        Ok(None)
    }
    /// Adds a page to the host history when the location differs.
    fn push_route(&self, _route: &str) -> std::io::Result<()> {
        Ok(())
    }
    /// Observes host-initiated changes to the location.
    fn observe_route(
        &self,
        _changed: Box<dyn FnMut()>,
    ) -> std::io::Result<Option<WindowSubscription>> {
        Ok(None)
    }
    /// Returns the current compositor capabilities.
    fn backdrop_capabilities(&self) -> BackdropCapabilities {
        BackdropCapabilities::default()
    }
    /// Observes desktop backdrop capability changes on the UI thread.
    fn observe_backdrop_capabilities(
        &self,
        _listener: Box<dyn FnMut(BackdropCapabilities)>,
    ) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Replaces the surface backdrop. An empty slice clears it.
    fn set_backdrop_regions(&self, _regions: &[BackdropRegion]) -> std::io::Result<()> {
        Ok(())
    }
    /// Requests compositor blur behind the given surface-local rectangles when supported.
    fn set_background_blur_region(&self, _rects: &[SurfaceRect]) -> std::io::Result<()> {
        Ok(())
    }
    /// Reports the control layout for a custom title bar, independently of decoration visibility.
    fn title_bar_controls(&self) -> TitleBarControls {
        TitleBarControls::None
    }
    /// Filters custom frame controls according to the window's configuration.
    fn window_control_enabled(&self, _control: WindowControl) -> bool {
        true
    }
    /// Returns whether the window should draw client-side decorations.
    fn client_decorations(&self) -> bool {
        false
    }
    /// Registers a UI-thread listener invoked when negotiated client-side decorations change.
    fn observe_client_decorations(&self, _listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Returns the most recently confirmed top-level state, when available.
    fn state(&self) -> Option<WindowState> {
        None
    }
    /// Samples the frame counters maintained by the host.
    fn frame_stats(&self) -> Option<FrameStats> {
        None
    }
    /// Observes confirmed top-level state changes on the UI thread.
    fn observe_state(&self, _listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Returns the latest system insets reported by this host, when available.
    fn insets(&self) -> Option<WindowInsets> {
        None
    }
    /// Observes changes to system insets on the UI thread.
    fn observe_insets(&self, _listener: Box<dyn FnMut(WindowInsets)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Whether the host reports a preference for reduced motion.
    fn prefers_reduced_motion(&self) -> bool {
        false
    }
    /// Observes the host's reduced-motion preference on the UI thread.
    fn observe_reduced_motion(&self, _listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// The host's preferred multiplier for UI animation durations.
    fn animation_scale(&self) -> f32 {
        if self.prefers_reduced_motion() {
            0.0
        } else {
            1.0
        }
    }
    /// Observes changes to the preferred UI animation duration multiplier.
    fn observe_animation_scale(&self, mut listener: Box<dyn FnMut(f32)>) -> WindowSubscription {
        self.observe_reduced_motion(Box::new(move |reduced| {
            listener(if reduced { 0.0 } else { 1.0 })
        }))
    }
    /// Reads the host's color scheme, when reported.
    fn color_scheme(&self) -> Option<ColorScheme> {
        None
    }
    /// Observes the host's color scheme on the UI thread.
    fn observe_color_scheme(
        &self,
        _listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Reads the host's system accent or dynamic wallpaper seed color, when reported.
    fn accent_color(&self) -> Option<crate::Rgba> {
        None
    }
    /// Observes changes to the host's system accent color on the UI thread.
    fn observe_accent_color(
        &self,
        _listener: Box<dyn FnMut(Option<crate::Rgba>)>,
    ) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Sets or clears this top-level window's exported application menu.
    fn set_app_menu(&self, _menu: Option<AppMenu>) -> std::io::Result<()> {
        Ok(())
    }
    /// Returns where this window's application menu is currently presented.
    fn app_menu_presentation(&self) -> AppMenuPresentation {
        AppMenuPresentation::Local
    }
    /// Observes host changes to application menu presentation mode on the UI thread.
    fn observe_app_menu_presentation(
        &self,
        _listener: Box<dyn FnMut(AppMenuPresentation)>,
    ) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Observes action IDs activated from a host-presented menu on the UI thread.
    fn observe_app_menu_actions(&self, _listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Offers absolute local paths to a native copy target.
    fn drag_files(&self, _paths: Vec<std::path::PathBuf>) -> FileDrag {
        Box::pin(std::future::ready(Err(
            std::io::ErrorKind::Unsupported.into()
        )))
    }
    /// Registers a UI-thread handler for in-process native cross-window drag events targeting this window.
    fn set_system_drag_handler(
        &self,
        _handler: Box<dyn FnMut(SystemDragEvent) -> SystemDragResponse>,
    ) -> WindowSubscription {
        WindowSubscription::default()
    }
    /// Returns the UI-thread text shaper attached to this window, when available.
    fn text_shaper(&self) -> Option<crate::TextShaper> {
        None
    }
    /// Attaches a UI-thread text shaper to this window when not already set.
    fn attach_text_shaper(&self, _shaper: crate::TextShaper) {}
    /// Sets the predicate for user-initiated top-level close requests.
    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>);
    /// Marks the window closed and schedules native teardown before the event loop sleeps.
    fn close(&self);
}

/// A cloneable UI-thread reference to one window. Handles compare equal when they
/// refer to the same window, including after it closes.
#[derive(Clone, Debug)]
pub struct WindowHandle(Weak<dyn PlatformWindow>);

impl WindowHandle {
    fn live_window(&self) -> std::io::Result<Rc<dyn PlatformWindow>> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "window closed"))
    }

    /// Requests a frame without changing UI state. Repeated requests before a
    /// frame coalesce. Request again during drawing to animate the next frame.
    pub fn request_redraw(&self) {
        if let Some(window) = self.0.upgrade().filter(|window| window.is_open()) {
            window.request_redraw();
        }
    }

    /// Current scheduling preference, if the window supports runtime changes.
    pub fn frame_pacing(&self) -> Option<FramePacing> {
        let window = self.0.upgrade().filter(|w| w.is_open())?;
        window.frame_schedule().map(FrameSchedule::get)
    }

    /// Changes pacing on the next frame. Display-driven hosts can limit animation
    /// ticks but remain bound by their native refresh rate.
    pub fn set_frame_pacing(&self, pacing: FramePacing) {
        if let Some(window) = self.0.upgrade().filter(|w| w.is_open())
            && let Some(schedule) = window.frame_schedule()
            && schedule.set(pacing)
        {
            window.request_redraw();
        }
    }

    /// Returns the open window's shared text shaper, reusing its fonts and shaping cache.
    pub fn text_shaper(&self) -> Option<crate::TextShaper> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())?
            .text_shaper()
    }

    /// Attaches a UI's text shaper to this window for hosts that build the UI outside
    /// the window constructor.
    pub fn attach_text_shaper(&self, shaper: crate::TextShaper) {
        if let Some(window) = self.0.upgrade().filter(|window| window.is_open()) {
            window.attach_text_shaper(shaper);
        }
    }

    /// Returns the open window's renderer state when its type matches.
    pub fn renderer_context<T: 'static>(&self) -> Option<Rc<T>> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())?
            .renderer_context()?
            .downcast()
            .ok()
    }

    /// Creates a handle for a host-owned window. The host retains the target for its lifetime.
    pub fn new(window: Weak<dyn PlatformWindow>) -> Self {
        Self(window)
    }

    /// Returns true from successful creation until the window closes or the host exits.
    pub fn is_open(&self) -> bool {
        self.0.upgrade().is_some_and(|window| window.is_open())
    }

    /// Returns a worker-thread importer when this open window supports native video.
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ))]
    pub fn video_output(&self) -> Option<std::sync::Arc<dyn VideoOutput>> {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .and_then(|w| w.video_output())
    }
    /// Tracks attached or replacement video outputs without retaining the player.
    #[cfg(any(target_os = "windows", target_os = "ios"))]
    pub fn observe_video_output(&self, listener: &std::sync::Arc<VideoOutputListener>) {
        if let Some(window) = self.0.upgrade().filter(|w| w.is_open()) {
            window.observe_video_output(std::sync::Arc::downgrade(listener));
        }
    }

    /// Asks the window system to bring this window to the user's attention.
    /// If a modal dialog blocks this window, activation targets the dialog that accepts input.
    /// The window system decides whether to raise it or transfer keyboard focus.
    /// Closed windows and hosts without activation support ignore the request.
    pub fn activate(&self) {
        if let Some(window) = self.0.upgrade().filter(|window| window.is_open()) {
            window.activate();
        }
    }

    /// Hides or shows the window without closing it. Hidden windows keep the application alive.
    /// On Windows, hiding removes the taskbar entry and hides owned windows. Call
    /// [`Self::activate`] after showing to request focus or restore a minimized window.
    pub fn set_visible(&self, visible: bool) -> std::io::Result<()> {
        self.live_window()?.set_visible(visible)
    }

    /// Returns the requested [taskbar or Dock policy](WindowOptions::skip_taskbar()).
    /// Windows may omit the button for hidden or owned windows even when this returns
    /// `Some(false)`. Returns `None` for closed windows and unsupported platforms.
    pub fn skips_taskbar(&self) -> Option<bool> {
        self.live_window().ok()?.skips_taskbar()
    }

    /// On Windows, hides this window's taskbar button without hiding the window or tray icon.
    /// Pass `false` to restore the default behavior.
    ///
    /// Controlling the application's Dock icon on macOS is currently unsupported.
    /// Both macOS and Linux return `Unsupported`.
    pub fn set_skip_taskbar(&self, skip: bool) -> std::io::Result<()> {
        self.live_window()?.set_skip_taskbar(skip)
    }

    /// Sets Windows taskbar progress. The latest value is retained while the button
    /// is hidden. Use [TaskbarProgress::None] to clear it, even after reaching 100%.
    /// Other platforms return `Unsupported`.
    pub fn set_taskbar_progress(&self, progress: TaskbarProgress) -> std::io::Result<()> {
        let window = self.live_window()?;
        if let TaskbarProgress::Normal(percent)
        | TaskbarProgress::Paused(percent)
        | TaskbarProgress::Error(percent) = progress
            && percent > 100
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "taskbar progress exceeds 100",
            ));
        }
        window.set_taskbar_progress(progress)
    }

    /// Sets a Windows taskbar overlay independently of progress. Pass `None` to
    /// clear this window's overlay. Windows may show another window's overlay
    /// on a grouped button. Other platforms return `Unsupported`.
    pub fn set_taskbar_overlay(&self, overlay: Option<TaskbarOverlay>) -> std::io::Result<()> {
        self.live_window()?.set_taskbar_overlay(overlay)
    }

    /// Replaces the buttons below this window's taskbar preview in display order.
    /// Pass `[]` to hide all buttons. Windows accepts up to seven unique, nonempty
    /// action IDs. Other platforms return `Unsupported`.
    pub fn set_thumbnail_buttons(
        &self,
        buttons: impl Into<Vec<ThumbnailButton>>,
    ) -> std::io::Result<()> {
        self.live_window()?.set_thumbnail_buttons(buttons.into())
    }

    /// Receives [thumbnail button](ThumbnailButton) action IDs on the UI thread.
    /// Keep the subscription alive while handling clicks.
    pub fn observe_thumbnail_actions(
        &self,
        listener: impl FnMut(String) + 'static,
    ) -> WindowSubscription {
        self.live_window()
            .map(|window| window.observe_thumbnail_actions(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Updates the native window title or the browser tab title.
    /// Returns `InvalidInput` for a title containing a null byte and `BrokenPipe`
    /// if the window has closed.
    pub fn set_title(&self, title: &str) -> std::io::Result<()> {
        let window = self.live_window()?;
        if title.contains('\0') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "window title contains a null byte",
            ));
        }
        window.set_title(title)
    }

    /// Changes this window's Windows title bar and task switcher icon.
    /// Pass `None` to restore the executable's default icon. Other hosts return `Unsupported`.
    pub fn set_icon(&self, icon: Option<&crate::ImageAsset>) -> std::io::Result<()> {
        self.live_window()?.set_icon(icon)
    }

    /// Returns the current display, including its work area and scale.
    pub fn display(&self) -> std::io::Result<DisplayInfo> {
        self.live_window()?.display()
    }

    /// Reads normal bounds and the maximized and fullscreen states for later restoration.
    pub fn placement(&self) -> std::io::Result<WindowPlacement> {
        self.live_window()?.placement()
    }

    /// Restores a window layout. Returns `NotFound` for a disconnected display and
    /// `Unsupported` on hosts without desktop placement.
    pub fn set_placement(&self, placement: &WindowPlacement) -> std::io::Result<()> {
        self.live_window()?.set_placement(placement)
    }

    /// Changes the normal client size in logical pixels.
    pub fn resize(&self, size: Size) -> std::io::Result<()> {
        self.set_placement(&WindowPlacement {
            size,
            ..self.placement()?
        })
    }

    /// Positions the normal frame relative to the current work area in logical pixels.
    pub fn set_position(&self, position: Origin) -> std::io::Result<()> {
        self.set_placement(&WindowPlacement {
            position,
            ..self.placement()?
        })
    }

    /// Moves to a display while retaining the logical client size.
    pub fn move_to_display(&self, display: &DisplayInfo) -> std::io::Result<()> {
        self.set_placement(&WindowPlacement {
            display_id: display.id.clone(),
            ..self.placement()?
        })
    }

    /// Requests minimization. The window system decides whether to honor it.
    pub fn minimize(&self) -> std::io::Result<()> {
        self.live_window()?.minimize()
    }

    /// Requests maximized or normal bounds. Observe [`WindowState::maximized`] for confirmation.
    /// On Windows the request takes effect after leaving fullscreen or restoring from minimization.
    pub fn set_maximized(&self, maximized: bool) -> std::io::Result<()> {
        self.live_window()?.set_maximized(maximized)
    }

    /// Requests fullscreen presentation. Read or observe [`WindowState`] for the confirmed state.
    /// Returns `BrokenPipe` for a closed window or `Unsupported` when the host cannot handle the request.
    pub fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        self.live_window()?.set_fullscreen(fullscreen)
    }

    /// Returns `None` if the window is closed or the host cannot report its stacking level.
    pub fn is_always_on_top(&self) -> Option<bool> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())?
            .is_always_on_top()
    }

    /// Changes the stacking level requested by [`WindowOptions::always_on_top`].
    /// Returns `BrokenPipe` for a closed window or `Unsupported` if the host cannot change it.
    pub fn set_always_on_top(&self, enabled: bool) -> std::io::Result<()> {
        self.live_window()?.set_always_on_top(enabled)
    }

    /// Sets the foreground appearance of the status and navigation bars independently.
    /// Returns `BrokenPipe` for a closed window or `Unsupported` when the host cannot handle the request.
    pub fn set_system_bar_appearance(
        &self,
        appearance: SystemBarAppearance,
    ) -> std::io::Result<()> {
        self.live_window()?.set_system_bar_appearance(appearance)
    }

    /// Requests a screen orientation. A successful result means the host accepted the request.
    /// Returns `BrokenPipe` for a closed window or `Unsupported` when the host cannot handle the request.
    pub fn set_screen_orientation(&self, orientation: ScreenOrientation) -> std::io::Result<()> {
        self.live_window()?.set_screen_orientation(orientation)
    }

    /// Requests the software keyboard for the focused editor, or dismisses it without blurring.
    /// The host decides whether to show it. Observe [`Self::observe_insets`] for occlusion.
    pub fn set_soft_keyboard_visible(&self, visible: bool) -> std::io::Result<()> {
        self.live_window()?.set_soft_keyboard_visible(visible)
    }

    /// Requests system touch feedback for an interaction in this window.
    /// Returns whether the host accepted the request. The system controls the effect and playback.
    pub fn perform_haptic_feedback(&self, feedback: HapticFeedback) -> bool {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .is_some_and(|window| window.perform_haptic_feedback(feedback))
    }

    /// Borrows the open host for a platform-specific window extension.
    /// Returns `None` for a closed window or a different host implementation.
    pub fn with_platform_window<W: PlatformWindow, R>(&self, f: impl FnOnce(&W) -> R) -> Option<R> {
        let window = self.0.upgrade().filter(|window| window.is_open())?;
        (window.as_ref() as &dyn std::any::Any)
            .downcast_ref()
            .map(f)
    }

    /// Returns the most recently advertised desktop backdrop capabilities.
    pub fn backdrop_capabilities(&self) -> BackdropCapabilities {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .map(|w| w.backdrop_capabilities())
            .unwrap_or_default()
    }

    /// Receives changes as the compositor advertises or withdraws effects.
    pub fn observe_backdrop_capabilities(
        &self,
        listener: impl FnMut(BackdropCapabilities) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_backdrop_capabilities(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Replaces the surface backdrop, including any previous ordinary blur request.
    /// An empty slice clears it. Unsupported optical parameters are ignored.
    pub fn set_backdrop_regions(&self, regions: &[BackdropRegion]) -> std::io::Result<()> {
        self.live_window()?.set_backdrop_regions(regions)
    }

    /// Requests compositor blur behind these window-local rectangles. An empty slice clears it.
    /// The effect is visible through transparent content on hosts that support background blur.
    pub fn set_background_blur_region(&self, rects: &[SurfaceRect]) -> std::io::Result<()> {
        let window = self.live_window()?;
        window.set_background_blur_region(rects)
    }

    /// Reports the control layout to use when drawing this window's title bar.
    pub fn title_bar_controls(&self) -> TitleBarControls {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .map_or(TitleBarControls::None, |w| w.title_bar_controls())
    }

    /// Whether the window configuration allows this custom frame control.
    /// Visibility and transient states such as fullscreen are handled separately.
    pub fn window_control_enabled(&self, control: WindowControl) -> bool {
        self.0
            .upgrade()
            .is_some_and(|w| w.is_open() && w.window_control_enabled(control))
    }

    /// Returns whether this window should render client-side decorations.
    ///
    /// Returns `false` when the compositor negotiates server-side decorations or
    /// requests undecorated content via `xdg-decoration`.
    pub fn client_decorations(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|window| window.client_decorations())
    }

    /// Registers a UI-thread callback invoked when the compositor updates whether
    /// client-side decorations should be rendered.
    pub fn observe_client_decorations(
        &self,
        listener: impl FnMut(bool) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_client_decorations(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Returns the state confirmed for this open top-level window.
    pub fn state(&self) -> Option<WindowState> {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .and_then(|w| w.state())
    }

    /// Samples this window's frame counters if the host provides them.
    pub fn frame_stats(&self) -> Option<FrameStats> {
        self.0.upgrade().filter(|w| w.is_open())?.frame_stats()
    }

    /// Receives subsequent state changes on the UI thread.
    pub fn observe_state(&self, listener: impl FnMut(WindowState) + 'static) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_state(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Returns the latest system insets for this open window, when reported by the host.
    pub fn insets(&self) -> Option<WindowInsets> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .and_then(|window| window.insets())
    }

    /// Receives subsequent changes to system insets on the UI thread.
    pub fn observe_insets(
        &self,
        listener: impl FnMut(WindowInsets) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_insets(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Whether the host asks the application to reduce nonessential motion.
    pub fn prefers_reduced_motion(&self) -> bool {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .is_some_and(|window| window.prefers_reduced_motion())
    }

    /// Receives subsequent changes to the reduced-motion preference on the UI thread.
    pub fn observe_reduced_motion(
        &self,
        listener: impl FnMut(bool) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_reduced_motion(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Suggested multiplier for UI animation durations. Zero requests instant transitions.
    pub fn animation_scale(&self) -> f32 {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .map_or(1.0, |w| w.animation_scale())
    }

    /// Receives changes to the preferred UI animation duration multiplier on the UI thread.
    pub fn observe_animation_scale(
        &self,
        listener: impl FnMut(f32) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|w| w.is_open())
            .map(|w| w.observe_animation_scale(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Returns the host's color scheme, or `None` when no preference is available.
    pub fn color_scheme(&self) -> Option<ColorScheme> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())?
            .color_scheme()
    }

    /// Receives subsequent color scheme changes on the UI thread.
    pub fn observe_color_scheme(
        &self,
        listener: impl FnMut(Option<ColorScheme>) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_color_scheme(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Returns the host's system accent or dynamic wallpaper seed color, when available.
    pub fn accent_color(&self) -> Option<crate::Rgba> {
        self.0
            .upgrade()
            .filter(|window| window.is_open())?
            .accent_color()
    }

    /// Receives subsequent system accent color changes on the UI thread.
    pub fn observe_accent_color(
        &self,
        listener: impl FnMut(Option<crate::Rgba>) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_accent_color(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Publishes or clears this top-level window's exported application menu.
    ///
    /// Windows displays a menu bar with native decorations. In fullscreen or
    /// with a custom frame, presentation returns to [`AppMenuPresentation::Local`].
    /// Returns `BrokenPipe` if the window is closed or `InvalidInput` if the menu
    /// contains an empty action identifier or any NUL byte.
    pub fn set_app_menu(&self, menu: Option<AppMenu>) -> std::io::Result<()> {
        let window = self.live_window()?;
        if let Some(menu) = &menu {
            menu.validate()?;
        }
        window.set_app_menu(menu)
    }

    /// Returns where this window's application menu is presented.
    pub fn app_menu_presentation(&self) -> AppMenuPresentation {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.app_menu_presentation())
            .unwrap_or(AppMenuPresentation::Local)
    }

    /// Receives changes to the menu's presentation on the UI thread.
    pub fn observe_app_menu_presentation(
        &self,
        listener: impl FnMut(AppMenuPresentation) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_app_menu_presentation(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Receives action identifiers from a host-presented application menu on the UI thread.
    pub fn observe_app_menu_actions(
        &self,
        listener: impl FnMut(String) + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.observe_app_menu_actions(Box::new(listener)))
            .unwrap_or_default()
    }

    /// Registers a UI-thread handler for in-process native cross-window drag events targeting this window.
    /// Dropping the returned [`WindowSubscription`] unregisters the handler.
    pub fn set_system_drag_handler(
        &self,
        handler: impl FnMut(SystemDragEvent) -> SystemDragResponse + 'static,
    ) -> WindowSubscription {
        self.0
            .upgrade()
            .filter(|window| window.is_open())
            .map(|window| window.set_system_drag_handler(Box::new(handler)))
            .unwrap_or_default()
    }

    /// Replaces the handler for native and title-bar close requests on this top-level window.
    /// Return true to close, or false to keep it open. Requests are accepted by default.
    pub fn set_close_guard(&self, handler: impl Fn() -> bool + 'static) {
        if let Some(window) = self.0.upgrade().filter(|window| window.is_open()) {
            window.set_close_guard(Rc::new(handler));
        }
    }

    /// Closes the window or unmounts the browser view, including after application confirmation.
    /// All clones immediately observe it as closed.
    /// Repeated requests and requests after the window is gone have no effect.
    pub fn close(&self) {
        if let Some(window) = self.0.upgrade() {
            window.close();
        }
    }
}

impl PartialEq for WindowHandle {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for WindowHandle {}

impl std::hash::Hash for WindowHandle {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.as_ptr().cast::<()>().hash(state);
    }
}

/// Edge or corner moved during an interactive window resize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    /// Top edge.
    Top,
    /// Upper right corner.
    TopRight,
    /// Right edge.
    Right,
    /// Lower right corner.
    BottomRight,
    /// Bottom edge.
    Bottom,
    /// Lower left corner.
    BottomLeft,
    /// Left edge.
    Left,
    /// Upper left corner.
    TopLeft,
}

/// Native window operation assigned to an element in a custom window frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowControl {
    /// Begin an interactive move on primary press.
    Drag,
    /// Begin resizing from an edge or corner on primary press.
    Resize(ResizeEdge),
    /// Minimize this window on click.
    Minimize,
    /// Switch between maximized and restored on click.
    ToggleMaximize,
    /// Toggle the preference for native decorations on click.
    ToggleDecorations,
    /// Close this window on click.
    Close,
}

/// An application action available from a window's taskbar preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailButton {
    /// Stable identifier delivered to [WindowHandle::observe_thumbnail_actions].
    pub id: String,
    /// Artwork for the native button.
    pub icon: crate::ImageAsset,
    /// Hover hint, up to 259 UTF-16 code units on Windows.
    pub tooltip: String,
    /// Whether clicks can trigger this action.
    pub enabled: bool,
    /// Whether to close the preview immediately on activation.
    pub dismiss_on_click: bool,
}

impl ThumbnailButton {
    /// Creates an enabled button that keeps the preview open.
    pub fn new(id: impl Into<String>, icon: crate::ImageAsset, tooltip: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            icon,
            tooltip: tooltip.into(),
            enabled: true,
            dismiss_on_click: false,
        }
    }

    /// Disables an unavailable action without moving its neighbors.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Chooses whether the preview closes when the action is triggered.
    pub fn dismiss_on_click(mut self, dismiss: bool) -> Self {
        self.dismiss_on_click = dismiss;
        self
    }
}

/// A status icon drawn over a window's taskbar button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskbarOverlay {
    /// Square artwork, typically 16 by 16 pixels at 96 DPI.
    pub icon: crate::ImageAsset,
    /// Accessible text describing the status conveyed by the icon.
    pub description: String,
}

impl TaskbarOverlay {
    /// Pairs an application-provided icon with its accessible description.
    pub fn new(icon: crate::ImageAsset, description: impl Into<String>) -> Self {
        Self {
            icon,
            description: description.into(),
        }
    }
}

/// Progress shown on a window's taskbar button. Values are percentages from 0 to 100.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskbarProgress {
    /// Remove the progress indicator.
    #[default]
    None,
    /// Show activity when the total is unknown.
    Indeterminate,
    /// Work is advancing.
    Normal(u8),
    /// Work is suspended at the given percentage.
    Paused(u8),
    /// Work stopped at the given percentage due to an error.
    Error(u8),
}

/// How the window's pixels compose with the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowBackground {
    /// Draw onto an opaque canvas.
    #[default]
    Opaque,
    /// Preserve per-pixel alpha, including fully transparent unpainted areas.
    Transparent,
}

/// Rendering backend requested by an application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// Rasterize on the CPU.
    Cpu,
    /// Render on the GPU. Requires the platform's `gpu` feature.
    Gpu,
}

/// Allocation preference for the GPU device shared by an application's windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuMemoryPolicy {
    /// Favor allocation performance.
    #[default]
    Performance,
    /// Favor a smaller memory footprint.
    MemoryUsage,
}

/// Natural dimensions that become available after a window's content starts loading.
#[derive(Clone, Default, Debug)]
pub struct PendingContentSize(Rc<std::cell::RefCell<ContentSizeState>>);

#[derive(Default, Debug)]
struct ContentSizeState {
    pixels: Option<DeviceSize>,
    waiters: Vec<std::task::Waker>,
}

impl PendingContentSize {
    /// Supplies the initial content dimensions and wakes windows awaiting their first frame.
    pub fn resolve(&self, pixels: DeviceSize) -> Result<()> {
        anyhow::ensure!(
            pixels.width > 0 && pixels.height > 0,
            "empty window content size"
        );
        let mut state = self.0.borrow_mut();
        anyhow::ensure!(
            state.pixels.is_none(),
            "window content size already resolved"
        );
        state.pixels = Some(pixels);
        let waiters = std::mem::take(&mut state.waiters);
        drop(state);
        for waker in waiters {
            waker.wake();
        }
        Ok(())
    }

    /// Returns the dimensions or registers the event loop to wake when they arrive.
    pub fn poll(&self, waker: &std::task::Waker) -> Option<DeviceSize> {
        let mut state = self.0.borrow_mut();
        if state.pixels.is_none() && !state.waiters.iter().any(|w| w.will_wake(waker)) {
            state.waiters.push(waker.clone());
        }
        state.pixels
    }
}

/// Source of the natural device-pixel dimensions for a fixed-content window.
#[derive(Clone, Copy, Debug)]
pub enum WindowContentSize<'a> {
    /// Dimensions available at window creation.
    Known(DeviceSize),
    /// Keep the window unmapped until its dimensions arrive.
    Pending(&'a PendingContentSize),
}

/// Scheduling preference for a window with pending frame requests.
/// Hosts with a fixed display cadence may always use vertical sync.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FramePacing {
    /// Follow the display's frame callbacks.
    #[default]
    Vsync,
    /// Limit frame starts per second. Zero selects display pacing.
    Limit(u32),
    /// Start the next requested frame as soon as buffers are available.
    Uncapped,
}

impl FramePacing {
    /// Minimum interval between requested frames, or None for display sync.
    pub fn interval(self) -> Option<std::time::Duration> {
        use std::time::Duration;
        match self {
            Self::Vsync | Self::Limit(0) => None,
            Self::Limit(fps) => Some(Duration::from_nanos(
                1_000_000_000_u64.div_ceil(u64::from(fps)),
            )),
            Self::Uncapped => Some(Duration::ZERO),
        }
    }
}

/// Per-window pacing state shared by the host and the UI thread.
#[doc(hidden)]
#[derive(Default)]
pub struct FrameSchedule {
    pacing: std::cell::Cell<FramePacing>,
    next: std::cell::Cell<Option<Instant>>,
}

impl FrameSchedule {
    /// Current request, including changes made while rendering.
    pub fn get(&self) -> FramePacing {
        self.pacing.get()
    }

    /// Resets the tick deadline only when the preference changes.
    pub fn set(&self, pacing: FramePacing) -> bool {
        if self.pacing.replace(pacing) == pacing {
            return false;
        }
        self.reset_deadline();
        true
    }

    /// Allows the first tick on a replacement surface without changing the rate limit.
    pub fn reset_deadline(&self) {
        self.next.set(None);
    }

    /// Earliest eligible display tick while a rate limit is active.
    pub fn next_tick(&self) -> Option<Instant> {
        self.next.get()
    }

    /// Filters native display ticks while keeping fractional frame intervals.
    pub fn accept_tick(&self, now: Instant) -> bool {
        let Some(period) = self.get().interval().filter(|period| !period.is_zero()) else {
            return true;
        };
        let next = self.next.get().unwrap_or(now);
        if now < next {
            return false;
        }
        let base = if now - next >= period { now } else { next };
        self.next.set(Some(base + period));
        true
    }
}

/// Cumulative counters sampled on the UI thread for one open window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameStats {
    /// Monotonic time of this sample.
    pub sampled_at: Instant,
    /// Frames produced by the renderer, including unchanged output.
    pub rendered: u64,
    /// New buffers submitted to the window system.
    pub submitted: u64,
    /// Submissions confirmed visible by the compositor, when feedback is available.
    pub presented: Option<u64>,
}

/// Average frames per second between two samples from the same window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRates {
    /// Renderer output rate, independent of GPU completion.
    pub rendered: f64,
    /// Rate of new buffers submitted to the window system.
    pub submitted: f64,
    /// Rate of positive presentation feedback, when available.
    pub presented: Option<f64>,
}

impl FrameStats {
    /// Computes rates over a positive sampling interval from the same window.
    pub fn rates_since(self, earlier: Self) -> Option<FrameRates> {
        let seconds = self
            .sampled_at
            .saturating_duration_since(earlier.sampled_at)
            .as_secs_f64();
        if seconds == 0.0 {
            return None;
        }
        let rate = |count: u64, start| count.checked_sub(start).map(|n| n as f64 / seconds);
        Some(FrameRates {
            rendered: rate(self.rendered, earlier.rendered)?,
            submitted: rate(self.submitted, earlier.submitted)?,
            presented: self
                .presented
                .zip(earlier.presented)
                .and_then(|(n, start)| rate(n, start)),
        })
    }
}

/// Options applied when opening a window.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct WindowOptions<'a> {
    /// Overrides the platform's default renderer for this window.
    pub renderer: Option<Renderer>,
    /// Preferred scheduling of requested frames.
    pub frame_pacing: FramePacing,
    /// Maximum device pixels per CPU raster surface. `None` disables the application limit.
    pub cpu_pixel_budget: Option<u64>,
    /// Optional parent for an auxiliary window in the same application.
    pub parent: Option<&'a WindowHandle>,
    /// Blocks input to the parent while this dialog is shown. Requires an open parent.
    pub modal: bool,
    /// Whether to request stacking above other ordinary windows.
    pub always_on_top: bool,
    /// Whether to skip the taskbar or Dock entry. See [platform support](Self::skip_taskbar()).
    pub skip_taskbar: bool,
    /// Composition of the window background with the desktop.
    pub background: WindowBackground,
    /// Whether to request the native window frame and title bar. Defaults to true.
    pub native_decorations: bool,
    /// Whether the host or the application accounts for system insets.
    pub inset_handling: InsetHandling,
    /// Human-readable window title.
    pub title: &'a str,
    /// Optional window icon. See [platform support](Self::icon()).
    pub icon: Option<&'a crate::ImageAsset>,
    /// Optional application identifier used by the window system to group windows.
    pub app_id: Option<&'a str>,
    /// Whether the user can resize this window. Defaults to true.
    pub resizable: bool,
    /// Optional lower bound on the requested content size in logical pixels.
    pub min_size: Option<Size>,
    /// Optional upper bound on the requested content size in logical pixels.
    pub max_size: Option<Size>,
    /// Preferred content size before the host supplies an allocation.
    pub size: Size,
    /// Natural device-pixel dimensions for a window fitted to its display.
    pub content_pixels: Option<WindowContentSize<'a>>,
    /// Fraction of each available dimension used to bound fixed pixel content.
    pub content_bounds_fraction: f32,
}

impl<'a> WindowOptions<'a> {
    /// Creates a titled window configuration with an 800 × 600 logical-pixel preference.
    pub const fn new(title: &'a str) -> Self {
        Self {
            renderer: None,
            frame_pacing: FramePacing::Vsync,
            cpu_pixel_budget: Some(crate::raster::DEFAULT_CPU_PIXEL_BUDGET),
            parent: None,
            modal: false,
            always_on_top: false,
            skip_taskbar: false,
            native_decorations: true,
            inset_handling: InsetHandling::Host,
            background: WindowBackground::Opaque,
            title,
            icon: None,
            app_id: None,
            resizable: true,
            content_pixels: None,
            content_bounds_fraction: 1.0,
            min_size: None,
            max_size: None,
            size: Size {
                width: px(800.0),
                height: px(600.0),
            },
        }
    }

    /// Selects the renderer for this window.
    pub const fn renderer(mut self, renderer: Renderer) -> Self {
        self.renderer = Some(renderer);
        self
    }

    /// Selects how pending frames are paced. Idle windows remain idle.
    pub const fn frame_pacing(mut self, pacing: FramePacing) -> Self {
        self.frame_pacing = pacing;
        self
    }

    /// Sets the device-pixel budget per CPU raster surface (16,777,216 by default).
    /// Pass `None` to use only platform and allocation limits.
    pub fn cpu_pixel_budget(mut self, pixels: impl Into<Option<u64>>) -> Self {
        self.cpu_pixel_budget = pixels.into();
        self
    }

    /// Associates this window with an open parent. Each window can be closed independently.
    pub const fn parent(mut self, parent: &'a WindowHandle) -> Self {
        self.parent = Some(parent);
        self.modal = false;
        self
    }

    /// Blocks input to the given parent while the dialog is shown.
    /// Closing the parent also closes its modal dialogs.
    pub const fn modal_for(mut self, parent: &'a WindowHandle) -> Self {
        self.parent = Some(parent);
        self.modal = true;
        self
    }

    /// Requests that this window stay above other ordinary windows.
    /// Window systems without this capability open the window at its usual level.
    pub const fn always_on_top(mut self) -> Self {
        self.always_on_top = true;
        self
    }

    /// Requests that the desktop omit the entry without hiding the window. Defaults to `false`.
    ///
    /// - On Windows, `true` hides this window's taskbar button.
    /// - On macOS, the Dock icon belongs to the application. Solor currently ignores this option.
    /// - Linux does not yet support this option and keeps the desktop's default behavior.
    pub const fn skip_taskbar(mut self, skip: bool) -> Self {
        self.skip_taskbar = skip;
        self
    }

    /// Enables per-pixel transparency for the window content.
    pub const fn transparent(mut self) -> Self {
        self.background = WindowBackground::Transparent;
        self
    }

    /// Requests the native frame and title bar when enabled.
    pub const fn decorations(mut self, enabled: bool) -> Self {
        self.native_decorations = enabled;
        self
    }

    /// Requests a window without the native frame or title bar.
    pub const fn without_decorations(self) -> Self {
        self.decorations(false)
    }

    /// Selects how system insets affect the drawable viewport on supporting hosts.
    pub const fn inset_handling(mut self, handling: InsetHandling) -> Self {
        self.inset_handling = handling;
        self
    }

    /// Overrides the executable icon for this window on Windows. Other hosts ignore it.
    pub const fn icon(mut self, icon: &'a crate::ImageAsset) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Associates the window with an application identifier. On Windows this sets the
    /// per-window AppUserModelID for taskbar grouping (at most 128 UTF-16 units, no spaces).
    pub const fn app_id(mut self, id: &'a str) -> Self {
        self.app_id = Some(id);
        self
    }

    /// Allows user resizing when enabled. A fixed window requests its bounded initial size.
    pub const fn resizable(mut self, enabled: bool) -> Self {
        self.resizable = enabled;
        if enabled {
            self.content_pixels = None;
        }
        self
    }

    /// Sets the minimum content width and height in logical pixels.
    pub const fn min_size(mut self, width: Pixels, height: Pixels) -> Self {
        self.min_size = Some(Size { width, height });
        self
    }

    /// Sets the maximum content width and height in logical pixels.
    pub const fn max_size(mut self, width: Pixels, height: Pixels) -> Self {
        self.max_size = Some(Size { width, height });
        self
    }

    /// Sets the preferred content size. The window system supplies the actual allocation.
    pub const fn size(mut self, width: Pixels, height: Pixels) -> Self {
        self.size = Size { width, height };
        self.content_pixels = None;
        self
    }

    /// Fits fixed-size content to the display at its native pixel density. The
    /// preferred logical size bounds the content until display bounds are known.
    pub const fn fixed_content_size(mut self, pixels: DeviceSize) -> Self {
        self.content_pixels = Some(WindowContentSize::Known(pixels));
        self.resizable = false;
        self
    }

    /// Shows the window at its fitted size once its natural dimensions are available.
    pub const fn deferred_content_size(mut self, size: &'a PendingContentSize) -> Self {
        self.content_pixels = Some(WindowContentSize::Pending(size));
        self.resizable = false;
        self
    }

    /// Limits fixed pixel content to a fraction of each available dimension (0 to 1).
    pub fn content_bounds_fraction(mut self, fraction: f32) -> Self {
        self.content_bounds_fraction = fraction.clamp(0.0, 1.0);
        self
    }
}

/// Input or a frame opportunity delivered on the window's event thread.
pub enum WindowEvent {
    /// The host confirmed a new top-level presentation state.
    StateChanged(WindowState),
    /// A positioned sample or the end of a pointer sequence.
    Pointer(PointerInput),
    /// A file-drop recipient gained its first hovering drag or lost its last one.
    FileDropHover {
        /// Recipient in the submitted frame.
        target: crate::NodeId,
        /// Whether an external file drag is over the target.
        hovered: bool,
    },
    /// Whether the window currently has native keyboard focus.
    KeyboardFocus(bool),
    /// A layout-resolved key press or release for this window.
    Key(crate::keyboard::KeyEvent),
    /// A text edit from the active platform input method.
    TextInput(crate::text::TextInputEvent),
    /// A requested frame opportunity with a monotonic animation timestamp.
    /// Timestamps in one window share an origin and can be subtracted to measure cadence.
    FrameReady(std::time::Duration),
}

/// The format a renderer submits to a compatible window.
pub trait Presentation {
    /// One submission, which may borrow the renderer's output.
    type Frame<'a>;
}

/// Hosts a window and owns native events and presentation resources.
pub trait Platform {
    /// Presentation format accepted by this implementation.
    type Target: Presentation;

    /// Opens a window and runs or registers its event handler.
    fn run_window(
        &self,
        options: WindowOptions<'_>,
        handler: Box<dyn WindowHandler<Self::Target>>,
    ) -> Result<()>;
}

/// Work requested by a handler while processing one window event.
#[derive(Default)]
pub struct EventResponse {
    /// Input claimed by the view, including default actions. A passive key
    /// listener or a redraw alone leaves the input available to the host.
    pub consumed: bool,
    /// Schedule a frame for pending UI changes.
    pub redraw: bool,
    /// Apply this operation to the originating window during dispatch.
    pub window_control: Option<WindowControl>,
}

/// Application side of a single window. All calls are serialized on its event thread.
pub trait WindowHandler<T: Presentation> {
    /// Returns the UI's shared text shaper when this handler mounts a Solor [`crate::Ui`].
    fn text_shaper(&self) -> Option<crate::TextShaper> {
        None
    }

    /// Hits a window control in the submitted frame without dispatching a pointer event.
    fn window_control_at(&self, _position: crate::layout::Origin) -> Option<WindowControl> {
        None
    }

    /// Finds a file-drop recipient at a logical position in the submitted frame.
    fn file_drop_target(&self, _position: crate::layout::Origin) -> Option<crate::NodeId> {
        None
    }

    /// Delivers local paths to the recipient captured at release. Returns whether it handled the drop.
    fn drop_files(
        &mut self,
        _target: crate::NodeId,
        _paths: &[std::path::PathBuf],
    ) -> Result<bool> {
        Ok(false)
    }

    /// Whether the host should intercept system Back for this window.
    fn handles_back(&self) -> Result<bool> {
        Ok(false)
    }

    /// Delivers a Back gesture or button press. Return false to allow the host action.
    fn dispatch_back(&mut self, _event: crate::BackEvent) -> Result<bool> {
        Ok(false)
    }

    /// Identifies the current text-input focus within this window. The token changes
    /// when a field regains focus so queued edits can be matched to their session.
    fn text_input_session(&self) -> Option<u64> {
        None
    }

    /// Returns the focused editor's keyboard layout hint.
    fn text_input_purpose(&self) -> crate::text::TextInputPurpose {
        crate::text::TextInputPurpose::Text
    }

    /// Returns whether the focused editor requests multiline text entry.
    fn text_input_multiline(&self) -> bool {
        false
    }

    /// Returns the focused editor's entry mode (`SingleLine`, `Multiline`, or `Password`).
    fn text_input_mode(&self) -> crate::text::TextInputMode {
        if self.text_input_multiline() {
            crate::text::TextInputMode::Multiline
        } else {
            crate::text::TextInputMode::SingleLine
        }
    }

    /// Returns whether the focused editor currently allows IME composition.
    fn text_input_ime_enabled(&self) -> bool {
        self.text_input_session().is_some()
    }

    /// Returns the focused insertion point in logical window coordinates.
    fn caret_bounds(&self) -> Option<crate::text::CaretBounds> {
        None
    }

    /// Borrows the focused editor when its contents may be shared with the input method.
    fn input_method_state(&mut self) -> Option<&crate::text::TextInputState> {
        None
    }

    /// Queries the focused editor for committed context within the host's byte budget.
    fn surrounding_text(&mut self, max_bytes: usize) -> Option<crate::text::SurroundingText<'_>> {
        self.input_method_state()?.surrounding_text(max_bytes)
    }

    /// Informs the view whether native resize controls are available before the first frame.
    fn set_window_resizable(&mut self, _resizable: bool) -> Result<()> {
        Ok(())
    }

    /// Supplies the system clipboard for this window.
    fn set_clipboard(&mut self, _clipboard: std::rc::Rc<dyn crate::clipboard::PlatformClipboard>) {}

    /// Enables or disables semantic control-tree tracking for this window.
    fn set_semantics_enabled(&mut self, _enabled: bool) -> Result<()> {
        Ok(())
    }

    /// Enables semantics if needed and returns a baseline semantic tree snapshot.
    fn semantic_tree(&mut self) -> Result<Option<crate::SemanticTree>> {
        Ok(None)
    }

    /// Returns incremental semantic updates since the previous snapshot or update, if any.
    fn take_semantic_updates(&mut self) -> Result<Option<crate::SemanticUpdate>> {
        Ok(None)
    }

    /// Dispatches a coordinate-free semantic action to `target`, returning whether it was handled.
    fn dispatch_semantic_action(
        &mut self,
        _target: crate::SemanticNodeId,
        _action: crate::SemanticAction,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Polls foreground work before checking redraw deadlines. The waker interrupts
    /// the event loop when a pending task becomes ready.
    fn poll_tasks(&mut self, _waker: &std::task::Waker) -> Result<()> {
        Ok(())
    }

    /// Handles an event and returns any requested redraw and native window operation.
    fn event(&mut self, event: WindowEvent) -> Result<EventResponse>;

    /// Cursor requested for this mouse after input delivery or frame submission.
    fn pointer_cursor(&self, _pointer: crate::pointer::PointerId) -> crate::style::Cursor {
        crate::style::Cursor::Default
    }

    /// Earliest monotonic deadline for an on-demand redraw. Recheck after input or submission.
    fn next_redraw(&self) -> Option<Instant> {
        None
    }

    /// Prepares output for the current logical allocation and device scale.
    fn frame(&mut self, size: Size, scale: RasterScale) -> Result<T::Frame<'_>>;

    /// Acknowledges successful submission, including a frame with unchanged pixels.
    /// This is the point at which a view may accept its prepared pointer geometry.
    fn frame_submitted(&mut self) -> Result<()> {
        Ok(())
    }

    /// Releases transient offscreen caches after a visible window has been idle.
    fn trim_idle(&mut self) {}

    /// Releases retained rendering caches while the window is hidden or minimized.
    fn trim_hidden(&mut self) {}
}
