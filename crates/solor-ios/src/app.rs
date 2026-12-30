//! UIKit application, scene delegate, view host, and event loop integration for iOS / iPadOS.
use crate::{
    buffer::CpuLayerPresenter,
    display_link::DisplayLink,
    events::{TouchKind, TouchPhase, TouchTracker},
    insets::{scale_from_screen, viewport_size_from_bounds, window_insets_from_safe_area},
    life::WindowLife,
    wake::{IosWake, RedrawTimer, TickGuard},
};
use anyhow::{Context as _, Result, ensure};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_core_foundation::CGRect;
use objc2_foundation::{
    NSDictionary, NSNotification, NSNotificationCenter, NSObjectProtocol, NSSet, NSString, NSURL,
};
use objc2_quartz_core::{CALayer, CATransaction};
use objc2_ui_kit::{
    UIAccessibilityIsReduceMotionEnabled, UIAccessibilityReduceMotionStatusDidChangeNotification,
    UIApplication, UIApplicationDelegate, UIColor, UIEvent, UIResponder, UIScene,
    UISceneConfiguration, UISceneConnectionOptions, UISceneDelegate, UISceneSession, UITouch,
    UITouchType, UITraitCollection, UITraitEnvironment, UIUserInterfaceStyle, UIView,
    UIViewController, UIWindow, UIWindowScene, UIWindowSceneDelegate,
};
use solor::{
    Instant, Render, Ui, ViewFrame,
    layout::Size,
    platform::{
        ColorScheme, PlatformWindow, Presentation, Renderer, UiWindow, ViewRenderer,
        WindowBackground, WindowEvent, WindowHandle, WindowHandler, WindowOptions,
    },
    raster::RasterScale,
};
use solor_render_cpu::CpuRenderer;
use std::{cell::RefCell, ptr::NonNull, rc::Rc, sync::Arc, task::Waker, time::Duration};

struct IosPresentation;

enum IosFrame {
    Ready {
        animate: bool,
        submitted: bool,
    },
    Skipped {
        animate: bool,
    },
    #[cfg(feature = "gpu")]
    Retry,
}

impl Presentation for IosPresentation {
    type Frame<'a> = IosFrame;
}

enum RenderBackend {
    Cpu {
        renderer: Box<CpuRenderer>,
        presenter: Option<CpuLayerPresenter>,
        layer: Option<Retained<CALayer>>,
        background: WindowBackground,
        needs_upload: bool,
    },
    #[cfg(feature = "gpu")]
    Gpu {
        presenter: Option<Box<crate::gpu::Presenter>>,
        layer: Option<Retained<objc2_quartz_core::CAMetalLayer>>,
        background: WindowBackground,
        frame_pacing: solor::platform::FramePacing,
        memory_policy: solor::platform::GpuMemoryPolicy,
        requirements: Box<solor_render_gpu::GpuRequirements>,
        max_dimension: u32,
    },
}

struct IosRenderer {
    backend: RenderBackend,
}

impl IosRenderer {
    fn new_cpu(background: WindowBackground, cpu_pixel_budget: Option<u64>) -> Self {
        Self {
            backend: RenderBackend::Cpu {
                renderer: Box::new(CpuRenderer::new(background, cpu_pixel_budget)),
                presenter: None,
                layer: None,
                background,
                needs_upload: true,
            },
        }
    }

    #[cfg(feature = "gpu")]
    fn new_gpu(
        background: WindowBackground,
        frame_pacing: solor::platform::FramePacing,
        memory_policy: solor::platform::GpuMemoryPolicy,
        requirements: solor_render_gpu::GpuRequirements,
    ) -> Self {
        Self {
            backend: RenderBackend::Gpu {
                presenter: None,
                layer: None,
                background,
                frame_pacing,
                memory_policy,
                requirements: Box::new(requirements),
                max_dimension: 4096,
            },
        }
    }

