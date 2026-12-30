//! Window lifecycle, modal hierarchy, and host-state listeners.
use crate::{
    drag::is_pointer_drag_event,
    motion::{AccentObserver, MotionObserver},
    placement,
};
use block2::StackBlock;
use futures_channel::oneshot;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor,
    NSColorSpace, NSEvent, NSHapticFeedbackManager, NSHapticFeedbackPattern,
    NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer, NSView, NSWindow,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_core_foundation::CGFloat;
use objc2_foundation::{NSArray, NSRect};
use solor::{
    Instant, Pixels, Rgba,
    layout::Size,
    platform::{
        AppMenu, AppMenuPresentation, BackdropCapabilities, BackdropFallback, BackdropRegion,
        ColorScheme, DisplayInfo, FileDrag, FrameStats, HapticFeedback, PlatformWindow,
        SurfaceRect, SystemDragEvent, SystemDragResponse, TitleBarControls, WindowControl,
        WindowHandle, WindowListeners, WindowPlacement, WindowState, WindowSubscription,
    },
    style::Corners,
};
use std::{
    cell::{Cell, RefCell},
    future::ready,
    io,
    path::PathBuf,
    rc::{Rc, Weak},
};

pub(crate) const MAX_BACKDROP_REGIONS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlurRegionEntry {
    pub(crate) rect: SurfaceRect,
    pub(crate) radii: Corners<Pixels>,
}

pub(crate) fn validate_backdrop_region(region: &BackdropRegion) -> io::Result<()> {
    let invalid = |msg| io::Error::new(io::ErrorKind::InvalidInput, msg);
    let bounds = region.bounds;
    if !bounds.origin.x.get().is_finite()
        || !bounds.origin.y.get().is_finite()
        || !bounds.size.width.get().is_finite()
        || !bounds.size.height.get().is_finite()
        || bounds.size.width.get() <= 0.0
        || bounds.size.height.get() <= 0.0
    {
        return Err(invalid("invalid backdrop rectangle"));
    }
    let r = region.radii;
    if ![r.top_left, r.top_right, r.bottom_right, r.bottom_left]
        .iter()
        .all(|v| v.is_extent())
        || !region.corner_exponent.is_finite()
        || region.corner_exponent < 2.0
    {
        return Err(invalid("invalid backdrop corner radius or exponent"));
    }
    let m = region.material;
    let unit = |x: f32| (0.0..=1.0).contains(&x);
    if ![m.blur_radius, m.bevel_width, m.dispersion, m.rim_width]
        .iter()
        .all(|v| v.is_extent())
        || !m.refraction.get().is_finite()
        || !m.bevel_power.is_finite()
        || m.bevel_power <= 0.0
        || !unit(m.frost)
        || !unit(m.edge_frost)
        || !m.contrast.is_finite()
        || m.contrast < 0.0
        || !m.saturation.is_finite()
        || m.saturation < 0.0
        || !(-1.0..=1.0).contains(&m.brightness)
        || !unit(m.sheen)
        || !unit(m.caustic)
        || !m.light_angle.is_finite()
        || !(0.0..=0.25).contains(&m.noise)
    {
        return Err(invalid("invalid backdrop material parameters"));
    }
    Ok(())
}

pub(crate) fn map_haptic_pattern(feedback: HapticFeedback) -> NSHapticFeedbackPattern {
    match feedback {
        HapticFeedback::Selection | HapticFeedback::GestureStart | HapticFeedback::GestureEnd => {
            NSHapticFeedbackPattern::Alignment
        }
        HapticFeedback::Confirm | HapticFeedback::Reject => NSHapticFeedbackPattern::LevelChange,
        HapticFeedback::LongPress => NSHapticFeedbackPattern::Generic,
    }
}

pub(crate) struct PendingFileDrag {
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) trigger_event: Retained<NSEvent>,
    pub(crate) result: oneshot::Sender<io::Result<bool>>,
}

#[derive(Clone)]
pub(crate) struct NativeWindowBridge {
    pub(crate) ns_window: Retained<NSWindow>,
    pub(crate) ns_view: Retained<NSView>,
    pub(crate) min_size: Option<Size>,
    pub(crate) max_size: Option<Size>,
}

type DragEventHandler = Rc<RefCell<dyn FnMut(SystemDragEvent) -> SystemDragResponse>>;

