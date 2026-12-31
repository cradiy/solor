//! UI-thread lifecycle, insets, appearance, orientation, haptics, and frame statistics for iOS.
use crate::insets::with_ime_bottom;
use solor::{
    Rgba,
    platform::{
        ColorScheme, DisplayInfo, FrameSchedule, FrameStats, HapticFeedback, PlatformWindow,
        ScreenOrientation, SystemBarAppearance, TitleBarControls, WindowHandle, WindowInsets,
        WindowListeners, WindowState, WindowSubscription,
    },
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    io,
    rc::Rc,
};

/// Shared UI-thread lifecycle state implementing [`PlatformWindow`] on iOS / iPadOS.
pub(crate) struct WindowLife {
    pub(crate) schedule: FrameSchedule,
    pub(crate) text_shaper: OnceCell<solor::TextShaper>,
    #[cfg(all(target_os = "ios", feature = "gpu"))]
    pub(crate) gpu_hooks: OnceCell<std::rc::Weak<solor_render_gpu::GpuRenderHooks>>,
    #[cfg(target_os = "ios")]
    video_output: RefCell<Option<std::sync::Arc<dyn solor::platform::VideoOutput>>>,
    #[cfg(target_os = "ios")]
    video_output_listeners: RefCell<Vec<std::sync::Weak<solor::platform::VideoOutputListener>>>,
    redraw_requested: Cell<bool>,
    drawing: Cell<bool>,
    open: Cell<bool>,
    state: Cell<WindowState>,
    state_listeners: WindowListeners<WindowState>,
    insets: Cell<Option<WindowInsets>>,
    ime_bottom: Cell<f64>,
    inset_listeners: WindowListeners<WindowInsets>,
    reduced_motion: Cell<bool>,
    motion_listeners: WindowListeners<bool>,
    color_scheme: Cell<Option<ColorScheme>>,
    color_scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_color: Cell<Option<Rgba>>,
    accent_color_listeners: WindowListeners<Option<Rgba>>,
    display: RefCell<Option<DisplayInfo>>,
    system_bar_appearance: Cell<SystemBarAppearance>,
    system_bar_dirty: Cell<bool>,
    screen_orientation: Cell<ScreenOrientation>,
    orientation_dirty: Cell<bool>,
    soft_keyboard_request: Cell<Option<bool>>,
    rendered_frames: Cell<u64>,
    submitted_frames: Cell<u64>,
    close_guard: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    on_wake: Rc<dyn Fn()>,
}

impl WindowLife {
    /// Creates a new open iOS window lifecycle handle bound to a host wake callback.
    pub(crate) fn new(on_wake: Rc<dyn Fn()>) -> Rc<Self> {
        Rc::new(Self {
            schedule: FrameSchedule::default(),
            text_shaper: OnceCell::new(),
            #[cfg(all(target_os = "ios", feature = "gpu"))]
            gpu_hooks: OnceCell::new(),
            #[cfg(target_os = "ios")]
            video_output: RefCell::new(None),
            #[cfg(target_os = "ios")]
            video_output_listeners: RefCell::new(Vec::new()),
            redraw_requested: Cell::new(true),
            drawing: Cell::new(false),
            open: Cell::new(true),
            state: Cell::new(WindowState {
                active: true,
                maximized: false,
                fullscreen: false,
            }),
            state_listeners: WindowListeners::default(),
            insets: Cell::new(None),
            ime_bottom: Cell::new(0.0),
            inset_listeners: WindowListeners::default(),
            reduced_motion: Cell::new(false),
            motion_listeners: WindowListeners::default(),
            color_scheme: Cell::new(None),
            color_scheme_listeners: WindowListeners::default(),
            accent_color: Cell::new(None),
            accent_color_listeners: WindowListeners::default(),
            display: RefCell::new(None),
            system_bar_appearance: Cell::new(SystemBarAppearance::default()),
            system_bar_dirty: Cell::new(false),
            screen_orientation: Cell::new(ScreenOrientation::Automatic),
            orientation_dirty: Cell::new(false),
            soft_keyboard_request: Cell::new(None),
            rendered_frames: Cell::new(0),
            submitted_frames: Cell::new(0),
            close_guard: RefCell::new(None),
            on_wake,
        })
    }