    fn attach_view(
        &mut self,
        view: &UIView,
        scale: RasterScale,
        wake: &Arc<IosWake>,
        life: &Rc<WindowLife>,
    ) -> Result<()> {
        let _ = wake;
        let _ = life;
        match &mut self.backend {
            RenderBackend::Cpu {
                presenter,
                layer,
                needs_upload,
                ..
            } => {
                let sublayer = CALayer::layer();
                sublayer.setFrame(view.bounds());
                sublayer.setContentsScale(scale.0);
                view.layer().addSublayer(&sublayer);
                *presenter = Some(CpuLayerPresenter::new()?);
                *layer = Some(sublayer);
                *needs_upload = true;
                Ok(())
            }
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter,
                layer,
                background,
                frame_pacing,
                memory_policy,
                requirements,
                max_dimension,
            } => {
                let metal_layer = objc2_quartz_core::CAMetalLayer::layer();
                metal_layer.setFrame(view.bounds());
                metal_layer.setContentsScale(scale.0);
                view.layer().addSublayer(&metal_layer);

                let waker = Waker::from(wake.clone());
                let shared = Rc::new(RefCell::new(crate::gpu::GpuContext::new(
                    *memory_policy,
                    (**requirements).clone(),
                    waker,
                )));
                let redraw_handle = life.handle();
                let hooks =
                    solor_render_gpu::GpuRenderHooks::new(move || redraw_handle.request_redraw());
                let _ = life.gpu_hooks.set(Rc::downgrade(&hooks));

                let created = crate::gpu::Presenter::new(
                    hooks,
                    &shared,
                    metal_layer.clone(),
                    *background,
                    *frame_pacing,
                )?;
                created.publish();
                *max_dimension = created.max_dimension();
                *presenter = Some(Box::new(created));
                *layer = Some(metal_layer);
                Ok(())
            }
        }
    }

    fn sync_layer_geometry(&self, bounds: CGRect, scale: RasterScale) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        match &self.backend {
            RenderBackend::Cpu {
                layer: Some(layer), ..
            } => {
                layer.setFrame(bounds);
                layer.setContentsScale(scale.0);
            }
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                layer: Some(layer), ..
            } => {
                layer.setFrame(bounds);
                layer.setContentsScale(scale.0);
            }
            _ => {}
        }
        CATransaction::commit();
    }

    fn invalidate_surface(&mut self) {
        match &mut self.backend {
            RenderBackend::Cpu { needs_upload, .. } => *needs_upload = true,
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu { .. } => {}
        }
    }

    fn recover_if_lost(&mut self) -> Result<()> {
        #[cfg(feature = "gpu")]
        if let RenderBackend::Gpu {
            presenter: Some(presenter),
            max_dimension,
            ..
        } = &mut self.backend
            && presenter.watch.is_lost()
        {
            presenter.recover()?;
            *max_dimension = presenter.max_dimension();
        }
        Ok(())
    }

    fn effective_scale(&self, viewport: Size, preferred: RasterScale) -> Result<RasterScale> {
        let _ = viewport;
        match &self.backend {
            RenderBackend::Cpu { .. } => Ok(preferred),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu { max_dimension, .. } => {
                Ok(crate::gpu::budgeted_gpu_target(viewport, preferred, *max_dimension)?.0)
            }
        }
    }
}

impl ViewRenderer for IosRenderer {
    type Target = IosPresentation;

    fn has_svg_raster(&self, raster: &solor::raster::svg::SvgRaster, mask: bool) -> bool {
        match &self.backend {
            RenderBackend::Cpu { renderer, .. } => renderer.has_svg_raster(raster, mask),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: Some(presenter),
                ..
            } => presenter.has_svg_raster(raster, mask),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: None, ..
            } => false,
        }
    }

    fn render(
        &mut self,
        frame: ViewFrame,
        size: Size,
        scale: RasterScale,
        reset: bool,
    ) -> Result<IosFrame> {
        match &mut self.backend {
            RenderBackend::Cpu {
                renderer,
                presenter,
                layer,
                background,
                needs_upload,
            } => {
                let expected = scale.buffer_size(size)?;
                let raster = renderer.render(frame, size, scale, reset || *needs_upload)?;
                let animate = raster.request_callback;
                let (Some(presenter), Some(layer)) = (presenter.as_mut(), layer.as_ref()) else {
                    return Ok(IosFrame::Skipped { animate });
                };
                let submitted = presenter.present(
                    layer,
                    &raster,
                    expected,
                    scale,
                    *background,
                    *needs_upload,
                )?;
                *needs_upload = false;
                Ok(IosFrame::Ready { animate, submitted })
            }
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu { presenter, .. } => {
                let Some(presenter) = presenter.as_mut() else {
                    return Ok(IosFrame::Skipped {
                        animate: frame.requests_animation_frame(),
                    });
                };
                match presenter.render(frame, size, scale, reset)? {
                    crate::gpu::GpuOutput::Present(gpu_frame) => {
                        gpu_frame.queue.present(gpu_frame.texture);
                        Ok(IosFrame::Ready {
                            animate: gpu_frame.request_callback,
                            submitted: true,
                        })
                    }
                    crate::gpu::GpuOutput::Skipped { request_callback } => Ok(IosFrame::Skipped {
                        animate: request_callback,
                    }),
                    crate::gpu::GpuOutput::Retry => Ok(IosFrame::Retry),
                }
            }
        }
    }

    fn trim_idle(&mut self) {
        match &mut self.backend {
            RenderBackend::Cpu { renderer, .. } => renderer.trim_idle(),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: Some(presenter),
                ..
            } => presenter.trim_idle(),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: None, ..
            } => {}
        }
    }

    fn trim_hidden(&mut self) {
        match &mut self.backend {
            RenderBackend::Cpu {
                renderer,
                needs_upload,
                ..
            } => {
                *needs_upload = true;
                renderer.trim_hidden();
            }
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: Some(presenter),
                ..
            } => presenter.trim_hidden(),
            #[cfg(feature = "gpu")]
            RenderBackend::Gpu {
                presenter: None, ..
            } => {}
        }
    }
}

