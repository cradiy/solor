use super::{
    DamageAudit, Mapping, Wayland, Window, WindowView,
    activation::{Activation, ActivationTarget},
    buffer::PixelOrder,
    extension::{Extensions, WaylandExtension, WaylandSurface},
    floating,
    parent::Toplevels,
    pointer,
    role::{ContentPixels, Request, Role},
};
use crate::{
    layer_shell::LayerShellOptions,
    popup::PopupHandle,
    surface_control::{BackdropRequest, Binding, Control},
};
use anyhow::Context as _;
use rustix::event::PollFlags;
use solor::{
    Instant,
    platform::{
        AppMenu, AppMenuPresentation, BackdropCapabilities, BackdropRegion, ColorScheme,
        FrameStats, PlatformWindow, SurfaceRect, SystemDragEnd, SystemDragEvent, SystemDragId,
        SystemDragOptions, SystemDragResponse, SystemDragSession, TitleBarControls,
        WindowBackground, WindowControl, WindowEvent, WindowHandle, WindowHandler, WindowListeners,
        WindowOptions, WindowState, WindowSubscription,
    },
    raster::Rgba8,
};
#[cfg(feature = "gpu")]
use solor_render_gpu::GpuRenderHooks;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    rc::{Rc, Weak},
};
use wayland_client::{
    Connection, EventQueue, Proxy, QueueHandle,
    backend::{ObjectId, WaylandError},
    globals::{GlobalList, registry_queue_init},
    protocol::{wl_compositor, wl_shm, wl_surface},
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
    fractional_scale::v1::client::wp_fractional_scale_manager_v1,
    pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
    presentation_time::client::wp_presentation, viewporter::client::wp_viewporter,
};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;

#[derive(Default)]
pub(super) struct Desktop {
    pub(super) menus: Rc<super::menu::Menus>,
    pub(super) app_menus: super::app_menu::Managers,
    pub(super) locks: Rc<super::session_lock::Locks>,
    pub(super) effects: super::background_effect::Managers,
    pub(super) file_drags: HashMap<u32, super::clipboard::Drag>,
    pub(super) file_drop_hover: smallvec::SmallVec<[(ObjectId, solor::NodeId); 1]>,
    pub(super) file_drops: Vec<super::clipboard::PendingDrop>,
    pub(super) native_drag: Option<super::drag::ActiveNativeDrag>,
    pub(super) incoming_native_drag: HashMap<u32, super::drag::IncomingNativeDrag>,
    pub(super) compositor_handle: Option<wl_compositor::WlCompositor>,
    pub(super) clipboard: Option<Rc<super::clipboard::Clipboard>>,
    pub(super) text_inputs: Option<super::text_input::Manager>,
    pub(super) activation: Option<Rc<Activation>>,
    pub(super) popup_only: bool,
    pub(super) monotonic_presentation: bool,
    pub(super) trace_submissions: bool,
    pub(super) windows: HashMap<ObjectId, Window>,
    pub(super) seats: Vec<pointer::Seat>,
    pub(super) outputs: Option<super::output::OutputScales>,
    pub(super) pointer_locks: Option<pointer::PointerLocks>,
    pub(super) pointer_gestures: Option<ZwpPointerGesturesV1>,
    pub(super) cursor_shapes: Option<WpCursorShapeManagerV1>,
    pub(super) rgb_opaque: bool,
    pub(super) rgb_transparent: bool,
}

impl Desktop {
    fn order(&self, background: WindowBackground) -> PixelOrder {
        match background {
            WindowBackground::Opaque if self.rgb_opaque => PixelOrder::Rgb,
            WindowBackground::Transparent if self.rgb_transparent => PixelOrder::Rgb,
            _ => PixelOrder::Bgr,
        }
    }
}

/// A UI-thread handle for opening windows on a running Wayland connection.
#[derive(Clone)]
pub struct WaylandApplication(Weak<WindowFactory>);

type WindowErrorHandler = dyn Fn(WindowHandle, &anyhow::Error);

impl WaylandApplication {
    /// Returns the CPU pixel budget used when mounting shell surfaces on this host.
    pub fn shell_cpu_pixel_budget(&self) -> anyhow::Result<Option<u64>> {
        Ok(self.factory()?.shell_cpu_pixel_budget)
    }

    /// Sets the UI-thread callback for failures that close an ordinary window.
    pub fn on_window_error(
        &self,
        handler: impl Fn(WindowHandle, &anyhow::Error) + 'static,
    ) -> anyhow::Result<()> {
        self.factory()?
            .error_handler
            .replace(Some(Rc::new(handler)));
        Ok(())
    }