    /// Updates the native Metal video output attached to this window and notifies listeners.
    #[cfg(all(target_os = "ios", feature = "gpu"))]
    pub(crate) fn set_video_output(
        &self,
        output: Option<std::sync::Arc<dyn solor::platform::VideoOutput>>,
    ) {
        self.video_output.replace(output.clone());
        let Some(output) = output else {
            return;
        };
        let mut active = Vec::new();
        self.video_output_listeners.borrow_mut().retain(|weak| {
            if let Some(listener) = weak.upgrade() {
                active.push(listener);
                true
            } else {
                false
            }
        });
        for listener in active {
            listener(output.clone());
        }
    }

    /// Creates a [`WindowHandle`] referring to this window.
    pub(crate) fn handle(self: &Rc<Self>) -> WindowHandle {
        let weak: std::rc::Weak<dyn PlatformWindow> = Rc::downgrade(self) as _;
        WindowHandle::new(weak)
    }

    /// Marks whether a frame is currently being recorded/presented.
    pub(crate) fn set_drawing(&self, drawing: bool) {
        self.drawing.set(drawing);
    }

    /// Returns and clears the pending redraw flag.
    pub(crate) fn take_redraw_requested(&self) -> bool {
        self.redraw_requested.replace(false)
    }

    /// Updates active window state and notifies observers on change.
    pub(crate) fn set_active(&self, active: bool) {
        let next = WindowState {
            active,
            ..self.state.get()
        };
        if self.state.replace(next) != next {
            self.state_listeners.notify(next);
        }
    }

    /// Updates safe area insets while preserving the current software keyboard IME inset.
    pub(crate) fn set_insets(&self, safe_area_insets: WindowInsets) -> bool {
        let merged = with_ime_bottom(safe_area_insets, self.ime_bottom.get());
        if self.insets.replace(Some(merged)) != Some(merged) {
            self.inset_listeners.notify(merged);
            true
        } else {
            false
        }
    }

    /// Updates the software keyboard bottom overlap in logical points and notifies observers.
    pub(crate) fn set_ime_bottom(&self, bottom: f64) -> bool {
        let clamped = if bottom.is_finite() && bottom > 0.0 {
            bottom
        } else {
            0.0
        };
        self.ime_bottom.set(clamped);
        let base = self.insets.get().unwrap_or_default();
        let merged = with_ime_bottom(base, clamped);
        if self.insets.replace(Some(merged)) != Some(merged) {
            self.inset_listeners.notify(merged);
            true
        } else {
            false
        }
    }

    /// Returns the currently requested system bar appearance.
    pub(crate) fn system_bar_appearance(&self) -> SystemBarAppearance {
        self.system_bar_appearance.get()
    }

    /// Returns and clears whether system bar appearance changed since last flush.
    pub(crate) fn take_system_bar_dirty(&self) -> bool {
        self.system_bar_dirty.replace(false)
    }

    /// Returns the currently requested screen orientation.
    pub(crate) fn screen_orientation(&self) -> ScreenOrientation {
        self.screen_orientation.get()
    }

    /// Returns and clears whether screen orientation changed since last flush.
    pub(crate) fn take_orientation_dirty(&self) -> bool {
        self.orientation_dirty.replace(false)
    }

    /// Returns and clears any explicit software keyboard show/hide request.
    pub(crate) fn take_soft_keyboard_request(&self) -> Option<bool> {
        self.soft_keyboard_request.take()
    }

    /// Updates the system color scheme and notifies observers when changed.
    pub(crate) fn set_color_scheme(&self, scheme: Option<ColorScheme>) -> bool {
        if self.color_scheme.replace(scheme) != scheme {
            self.color_scheme_listeners.notify(scheme);
            true
        } else {
            false
        }
    }

    /// Updates the system/view accent tint color and notifies observers when changed.
    pub(crate) fn set_accent_color(&self, color: Option<Rgba>) -> bool {
        if self.accent_color.replace(color) != color {
            self.accent_color_listeners.notify(color);
            true
        } else {
            false
        }
    }

    /// Updates the current screen [`DisplayInfo`] snapshot.
    pub(crate) fn set_display(&self, display: DisplayInfo) {
        self.display.replace(Some(display));
    }

    /// Updates the reduced-motion preference and notifies observers when changed.
    pub(crate) fn set_reduced_motion(&self, reduced: bool) -> bool {
        if self.reduced_motion.replace(reduced) != reduced {
            self.motion_listeners.notify(reduced);
            true
        } else {
            false
        }
    }

    /// Records a rendered frame count increment.
    pub(crate) fn record_rendered(&self) {
        self.rendered_frames
            .set(self.rendered_frames.get().saturating_add(1));
    }