struct PendingApp {
    life: Rc<WindowLife>,
    wake: Arc<IosWake>,
    background: WindowBackground,
    window: Box<UiWindow<IosRenderer>>,
}

struct IosRuntime {
    life: Rc<WindowLife>,
    wake: Arc<IosWake>,
    waker: Waker,
    window: Box<UiWindow<IosRenderer>>,
    view: Retained<SolorView>,
    display_link: DisplayLink,
    redraw_timer: RedrawTimer,
    touches: TouchTracker,
    viewport: Size,
    scale: RasterScale,
    wants_animation: bool,
    in_background: bool,
    _tick_guard: TickGuard,
    motion_observer: Option<Retained<objc2::runtime::ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for IosRuntime {
    fn drop(&mut self) {
        if let Some(observer) = self.motion_observer.take() {
            #[allow(unsafe_code)]
            // SAFETY: Removes the notification center observer registered when `IosRuntime` was created.
            unsafe {
                NSNotificationCenter::defaultCenter().removeObserver((*observer).as_ref());
            }
        }
        self.life.mark_closed();
    }
}

thread_local! {
    static PENDING_APP: RefCell<Option<PendingApp>> = const { RefCell::new(None) };
    static RUNTIME: RefCell<Option<IosRuntime>> = const { RefCell::new(None) };
    static SCENE_WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
}

fn with_runtime(f: impl FnOnce(&mut IosRuntime)) {
    RUNTIME.with(|slot| {
        if let Ok(mut guard) = slot.try_borrow_mut()
            && let Some(runtime) = guard.as_mut()
        {
            f(runtime);
        }
    });
}

fn read_color_scheme(traits: &UITraitCollection) -> Option<ColorScheme> {
    #[allow(unsafe_code)]
    // SAFETY: `traits` is a valid `UITraitCollection` accessed on the main thread.
    let style = unsafe { traits.userInterfaceStyle() };
    match style {
        UIUserInterfaceStyle::Dark => Some(ColorScheme::Dark),
        UIUserInterfaceStyle::Light => Some(ColorScheme::Light),
        _ => None,
    }
}

fn refresh_view_geometry(runtime: &mut IosRuntime) {
    let bounds = runtime.view.bounds();
    let scale = runtime
        .view
        .window()
        .and_then(|win| win.windowScene())
        .map(|scene| scale_from_screen(scene.screen().scale()))
        .unwrap_or(runtime.scale);
    let viewport = viewport_size_from_bounds(bounds.size.width, bounds.size.height);
    runtime.window.renderer().sync_layer_geometry(bounds, scale);

    let changed = viewport != runtime.viewport || scale != runtime.scale;
    if changed {
        runtime.viewport = viewport;
        runtime.scale = scale;
        runtime.window.renderer_mut().invalidate_surface();
        runtime.life.request_redraw();
    }

    let safe = runtime.view.safeAreaInsets();
    let insets = window_insets_from_safe_area(safe.top, safe.left, safe.bottom, safe.right);
    if runtime.life.set_insets(insets) {
        runtime.life.request_redraw();
    }
}

fn tick_runtime(frame_time: Option<Duration>, mtm: MainThreadMarker) {
    with_runtime(|runtime| {
        runtime.wake.clear_pending();
        if !runtime.life.is_open() {
            runtime.display_link.set_active(false);
            runtime.redraw_timer.update(None, mtm);
            return;
        }
        if let Err(err) = runtime.window.renderer_mut().recover_if_lost() {
            log::warn!("iOS GPU recovery failed: {err:#}");
        }
        if let Some(time) = frame_time
            && let Err(err) = runtime.window.event(WindowEvent::FrameReady(time))
        {
            log::warn!("iOS FrameReady failed: {err:#}");
        }
        if let Err(err) = runtime.window.poll_tasks(&runtime.waker) {
            log::warn!("iOS poll_tasks failed: {err:#}");
        }

        let now = Instant::now();
        let next_deadline = runtime.window.next_redraw();
        let deadline_due = next_deadline.is_some_and(|deadline| deadline <= now);
        let needs_draw = runtime.life.take_redraw_requested()
            || deadline_due
            || (frame_time.is_some() && runtime.wants_animation);

        if needs_draw && !runtime.in_background {
            render_one_frame(runtime);
        }

        let after_deadline = runtime.window.next_redraw();
        let redraw_pending = runtime.life.take_redraw_requested();
        if redraw_pending {
            runtime.life.request_redraw();
        }
        let animate = !runtime.in_background && runtime.wants_animation;
        runtime.display_link.set_active(animate);
        runtime.redraw_timer.update(
            if animate || runtime.in_background {
                None
            } else {
                after_deadline
            },
            mtm,
        );
    });
}

fn render_one_frame(runtime: &mut IosRuntime) {
    let viewport = runtime.viewport;
    if viewport.width.get() <= 0.0 || viewport.height.get() <= 0.0 {
        return;
    }
    let scale = match runtime
        .window
        .renderer()
        .effective_scale(viewport, runtime.scale)
    {
        Ok(scale) => scale,
        Err(err) => {
            log::warn!("iOS surface scale calculation failed: {err:#}");
            return;
        }
    };
    runtime.life.set_drawing(true);
    let result = match runtime.window.frame(viewport, scale) {
        Ok(IosFrame::Ready { animate, submitted }) => {
            runtime.wants_animation = animate;
            runtime.life.record_rendered();
            if submitted {
                runtime.life.record_submitted();
            }
            runtime.window.frame_submitted()
        }
        Ok(IosFrame::Skipped { animate }) => {
            runtime.wants_animation = animate;
            runtime.window.frame_submitted()
        }
        #[cfg(feature = "gpu")]
        Ok(IosFrame::Retry) => {
            runtime.life.request_redraw();
            Ok(())
        }
        Err(err) => Err(err),
    };
    runtime.life.set_drawing(false);
    if let Err(err) = result {
        log::warn!("iOS frame presentation failed: {err:#}");
    }
}

fn dispatch_touches(view: &SolorView, touches: &NSSet<UITouch>, phase: TouchPhase) {
    let mtm = MainThreadMarker::from(view);
    let mut should_tick = false;
    with_runtime(|runtime| {
        for touch in touches.iter() {
            let key = (&*touch as *const UITouch) as usize;
            let loc = touch.locationInView(Some(view));
            let kind = if touch.r#type() == UITouchType::Pencil {
                TouchKind::Pen
            } else {
                TouchKind::Touch
            };
            let timestamp = Duration::from_secs_f64(touch.timestamp().max(0.0));
            if let Some(input) = runtime.touches.handle(key, phase, kind, loc.x, loc.y) {
                match runtime.window.pointer_at(input, timestamp) {
                    Ok(response) => {
                        if response.redraw {
                            runtime.life.request_redraw();
                        }
                        should_tick = true;
                    }
                    Err(err) => {
                        log::warn!("iOS pointer dispatch failed: {err:#}");
                    }
                }
            }
        }
    });
    if should_tick {
        tick_runtime(None, mtm);
    }
}