    /// Delivers background messages on the UI thread, including while no windows are open.
    /// Dropping the last sender drains queued messages and releases the channel.
    pub fn channel<T: Send + 'static>(
        &self,
        capacity: usize,
        receive: impl FnMut(&WaylandApplication, T) + 'static,
    ) -> anyhow::Result<super::ApplicationSender<T>> {
        anyhow::ensure!(
            capacity > 0,
            "application channel requires a positive capacity"
        );
        let factory = self.factory()?;
        let (sender, inbox) =
            solor::platform::channel::channel(capacity, factory.wake.clone().into(), receive);
        factory.inboxes.borrow_mut().push(inbox);
        Ok(sender)
    }

    /// Creates an XDG toplevel and schedules it for dispatch after the current callback.
    /// Returns an error if the application has exited or window creation fails.
    pub fn open_window(
        &self,
        options: WindowOptions<'_>,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> anyhow::Result<WindowHandle> {
        self.build_window(options, |_| Ok(view))
    }

    /// Builds the window's handler with a weak handle to its newly created toplevel.
    pub fn build_window(
        &self,
        options: WindowOptions<'_>,
        build: impl FnOnce(WindowHandle) -> anyhow::Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> anyhow::Result<WindowHandle> {
        self.factory()?
            .open(Request::Toplevel(options), None, build)
    }

    pub(super) fn factory(&self) -> anyhow::Result<Rc<WindowFactory>> {
        self.0.upgrade().context("application has exited")
    }

    /// Starts an in-process Wayland native cross-window drag session from `source`.
    ///
    /// Must be invoked while a primary pointer press is active on `source`.
    pub fn start_system_drag(
        &self,
        source: &WindowHandle,
        options: SystemDragOptions,
        icon: Option<Box<dyn WindowHandler<Rgba8>>>,
        on_end: impl FnOnce(SystemDragEnd) + 'static,
    ) -> anyhow::Result<SystemDragSession> {
        anyhow::ensure!(source.is_open(), "drag source window is closed");
        if let Some(size) = options.icon_size {
            anyhow::ensure!(
                size.width.get().is_finite()
                    && size.height.get().is_finite()
                    && size.width.get() > 0.0
                    && size.height.get() > 0.0,
                "invalid drag icon size"
            );
        }
        anyhow::ensure!(
            options.icon_hotspot.x.get().is_finite() && options.icon_hotspot.y.get().is_finite(),
            "invalid drag icon hotspot"
        );

        let factory = self.factory()?;
        anyhow::ensure!(
            factory.pending_drag.borrow().is_none(),
            "a system drag is already queued"
        );
        let raw_id = factory.next_drag_id.get();
        factory.next_drag_id.set(raw_id + 1);
        let id = SystemDragId::new(raw_id);
        let session = super::drag::WaylandDragSession::new(id, options, factory.revisit.clone());
        let handle = session.handle();
        *factory.pending_drag.borrow_mut() = Some(super::drag::PendingSystemDrag {
            id,
            source: source.clone(),
            options,
            icon,
            session,
            on_end: Box::new(on_end),
        });
        factory.revisit.set(true);
        Ok(handle)
    }

    /// Opens a layer surface on this event loop.
    pub fn open_layer_surface(
        &self,
        options: LayerShellOptions<'_>,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> anyhow::Result<WindowHandle> {
        self.build_layer_surface(options, |_| Ok(view))
    }

    /// Builds a layer surface with its UI-thread window handle.
    pub fn build_layer_surface(
        &self,
        options: LayerShellOptions<'_>,
        build: impl FnOnce(WindowHandle) -> anyhow::Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> anyhow::Result<WindowHandle> {
        self.factory()?.open(
            Request::Layer(options),
            options.handle.map(|h| h.claim()).transpose()?,
            build,
        )
    }

    /// Opens an anchored XDG popup on a mapped toplevel, layer surface or popup.
    pub fn build_popup(
        &self,
        options: solor::platform::PopupOptions,
        build: impl FnOnce(WindowHandle) -> anyhow::Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> anyhow::Result<WindowHandle> {
        self.factory()?.open(Request::Menu(options), None, build)
    }

    /// Requests a new logical size for a mapped anchored popup using xdg-shell v3.
    pub fn resize_popup(
        &self,
        popup: &WindowHandle,
        size: solor::layout::Size,
    ) -> anyhow::Result<()> {
        let factory = self.factory()?;
        factory.menus.menu(popup, true)?.resize(size, &factory.qh)
    }

    /// Sets the pointer and touch region of an anchored popup in surface-local logical pixels.
    /// Use `None` for the full surface or an empty slice to pass all input through.
    pub fn set_popup_input_region(
        &self,
        popup: &WindowHandle,
        rects: Option<&[SurfaceRect]>,
    ) -> anyhow::Result<()> {
        let factory = self.factory()?;
        let menu = factory.menus.menu(popup, false)?;
        menu.region
            .replace(Some(crate::surface_control::InputRegion::from_rects(
                rects,
            )?));
        factory.revisit.set(true);
        Ok(())
    }

    /// Opens an anchored popup using the application's GPU device.
    #[cfg(feature = "gpu")]
    pub fn build_gpu_popup<R: solor::Render>(
        &self,
        options: solor::platform::PopupOptions,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> anyhow::Result<WindowHandle> {
        let background = options.background;
        self.build_gpu(Request::Menu(options), None, background, ui, root)
    }

    /// Mounts a Solor view on a native GPU surface for an XDG toplevel.
    #[cfg(feature = "gpu")]
    pub fn build_gpu_window<R: solor::Render>(
        &self,
        options: WindowOptions<'_>,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> anyhow::Result<WindowHandle> {
        self.build_gpu(
            Request::Toplevel(options),
            None,
            options.background,
            ui,
            root,
        )
    }

    /// Mounts a GPU view on a layer surface using the application's shared device.
    #[cfg(feature = "gpu")]
    pub fn open_gpu_layer_surface(
        &self,
        options: LayerShellOptions<'_>,
        ui: solor::Ui,
        root: impl solor::Render,
    ) -> anyhow::Result<WindowHandle> {
        self.build_gpu_layer_surface(options, ui, |_| root)
    }

    /// Builds a GPU layer surface with its UI-thread window handle.
    #[cfg(feature = "gpu")]
    pub fn build_gpu_layer_surface<R: solor::Render>(
        &self,
        options: LayerShellOptions<'_>,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> anyhow::Result<WindowHandle> {
        self.build_gpu(
            Request::Layer(options),
            options.handle.map(|h| h.claim()).transpose()?,
            options.background,
            ui,
            root,
        )
    }

    #[cfg(feature = "gpu")]
    pub(super) fn build_gpu<R: solor::Render>(
        &self,
        request: Request<'_>,
        control: Option<Binding>,
        background: WindowBackground,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> anyhow::Result<WindowHandle> {
        let windows = self.factory()?;
        let pacing = request.frame_pacing();
        windows.open_with_surface(request, control, |life, surface| {
            let window = life.handle();
            let hooks = GpuRenderHooks::new(move || window.request_redraw());
            let presenter = super::gpu::Presenter::new(
                &mut windows.gpu.borrow_mut(),
                surface,
                background,
                pacing,
                windows.trace_submissions,
                hooks.clone(),
            )?;
            life.gpu_hooks.get_or_init(|| Rc::downgrade(&hooks));
            life.video_output.replace(presenter.video_output());
            let _ = life.text_shaper.set(ui.text_shaper());
            presenter.publish();
            let max_dimension = presenter.max_dimension();
            Ok(WindowView::Gpu(
                Box::new(solor::platform::UiWindow::with_renderer(
                    ui,
                    root(life.handle()),
                    presenter,
                )?),
                max_dimension,
            ))
        })
    }
}

enum BackdropRequests {
    Local(Cell<Option<BackdropRequest>>),
    Shared(Control),
}

type DragEventHandler = Rc<RefCell<dyn FnMut(SystemDragEvent) -> SystemDragResponse>>;

pub(super) struct WindowLife {
    pub(crate) schedule: solor::platform::FrameSchedule,
    pub(super) extensions: std::cell::OnceCell<Extensions>,
    toplevel: std::cell::OnceCell<XdgToplevel>,
    text_shaper: std::cell::OnceCell<solor::TextShaper>,
    resizable: Cell<bool>,
    #[cfg(feature = "gpu")]
    gpu_hooks: std::cell::OnceCell<Weak<GpuRenderHooks>>,
    pub(super) redraw_requested: Cell<bool>,
    drawing: Cell<bool>,
    #[cfg(feature = "gpu")]
    video_output: RefCell<Option<std::sync::Arc<dyn solor::platform::VideoOutput>>>,
    backdrop: BackdropRequests,
    pub(super) activation: Option<ActivationTarget>,
    activation_source: Option<(Rc<Activation>, ObjectId)>,
    open: Cell<bool>,
    should_close: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    title: RefCell<String>,
    title_update: RefCell<Option<String>>,
    state: Cell<Option<WindowState>>,
    rendered: Cell<u64>,
    submitted: Cell<u64>,
    presented: Cell<Option<u64>>,
    pointer_lock: Cell<Option<bool>>,
    locked_seats: Cell<usize>,
    pointer_lock_listeners: WindowListeners<bool>,
    pub(super) relative_motion: WindowListeners<[f64; 2]>,
    state_listeners: WindowListeners<WindowState>,
    backdrop_caps: Cell<BackdropCapabilities>,
    preferences: Cell<super::settings::Preferences>,
    motion_listeners: WindowListeners<bool>,
    backdrop_listeners: WindowListeners<BackdropCapabilities>,
    color_scheme_listeners: WindowListeners<Option<ColorScheme>>,
    accent_color_listeners: WindowListeners<Option<solor::Rgba>>,
    client_decorations: Cell<bool>,
    decoration_listeners: WindowListeners<bool>,
    app_menu_update: RefCell<Option<Option<AppMenu>>>,
    app_menu_presentation: Cell<AppMenuPresentation>,
    app_menu_presentation_listeners: WindowListeners<AppMenuPresentation>,
    app_menu_action_listeners: WindowListeners<String>,
    system_drag_handler: Rc<RefCell<Option<(u64, DragEventHandler)>>>,
    next_drag_handler_token: Cell<u64>,
    modal_parent: Weak<Self>,
    modal_children: RefCell<Vec<Weak<Self>>>,
    cancel_pointer: Cell<bool>,
    pub(super) revisit: Rc<Cell<bool>>,
}

impl WindowLife {
    pub(super) fn record_frame(&self, commits: usize) {
        self.rendered.set(self.rendered.get() + 1);
        self.submitted.set(commits as u64);
    }

    pub(super) fn record_presentation(&self) {
        self.presented.set(self.presented.get().map(|n| n + 1));
    }

    pub(super) fn new(
        activation: Option<ActivationTarget>,
        activation_source: Option<(Rc<Activation>, ObjectId)>,
        revisit: Rc<Cell<bool>>,
        modal_parent: Weak<Self>,
        control: Option<&Binding>,
    ) -> Rc<Self> {
        Rc::new(Self {
            extensions: Default::default(),
            toplevel: Default::default(),
            text_shaper: Default::default(),
            resizable: Cell::default(),
            #[cfg(feature = "gpu")]
            gpu_hooks: Default::default(),
            schedule: Default::default(),
            redraw_requested: Cell::default(),
            drawing: Cell::default(),
            #[cfg(feature = "gpu")]
            video_output: Default::default(),
            backdrop: match control {
                Some(binding) => BackdropRequests::Shared(binding.control()),
                None => BackdropRequests::Local(Cell::default()),
            },
            activation,
            activation_source,
            open: Cell::new(true),
            should_close: Default::default(),
            title: Default::default(),
            title_update: Default::default(),
            state: Default::default(),
            rendered: Cell::default(),
            submitted: Cell::default(),
            presented: Cell::default(),
            pointer_lock: Default::default(),
            locked_seats: Default::default(),
            pointer_lock_listeners: Default::default(),
            relative_motion: Default::default(),
            state_listeners: Default::default(),
            backdrop_caps: Cell::default(),
            preferences: Default::default(),
            motion_listeners: Default::default(),
            backdrop_listeners: Default::default(),
            color_scheme_listeners: Default::default(),
            accent_color_listeners: Default::default(),
            client_decorations: Cell::new(false),
            decoration_listeners: Default::default(),
            app_menu_update: Default::default(),
            app_menu_presentation: Default::default(),
            app_menu_presentation_listeners: Default::default(),
            app_menu_action_listeners: Default::default(),
            system_drag_handler: Default::default(),
            next_drag_handler_token: Cell::new(1),
            revisit,
            modal_parent,
            modal_children: RefCell::default(),
            cancel_pointer: Cell::default(),
        })
    }

    pub(super) fn request_close(&self) {
        if self.is_open() && !self.blocked() {
            let handler = self.should_close.borrow().clone();
            if handler.is_none_or(|allow| allow()) {
                self.close();
            }
        }
    }

    pub(super) fn confirm_state(&self, state: WindowState) -> bool {
        if self.state.replace(Some(state)) == Some(state) {
            return false;
        }
        self.state_listeners.notify(state);
        true
    }

    fn request_backdrop(&self, request: BackdropRequest) -> io::Result<()> {
        match &self.backdrop {
            BackdropRequests::Shared(control) => control.set_backdrop(request),
            BackdropRequests::Local(pending) => {
                pending.set(Some(request));
                self.revisit.set(true);
                Ok(())
            }
        }
    }

    fn update_backdrop_caps(&self, caps: BackdropCapabilities) {
        if self.is_open() && self.backdrop_caps.replace(caps) != caps {
            if let BackdropRequests::Shared(control) = &self.backdrop {
                control.set_capabilities(caps);
            }
            self.backdrop_listeners.notify(caps);
        }
    }

    fn update_preferences(&self, preferences: super::settings::Preferences) {
        if self.is_open() {
            let previous = self.preferences.replace(preferences);
            if previous.reduced_motion != preferences.reduced_motion {
                self.motion_listeners.notify(preferences.reduced_motion);
            }
            if previous.color_scheme != preferences.color_scheme {
                self.color_scheme_listeners.notify(preferences.color_scheme);
            }
            if previous.accent_color != preferences.accent_color {
                self.accent_color_listeners.notify(preferences.accent_color);
            }
        }
    }

    pub(super) fn set_client_decorations(&self, enabled: bool) -> bool {
        if self.client_decorations.replace(enabled) == enabled {
            return false;
        }
        self.decoration_listeners.notify(enabled);
        self.revisit.set(true);
        true
    }

    pub(super) fn handle(self: &Rc<Self>) -> WindowHandle {
        let target = Rc::downgrade(self);
        WindowHandle::new(target)
    }

    pub(super) fn dispatch_system_drag(&self, event: SystemDragEvent) -> SystemDragResponse {
        let handler = self
            .system_drag_handler
            .borrow()
            .as_ref()
            .map(|(_, cb)| cb.clone());
        match handler {
            Some(cb) => {
                self.revisit.set(true);
                (cb.borrow_mut())(event)
            }
            None => SystemDragResponse::reject(),
        }
    }

    fn attach_modal(self: &Rc<Self>, parent: &Self) {
        if !parent.is_open() {
            self.close();
        } else if self.is_open() {
            let mut children = parent.modal_children.borrow_mut();
            if children.is_empty() {
                parent.cancel_pointer.set(true);
            }
            children.push(Rc::downgrade(self));
            if let Some(source) = &parent.activation {
                let modal = self.modal_activation_window();
                if let Some(target) = &modal.as_deref().unwrap_or(self).activation {
                    source.redirect_pending(target);
                }
            }
        }
    }

    /// Follow the newest open modal at each level to a window that accepts input.
    fn modal_activation_window(&self) -> Option<Rc<Self>> {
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

    fn with_activation_target(&self, f: impl FnOnce(&ActivationTarget)) {
        let modal = self.modal_activation_window();
        if let Some(target) = &modal.as_deref().unwrap_or(self).activation {
            f(target);
        }
    }

    pub(super) fn pointer_lock_changed(&self, locked: bool) {
        let count = self.locked_seats.get();
        let next = if locked { count + 1 } else { count - 1 };
        self.locked_seats.set(next);
        if (count == 0) != (next == 0) {
            self.pointer_lock_listeners.notify(next != 0);
        }
    }

    pub(super) fn wants_pointer_lock(&self) -> bool {
        self.pointer_lock.get() == Some(true) && self.is_open() && !self.blocked()
    }

    pub(super) fn blocked(&self) -> bool {
        !self.modal_children.borrow().is_empty()
    }

    pub(super) fn take_pointer_cancel(&self) -> bool {
        self.cancel_pointer.replace(false)
    }

    pub(super) fn title(&self) -> String {
        self.title.borrow().clone()
    }

    pub(super) fn take_title_update(&self) -> Option<String> {
        self.title_update.borrow_mut().take()
    }

    pub(super) fn take_app_menu_update(&self) -> Option<Option<AppMenu>> {
        self.app_menu_update.borrow_mut().take()
    }

    pub(super) fn set_app_menu_presentation(&self, presentation: AppMenuPresentation) {
        if self.app_menu_presentation.replace(presentation) != presentation {
            self.app_menu_presentation_listeners.notify(presentation);
            self.revisit.set(true);
        }
    }

    pub(super) fn notify_app_menu_action(&self, action_id: String) {
        if self.is_open() {
            self.app_menu_action_listeners.notify(action_id);
        }
    }
}

/// Native operations for Wayland windows.
pub trait WaylandWindowExt {
    /// Attaches application-owned Wayland protocol objects to the content surface.
    /// Solor dispatches their queue while the extension handle and window are live.
    fn attach_wayland_extension<S: 'static>(
        &self,
        init: impl FnOnce(WaylandSurface<'_, S>) -> anyhow::Result<S>,
    ) -> anyhow::Result<WaylandExtension<S>>;

    /// Publishes double-buffered extension state without requesting a redraw.
    /// Multiple requests in the same event loop turn share a surface commit.
    fn request_wayland_commit(&self);

    /// Requests a pointer lock while this surface has pointer focus. The compositor
    /// decides when to activate it. Returns an error if either protocol is unavailable.
    fn set_pointer_lock(&self, locked: bool) -> anyhow::Result<()>;

    /// Whether the compositor has activated a pointer lock on any seat for this window.
    fn is_pointer_locked(&self) -> bool;

    /// Observes changes to the active lock state, including loss of pointer focus.
    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription;

    /// Receives unaccelerated Wayland deltas while the lock is active.
    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription;

    /// Requests a token from the user input currently being dispatched to this window.
    /// The UI-thread callback receives `None` when no token is available.
    fn request_activation_token(&self, reply: impl FnOnce(Option<String>) + 'static);

    /// Submits a received token for this toplevel or its active modal dialog once mapped.
    /// The compositor decides whether to grant focus.
    fn activate_with_token(&self, token: String);
}

impl WaylandWindowExt for WindowHandle {
    fn attach_wayland_extension<S: 'static>(
        &self,
        init: impl FnOnce(WaylandSurface<'_, S>) -> anyhow::Result<S>,
    ) -> anyhow::Result<WaylandExtension<S>> {
        self.with_platform_window(|life: &WindowLife| {
            life.extensions
                .get()
                .context("Wayland surface unavailable")?
                .attach(self.clone(), init)
        })
        .context("Wayland window is closed or unavailable")?
    }

    fn request_wayland_commit(&self) {
        self.with_platform_window(|life: &WindowLife| {
            if let Some(host) = life.extensions.get() {
                host.commit.set(true);
                life.revisit.set(true);
            }
        });
    }

    fn set_pointer_lock(&self, locked: bool) -> anyhow::Result<()> {
        self.with_platform_window(|life: &WindowLife| {
            if let Some(current) = life.pointer_lock.get() {
                if current != locked {
                    life.pointer_lock.set(Some(locked));
                    life.revisit.set(true);
                }
            } else {
                anyhow::ensure!(
                    !locked,
                    "Wayland pointer constraints and relative pointer are required"
                );
            }
            Ok(())
        })
        .context("Wayland window is closed or unavailable")?
    }

    fn is_pointer_locked(&self) -> bool {
        self.with_platform_window(|life: &WindowLife| {
            life.is_open() && life.locked_seats.get() != 0
        })
        .unwrap_or(false)
    }

    fn observe_pointer_lock(&self, listener: impl FnMut(bool) + 'static) -> WindowSubscription {
        self.with_platform_window(|life: &WindowLife| {
            life.pointer_lock_listeners.observe(Box::new(listener))
        })
        .unwrap_or_default()
    }

    fn observe_relative_pointer(
        &self,
        listener: impl FnMut([f64; 2]) + 'static,
    ) -> WindowSubscription {
        self.with_platform_window(|life: &WindowLife| {
            life.relative_motion.observe(Box::new(listener))
        })
        .unwrap_or_default()
    }

    fn request_activation_token(&self, reply: impl FnOnce(Option<String>) + 'static) {
        let source = self.with_platform_window(|life: &WindowLife| life.activation_source.clone());
        if let Some((activation, id)) = source.flatten() {
            activation.request_token(&id, Box::new(reply));
        } else {
            reply(None);
        }
    }

    fn activate_with_token(&self, token: String) {
        if token.is_empty() || token.contains('\0') {
            return;
        }
        self.with_platform_window(|life: &WindowLife| {
            life.with_activation_target(|target| {
                target.grant(token);
                life.revisit.set(true);
            });
        });
    }
}

impl PlatformWindow for WindowLife {
    fn frame_schedule(&self) -> Option<&solor::platform::FrameSchedule> {
        Some(&self.schedule)
    }

    fn request_redraw(&self) {
        // In-frame requests use the pacer so uncapped rendering still polls input.
        if !self.redraw_requested.replace(true) && !self.drawing.get() {
            self.revisit.set(true);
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

    fn frame_stats(&self) -> Option<FrameStats> {
        Some(FrameStats {
            sampled_at: Instant::now(),
            rendered: self.rendered.get(),
            submitted: self.submitted.get(),
            presented: self.presented.get(),
        })
    }

    fn title_bar_controls(&self) -> TitleBarControls {
        if self.toplevel.get().is_some() {
            TitleBarControls::Application
        } else {
            TitleBarControls::None
        }
    }

    fn window_control_enabled(&self, control: WindowControl) -> bool {
        match control {
            WindowControl::Resize(_) | WindowControl::ToggleMaximize => self.resizable.get(),
            WindowControl::Minimize => self.toplevel.get().is_some(),
            _ => true,
        }
    }

    fn set_title(&self, title: &str) -> io::Result<()> {
        let toplevel = self.toplevel.get().ok_or(io::ErrorKind::Unsupported)?;
        toplevel.set_title(title.to_owned());
        *self.title.borrow_mut() = title.to_owned();
        self.title_update.replace(Some(title.to_owned()));
        self.revisit.set(true);
        Ok(())
    }

    fn minimize(&self) -> io::Result<()> {
        let top = self.toplevel.get().ok_or(io::ErrorKind::Unsupported)?;
        top.set_minimized();
        Ok(())
    }

    fn set_maximized(&self, maximized: bool) -> io::Result<()> {
        let top = self.toplevel.get().ok_or(io::ErrorKind::Unsupported)?;
        if !self.resizable.get() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if maximized {
            top.set_maximized();
        } else {
            top.unset_maximized();
        }
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> io::Result<()> {
        let top = self.toplevel.get().ok_or(io::ErrorKind::Unsupported)?;
        if fullscreen {
            top.set_fullscreen(None);
        } else {
            top.unset_fullscreen();
        }
        Ok(())
    }

    #[cfg(feature = "gpu")]
    fn video_output(&self) -> Option<std::sync::Arc<dyn solor::platform::VideoOutput>> {
        self.video_output.borrow().clone()
    }

    fn set_close_guard(&self, handler: Rc<dyn Fn() -> bool>) {
        self.should_close.replace(Some(handler));
    }

    fn state(&self) -> Option<WindowState> {
        self.state.get()
    }
    fn observe_state(&self, listener: Box<dyn FnMut(WindowState)>) -> WindowSubscription {
        self.state_listeners.observe(listener)
    }

    fn prefers_reduced_motion(&self) -> bool {
        self.preferences.get().reduced_motion
    }

    fn observe_reduced_motion(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.motion_listeners.observe(listener)
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        self.preferences.get().color_scheme
    }

    fn observe_color_scheme(
        &self,
        listener: Box<dyn FnMut(Option<ColorScheme>)>,
    ) -> WindowSubscription {
        self.color_scheme_listeners.observe(listener)
    }

    fn accent_color(&self) -> Option<solor::Rgba> {
        self.preferences.get().accent_color
    }

    fn observe_accent_color(
        &self,
        listener: Box<dyn FnMut(Option<solor::Rgba>)>,
    ) -> WindowSubscription {
        self.accent_color_listeners.observe(listener)
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn backdrop_capabilities(&self) -> BackdropCapabilities {
        self.backdrop_caps.get()
    }

    fn observe_backdrop_capabilities(
        &self,
        listener: Box<dyn FnMut(BackdropCapabilities)>,
    ) -> WindowSubscription {
        self.backdrop_listeners.observe(listener)
    }

    fn set_backdrop_regions(&self, regions: &[BackdropRegion]) -> io::Result<()> {
        self.request_backdrop(BackdropRequest::optical(regions)?)
    }

    fn set_background_blur_region(&self, rects: &[SurfaceRect]) -> io::Result<()> {
        self.request_backdrop(BackdropRequest::blur(rects)?)
    }

    fn client_decorations(&self) -> bool {
        self.client_decorations.get()
    }

    fn observe_client_decorations(&self, listener: Box<dyn FnMut(bool)>) -> WindowSubscription {
        self.decoration_listeners.observe(listener)
    }

    fn set_app_menu(&self, menu: Option<AppMenu>) -> io::Result<()> {
        if self.toplevel.get().is_none() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.app_menu_update.replace(Some(menu));
        self.revisit.set(true);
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
        self.next_drag_handler_token.set(token + 1);
        *self.system_drag_handler.borrow_mut() = Some((token, Rc::new(RefCell::new(handler))));
        let slot = self.system_drag_handler.clone();
        WindowSubscription::new(move || {
            let mut guard = slot.borrow_mut();
            if guard.as_ref().is_some_and(|(t, _)| *t == token) {
                *guard = None;
            }
        })
    }

    fn activate(&self) {
        self.with_activation_target(ActivationTarget::request);
    }

    fn close(&self) {
        if self.open.replace(false) {
            if let Some(host) = self.extensions.get() {
                host.clear();
            }
            self.pointer_lock_listeners.clear();
            self.relative_motion.clear();
            self.state_listeners.clear();
            self.decoration_listeners.clear();
            self.motion_listeners.clear();
            self.backdrop_listeners.clear();
            self.color_scheme_listeners.clear();
            self.accent_color_listeners.clear();
            self.app_menu_presentation_listeners.clear();
            self.app_menu_action_listeners.clear();
            *self.system_drag_handler.borrow_mut() = None;
            if let Some(target) = &self.activation {
                target.cancel();
            }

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
            self.revisit.set(true);
        }
    }
}

impl Drop for WindowLife {
    fn drop(&mut self) {
        self.close();
    }
}

struct EventLoop {
    windows: Rc<WindowFactory>,
    connection: Connection,
    queue: EventQueue<Desktop>,
    desktop: Desktop,
    settings: Option<super::settings::Monitor>,
}

pub(super) struct WindowFactory {
    pointer_lock_supported: bool,
    pub(super) shell_cpu_pixel_budget: Option<u64>,
    error_handler: RefCell<Option<Rc<WindowErrorHandler>>>,
    pub(super) locks: Rc<super::session_lock::Locks>,
    wake: std::sync::Arc<super::wake::EventWake>,
    inboxes: RefCell<Vec<solor::platform::channel::Inbox<WaylandApplication>>>,
    menus: Rc<super::menu::Menus>,
    #[cfg(feature = "gpu")]
    gpu: RefCell<super::gpu::GpuContext>,
    clipboard: Option<Rc<super::clipboard::Clipboard>>,
    toplevels: Toplevels,
    default_app_id: Option<String>,
    activation: Option<Rc<Activation>>,
    pub(super) qh: QueueHandle<Desktop>,
    pending: RefCell<Vec<Window>>,
    pub(super) revisit: Rc<Cell<bool>>,
    pub(super) globals: Option<GlobalList>,
    pub(super) compositor: wl_compositor::WlCompositor,
    pub(super) shm: wl_shm::WlShm,
    pub(super) viewporter: Option<wp_viewporter::WpViewporter>,
    scale_manager: Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    presentation: Option<wp_presentation::WpPresentation>,
    verify_shm: bool,
    trace_submissions: bool,
    pub(in crate::wayland) connect_accessibility: bool,
    backdrop_caps: Cell<BackdropCapabilities>,
    preferences: Cell<super::settings::Preferences>,
    next_drag_id: Cell<u64>,
    pending_drag: RefCell<Option<super::drag::PendingSystemDrag>>,
}

impl Wayland {
    /// Opens the initial windows, then dispatches until all windows, channels and session locks close.
    pub fn run(
        &self,
        setup: impl FnOnce(WaylandApplication) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let mut events = EventLoop::new(self, Connection::connect_to_env()?, false)?;
        setup(WaylandApplication(Rc::downgrade(&events.windows)))?;
        events.dispatch()
    }

    /// Runs a desktop layer surface until the compositor or the application closes it.
    pub fn run_layer_surface(
        &self,
        options: LayerShellOptions<'_>,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> anyhow::Result<()> {
        self.run(|app| app.open_layer_surface(options, view).map(drop))
    }

    /// Runs a transparent, client-sized popup on the supplied connection. The
    /// host keeps reading the connection on its own thread. The factory assigns
    /// a role that can present without a configure handshake; its return value
    /// owns that role and must destroy it on drop.
    pub fn run_popup<R: 'static>(
        &self,
        connection: Connection,
        handle: &PopupHandle,
        assign: impl FnOnce(&wl_surface::WlSurface) -> anyhow::Result<R>,
        view: Box<dyn WindowHandler<Rgba8>>,
    ) -> anyhow::Result<()> {
        self.run_popup_with(connection, handle, assign, |app, request, control| {
            app.factory()?.open(request, Some(control), |_| Ok(view))
        })
    }

    /// Runs a GPU-rendered transparent popup on the supplied host connection.
    #[cfg(feature = "gpu")]
    pub fn run_gpu_popup<R: 'static>(
        &self,
        connection: Connection,
        handle: &PopupHandle,
        assign: impl FnOnce(&wl_surface::WlSurface) -> anyhow::Result<R>,
        ui: solor::Ui,
        root: impl solor::Render,
    ) -> anyhow::Result<()> {
        self.run_popup_with(connection, handle, assign, |app, request, control| {
            app.build_gpu(
                request,
                Some(control),
                WindowBackground::Transparent,
                ui,
                |_| root,
            )
        })
    }

    fn run_popup_with<'a, R: 'static>(
        &self,
        connection: Connection,
        handle: &PopupHandle,
        assign: impl FnOnce(&wl_surface::WlSurface) -> anyhow::Result<R> + 'a,
        open: impl FnOnce(&WaylandApplication, Request<'a>, Binding) -> anyhow::Result<WindowHandle>,
    ) -> anyhow::Result<()> {
        let control = handle.0.claim()?;
        let mut events = EventLoop::new(self, connection, true)?;
        let request = Request::Popup(Box::new(move |surface| Ok(Box::new(assign(surface)?))));
        open(
            &WaylandApplication(Rc::downgrade(&events.windows)),
            request,
            control,
        )?;
        events.dispatch()
    }
}

impl EventLoop {
    pub(super) fn new(host: &Wayland, connection: Connection, guest: bool) -> anyhow::Result<Self> {
        let (globals, queue) = registry_queue_init::<Desktop>(&connection)?;
        let qh = queue.handle();
        let viewporter = globals.bind(&qh, 1..=1, ()).ok();
        let scale_manager = viewporter
            .as_ref()
            .and_then(|_| globals.bind(&qh, 1..=1, ()).ok());
        let mut desktop = Desktop {
            outputs: scale_manager.is_none().then(Default::default),
            popup_only: guest,
            trace_submissions: host.trace_submissions,
            clipboard: if guest {
                None
            } else {
                super::clipboard::Clipboard::bind(&globals, &qh)
            },
            text_inputs: if guest {
                None
            } else {
                globals.bind(&qh, 1..=1, ()).ok()
            },
            activation: if guest {
                None
            } else {
                Activation::bind(&globals, &qh)
            },
            pointer_locks: pointer::PointerLocks::bind(&globals, &qh),
            pointer_gestures: globals.bind(&qh, 1..=3, ()).ok(),
            cursor_shapes: globals.bind(&qh, 1..=1, ()).ok(),
            ..Desktop::default()
        };
        for global in globals.contents().clone_list() {
            if global.interface == "wl_output"
                && let Some(outputs) = &mut desktop.outputs
            {
                outputs.bind(globals.registry(), global.name, global.version, &qh);
            }
            desktop.bind_background_effects(
                globals.registry(),
                global.name,
                &global.interface,
                &qh,
            );
            desktop.bind_app_menu(
                globals.registry(),
                global.name,
                &global.interface,
                global.version,
                &qh,
            );
            if global.interface == "wl_seat" {
                desktop.add_seat(globals.registry(), global.name, global.version, &qh);
            }
        }
        let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=4, ())?;
        desktop.compositor_handle = Some(compositor.clone());
        let wake = super::wake::EventWake::new()?;
        let windows = WindowFactory {
            pointer_lock_supported: desktop.pointer_locks.is_some(),
            shell_cpu_pixel_budget: host.shell_cpu_pixel_budget,
            error_handler: Default::default(),
            locks: desktop.locks.clone(),
            wake: wake.clone(),
            inboxes: Default::default(),
            menus: desktop.menus.clone(),
            #[cfg(feature = "gpu")]
            gpu: RefCell::new(super::gpu::GpuContext::new(
                host.gpu_memory_policy,
                host.gpu_requirements.clone(),
                std::task::Waker::from(wake),
            )),
            clipboard: desktop.clipboard.clone(),
            toplevels: Toplevels::default(),
            default_app_id: std::env::var("SOLOR_APPLICATION_ID")
                .ok()
                .filter(|id| !id.is_empty()),
            activation: desktop.activation.clone(),
            compositor,
            shm: globals.bind(&qh, 1..=1, ())?,
            viewporter,
            scale_manager,
            presentation: globals.bind(&qh, 1..=1, ()).ok(),
            trace_submissions: host.trace_submissions,
            verify_shm: host.verify_shm,
            connect_accessibility: !guest,
            qh,
            globals: Some(globals),
            pending: RefCell::default(),
            revisit: Rc::default(),
            backdrop_caps: Cell::default(),
            preferences: Cell::default(),
            next_drag_id: Cell::new(1),
            pending_drag: RefCell::default(),
        };
        let settings = super::settings::Monitor::start(windows.wake.clone())
            .map_err(|error| log::debug!("start desktop settings observer: {error:#}"))
            .ok();
        Ok(Self {
            windows: Rc::new(windows),
            connection,
            queue,
            desktop,
            settings,
        })
    }
}

impl WindowFactory {
    fn fail_window(
        &self,
        window: &Window,
        error: anyhow::Error,
        first_error: &mut Option<anyhow::Error>,
    ) -> anyhow::Result<()> {
        let error = error.context(format!("window {}", window.surface.id()));
        if matches!(window.role, Role::Lock { .. }) {
            return Err(error);
        }
        window.life.close();
        log::error!("{error:#}");
        let handler = self.error_handler.borrow().clone();
        if let Some(handler) = handler {
            handler(window.life.handle(), &error);
        }
        first_error.get_or_insert(error);
        Ok(())
    }

    pub(super) fn open(
        self: &Rc<Self>,
        request: Request<'_>,
        control: Option<Binding>,
        build: impl FnOnce(WindowHandle) -> anyhow::Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> anyhow::Result<WindowHandle> {
        let budget = match &request {
            Request::Toplevel(options) => options.cpu_pixel_budget,
            _ => self.shell_cpu_pixel_budget,
        };
        self.open_with_surface(request, control, |life, _| {
            build(life.handle()).map(|view| WindowView::Shm(view, budget))
        })
    }

    fn open_with_surface(
        self: &Rc<Self>,
        request: Request<'_>,
        control: Option<Binding>,
        build: impl FnOnce(&Rc<WindowLife>, &wl_surface::WlSurface) -> anyhow::Result<WindowView>,
    ) -> anyhow::Result<WindowHandle> {
        let request = match request {
            Request::Toplevel(mut options) => {
                options.app_id = options.app_id.or(self.default_app_id.as_deref());
                Request::Toplevel(options)
            }
            request => request,
        };
        let modal_parent = match &request {
            Request::Toplevel(options) => {
                anyhow::ensure!(
                    !options.modal || options.parent.is_some(),
                    "a modal window requires a parent"
                );
                options
                    .parent
                    .map(|handle| {
                        self.toplevels
                            .parent_life(handle)
                            .map(|life| (handle, life))
                    })
                    .transpose()?
                    .filter(|_| options.modal)
            }
            Request::Layer(_) | Request::Popup(_) | Request::Menu(_) | Request::Lock(..) => None,
        };
        let surface = self.compositor.create_surface(&self.qh, ());
        match self.create_window(
            &surface,
            request,
            control,
            modal_parent
                .as_ref()
                .map(|(_, life)| Rc::downgrade(life))
                .unwrap_or_default(),
            build,
        ) {
            Ok((window, handle)) => {
                if let Some((parent_handle, parent)) = modal_parent {
                    window.life.attach_modal(&parent);
                    if window.life.is_open() {
                        self.menus.dismiss_child(parent_handle);
                    }
                }
                self.pending.borrow_mut().push(window);
                Ok(handle)
            }
            Err(error) => {
                surface.destroy();
                Err(error)
            }
        }
    }

    fn create_window(
        self: &Rc<Self>,
        surface: &wl_surface::WlSurface,
        request: Request<'_>,
        control: Option<Binding>,
        modal_parent: Weak<WindowLife>,
        build: impl FnOnce(&Rc<WindowLife>, &wl_surface::WlSurface) -> anyhow::Result<WindowView>,
    ) -> anyhow::Result<(Window, WindowHandle)> {
        let qh = &self.qh;
        let background = match &request {
            Request::Menu(options) => options.background,
            Request::Popup(_) => WindowBackground::Transparent,
            Request::Lock(..) => WindowBackground::Opaque,
            Request::Layer(options) => options.background,
            Request::Toplevel(options) => options.background,
        };
        let parent = match &request {
            Request::Toplevel(options) => options.parent,
            Request::Layer(_) | Request::Popup(_) | Request::Menu(_) | Request::Lock(..) => None,
        };
        let activation = match (&request, &self.activation) {
            (Request::Toplevel(options), Some(activation)) => Some(ActivationTarget {
                activation: activation.clone(),
                id: surface.id(),
                app_id: options.app_id.map(str::to_owned),
            }),
            _ => None,
        };
        let globals = self.globals.as_ref().expect("live window factory");
        let life = WindowLife::new(
            activation,
            self.activation
                .as_ref()
                .map(|activation| (activation.clone(), surface.id())),
            self.revisit.clone(),
            modal_parent,
            control.as_ref(),
        );
        life.schedule.set(request.frame_pacing());
        let pacer = super::presentation::FramePacer::new(life.schedule.get());
        life.presented.set(self.presentation.as_ref().map(|_| 0));
        life.preferences.set(self.preferences.get());
        life.update_backdrop_caps(self.backdrop_caps.get());
        if self.pointer_lock_supported {
            life.pointer_lock.set(Some(false));
        }
        let handle = life.handle();
        let mut input_region = super::input_region::SurfaceInputRegion::default();
        if matches!(&request, Request::Menu(options) if options.input_transparent) {
            input_region.update(Some(crate::surface_control::InputRegion::Rects(Vec::new())));
        }
        let requested_csd = match &request {
            Request::Toplevel(options) => !options.native_decorations,
            _ => false,
        };
        let initial_title = match &request {
            Request::Toplevel(options) => Some(options.title.to_owned()),
            _ => None,
        };
        if let Some(title) = &initial_title {
            *life.title.borrow_mut() = title.clone();
        }
        let (mut role, size) = request.create(globals, qh, surface, &self.menus, handle.clone())?;
        if matches!(
            &role,
            Role::Toplevel {
                decorations: None,
                ..
            }
        ) {
            life.set_client_decorations(requested_csd);
        }
        if let (Some(control), Role::Layer(layer, placement)) = (&control, &role) {
            control.set_layer_rules(crate::layer_shell::LayerRules {
                anchor: placement.anchor,
                movable: placement.movable,
                version: layer.version(),
            })?;
        }
        let registration = match &role {
            Role::Toplevel { top, resizable, .. } => {
                life.toplevel.get_or_init(|| top.clone());
                life.resizable.set(*resizable);
                Some(self.toplevels.register(handle.clone(), &life, top, parent))
            }
            Role::Layer(..) | Role::Popup { .. } | Role::Menu(_) | Role::Lock { .. } => None,
        };
        let floating = match &role {
            Role::Layer(_, p) if p.movable => Some(floating::FloatingPanel::new(
                globals,
                &self.compositor,
                &self.shm,
                self.viewporter
                    .as_ref()
                    .context("movable layer surfaces require wp_viewporter")?,
                surface,
                floating::Geometry::new(size, p.anchor, p.margin),
                qh,
            )?),
            _ => None,
        };
        let content = floating.as_ref().map_or(surface, |p| &p.content);
        let popup_parent = self.menus.register(&role, &handle, &life);
        life.extensions
            .get_or_init(|| Extensions::new(self, content));
        let mut view = build(&life, content)?;
        if let Some(shaper) = view.text_shaper() {
            let _ = life.text_shaper.set(shaper);
        }
        let (size, _) = role.display_size(size, 120, &view);
        let buffer_size = view
            .buffer_size(120, size)?
            .context("initial size exceeds render target limits")?;
        if let Some(hub) = &self.clipboard {
            view.set_clipboard(hub.window(surface.id()));
        }
        view.set_window_resizable(life.resizable.get())?;
        let viewport = self
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(content, qh, ()));

        let mapping = if matches!(role, Role::Lock { .. }) {
            Mapping::AwaitingConfigure
        } else {
            Mapping::Hidden
        };
        let window = Window {
            popup_parent,
            app_menu: None,
            control,
            preedit_owner: None,
            role,
            floating,
            pending_state: None,
            configure_pending: false,
            presentation: self.presentation.clone(),
            frame_clock: Default::default(),
            pacer,
            fractional: self
                .scale_manager
                .as_ref()
                .map(|m| m.get_fractional_scale(surface, qh, surface.id())),
            entered_outputs: Default::default(),
            viewport,
            scale_120: 120,
            buffer_size: Some(buffer_size),
            surface: surface.clone(),
            shm: self.shm.clone(),
            background,
            pixel_order: PixelOrder::Bgr,
            slots: [None, None],
            next_slot: 0,
            view,
            accessibility: super::accessibility::AccessibilityBridge::new(
                initial_title,
                self.wake.clone(),
                self.connect_accessibility,
            ),
            full_damage: true,
            failure: None,
            trace: self.trace_submissions,
            size,
            pending_size: None,
            mapping,
            input_region,
            backdrop: None,
            dirty: true,
            idle_trim_at: None,
            #[cfg(feature = "gpu")]
            acquire_retry: None,
            waiting: None,
            life,
            registration,
            commits: 0,
            audit: self.verify_shm.then(DamageAudit::default),
            start: Instant::now(),
        };
        Ok((window, handle))
    }
}

impl EventLoop {
    fn dispatch(&mut self) -> anyhow::Result<()> {
        let qh = self.queue.handle();
        let wake = &self.windows.wake;
        let app = WaylandApplication(Rc::downgrade(&self.windows));
        let mut inboxes = Vec::new();
        let mut first_window_error = None;
        let waker = std::task::Waker::from(wake.clone());
        let mut work_started = Instant::now();
        let mut work_stalled = false;
        loop {
            self.windows.revisit.set(false);
            if let Some(preferences) = self.settings.as_ref().and_then(|settings| settings.take()) {
                self.windows.preferences.set(preferences);
                let pending: smallvec::SmallVec<[_; 4]> = self
                    .windows
                    .pending
                    .borrow()
                    .iter()
                    .map(|window| window.life.clone())
                    .collect();
                for life in pending {
                    life.update_preferences(preferences);
                }
                for window in self.desktop.windows.values() {
                    window.life.update_preferences(preferences);
                }
            }
            inboxes.append(&mut self.windows.inboxes.borrow_mut());
            let mut more = false;
            inboxes.retain_mut(|receive| match receive(&app) {
                solor::platform::channel::Poll::More => {
                    more = true;
                    true
                }
                solor::platform::channel::Poll::Idle => true,
                solor::platform::channel::Poll::Closed => false,
            });
            if let Some(globals) = &self.windows.globals {
                self.windows.locks.sync_outputs(globals);
            }
            for mut window in self.windows.pending.take() {
                window
                    .life
                    .update_backdrop_caps(self.windows.backdrop_caps.get());
                window.pixel_order = self.desktop.order(window.background);
                self.desktop.windows.insert(window.surface.id(), window);
            }
            if self.desktop.popup_only {
                let mut cx = std::task::Context::from_waker(&waker);
                if let std::task::Poll::Ready(result) =
                    self.queue.poll_dispatch_pending(&mut cx, &mut self.desktop)
                {
                    match result? {}
                }
            }
            let caps = self.desktop.effects.capabilities();
            if self.windows.backdrop_caps.replace(caps) != caps {
                for window in self.desktop.windows.values() {
                    window.life.update_backdrop_caps(caps);
                }
            }
            self.desktop.deliver_file_drops();
            if let Some(pending) = self.windows.pending_drag.take() {
                self.desktop
                    .begin_native_drag(pending, &self.windows, &self.connection, &qh);
            }
            let registrar_changed = self.desktop.app_menus.take_registrar_changed();
            let app_menu_globals_dirty = self.desktop.app_menus.take_globals_dirty();
            for (window_key, action_id) in self.desktop.app_menus.take_actions() {
                if let Some(window) = self.desktop.windows.values().find(|window| {
                    window
                        .app_menu
                        .as_ref()
                        .is_some_and(|menu| menu.key() == window_key)
                }) && window.life.is_open()
                    && !window.life.blocked()
                {
                    window.life.notify_app_menu_action(action_id);
                    self.windows.revisit.set(true);
                }
            }
            if super::keyboard::has_held_repeat(&self.desktop.seats) {
                // Drain already-queued Wayland events (such as `wl_keyboard::Key::Released`)
                // before synthesizing any client-side key repeats.
                dispatch_available(&mut self.queue, &mut self.desktop)?;
                if work_stalled {
                    super::keyboard::handle_repeat_stall(&mut self.desktop.seats, Instant::now());
                }
            }
            if work_stalled {
                work_stalled = false;
                work_started = Instant::now();
            }
            let mut deadline = more.then(Instant::now);
            let mut closed = Vec::new();
            for (id, window) in &mut self.desktop.windows {
                if window.life.is_open()
                    && let Some(host) = window.life.extensions.get()
                    && let Err(error) = host.dispatch(&waker)
                {
                    window.record_failure(error.context("dispatching a Wayland extension"));
                }
                if window.life.is_open() {
                    let pending_menu = window.life.take_app_menu_update();
                    if pending_menu.is_some()
                        || registrar_changed.is_some()
                        || app_menu_globals_dirty
                    {
                        window.sync_app_menu(&mut self.desktop.app_menus, wake, pending_menu, &qh);
                    }
                }
                #[cfg(feature = "gpu")]
                if window.failure.is_none()
                    && window.life.is_open()
                    && let Err(error) = window.recover_gpu(&self.windows)
                {
                    window.record_failure(error.context("recovering GPU window"));
                }
                if window.failure.is_none()
                    && window.life.is_open()
                    && let Err(error) = window.view.poll_tasks(&waker)
                {
                    window.record_failure(error.context("polling foreground tasks"));
                }
                if let Some(error) = window.failure.take() {
                    self.windows
                        .fail_window(window, error, &mut first_window_error)?;
                }
                let update = window.control.as_ref().map(Binding::take);
                let Some(visible) = update
                    .as_ref()
                    .map_or(Some(true), |u| u.visible)
                    .filter(|_| window.life.is_open())
                else {
                    if let Some(parent) = &window.popup_parent {
                        parent.unmap();
                    }
                    closed.push(id.clone());
                    continue;
                };
                let hidden_for_drag = self
                    .desktop
                    .native_drag
                    .as_ref()
                    .is_some_and(|drag| drag.hidden_source.as_ref() == Some(id));
                let visible = visible && !hidden_for_drag;
                if let Role::Toplevel { fit: Some(fit), .. } = &mut window.role
                    && let ContentPixels::Pending(pending) = &fit.content
                {
                    let Some(size) = pending.poll(&waker) else {
                        continue;
                    };
                    fit.content = ContentPixels::Ready(size);
                    window.configure_display(window.size, window.scale_120);
                }
                pointer::cancel_modal_gestures(&mut self.desktop.seats, id, window);
                if let Some(update) = update {
                    if let Some(size) = update.size {
                        window.resize(size);
                    }
                    window.input_region.update(update.region);
                    if let Some(region) = update.backdrop {
                        window.set_backdrop(region);
                    }
                    window.update_layer(update.layer, visible);
                }
                if let BackdropRequests::Local(pending) = &window.life.backdrop
                    && let Some(region) = pending.take()
                {
                    window.set_backdrop(region);
                }
                let mut commit_state = false;
                if let Role::Menu(menu) = &window.role {
                    let (region, repositioned) = menu.take_update();
                    window.input_region.update(region);
                    if window.mapping == Mapping::Mapped && !window.full_damage {
                        commit_state = window.apply_input_region(&self.windows.compositor, &qh)
                            || repositioned;
                    }
                }
                if visible
                    && !self.desktop.popup_only
                    && (window.control.is_some() || window.floating.is_some())
                {
                    commit_state |= window.apply_input_region(&self.windows.compositor, &qh);
                }
                if !visible && window.mapping.accepts_pointer_focus() {
                    if window.mapping == Mapping::Mapped
                        && let Some(parent) = &window.popup_parent
                    {
                        parent.unmap();
                    }
                    pointer::cancel_focus(&mut self.desktop.seats, id, window);
                }
                if window.mapping == Mapping::Hidden
                    && let Some(registration) = &mut window.registration
                    && !registration.prepare_map()
                {
                    continue;
                }
                window.set_visible(visible, &self.connection, &qh);
                if visible {
                    let mut content_changed =
                        window.apply_backdrop(&self.desktop.effects, &self.windows.compositor, &qh);
                    if matches!(window.mapping, Mapping::Mapped | Mapping::Ready)
                        && let Some(host) = window.life.extensions.get()
                    {
                        content_changed |= host.commit.take();
                    }
                    if content_changed && window.mapping == Mapping::Mapped {
                        if let Some(panel) = &window.floating {
                            panel.content.commit();
                        }
                        commit_state = true;
                    }
                    if commit_state
                        && !window.configure_pending
                        && window.mapping == Mapping::Mapped
                        && (!window.full_damage || matches!(window.role, Role::Layer(..)))
                    {
                        window.surface.commit();
                    }
                    if let Some(next) = super::keyboard::repeat_keys(
                        &mut self.desktop.seats,
                        id,
                        window,
                        Instant::now(),
                    ) {
                        deadline = Some(deadline.map_or(next, |d: Instant| d.min(next)));
                    }
                    if self.desktop.popup_only && window.input_region.changed() {
                        window.dirty = true;
                    }
                    if let Err(error) = window.sync_accessibility() {
                        self.windows.fail_window(
                            window,
                            error.context("syncing accessibility"),
                            &mut first_window_error,
                        )?;
                    }
                    let mut redraw_deadline = None;
                    match window.present_if_due(&self.windows.compositor, &qh) {
                        Ok(Some(next)) => {
                            redraw_deadline = Some(next);
                            deadline = Some(deadline.map_or(next, |d| d.min(next)));
                        }
                        Ok(None) => {}
                        Err(error) => {
                            self.windows.fail_window(
                                window,
                                error.context("presenting frame"),
                                &mut first_window_error,
                            )?;
                        }
                    }
                    if redraw_deadline.is_none()
                        && let Some(trim) = window.trim_idle_if_due()
                    {
                        deadline = Some(deadline.map_or(trim, |d| d.min(trim)));
                    }
                    if window.accessibility.is_active()
                        && let Err(error) = window.sync_accessibility()
                    {
                        self.windows.fail_window(
                            window,
                            error.context("syncing accessibility"),
                            &mut first_window_error,
                        )?;
                    }
                }
            }
            let had_closed = !closed.is_empty();
            for id in closed {
                self.desktop.cleanup_incoming_drag_for_window(&id);
                if let Some(mut window) = self.desktop.windows.remove(&id) {
                    pointer::cancel_focus(&mut self.desktop.seats, &id, &mut window);
                    window.destroy();
                }
            }
            if had_closed {
                trim_heap();
            }
            if let Some(icon_deadline) = self.desktop.sync_native_drag(&waker, &qh)? {
                deadline = Some(deadline.map_or(icon_deadline, |d: Instant| d.min(icon_deadline)));
            }
            if let Some(activation) = &self.desktop.activation {
                activation.apply(&self.desktop);
            }
            self.desktop.sync_cursors(&self.windows.compositor, &qh);
            self.desktop.sync_text_inputs();
            // A newly mapped parent or a callback can make another window ready.
            if self.desktop.sync_file_drop_hover()
                || self.windows.revisit.get()
                || !self.windows.pending.borrow().is_empty()
                || !self.windows.inboxes.borrow().is_empty()
                || self.windows.pending_drag.borrow().is_some()
            {
                work_stalled |= Instant::now().saturating_duration_since(work_started)
                    > super::keyboard::REPEAT_STALL_THRESHOLD;
                continue;
            }
            let write_interest = flush_interest(&self.queue)?;
            if self.desktop.windows.is_empty()
                && inboxes.is_empty()
                && !self.windows.locks.active()
                && self.desktop.native_drag.is_none()
            {
                return first_window_error.map_or(Ok(()), Err);
            }
            work_stalled = Instant::now().saturating_duration_since(work_started)
                > super::keyboard::REPEAT_STALL_THRESHOLD;
            dispatch_until(
                &mut self.queue,
                &mut self.desktop,
                write_interest,
                deadline,
                wake,
            )?;
            work_started = Instant::now();
        }
    }
}

impl Drop for WindowFactory {
    fn drop(&mut self) {
        if let Some(m) = self.scale_manager.take() {
            m.destroy();
        }
        if let Some(v) = self.viewporter.take() {
            v.destroy();
        }
        if let Some(presentation) = self.presentation.take() {
            presentation.destroy();
        }
        let registry = self.globals.take().expect("live window factory");
        let proxy = registry.registry().clone();
        registry.destroy();
        if let Some(backend) = proxy.backend().upgrade() {
            // These bound protocol versions have no destructor request.
            for id in [self.compositor.id(), self.shm.id()] {
                let _ = backend.destroy_object(&id);
            }
            if proxy.is_alive() {
                let _ = backend.destroy_object(&proxy.id());
            }
            let _ = backend.flush();
        }
    }
}

impl Drop for EventLoop {
    fn drop(&mut self) {
        self.desktop.menus.dismiss_all();
        for (_, window) in self.desktop.windows.drain() {
            window.destroy();
        }
        for window in self.windows.pending.take() {
            window.destroy();
        }
        self.desktop.seats.clear();
        if let Some(manager) = self.desktop.cursor_shapes.take() {
            manager.destroy();
        }
    }
}

impl Window {
    #[cfg(feature = "gpu")]
    fn recover_gpu(&mut self, factory: &WindowFactory) -> anyhow::Result<()> {
        let WindowView::Gpu(view, max) = &mut self.view else {
            return Ok(());
        };
        let presenter = view.renderer_mut();
        if !presenter.watch_lost() {
            return Ok(());
        }
        self.life.video_output.take();
        presenter.hooks.detach_lost();
        if !self.life.is_open() {
            return Ok(());
        }
        presenter.rebuild(
            &mut factory.gpu.borrow_mut(),
            self.background,
            factory.trace_submissions,
        )?;
        *max = presenter.max_dimension();
        self.life.video_output.replace(presenter.video_output());
        presenter.publish();
        self.waiting = None;
        self.acquire_retry = None;
        self.pacer.reset();
        self.dirty = true;
        self.full_damage = true;
        Ok(())
    }

    fn present_if_due(
        &mut self,
        compositor: &wl_compositor::WlCompositor,
        qh: &QueueHandle<Desktop>,
    ) -> anyhow::Result<Option<Instant>> {
        if self.failure.is_some() {
            return Ok(None);
        }
        let Some(size) = self.buffer_size else {
            return Ok(None);
        };
        #[cfg(feature = "gpu")]
        if let Some(deadline) = self.acquire_retry.take()
            && Instant::now() < deadline
        {
            self.acquire_retry = Some(deadline);
            return Ok(Some(deadline));
        }
        if !matches!(self.mapping, Mapping::Ready | Mapping::Mapped) {
            return Ok(None);
        }
        let pacing = self.life.schedule.get();
        if self.pacer.pacing != pacing {
            let pending = self.waiting.take().is_some() || self.pacer.take_animation();
            self.frame_clock.clear_refresh();
            self.pacer = super::presentation::FramePacer::new(pacing);
            #[cfg(feature = "gpu")]
            if let WindowView::Gpu(view, _) = &mut self.view {
                view.renderer_mut().set_pacing(pacing);
            }
            if pending {
                let time = self.frame_clock.sample(self.start.elapsed());
                self.event(WindowEvent::FrameReady(time));
                if self.failure.is_some() || !self.life.is_open() {
                    return Ok(None);
                }
            }
        }
        if self.waiting.is_some() && !self.configure_pending {
            return Ok(None);
        }
        self.dirty |= self.life.redraw_requested.take();
        let redraw = if self.dirty {
            Some(self.start)
        } else {
            self.view.next_redraw()
        };
        if self.configure_pending && redraw.is_none_or(|time| time > Instant::now()) {
            // The current buffer already matches. Commit even if all SHM slots are busy.
            self.surface.commit();
            self.configure_pending = false;
            if self.waiting.is_some() {
                return Ok(None);
            }
        }
        let Some(next) = self.pacer.deadline(redraw) else {
            return Ok(None);
        };
        let now = Instant::now();
        if next > now && !self.configure_pending {
            return Ok(Some(next));
        }
        let Some(index) = [self.next_slot, 1 - self.next_slot]
            .into_iter()
            .find(|&i| self.slots[i].as_ref().is_none_or(|slot| !slot.busy))
        else {
            if self.trace {
                eprintln!("waiting_for_buffer_after={}", self.commits);
            }
            return Ok(None);
        };
        if next <= now && self.pacer.take_animation() {
            self.event(WindowEvent::FrameReady(now.duration_since(self.start)));
            if self.failure.is_some() || !self.life.is_open() {
                return Ok(None);
            }
        }
        self.dirty |= redraw.is_some_and(|time| time <= now);
        if self.dirty {
            self.life.drawing.set(true);
            let result = self.present(now, index, size, compositor, qh);
            self.life.drawing.set(false);
            result?;
        }
        #[cfg(feature = "gpu")]
        if let Some(deadline) = self.acquire_retry {
            return Ok(Some(deadline));
        }
        if self.pacer.pacing != self.life.schedule.get() {
            return Ok(Some(now));
        }
        if self.mapping == Mapping::Mapped && !self.dirty && self.waiting.is_none() {
            let next = if self.life.redraw_requested.get() {
                Some(now)
            } else {
                self.view.next_redraw()
            };
            Ok(self.pacer.deadline(next))
        } else {
            Ok(None)
        }
    }

    fn trim_idle_if_due(&mut self) -> Option<Instant> {
        if self.failure.is_some()
            || self.mapping != Mapping::Mapped
            || self.dirty
            || self.waiting.is_some()
            || self.life.redraw_requested.get()
        {
            return None;
        }
        let trim_at = self.idle_trim_at?;
        if Instant::now() >= trim_at {
            self.idle_trim_at = None;
            self.view.trim_idle();
            if self.slots[self.next_slot]
                .as_ref()
                .is_some_and(|slot| !slot.busy)
            {
                self.slots[self.next_slot] = None;
            }
            trim_heap();
            None
        } else {
            Some(trim_at)
        }
    }

    fn destroy(self) {
        self.life.close();
        drop(self.app_menu);
        drop(self.accessibility);
        drop(self.backdrop);
        drop(self.view);
        drop(self.popup_parent);
        drop(self.role);
        if let Some(f) = self.fractional {
            f.destroy();
        }
        if let Some(v) = self.viewport {
            v.destroy();
        }
        drop(self.floating);
        self.surface.destroy();
        if self.trace {
            eprintln!("closed commits={}", self.commits);
        }
    }
}

fn flush_interest(queue: &EventQueue<Desktop>) -> Result<PollFlags, WaylandError> {
    match queue.flush() {
        Ok(()) => Ok(PollFlags::empty()),
        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => Ok(PollFlags::OUT),
        Err(error) => Err(error),
    }
}

fn dispatch_available(
    queue: &mut EventQueue<Desktop>,
    desktop: &mut Desktop,
) -> anyhow::Result<()> {
    use rustix::event::{PollFd, Timespec, poll};
    if desktop.popup_only {
        return Ok(());
    }
    queue.dispatch_pending(desktop)?;
    if let Some(guard) = queue.prepare_read() {
        let mut fds = [PollFd::new(queue, PollFlags::IN)];
        let zero = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        match poll(&mut fds, Some(&zero)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let ready = fds[0].revents();
        anyhow::ensure!(
            !ready.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL),
            "Wayland connection closed"
        );
        if ready.contains(PollFlags::IN) {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
    queue.dispatch_pending(desktop)?;
    Ok(())
}

// A pending hint can wake an otherwise idle window. Input queued before the
// deadline gets the opportunity to cancel or replace it before presentation.
fn dispatch_until(
    queue: &mut EventQueue<Desktop>,
    desktop: &mut Desktop,
    write_interest: PollFlags,
    deadline: Option<Instant>,
    wake: &super::wake::EventWake,
) -> anyhow::Result<()> {
    if desktop.popup_only {
        wait_for_events(queue, write_interest, deadline, wake, desktop)?;
        return Ok(());
    }
    if queue.dispatch_pending(desktop)? != 0 {
        return Ok(());
    }
    if let Some(guard) = queue.prepare_read()
        && wait_for_events(
            queue,
            PollFlags::IN | write_interest,
            deadline,
            wake,
            desktop,
        )?
    {
        match guard.read() {
            Ok(_) => {}
            Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error.into()),
        }
    }
    queue.dispatch_pending(desktop)?;
    Ok(())
}

fn wait_for_events(
    queue: &EventQueue<Desktop>,
    interest: PollFlags,
    deadline: Option<Instant>,
    wake: &super::wake::EventWake,
    desktop: &Desktop,
) -> anyhow::Result<bool> {
    use rustix::event::{PollFd, Timespec, poll};
    let mut transfers = desktop.clipboard.as_ref().map(|c| c.transfers.borrow_mut());
    if let Some(transfers) = &mut transfers {
        transfers.discard_cancelled();
    }
    let mut fds: smallvec::SmallVec<[_; 3]> = smallvec::smallvec![
        PollFd::new(queue, interest),
        PollFd::new(&wake.0, PollFlags::IN)
    ];
    let controls = || {
        desktop
            .windows
            .values()
            .filter_map(|window| window.control.as_ref())
    };
    fds.extend(controls().map(|c| PollFd::new(c.fd(), PollFlags::IN)));
    let clipboard_start = fds.len();
    if let Some(transfers) = &transfers {
        fds.extend(transfers.poll_fds());
    }
    let timeout = deadline
        .map(|t| Timespec::try_from(t.saturating_duration_since(Instant::now())))
        .transpose()?;
    match poll(&mut fds, timeout.as_ref()) {
        Ok(0) | Err(rustix::io::Errno::INTR) => return Ok(false),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    if !fds[1].revents().is_empty() {
        wake.drain()?;
    }
    for (control, fd) in controls().zip(&fds[2..clipboard_start]) {
        if !fd.revents().is_empty() {
            control.drain()?;
        }
    }

    let ready = fds[0].revents();
    let clipboard_ready: smallvec::SmallVec<[usize; 4]> = fds[clipboard_start..]
        .iter()
        .enumerate()
        .filter_map(|(i, fd)| (!fd.revents().is_empty()).then_some(i))
        .collect();
    drop(fds);
    if let Some(transfers) = &mut transfers {
        transfers.progress(&clipboard_ready);
    }
    anyhow::ensure!(
        !ready.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL),
        "Wayland connection closed"
    );
    if ready.contains(PollFlags::OUT) {
        flush_interest(queue)?;
    }
    Ok(ready.contains(PollFlags::IN))
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
pub(super) fn trim_heap() {
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    // SAFETY: `malloc_trim(0)` is a thread-safe GNU glibc function that requests the allocator
    // to return freed heap pages to the OS without invalidating any live allocation.
    unsafe {
        let _ = malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(super) fn trim_heap() {}

#[cfg(test)]
#[path = "../../tests/unit/window_handle.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/dispatch.rs"]
mod dispatch_tests;

#[cfg(test)]
#[path = "../../tests/unit/host.rs"]
pub(super) mod fixture;
