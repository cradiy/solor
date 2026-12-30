//! UI-thread lifecycle, insets, appearance, and frame statistics for an iOS window.
use solor::platform::{
    ColorScheme, FrameSchedule, FrameStats, PlatformWindow, TitleBarControls, WindowHandle,
    WindowInsets, WindowListeners, WindowState, WindowSubscription,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

/// Shared UI-thread lifecycle state implementing [`PlatformWindow`] on iOS / iPadOS.
pub(crate) struct WindowLife {
    pub(crate) schedule: FrameSchedule,
    pub(crate) text_shaper: OnceCell<solor::TextShaper>,
    #[cfg(all(target_os = "ios", feature = "gpu"))]
    pub(crate) gpu_hooks: OnceCell<std::rc::Weak<solor_render_gpu::GpuRenderHooks>>,
    redraw_requested: Cell<bool>,
    drawing: Cell<bool>,
    open: Cell<bool>,
    state: Cell<WindowState>,
    state_listeners: WindowListeners<WindowState>,
    insets: Cell<Option<WindowInsets>>,
    inset_listeners: WindowListeners<WindowInsets>,
    reduced_motion: Cell<bool>,
    motion_listeners: WindowListeners<bool>,
    color_scheme: Cell<Option<ColorScheme>>,
    color_scheme_listeners: WindowListeners<Option<ColorScheme>>,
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
            inset_listeners: WindowListeners::default(),
            reduced_motion: Cell::new(false),
            motion_listeners: WindowListeners::default(),
            color_scheme: Cell::new(None),
            color_scheme_listeners: WindowListeners::default(),
            rendered_frames: Cell::new(0),
            submitted_frames: Cell::new(0),
            close_guard: RefCell::new(None),
            on_wake,
        })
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

    /// Updates safe area / host insets and notifies observers when changed.
    pub(crate) fn set_insets(&self, insets: WindowInsets) -> bool {
        if self.insets.replace(Some(insets)) != Some(insets) {
            self.inset_listeners.notify(insets);
            true
        } else {
            false
        }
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
        *self.close_guard.borrow_mut() = None;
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

    fn text_shaper(&self) -> Option<solor::TextShaper> {
        self.text_shaper.get().cloned()
    }

    fn attach_text_shaper(&self, shaper: solor::TextShaper) {
        let _ = self.text_shaper.set(shaper);
    }

    fn is_open(&self) -> bool {
        self.open.get()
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