define_class!(
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SolorView"]
    struct SolorView;

    impl SolorView {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            #[allow(unsafe_code)]
            // SAFETY: Forwarding `layoutSubviews` to `UIView` superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), layoutSubviews];
            }
            let mtm = MainThreadMarker::from(self);
            with_runtime(refresh_view_geometry);
            tick_runtime(None, mtm);
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_insets_did_change(&self) {
            #[allow(unsafe_code)]
            // SAFETY: Forwarding `safeAreaInsetsDidChange` to `UIView` superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), safeAreaInsetsDidChange];
            }
            let mtm = MainThreadMarker::from(self);
            let safe = self.safeAreaInsets();
            let insets = window_insets_from_safe_area(safe.top, safe.left, safe.bottom, safe.right);
            let mut changed = false;
            with_runtime(|runtime| {
                if runtime.life.set_insets(insets) {
                    runtime.life.request_redraw();
                    changed = true;
                }
            });
            if changed {
                tick_runtime(None, mtm);
            }
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, previous: Option<&UITraitCollection>) {
            #[allow(unsafe_code)]
            // SAFETY: Forwarding `traitCollectionDidChange:` to `UIView` superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), traitCollectionDidChange: previous];
            }
            let mtm = MainThreadMarker::from(self);
            let scheme = read_color_scheme(&self.traitCollection());
            let mut changed = false;
            with_runtime(|runtime| {
                if runtime.life.set_color_scheme(scheme) {
                    runtime.life.request_redraw();
                    changed = true;
                }
            });
            if changed {
                tick_runtime(None, mtm);
            }
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            dispatch_touches(self, touches, TouchPhase::Began);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            dispatch_touches(self, touches, TouchPhase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            dispatch_touches(self, touches, TouchPhase::Ended);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, _event: Option<&UIEvent>) {
            dispatch_touches(self, touches, TouchPhase::Cancelled);
        }
    }
);

