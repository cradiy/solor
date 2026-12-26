//! Window lifecycle, modal hierarchy, and host-state listeners.
use crate::motion::{AccentObserver, MotionObserver};
use block2::StackBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor,
    NSColorSpace, NSWorkspace,
};
use objc2_core_foundation::CGFloat;
use objc2_foundation::NSArray;
use solor::{
    Rgba,
    platform::{
        AppMenu, AppMenuPresentation, ColorScheme, PlatformWindow, SurfaceRect, SystemDragEvent,
        SystemDragResponse, TitleBarControls, WindowHandle, WindowListeners, WindowState,
        WindowSubscription,
    },
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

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
    pending_title: Cell<Option<String>>,
    pending_fullscreen: Cell<Option<bool>>,
    blur_region: RefCell<Option<Vec<SurfaceRect>>>,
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
            pending_title: Cell::default(),
            pending_fullscreen: Cell::default(),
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

    pub(crate) fn take_title_request(&self) -> Option<String> {
        self.pending_title.take()
    }

    pub(crate) fn take_fullscreen_request(&self) -> Option<bool> {
        self.pending_fullscreen.take()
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

    /// Consumes pending background blur rectangles requested for this window.
    pub fn take_blur_region(&self) -> Option<Vec<SurfaceRect>> {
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

    fn set_title(&self, title: &str) -> std::io::Result<()> {
        if !self.is_open() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "window closed",
            ));
        }
        if self.is_popup {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        self.pending_title.set(Some(title.to_owned()));
        self.mark_revisit();
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> std::io::Result<()> {
        if !self.is_open() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "window closed",
            ));
        }
        if self.is_popup {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        self.pending_fullscreen.set(Some(fullscreen));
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

    fn set_background_blur_region(&self, rects: &[SurfaceRect]) -> std::io::Result<()> {
        if self.is_open() {
            *self.blur_region.borrow_mut() = Some(rects.to_vec());
            self.mark_revisit();
        }
        Ok(())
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
            self.pending_fullscreen.set(None);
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