/// Shared UI-thread lifecycle and modal tracking for a macOS window.
pub struct WindowLife {
    pub(crate) schedule: solor::platform::FrameSchedule,
    pub(crate) text_shaper: std::cell::OnceCell<solor::TextShaper>,
    #[cfg(feature = "gpu")]
    pub(crate) gpu_hooks: std::cell::OnceCell<std::rc::Weak<solor_render_gpu::GpuRenderHooks>>,
    pub(crate) redraw_requested: Cell<bool>,
    pub(crate) drawing: Cell<bool>,
    open: Cell<bool>,
    is_popup: bool,
    should_close: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    state: Cell<Option<WindowState>>,
    state_listeners: WindowListeners<WindowState>,
    reduced_motion: Cell<bool>,
    motion_listeners: WindowListeners<bool>,
    motion_observer: Cell<Option<MotionObserver>>,
    accent_observer: Cell<Option<AccentObserver>>,
    color_scheme: Cell<Option<ColorScheme>>,
    color_scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_color: Cell<Option<Rgba>>,
    accent_color_listeners: WindowListeners<Option<Rgba>>,
    client_decorations: Cell<bool>,
    decoration_listeners: WindowListeners<bool>,
    modal_parent: Weak<Self>,
    modal_children: RefCell<Vec<Weak<Self>>>,
    cancel_pointer: Cell<bool>,
    activate_requested: Cell<bool>,
    native: RefCell<Option<NativeWindowBridge>>,
    resizable: Cell<bool>,
    always_on_top: Cell<bool>,
    visible: Cell<bool>,
    normal_frame: Cell<Option<NSRect>>,
    pending_title: Cell<Option<String>>,
    pending_fullscreen: Cell<Option<bool>>,
    pending_visible: Cell<Option<bool>>,
    pending_minimize: Cell<bool>,
    pending_maximized: Cell<Option<bool>>,
    pending_always_on_top: Cell<Option<bool>>,
    pending_placement: RefCell<Option<WindowPlacement>>,
    pending_file_drag: RefCell<Option<PendingFileDrag>>,
    file_drag_active: Cell<bool>,
    wants_pointer_lock: Cell<bool>,
    pointer_locked: Cell<bool>,
    pointer_lock_listeners: WindowListeners<bool>,
    relative_pointer_listeners: WindowListeners<[f64; 2]>,
    rendered_frames: Cell<u64>,
    submitted_frames: Cell<u64>,
    blur_region: RefCell<Option<Vec<BlurRegionEntry>>>,
    app_menu: RefCell<Option<AppMenu>>,
    app_menu_generation: Cell<u64>,
    app_menu_presentation: Cell<AppMenuPresentation>,
    app_menu_presentation_listeners: WindowListeners<AppMenuPresentation>,
    app_menu_action_listeners: WindowListeners<String>,
    system_drag_handler: Rc<RefCell<Option<(u64, DragEventHandler)>>>,
    next_drag_handler_token: Cell<u64>,
    video_output: std::cell::RefCell<Option<std::sync::Arc<dyn solor::platform::VideoOutput>>>,
    revisit: Rc<Cell<bool>>,
    on_wake: Rc<dyn Fn()>,
}

impl WindowLife {
    /// Creates a new open window lifecycle node linked to the event loop wakeup flag.
    pub fn new(
        revisit: Rc<Cell<bool>>,
        modal_parent: Weak<Self>,
        client_decorations: bool,
        on_wake: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Self::create_with_role(revisit, modal_parent, client_decorations, false, on_wake)
    }

    pub(crate) fn new_popup(revisit: Rc<Cell<bool>>, on_wake: Rc<dyn Fn()>) -> Rc<Self> {
        Self::create_with_role(revisit, Weak::new(), false, true, on_wake)
    }