impl SolorView {
    fn new(frame: CGRect, background: WindowBackground, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        #[allow(unsafe_code)]
        // SAFETY: `UIView::initWithFrame:` initializes a fresh `SolorView` on the main thread.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setMultipleTouchEnabled(true);
        view.setOpaque(background == WindowBackground::Opaque);
        if background == WindowBackground::Transparent {
            view.setBackgroundColor(Some(&UIColor::clearColor()));
        } else {
            view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        }
        view
    }
}

define_class!(
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "SolorViewController"]
    struct SolorViewController;
);

impl SolorViewController {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        #[allow(unsafe_code)]
        // SAFETY: `UIViewController::init` initializes a fresh view controller on the main thread.
        unsafe {
            msg_send![super(this), init]
        }
    }
}

define_class!(
    #[unsafe(super(UIResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SolorSceneDelegate"]
    struct SolorSceneDelegate;

    unsafe impl NSObjectProtocol for SolorSceneDelegate {}

    unsafe impl UISceneDelegate for SolorSceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn scene_will_connect(
            &self,
            scene: &UIScene,
            _session: &UISceneSession,
            _connection_options: &UISceneConnectionOptions,
        ) {
            let mtm = MainThreadMarker::from(self);
            let Some(window_scene) = scene.downcast_ref::<UIWindowScene>() else {
                log::error!("SolorSceneDelegate connected to a non-UIWindowScene");
                return;
            };
            let pending = PENDING_APP.with(|slot| slot.borrow_mut().take());
            let Some(pending) = pending else {
                log::warn!("SolorSceneDelegate connected without a pending Solor application");
                return;
            };
            if let Err(err) = setup_window_scene(window_scene, pending, mtm) {
                log::error!("failed to initialize iOS window scene: {err:#}");
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, _scene: &UIScene) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                runtime.in_background = false;
                runtime.life.set_active(true);
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn scene_will_resign_active(&self, _scene: &UIScene) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                for cancel in runtime.touches.cancel_all() {
                    let _ = runtime.window.event(WindowEvent::Pointer(cancel));
                }
                runtime.life.set_active(false);
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn scene_will_enter_foreground(&self, _scene: &UIScene) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                runtime.in_background = false;
                runtime.window.renderer_mut().invalidate_surface();
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn scene_did_enter_background(&self, _scene: &UIScene) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                runtime.in_background = true;
                runtime.display_link.set_active(false);
                runtime.redraw_timer.update(None, mtm);
                runtime.window.trim_hidden();
            });
        }

        #[unsafe(method(sceneDidDisconnect:))]
        fn scene_did_disconnect(&self, _scene: &UIScene) {
            RUNTIME.with(|slot| {
                slot.borrow_mut().take();
            });
            SCENE_WINDOW.with(|slot| {
                slot.borrow_mut().take();
            });
        }
    }

    unsafe impl UIWindowSceneDelegate for SolorSceneDelegate {
        #[unsafe(method_id(window))]
        fn window(&self) -> Option<Retained<UIWindow>> {
            SCENE_WINDOW.with(|slot| slot.borrow().clone())
        }

        #[unsafe(method(setWindow:))]
        fn set_window(&self, window: Option<&UIWindow>) {
            SCENE_WINDOW.with(|slot| {
                *slot.borrow_mut() = window.map(Retained::from);
            });
        }
    }
);