    /// Records a submitted frame count increment.
    pub(crate) fn record_submitted(&self) {
        self.submitted_frames
            .set(self.submitted_frames.get().saturating_add(1));
    }

    /// Retires the window and clears all active listeners.
    pub(crate) fn mark_closed(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.state_listeners.clear();
        self.inset_listeners.clear();
        self.motion_listeners.clear();
        self.color_scheme_listeners.clear();
        self.accent_color_listeners.clear();
        self.display.replace(None);
        *self.close_guard.borrow_mut() = None;
        #[cfg(target_os = "ios")]
        {
            self.video_output.replace(None);
            self.video_output_listeners.borrow_mut().clear();
        }
    }
}

impl PlatformWindow for WindowLife {
    fn frame_schedule(&self) -> Option<&FrameSchedule> {
        Some(&self.schedule)
    }

    fn request_redraw(&self) {
        if !self.open.get() {
            return;
        }
        self.redraw_requested.set(true);
        if !self.drawing.get() {
            (self.on_wake)();
        }
    }

    #[cfg(all(target_os = "ios", feature = "gpu"))]
    fn renderer_context(&self) -> Option<Rc<dyn std::any::Any>> {
        Some(self.gpu_hooks.get()?.upgrade()?)
    }

    #[cfg(target_os = "ios")]
    fn video_output(&self) -> Option<std::sync::Arc<dyn solor::platform::VideoOutput>> {
        self.video_output.borrow().clone()
    }

    #[cfg(target_os = "ios")]
    fn observe_video_output(
        &self,
        listener: std::sync::Weak<solor::platform::VideoOutputListener>,
    ) {
        if self.is_open() {
            self.video_output_listeners.borrow_mut().push(listener);
        }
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

    fn display(&self) -> io::Result<DisplayInfo> {
        if !self.open.get() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "window closed"));
        }
        self.display
            .borrow()
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "display unavailable"))
    }

    fn set_system_bar_appearance(&self, appearance: SystemBarAppearance) -> io::Result<()> {
        if !self.open.get() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "window closed"));
        }
        if self.system_bar_appearance.replace(appearance) != appearance {
            self.system_bar_dirty.set(true);
            (self.on_wake)();
        }
        Ok(())
    }

    fn set_screen_orientation(&self, orientation: ScreenOrientation) -> io::Result<()> {
        if !self.open.get() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "window closed"));
        }
        if self.screen_orientation.replace(orientation) != orientation {
            self.orientation_dirty.set(true);
            (self.on_wake)();
        }
        Ok(())
    }

    fn set_soft_keyboard_visible(&self, visible: bool) -> io::Result<()> {
        if !self.open.get() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "window closed"));
        }
        self.soft_keyboard_request.set(Some(visible));
        (self.on_wake)();
        Ok(())
    }

    fn perform_haptic_feedback(&self, feedback: HapticFeedback) -> bool {
        #[cfg(target_os = "ios")]
        {
            if !self.open.get() {
                return false;
            }
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                return crate::haptics::perform_haptic(feedback, mtm);
            }
            false
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = feedback;
            false
        }
    }

    fn title_bar_controls(&self) -> TitleBarControls {
        TitleBarControls::None
    }

    fn state(&self) -> Option<WindowState> {
        self.is_open().then(|| self.state.get())
    }

    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        self.state_listeners.observe(listener)
    }

    fn insets(&self) -> Option<WindowInsets> {
        self.is_open().then(|| self.insets.get()).flatten()
    }

    fn observe_insets(&self, listener: Box<dyn FnMut(WindowInsets)>) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        self.inset_listeners.observe(listener)
    }

    fn frame_stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            sampled_at: solor::Instant::now(),
            rendered: self.rendered_frames.get(),
            submitted: self.submitted_frames.get(),
            presented: None,
        })
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion.get()
    }

    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        self.motion_listeners.observe(listener)
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme.get()
    }

    fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        self.color_scheme_listeners.observe(listener)
    }

    fn accent_color(&self) -> Option<Rgba> {
        self.is_open().then(|| self.accent_color.get()).flatten()
    }

    fn observe_accent_color(&self, listener: Box<dyn FnMut(Option<Rgba>)>) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        self.accent_color_listeners.observe(listener)
    }

    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        if self.is_open() {
            *self.close_guard.borrow_mut() = Some(handler);
        }
    }

    fn close(&self) {
        self.mark_closed();
    }
}

#[cfg(test)]
#[path = "../tests/unit/life.rs"]
mod tests;