    fn create_with_role(
        revisit: Rc<Cell<bool>>,
        modal_parent: Weak<Self>,
        client_decorations: bool,
        is_popup: bool,
        on_wake: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        Rc::new(Self {
            #[cfg(feature = "gpu")]
            gpu_hooks: Default::default(),
            text_shaper: Default::default(),
            schedule: Default::default(),
            redraw_requested: Cell::default(),
            drawing: Cell::default(),
            open: Cell::new(true),
            is_popup,
            should_close: RefCell::default(),
            state: Cell::default(),
            state_listeners: WindowListeners::default(),
            reduced_motion: Cell::default(),
            motion_listeners: WindowListeners::default(),
            motion_observer: Cell::default(),
            accent_observer: Cell::default(),
            color_scheme: Cell::default(),
            color_scheme_listeners: WindowListeners::default(),
            accent_color: Cell::default(),
            accent_color_listeners: WindowListeners::default(),
            client_decorations: Cell::new(client_decorations),
            decoration_listeners: WindowListeners::default(),
            modal_parent,
            modal_children: RefCell::default(),
            cancel_pointer: Cell::default(),
            activate_requested: Cell::default(),
            native: RefCell::default(),
            resizable: Cell::new(!is_popup),
            always_on_top: Cell::default(),
            visible: Cell::new(true),
            normal_frame: Cell::default(),
            pending_title: Cell::default(),
            pending_fullscreen: Cell::default(),
            pending_visible: Cell::default(),
            pending_minimize: Cell::default(),
            pending_maximized: Cell::default(),
            pending_always_on_top: Cell::default(),
            pending_placement: RefCell::default(),
            pending_file_drag: RefCell::default(),
            file_drag_active: Cell::default(),
            wants_pointer_lock: Cell::default(),
            pointer_locked: Cell::default(),
            pointer_lock_listeners: WindowListeners::default(),
            relative_pointer_listeners: WindowListeners::default(),
            rendered_frames: Cell::default(),
            submitted_frames: Cell::default(),
            blur_region: RefCell::default(),
            app_menu: RefCell::default(),
            app_menu_generation: Cell::default(),
            app_menu_presentation: Cell::default(),
            app_menu_presentation_listeners: WindowListeners::default(),
            app_menu_action_listeners: WindowListeners::default(),
            system_drag_handler: Rc::default(),
            next_drag_handler_token: Cell::new(1),
            video_output: Default::default(),
            revisit,
            on_wake,
        })
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn set_video_output(
        &self,
        output: Option<std::sync::Arc<dyn solor::platform::VideoOutput>>,
    ) {
        self.video_output.replace(output);
    }

    /// Returns a weak handle referencing this window.
    pub fn handle(self: &Rc<Self>) -> WindowHandle {
        let weak = Rc::downgrade(self);
        WindowHandle::new(weak)
    }

    pub(crate) fn initialize_appearance(self: &Rc<Self>, main: MainThreadMarker) {
        self.reduced_motion
            .set(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion());
        self.motion_observer
            .set(Some(MotionObserver::new(self, main)));
        self.accent_observer
            .set(Some(AccentObserver::new(self, main)));
        let appearance = NSApplication::sharedApplication(main).effectiveAppearance();
        self.update_color_scheme(&appearance);
    }

    pub(crate) fn refresh_reduced_motion(&self) {
        if self.is_open() {
            let reduced = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
            if self.reduced_motion.replace(reduced) != reduced {
                self.motion_listeners.notify(reduced);
            }
        }
    }

    pub(crate) fn refresh_accent_color(&self, main: MainThreadMarker) {
        if self.is_open() {
            let appearance = NSApplication::sharedApplication(main).effectiveAppearance();
            self.update_accent_color(&appearance);
        }
    }

    pub(crate) fn update_color_scheme(&self, appearance: &NSAppearance) {
        if !self.is_open() {
            return;
        }
        #[allow(unsafe_code)]
        // SAFETY: Both names are immutable AppKit constants.
        let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
        let scheme = appearance
            .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]))
            .map(|name| {
                if &*name == dark {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                }
            });
        if self.color_scheme.replace(scheme) != scheme {
            self.color_scheme_listeners.notify(scheme);
        }
        self.update_accent_color(appearance);
    }

    fn update_accent_color(&self, appearance: &NSAppearance) {
        if !self.is_open() {
            return;
        }
        let accent = resolve_control_accent_color(appearance);
        self.set_accent_color(accent);
    }

    fn set_accent_color(&self, accent: Option<Rgba>) {
        if self.is_open() && self.accent_color.replace(accent) != accent {
            self.accent_color_listeners.notify(accent);
        }
    }

    /// Evaluates the close guard for a user-initiated close request and closes if permitted.
    pub fn request_close(&self) -> bool {
        if !self.is_open() || self.blocked() {
            return false;
        }
        let handler = self.should_close.borrow().clone();
        if handler.is_none_or(|allow| allow()) {
            self.close();
            return true;
        }
        false
    }

    /// Records the confirmed top-level state and notifies subscribers when it changed.
    pub fn confirm_state(&self, state: WindowState) -> bool {
        if self.state.replace(Some(state)) == Some(state) {
            return false;
        }
        self.state_listeners.notify(state);
        true
    }

    /// Updates whether client-side decorations are active and notifies subscribers on change.
    pub fn set_client_decorations(&self, enabled: bool) -> bool {
        if self.client_decorations.replace(enabled) == enabled {
            return false;
        }
        self.decoration_listeners.notify(enabled);
        self.mark_revisit();
        true
    }

    /// Links this window as a modal child of `parent`, cancelling active parent input.
    pub fn attach_modal(self: &Rc<Self>, parent: &Self) {
        if !parent.is_open() {
            self.close();
            return;
        }
        if self.is_open() {
            let mut children = parent.modal_children.borrow_mut();
            if children.is_empty() {
                parent.cancel_pointer.set(true);
            }
            children.push(Rc::downgrade(self));
            parent.mark_revisit();
        }
    }

    /// Returns the newest open modal descendant that should receive activation instead.
    pub fn modal_activation_target(&self) -> Option<Rc<Self>> {
        let mut window = self.modal_children.borrow().last()?.upgrade()?;
        loop {
            let next = window
                .modal_children
                .borrow()
                .last()
                .and_then(Weak::upgrade);
            match next {
                Some(child) => window = child,
                None => return Some(window),
            }
        }
    }

    /// Returns true while at least one modal child is open.
    pub fn blocked(&self) -> bool {
        !self.modal_children.borrow().is_empty()
    }

    /// Consumes a pending pointer cancellation caused by opening a modal child.
    pub fn take_pointer_cancel(&self) -> bool {
        self.cancel_pointer.replace(false)
    }

    /// Consumes a pending programmatic activation request.
    pub fn take_activate_request(&self) -> bool {
        self.activate_requested.replace(false)
    }

    pub(crate) fn attach_native(
        &self,
        ns_window: Retained<NSWindow>,
        ns_view: Retained<NSView>,
        resizable: bool,
        always_on_top: bool,
        min_size: Option<Size>,
        max_size: Option<Size>,
    ) {
        let initial_frame = ns_window.frame();
        self.resizable.set(resizable && !self.is_popup);
        self.always_on_top.set(always_on_top && !self.is_popup);
        self.normal_frame.set(Some(initial_frame));
        *self.native.borrow_mut() = Some(NativeWindowBridge {
            ns_window,
            ns_view,
            min_size,
            max_size,
        });
    }

    pub(crate) fn with_ns_view<R>(&self, f: impl FnOnce(&NSView) -> R) -> Option<R> {
        let guard = self.native.borrow();
        guard.as_ref().map(|native| f(&native.ns_view))
    }

    pub(crate) fn request_pointer_lock(&self, locked: bool) -> anyhow::Result<()> {
        self.require_toplevel()?;
        if self.wants_pointer_lock.replace(locked) != locked {
            self.mark_revisit();
        }
        Ok(())
    }

    pub(crate) fn wants_pointer_lock(&self) -> bool {
        self.wants_pointer_lock.get()
    }

    pub(crate) fn is_pointer_locked(&self) -> bool {
        self.pointer_locked.get()
    }

    pub(crate) fn confirm_pointer_locked(&self, locked: bool) {
        if self.pointer_locked.replace(locked) != locked {
            self.pointer_lock_listeners.notify(locked);
        }
    }

    pub(crate) fn observe_pointer_lock(
        &self,
        listener: Box<dyn FnMut(bool)>,
    ) -> WindowSubscription {
        self.pointer_lock_listeners.observe(listener)
    }

    pub(crate) fn observe_relative_pointer(
        &self,
        listener: Box<dyn FnMut([f64; 2])>,
    ) -> WindowSubscription {
        self.relative_pointer_listeners.observe(listener)
    }

    pub(crate) fn notify_relative_pointer(&self, delta: [f64; 2]) {
        if self.is_open() && self.pointer_locked.get() {
            self.relative_pointer_listeners.notify(delta);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_resizable(&self, resizable: bool) {
        self.resizable.set(resizable && !self.is_popup);
    }

    pub(crate) fn set_normal_frame(&self, frame: NSRect) {
        self.normal_frame.set(Some(frame));
    }

    pub(crate) fn sync_normal_frame_from_window(&self) {
        let guard = self.native.borrow();
        let Some(native) = guard.as_ref() else {
            return;
        };
        if !self.is_popup
            && !native
                .ns_window
                .styleMask()
                .contains(NSWindowStyleMask::FullScreen)
            && !native.ns_window.isZoomed()
            && !native.ns_window.isMiniaturized()
        {
            self.normal_frame.set(Some(native.ns_window.frame()));
        }
    }

    pub(crate) fn visible_requested(&self) -> bool {
        self.visible.get()
    }

    pub(crate) fn record_rendered(&self, submitted: bool) {
        self.rendered_frames.set(self.rendered_frames.get() + 1);
        if submitted {
            self.submitted_frames.set(self.submitted_frames.get() + 1);
        }
    }

    pub(crate) fn take_visibility_request(&self) -> Option<bool> {
        self.pending_visible.take()
    }

    pub(crate) fn take_minimize_request(&self) -> bool {
        self.pending_minimize.replace(false)
    }

    pub(crate) fn take_maximized_request(&self) -> Option<bool> {
        self.pending_maximized.take()
    }

    pub(crate) fn take_always_on_top_request(&self) -> Option<bool> {
        self.pending_always_on_top.take()
    }

    pub(crate) fn take_placement_request(&self) -> Option<WindowPlacement> {
        self.pending_placement.borrow_mut().take()
    }

    pub(crate) fn take_file_drag_request(&self) -> Option<PendingFileDrag> {
        self.pending_file_drag.borrow_mut().take()
    }

    pub(crate) fn set_file_drag_active(&self, active: bool) {
        self.file_drag_active.set(active);
    }

    pub(crate) fn take_title_request(&self) -> Option<String> {
        self.pending_title.take()
    }

    pub(crate) fn take_fullscreen_request(&self) -> Option<bool> {
        self.pending_fullscreen.take()
    }

    fn require_open(&self) -> io::Result<()> {
        if self.is_open() {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "window closed"))
        }
    }

    fn require_toplevel(&self) -> io::Result<()> {
        self.require_open()?;
        if self.is_popup {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(())
    }

    pub(crate) fn app_menu(&self) -> Option<AppMenu> {
        self.app_menu.borrow().clone()
    }

    pub(crate) fn has_app_menu(&self) -> bool {
        self.app_menu.borrow().is_some()
    }

    pub(crate) fn app_menu_generation(&self) -> u64 {
        self.app_menu_generation.get()
    }

    pub(crate) fn notify_app_menu_action(&self, action_id: String) {
        if self.is_open() && !self.blocked() {
            self.app_menu_action_listeners.notify(action_id);
            self.mark_revisit();
        }
    }

    pub(crate) fn is_popup(&self) -> bool {
        self.is_popup
    }

    pub(crate) fn dispatch_system_drag(&self, event: SystemDragEvent) -> SystemDragResponse {
        if !self.is_open() || self.blocked() {
            return SystemDragResponse::reject();
        }
        let handler = self
            .system_drag_handler
            .borrow()
            .as_ref()
            .map(|(_, cb)| cb.clone());
        match handler {
            Some(cb) => {
                self.mark_revisit();
                (cb.borrow_mut())(event)
            }
            None => SystemDragResponse::reject(),
        }
    }

    /// Consumes pending background blur regions requested for this window.
    pub(crate) fn take_blur_region(&self) -> Option<Vec<BlurRegionEntry>> {
        self.blur_region.borrow_mut().take()
    }

    fn mark_revisit(&self) {
        self.revisit.set(true);
        (self.on_wake)();
    }
}