define_class!(
    #[unsafe(super(UIResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "SolorAppDelegate"]
    struct SolorAppDelegate;

    unsafe impl NSObjectProtocol for SolorAppDelegate {}

    unsafe impl UIApplicationDelegate for SolorAppDelegate {
        #[unsafe(method_id(application:configurationForConnectingSceneSession:options:))]
        fn application_configuration_for_connecting_scene_session(
            &self,
            _application: &UIApplication,
            connecting_scene_session: &UISceneSession,
            _options: &UISceneConnectionOptions,
        ) -> Retained<UISceneConfiguration> {
            let mtm = MainThreadMarker::from(self);
            let name = NSString::from_str("SolorDefaultConfiguration");
            let role = connecting_scene_session.role();
            let config =
                UISceneConfiguration::configurationWithName_sessionRole(Some(&name), &role, mtm);
            #[allow(unsafe_code)]
            // SAFETY: `SolorSceneDelegate` implements `UIWindowSceneDelegate`.
            unsafe {
                config.setDelegateClass(Some(SolorSceneDelegate::class()));
            }
            config
        }
    }
);

fn setup_window_scene(
    window_scene: &UIWindowScene,
    pending: PendingApp,
    mtm: MainThreadMarker,
) -> Result<()> {
    let screen = window_scene.screen();
    let bounds = screen.bounds();
    let scale = scale_from_screen(screen.scale());
    let max_fps = u32::try_from(screen.maximumFramesPerSecond().max(60)).unwrap_or(60);

    let PendingApp {
        life,
        wake,
        background,
        mut window,
    } = pending;

    let ui_window = UIWindow::initWithWindowScene(mtm.alloc(), window_scene);
    let view_controller = SolorViewController::new(mtm);
    let view = SolorView::new(bounds, background, mtm);
    view_controller.setView(Some(&view));
    ui_window.setRootViewController(Some(&view_controller));
    ui_window.makeKeyAndVisible();
    SCENE_WINDOW.with(|slot| {
        *slot.borrow_mut() = Some(ui_window);
    });

    let waker = Waker::from(wake.clone());
    let initial_scheme = read_color_scheme(&view.traitCollection());
    life.set_color_scheme(initial_scheme);
    life.set_reduced_motion(UIAccessibilityIsReduceMotionEnabled());
    let safe = view.safeAreaInsets();
    life.set_insets(window_insets_from_safe_area(
        safe.top,
        safe.left,
        safe.bottom,
        safe.right,
    ));

    window
        .renderer_mut()
        .attach_view(&view, scale, &wake, &life)?;
    window.renderer().sync_layer_geometry(view.bounds(), scale);

    let tick_guard = TickGuard::install(
        Box::new(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                tick_runtime(None, mtm);
            }
        }),
        mtm,
    );

    let display_link = DisplayLink::new(
        max_fps,
        Rc::new(move |timestamp| {
            if let Some(mtm) = MainThreadMarker::new() {
                tick_runtime(Some(timestamp), mtm);
            }
        }),
        mtm,
    );

    let motion_block = RcBlock::new(|_note: NonNull<NSNotification>| {
        let reduced = UIAccessibilityIsReduceMotionEnabled();
        let mut changed = false;
        with_runtime(|runtime| {
            if runtime.life.set_reduced_motion(reduced) {
                runtime.life.request_redraw();
                changed = true;
            }
        });
        if changed && let Some(mtm) = MainThreadMarker::new() {
            tick_runtime(None, mtm);
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: Notification observer is stored in `IosRuntime` and removed in `Drop`.
    let motion_observer = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(UIAccessibilityReduceMotionStatusDidChangeNotification),
            None,
            None,
            &motion_block,
        )
    };

    let viewport = viewport_size_from_bounds(view.bounds().size.width, view.bounds().size.height);
    let runtime = IosRuntime {
        life,
        wake,
        waker,
        window,
        view,
        display_link,
        redraw_timer: RedrawTimer::default(),
        touches: TouchTracker::default(),
        viewport,
        scale,
        wants_animation: false,
        in_background: false,
        _tick_guard: tick_guard,
        motion_observer: Some(motion_observer),
    };
    RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(runtime);
    });
    tick_runtime(None, mtm);
    Ok(())
}

fn launch_ui_application(pending: PendingApp) -> Result<()> {
    let mtm = MainThreadMarker::new().context("iOS UI must be started on the main thread")?;
    PENDING_APP.with(|slot| {
        *slot.borrow_mut() = Some(pending);
    });
    // Ensure both delegate classes are registered with the Objective-C runtime before UIKit lookup.
    let _ = SolorAppDelegate::class();
    let _ = SolorSceneDelegate::class();
    let delegate_name = NSString::from_str("SolorAppDelegate");
    UIApplication::main(None, Some(&delegate_name), mtm)
}

fn mount_and_launch<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    #[cfg(feature = "gpu")] requirements: Option<solor_render_gpu::GpuRequirements>,
) -> Result<()> {
    ensure!(
        options.parent.is_none() && !options.modal,
        "iOS windows cannot have a native parent or be modal"
    );
    let requested = options.renderer.unwrap_or(if cfg!(feature = "gpu") {
        Renderer::Gpu
    } else {
        Renderer::Cpu
    });
    #[cfg(not(feature = "gpu"))]
    ensure!(
        requested != Renderer::Gpu,
        "GPU rendering requires enabling the `gpu` feature on `solor-ios`"
    );

    let wake = IosWake::new();
    let wake_for_life = wake.clone();
    let life = WindowLife::new(Rc::new(move || wake_for_life.schedule_tick()));
    life.schedule.set(options.frame_pacing);
    let _ = life.text_shaper.set(ui.text_shaper());

    let ios_renderer = match requested {
        Renderer::Cpu => IosRenderer::new_cpu(options.background, options.cpu_pixel_budget),
        #[cfg(feature = "gpu")]
        Renderer::Gpu => IosRenderer::new_gpu(
            options.background,
            options.frame_pacing,
            solor::platform::GpuMemoryPolicy::default(),
            requirements.unwrap_or_default(),
        ),
        #[cfg(not(feature = "gpu"))]
        Renderer::Gpu => unreachable!(),
    };
    let window = Box::new(UiWindow::with_renderer(
        ui,
        root(life.handle()),
        ios_renderer,
    )?);
    launch_ui_application(PendingApp {
        life,
        wake,
        background: options.background,
        window,
    })
}

/// Mounts a Solor root view inside a UIKit `UIWindowScene` and enters `UIApplicationMain`.
pub fn run_window<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
) -> Result<()> {
    mount_and_launch(
        options,
        ui,
        root,
        #[cfg(feature = "gpu")]
        None,
    )
}

/// Mounts a Solor root view inside a UIKit `UIWindowScene` with explicit GPU requirements.
#[cfg(feature = "gpu")]
pub fn run_with_gpu_requirements<R: Render>(
    options: WindowOptions<'_>,
    ui: Ui,
    root: impl FnOnce(WindowHandle) -> R,
    requirements: Option<solor_render_gpu::GpuRequirements>,
) -> Result<()> {
    mount_and_launch(options, ui, root, requirements)
}

/// Opens a URL with the default application through `UIApplication`.
pub fn open_url(url: &str) -> Result<()> {
    let parsed = NSURL::URLWithString(&NSString::from_str(url)).context("invalid URL")?;
    let open_on_main = move |mtm: MainThreadMarker| {
        let app = UIApplication::sharedApplication(mtm);
        let options = NSDictionary::new();
        #[allow(unsafe_code)]
        // SAFETY: `parsed` is a valid `NSURL`, `options` is an empty `NSDictionary`, and `completion` is `None`.
        unsafe {
            app.openURL_options_completionHandler(&parsed, &options, None);
        }
    };
    if let Some(mtm) = MainThreadMarker::new() {
        open_on_main(mtm);
    } else {
        let url_owned = url.to_owned();
        DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new()
                && let Some(parsed) = NSURL::URLWithString(&NSString::from_str(&url_owned))
            {
                let app = UIApplication::sharedApplication(mtm);
                let options = NSDictionary::new();
                #[allow(unsafe_code)]
                // SAFETY: Running on the main thread with a valid `NSURL` and empty `NSDictionary`.
                unsafe {
                    app.openURL_options_completionHandler(&parsed, &options, None);
                }
            }
        });
    }
    Ok(())
}