impl PlatformWindow for WindowLife {
    fn frame_schedule(&self) -> Option<&solor::platform::FrameSchedule> {
        Some(&self.schedule)
    }

    fn request_redraw(&self) {
        if !self.redraw_requested.replace(true) && !self.drawing.get() {
            (self.on_wake)();
        }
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

    fn title_bar_controls(&self) -> TitleBarControls {
        if self.is_popup {
            TitleBarControls::None
        } else {
            TitleBarControls::NativeLeading {
                inset: solor::px(72.0),
            }
        }
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn video_output(&self) -> Option<std::sync::Arc<dyn solor::platform::VideoOutput>> {
        self.video_output.borrow().clone()
    }

    fn set_visible(&self, visible: bool) -> io::Result<()> {
        self.require_open()?;
        self.visible.set(visible);
        self.pending_visible.set(Some(visible));
        self.mark_revisit();
        Ok(())
    }

    fn display(&self) -> io::Result<DisplayInfo> {
        self.require_open()?;
        let guard = self.native.borrow();
        let native = guard.as_ref().ok_or(io::ErrorKind::Unsupported)?;
        let (info, _) = placement::display_for_window(&native.ns_window)?;
        Ok(info)
    }

    fn placement(&self) -> io::Result<WindowPlacement> {
        self.require_toplevel()?;
        if let Some(mut pending) = self.pending_placement.borrow().clone() {
            if let Some(maximized) = self.pending_maximized.get() {
                pending.maximized = maximized;
            }
            if let Some(fullscreen) = self.pending_fullscreen.get() {
                pending.fullscreen = fullscreen;
            }
            return Ok(pending);
        }
        let guard = self.native.borrow();
        let native = guard.as_ref().ok_or(io::ErrorKind::Unsupported)?;
        let (display, screen) = placement::display_for_window(&native.ns_window)?;
        let fullscreen = self.pending_fullscreen.get().unwrap_or_else(|| {
            native
                .ns_window
                .styleMask()
                .contains(NSWindowStyleMask::FullScreen)
        });
        let maximized = self
            .pending_maximized
            .get()
            .unwrap_or_else(|| native.ns_window.isZoomed());
        let normal = if !fullscreen && !maximized && !native.ns_window.isMiniaturized() {
            let live = native.ns_window.frame();
            self.normal_frame.set(Some(live));
            live
        } else {
            self.normal_frame
                .get()
                .unwrap_or_else(|| native.ns_window.frame())
        };
        let content_rect = native.ns_window.contentRectForFrameRect(normal);
        let content_size = Size {
            width: solor::px((content_rect.size.width as f32).max(1.0)),
            height: solor::px((content_rect.size.height as f32).max(1.0)),
        };
        Ok(placement::placement_from_bounds(
            display.id,
            normal,
            content_size,
            screen.visibleFrame(),
            maximized,
            fullscreen,
        ))
    }

    fn set_placement(&self, next: &WindowPlacement) -> io::Result<()> {
        self.require_toplevel()?;
        if next.maximized && !self.resizable.get() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let (min_size, max_size) = {
            let guard = self.native.borrow();
            match guard.as_ref() {
                Some(native) => {
                    let mtm = MainThreadMarker::from(&*native.ns_window);
                    if placement::find_screen_by_id(&next.display_id, mtm).is_none() {
                        return Err(io::ErrorKind::NotFound.into());
                    }
                    (native.min_size, native.max_size)
                }
                None => (None, None),
            }
        };
        let size = placement::clamp_content_size(next.size, min_size, max_size)?;
        let px_x = f64::from(next.position.x);
        let px_y = f64::from(next.position.y);
        if !px_x.is_finite() || !px_y.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "window position must be finite",
            ));
        }
        let normalized = WindowPlacement {
            display_id: next.display_id.clone(),
            position: next.position,
            size,
            maximized: next.maximized,
            fullscreen: next.fullscreen,
        };
        *self.pending_placement.borrow_mut() = Some(normalized);
        self.pending_maximized.set(None);
        self.pending_fullscreen.set(None);
        self.mark_revisit();
        Ok(())
    }

    fn minimize(&self) -> io::Result<()> {
        self.require_toplevel()?;
        self.pending_minimize.set(true);
        self.mark_revisit();
        Ok(())
    }

    fn set_maximized(&self, maximized: bool) -> io::Result<()> {
        self.require_toplevel()?;
        if !self.resizable.get() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.pending_maximized.set(Some(maximized));
        if let Some(pending) = self.pending_placement.borrow_mut().as_mut() {
            pending.maximized = maximized;
        }
        self.mark_revisit();
        Ok(())
    }

    fn is_always_on_top(&self) -> Option<bool> {
        (!self.is_popup).then(|| self.always_on_top.get())
    }

    fn set_always_on_top(&self, enabled: bool) -> io::Result<()> {
        self.require_toplevel()?;
        self.always_on_top.set(enabled);
        self.pending_always_on_top.set(Some(enabled));
        self.mark_revisit();
        Ok(())
    }

    fn set_title(&self, title: &str) -> std::io::Result<()> {
        self.require_toplevel()?;
        self.pending_title.set(Some(title.to_owned()));
        self.mark_revisit();
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        self.require_toplevel()?;
        self.pending_fullscreen.set(Some(fullscreen));
        if let Some(pending) = self.pending_placement.borrow_mut().as_mut() {
            pending.fullscreen = fullscreen;
        }
        self.mark_revisit();
        Ok(())
    }

    fn activate(&self) {
        if self.is_popup {
            return;
        }
        if let Some(modal) = self.modal_activation_target() {
            if modal.is_open() {
                modal.activate_requested.set(true);
                modal.mark_revisit();
            }
        } else if self.is_open() {
            self.activate_requested.set(true);
            self.mark_revisit();
        }
    }

    fn perform_haptic_feedback(&self, feedback: HapticFeedback) -> bool {
        if !self.is_open() {
            return false;
        }
        let pattern = map_haptic_pattern(feedback);
        let performer = NSHapticFeedbackManager::defaultPerformer();
        performer.performFeedbackPattern_performanceTime(
            pattern,
            NSHapticFeedbackPerformanceTime::Default,
        );
        true
    }

    fn backdrop_capabilities(&self) -> BackdropCapabilities {
        if !self.is_open() {
            return BackdropCapabilities::default();
        }
        BackdropCapabilities {
            standard_blur: true,
            ..BackdropCapabilities::default()
        }
    }

    fn set_backdrop_regions(&self, regions: &[BackdropRegion]) -> io::Result<()> {
        self.require_open()?;
        if regions.len() > MAX_BACKDROP_REGIONS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too many backdrop regions (maximum 32)",
            ));
        }
        for region in regions {
            validate_backdrop_region(region)?;
        }
        let entries = regions
            .iter()
            .filter(|region| region.fallback == BackdropFallback::Blur)
            .map(|region| BlurRegionEntry {
                rect: region.bounds,
                radii: region.radii,
            })
            .collect();
        *self.blur_region.borrow_mut() = Some(entries);
        self.mark_revisit();
        Ok(())
    }

    fn set_background_blur_region(&self, rects: &[SurfaceRect]) -> std::io::Result<()> {
        if self.is_open() {
            let entries = rects
                .iter()
                .copied()
                .map(|rect| BlurRegionEntry {
                    rect,
                    radii: Corners::default(),
                })
                .collect();
            *self.blur_region.borrow_mut() = Some(entries);
            self.mark_revisit();
        }
        Ok(())
    }

    fn window_control_enabled(&self, control: WindowControl) -> bool {
        if !self.is_open() {
            return false;
        }
        if self.is_popup {
            return !matches!(
                control,
                WindowControl::Resize(_)
                    | WindowControl::ToggleMaximize
                    | WindowControl::Minimize
                    | WindowControl::ToggleDecorations
            );
        }
        match control {
            WindowControl::Resize(_) | WindowControl::ToggleMaximize => self.resizable.get(),
            _ => true,
        }
    }

    fn client_decorations(&self) -> bool {
        self.client_decorations.get()
    }

    fn observe_client_decorations(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.decoration_listeners.observe(listener)
    }

    fn state(&self) -> Option<WindowState> {
        self.state.get()
    }

    fn frame_stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            sampled_at: Instant::now(),
            rendered: self.rendered_frames.get(),
            submitted: self.submitted_frames.get(),
            presented: None,
        })
    }

    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.state_listeners.observe(listener)
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.reduced_motion.get()
    }

    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.motion_listeners.observe(listener)
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.color_scheme.get()
    }

    fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        self.color_scheme_listeners.observe(listener)
    }

    fn accent_color(&self) -> Option<Rgba> {
        self.accent_color.get()
    }

    fn observe_accent_color(&self, listener: Box<dyn FnMut(Option<Rgba>)>) -> WindowSubscription {
        self.accent_color_listeners.observe(listener)
    }

    fn set_app_menu(&self, menu: Option<AppMenu>) -> std::io::Result<()> {
        if !self.is_open() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "window closed",
            ));
        }
        if self.is_popup {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        let presentation = if menu.is_some() {
            AppMenuPresentation::Global
        } else {
            AppMenuPresentation::Local
        };
        *self.app_menu.borrow_mut() = menu;
        self.app_menu_generation
            .set(self.app_menu_generation.get().wrapping_add(1).max(1));
        if self.app_menu_presentation.replace(presentation) != presentation {
            self.app_menu_presentation_listeners.notify(presentation);
        }
        self.mark_revisit();
        Ok(())
    }

    fn app_menu_presentation(&self) -> AppMenuPresentation {
        self.app_menu_presentation.get()
    }

    fn observe_app_menu_presentation(
        &self,
        listener: Box<dyn FnMut(AppMenuPresentation)>,
    ) -> WindowSubscription {
        self.app_menu_presentation_listeners.observe(listener)
    }

    fn observe_app_menu_actions(&self, listener: Box<dyn FnMut(String)>) -> WindowSubscription {
        self.app_menu_action_listeners.observe(listener)
    }

    fn drag_files(&self, paths: Vec<PathBuf>) -> FileDrag {
        if !self.is_open() {
            return Box::pin(ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "window closed",
            ))));
        }
        if self.is_popup {
            return Box::pin(ready(Err(io::ErrorKind::Unsupported.into())));
        }
        if paths.is_empty()
            || paths
                .iter()
                .any(|p| !p.is_absolute() || p.as_os_str().as_encoded_bytes().contains(&0))
        {
            return Box::pin(ready(Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "file drag requires absolute paths",
            ))));
        }
        if self.pending_file_drag.borrow().is_some() || self.file_drag_active.get() {
            return Box::pin(ready(Err(io::ErrorKind::WouldBlock.into())));
        }
        if self.blocked() {
            return Box::pin(ready(Ok(false)));
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return Box::pin(ready(Err(io::ErrorKind::Unsupported.into())));
        };
        let Some(trigger_event) = NSApplication::sharedApplication(mtm)
            .currentEvent()
            .filter(|event| is_pointer_drag_event(event))
        else {
            return Box::pin(ready(Ok(false)));
        };
        let (result, receive) = oneshot::channel();
        *self.pending_file_drag.borrow_mut() = Some(PendingFileDrag {
            paths,
            trigger_event,
            result,
        });
        self.mark_revisit();
        Box::pin(async move { receive.await.unwrap_or(Ok(false)) })
    }

    fn set_system_drag_handler(
        &self,
        handler: Box<dyn FnMut(SystemDragEvent) -> SystemDragResponse>,
    ) -> WindowSubscription {
        if !self.is_open() {
            return WindowSubscription::default();
        }
        let token = self.next_drag_handler_token.get();
        self.next_drag_handler_token
            .set(token.wrapping_add(1).max(1));
        *self.system_drag_handler.borrow_mut() = Some((token, Rc::new(RefCell::new(handler))));
        let slot = self.system_drag_handler.clone();
        WindowSubscription::new(move || {
            let mut guard = slot.borrow_mut();
            if guard.as_ref().is_some_and(|(t, _)| *t == token) {
                *guard = None;
            }
        })
    }

    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        self.should_close.replace(Some(handler));
    }

    fn close(&self) {
        if self.open.replace(false) {
            self.pending_title.set(None);
            self.pending_fullscreen.set(None);
            self.pending_visible.set(None);
            self.pending_minimize.set(false);
            self.pending_maximized.set(None);
            self.pending_always_on_top.set(None);
            *self.pending_placement.borrow_mut() = None;
            if let Some(pending) = self.pending_file_drag.borrow_mut().take() {
                let _ = pending.result.send(Ok(false));
            }
            self.file_drag_active.set(false);
            self.wants_pointer_lock.set(false);
            if self.pointer_locked.replace(false) {
                self.pointer_lock_listeners.notify(false);
            }
            self.pointer_lock_listeners.clear();
            self.relative_pointer_listeners.clear();
            *self.native.borrow_mut() = None;
            *self.app_menu.borrow_mut() = None;
            self.app_menu_presentation.set(AppMenuPresentation::Local);
            self.state_listeners.clear();
            self.decoration_listeners.clear();
            self.motion_listeners.clear();
            self.color_scheme_listeners.clear();
            self.accent_color_listeners.clear();
            self.app_menu_presentation_listeners.clear();
            self.app_menu_action_listeners.clear();
            *self.system_drag_handler.borrow_mut() = None;
            self.motion_observer.take();
            self.accent_observer.take();
            if let Some(parent) = self.modal_parent.upgrade() {
                parent
                    .modal_children
                    .borrow_mut()
                    .retain(|child| !std::ptr::eq(child.as_ptr(), self));
            }
            let children = self.modal_children.take();
            for child in children.into_iter().filter_map(|child| child.upgrade()) {
                child.close();
            }
            self.mark_revisit();
        }
    }
}

impl Drop for WindowLife {
    fn drop(&mut self) {
        self.close();
    }
}

fn resolve_control_accent_color(appearance: &NSAppearance) -> Option<Rgba> {
    let resolved = Cell::new(None);
    let block = StackBlock::new(|| {
        let color =
            NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
        resolved.set(color.and_then(|c| {
            srgb_components_to_rgba(
                c.redComponent(),
                c.greenComponent(),
                c.blueComponent(),
                c.alphaComponent(),
            )
        }));
    });
    appearance.performAsCurrentDrawingAppearance(&block);
    resolved.get()
}

fn srgb_components_to_rgba(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat) -> Option<Rgba> {
    let channel = |v: CGFloat| -> Option<u8> {
        v.is_finite()
            .then(|| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    };
    Some(Rgba::new(
        channel(r)?,
        channel(g)?,
        channel(b)?,
        channel(a)?,
    ))
}

#[cfg(test)]
#[path = "../tests/unit/life.rs"]
mod tests;
