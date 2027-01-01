//! UIKit application, scene delegate, view host, IME, hardware keyboard, and event loop for iOS.
use crate::{
    accessibility::{SemanticActionDispatcher, VoiceOverBridge},
    buffer::CpuLayerPresenter,
    clipboard::IosClipboard,
    cursor::PointerCursorBridge,
    display_link::DisplayLink,
    drop::{FileDropBridge, FileDropCallbacks},
    events::{TouchKind, TouchPhase, TouchTracker},
    gestures::{GestureReceivers, INDIRECT_POINTER_ID},
    host::HostSlot,
    ime::{
        ImeDocument, SolorTextPosition, SolorTextRange, keyboard_type_code, return_key_type_code,
        utf16_range_to_utf8,
    },
    insets::{
        compute_keyboard_overlap, display_info_from_screen, rgba_from_srgb_components,
        scale_from_screen, viewport_size_from_bounds, window_insets_from_safe_area,
    },
    keyboard::key_event_from_press,
    life::WindowLife,
    native_view, saved_state,
    url_requests::{close_url_requests, deliver_open_urls},
    wake::{IosWake, RedrawTimer, TickGuard},
};
use anyhow::{Context as _, Result, ensure};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{
    ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSAttributedStringKey, NSComparisonResult, NSDictionary, NSInteger, NSNotification,
    NSNotificationCenter, NSObjectProtocol, NSRange, NSRunLoop, NSRunLoopCommonModes, NSSet,
    NSString, NSTimer, NSURL, NSUserActivity, NSValue,
};
use objc2_quartz_core::{CALayer, CATransaction};
use objc2_ui_kit::{
    NSValueUIGeometryExtensions, NSWritingDirection, UIAccessibilityIsReduceMotionEnabled,
    UIAccessibilityIsVoiceOverRunning, UIAccessibilityReduceMotionStatusDidChangeNotification,
    UIAccessibilityVoiceOverStatusDidChangeNotification, UIApplication, UIApplicationDelegate,
    UIColor, UIEvent, UIInterfaceOrientationMask, UIKeyInput, UIKeyboardFrameEndUserInfoKey,
    UIKeyboardType, UIKeyboardWillChangeFrameNotification, UIKeyboardWillHideNotification,
    UIOpenURLContext, UIPress, UIPressesEvent, UIResponder, UIReturnKeyType, UIScene,
    UISceneConfiguration, UISceneConnectionOptions, UISceneDelegate, UISceneSession,
    UIStatusBarStyle, UITextInput, UITextInputDelegate, UITextInputStringTokenizer,
    UITextInputTokenizer, UITextInputTraits, UITextLayoutDirection, UITextPosition, UITextRange,
    UITextSelectionRect, UITextStorageDirection, UITouch, UITouchType, UITraitCollection,
    UITraitEnvironment, UIUserInterfaceStyle, UIView, UIViewController, UIWindow, UIWindowScene,
    UIWindowSceneDelegate, UIWindowSceneGeometryPreferencesIOS,
};
use solor::{
    Instant, Render, Ui, ViewFrame,
    keyboard::{Key, KeyEvent, KeyState, NamedKey},
    layout::Size,
    platform::{
        ColorScheme, PlatformWindow, Presentation, Renderer, ScreenOrientation, SystemBarStyle,
        UiWindow, ViewRenderer, WindowBackground, WindowEvent, WindowHandle, WindowHandler,
        WindowOptions,
    },
    raster::RasterScale,
    text::{Preedit, TextInputEvent, TextInputMode, TextSelection},
};
use solor_render_cpu::CpuRenderer;
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    rc::Rc,
    sync::Arc,
    task::Waker,
    time::Duration,
};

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
                life.set_video_output(Some(created.video_output()));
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

    fn recover_if_lost(&mut self, life: &WindowLife) -> Result<()> {
        #[cfg(not(feature = "gpu"))]
        let _ = life;
        #[cfg(feature = "gpu")]
        if let RenderBackend::Gpu {
            presenter: Some(presenter),
            max_dimension,
            ..
        } = &mut self.backend
            && presenter.watch.is_lost()
        {
            life.set_video_output(None);
            presenter.recover()?;
            life.set_video_output(Some(presenter.video_output()));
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
    view_controller: Retained<SolorViewController>,
    view: Retained<SolorView>,
    display_link: DisplayLink,
    redraw_timer: RedrawTimer,
    touches: TouchTracker,
    viewport: Size,
    scale: RasterScale,
    wants_animation: bool,
    in_background: bool,
    active_text_session: Option<u64>,
    input_delegate: Option<Retained<ProtocolObject<dyn UITextInputDelegate>>>,
    marked_text_style: Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>>,
    tokenizer: Option<Retained<ProtocolObject<dyn UITextInputTokenizer>>>,
    accessibility: VoiceOverBridge,
    a11y_dispatch: SemanticActionDispatcher,
    a11y_resolve_activate: Rc<dyn Fn(solor::SemanticNodeId) -> Option<solor::SemanticAction>>,
    gestures: GestureReceivers,
    cursor: PointerCursorBridge,
    _file_drop: FileDropBridge,
    _tick_guard: TickGuard,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for IosRuntime {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in self.observers.drain(..) {
            #[allow(unsafe_code)]
            // SAFETY: Removes notification center observers registered when `IosRuntime` was created.
            unsafe {
                center.removeObserver((*observer).as_ref());
            }
        }
        native_view::clear_all();
        saved_state::clear_store();
        self.life.mark_closed();
    }
}

#[derive(Clone)]
struct HostHandles {
    view_controller: Retained<SolorViewController>,
    view: Retained<SolorView>,
    life: Rc<WindowLife>,
}

thread_local! {
    static PENDING_APP: RefCell<Option<PendingApp>> = const { RefCell::new(None) };
    static HOST_SLOT: HostSlot<IosRuntime, HostHandles> = const { HostSlot::new() };
    static SCENE_WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
}

fn with_runtime<R>(f: impl FnOnce(&mut IosRuntime) -> R) -> Option<R> {
    HOST_SLOT.with(|slot| slot.with_runtime(f))
}

pub(crate) fn is_runtime_borrowed() -> bool {
    HOST_SLOT.with(HostSlot::is_runtime_borrowed)
}

pub(crate) fn active_view_controller_and_view()
-> Option<(Retained<UIViewController>, Retained<UIView>)> {
    HOST_SLOT.with(|slot| {
        slot.host().map(|handles| {
            (
                Retained::into_super(handles.view_controller),
                Retained::into_super(handles.view),
            )
        })
    })
}

pub(crate) type ModalAbortCallback = Rc<dyn Fn()>;

/// Presents `modal` from the top active presenter of `root_vc` on a clean main-runloop turn
/// (outside any `IosRuntime` mutable borrow and after any in-flight modal dismissal finishes).
pub(crate) fn present_modal_when_ready(
    root_vc: Retained<UIViewController>,
    modal: Retained<UIViewController>,
    cancelled: Option<Rc<Cell<bool>>>,
    on_aborted: Option<ModalAbortCallback>,
) {
    const MAX_RETRIES: u32 = 80;
    const RETRY_DELAY_SECS: f64 = 0.025;

    fn schedule_attempt(
        root_vc: Retained<UIViewController>,
        modal: Retained<UIViewController>,
        cancelled: Option<Rc<Cell<bool>>>,
        on_aborted: Option<ModalAbortCallback>,
        attempt: u32,
        delay: f64,
    ) {
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            try_present(
                root_vc.clone(),
                modal.clone(),
                cancelled.clone(),
                on_aborted.clone(),
                attempt,
            );
        });
        #[allow(unsafe_code)]
        // SAFETY: `block` runs on the main run loop and captures main-thread UIKit handles.
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(delay, false, &block) };
        #[allow(unsafe_code)]
        // SAFETY: `NSRunLoopCommonModes` is a static Foundation constant accessed on main thread.
        unsafe {
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
    }

    fn try_present(
        root_vc: Retained<UIViewController>,
        modal: Retained<UIViewController>,
        cancelled: Option<Rc<Cell<bool>>>,
        on_aborted: Option<ModalAbortCallback>,
        attempt: u32,
    ) {
        if cancelled.as_ref().is_some_and(|flag| flag.get()) {
            return;
        }
        if is_runtime_borrowed() {
            if attempt < MAX_RETRIES {
                schedule_attempt(root_vc, modal, cancelled, on_aborted, attempt + 1, 0.0);
            } else if let Some(abort) = on_aborted {
                abort();
            }
            return;
        }

        if root_vc.view().and_then(|v| v.window()).is_none() {
            if let Some(abort) = on_aborted {
                abort();
            }
            return;
        }

        let mut presenter = root_vc.clone();
        loop {
            if presenter.isBeingDismissed() || presenter.isBeingPresented() {
                if attempt < MAX_RETRIES {
                    schedule_attempt(
                        root_vc,
                        modal,
                        cancelled,
                        on_aborted,
                        attempt + 1,
                        RETRY_DELAY_SECS,
                    );
                } else if let Some(abort) = on_aborted {
                    abort();
                }
                return;
            }
            let Some(child) = presenter.presentedViewController() else {
                break;
            };
            if child.isBeingDismissed() || child.isBeingPresented() {
                if attempt < MAX_RETRIES {
                    schedule_attempt(
                        root_vc,
                        modal,
                        cancelled,
                        on_aborted,
                        attempt + 1,
                        RETRY_DELAY_SECS,
                    );
                } else if let Some(abort) = on_aborted {
                    abort();
                }
                return;
            }
            presenter = child;
        }

        presenter.presentViewController_animated_completion(&modal, true, None);
    }

    if is_runtime_borrowed() {
        schedule_attempt(root_vc, modal, cancelled, on_aborted, 0, 0.0);
    } else {
        try_present(root_vc, modal, cancelled, on_aborted, 0);
    }
}

fn deliver_url_contexts(contexts: &NSSet<UIOpenURLContext>) {
    let urls: Vec<String> = contexts
        .iter()
        .filter_map(|ctx| ctx.URL().absoluteString().map(|s| s.to_string()))
        .collect();
    if !urls.is_empty() {
        deliver_open_urls(urls);
    }
}

fn with_ime_document<R>(runtime: &mut IosRuntime, f: impl FnOnce(ImeDocument<'_>) -> R) -> R {
    if let Some(state) = runtime.window.input_method_state() {
        let text = state.text();
        let sel = state.selection().range();
        if let Some(preedit) = state.preedit() {
            let prefix = &text[..sel.start];
            let suffix = &text[sel.end..];
            let pre_sel = preedit
                .selection
                .map_or(preedit.text.len()..preedit.text.len(), |s| s.range());
            let doc = ImeDocument {
                parts: [prefix, &preedit.text, suffix],
                selection: (prefix.len() + pre_sel.start)..(prefix.len() + pre_sel.end),
            };
            return f(doc);
        }
        let doc = ImeDocument {
            parts: [text, "", ""],
            selection: sel,
        };
        return f(doc);
    }
    f(ImeDocument {
        parts: ["", "", ""],
        selection: 0..0,
    })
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

fn read_accent_color(view: &UIView) -> Option<solor::Rgba> {
    let color = view.tintColor()?;
    let resolved = color.resolvedColorWithTraitCollection(&view.traitCollection());
    let (mut r, mut g, mut b, mut a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0.0, 0.0, 0.0, 0.0);
    #[allow(unsafe_code)]
    // SAFETY: `r`, `g`, `b`, `a` are valid stack-allocated `CGFloat` out-parameters for
    // `-[UIColor getRed:green:blue:alpha:]` on a resolved `UIColor`.
    let ok = unsafe { resolved.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a) };
    if ok {
        rgba_from_srgb_components(r, g, b, a)
    } else {
        None
    }
}

fn orientation_mask(orientation: ScreenOrientation) -> UIInterfaceOrientationMask {
    match orientation {
        ScreenOrientation::Automatic => UIInterfaceOrientationMask::All,
        ScreenOrientation::Portrait => UIInterfaceOrientationMask::Portrait,
        ScreenOrientation::Landscape => UIInterfaceOrientationMask::Landscape,
        ScreenOrientation::ReversePortrait => UIInterfaceOrientationMask::PortraitUpsideDown,
        ScreenOrientation::ReverseLandscape => UIInterfaceOrientationMask::LandscapeLeft,
        ScreenOrientation::Locked => UIInterfaceOrientationMask::All,
    }
}

fn refresh_view_geometry(runtime: &mut IosRuntime) {
    let bounds = runtime.view.bounds();
    let screen = runtime
        .view
        .window()
        .and_then(|win| win.windowScene())
        .map(|scene| scene.screen());
    let scale = screen
        .as_deref()
        .map(|s| scale_from_screen(s.scale()))
        .unwrap_or(runtime.scale);
    let max_fps = screen
        .as_deref()
        .and_then(|s| u32::try_from(s.maximumFramesPerSecond()).ok())
        .filter(|&hz| hz > 0);
    let screen_bounds = screen.as_deref().map(|s| s.bounds()).unwrap_or(bounds);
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
    runtime.life.set_display(display_info_from_screen(
        screen_bounds.size.width,
        screen_bounds.size.height,
        safe.top,
        safe.left,
        safe.bottom,
        safe.right,
        scale.0,
        max_fps,
    ));
}

fn sync_host_controls(runtime: &mut IosRuntime, mtm: MainThreadMarker) {
    if runtime.life.take_system_bar_dirty() {
        runtime.view_controller.setNeedsStatusBarAppearanceUpdate();
    }
    if runtime.life.take_orientation_dirty() {
        let mask = orientation_mask(runtime.life.screen_orientation());
        runtime
            .view_controller
            .setNeedsUpdateOfSupportedInterfaceOrientations();
        if let Some(scene) = runtime.view.window().and_then(|win| win.windowScene()) {
            let prefs = UIWindowSceneGeometryPreferencesIOS::initWithInterfaceOrientations(
                mtm.alloc(),
                mask,
            );
            scene.requestGeometryUpdateWithPreferences_errorHandler(&prefs, None);
        }
    }

    let handles_back = runtime.window.handles_back().unwrap_or(false);
    runtime.gestures.set_back_gesture_enabled(handles_back);
    runtime
        .cursor
        .sync(runtime.window.pointer_cursor(INDIRECT_POINTER_ID));

    let current_session = runtime.window.text_input_session();
    let session_changed = current_session != runtime.active_text_session;
    runtime.active_text_session = current_session;

    let explicit_keyboard = runtime.life.take_soft_keyboard_request();
    if let Some(show) = explicit_keyboard {
        if show {
            let _ = runtime.view.becomeFirstResponder();
            runtime.view.reloadInputViews();
        } else {
            let _ = runtime.view.resignFirstResponder();
        }
    } else if session_changed {
        if current_session.is_some() {
            let _ = runtime.view.becomeFirstResponder();
            runtime.view.reloadInputViews();
        } else {
            let _ = runtime.view.resignFirstResponder();
        }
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
        if let Err(err) = runtime.window.renderer_mut().recover_if_lost(&runtime.life) {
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

        let deadline_due = runtime
            .window
            .next_redraw()
            .is_some_and(|deadline| deadline <= Instant::now());
        let needs_draw = runtime.life.take_redraw_requested()
            || deadline_due
            || (frame_time.is_some() && runtime.wants_animation);

        if needs_draw && !runtime.in_background {
            render_one_frame(runtime);
            native_view::sync(
                |anchor| runtime.window.anchor_bounds(anchor),
                runtime.viewport,
            );
            sync_accessibility_updates(runtime, mtm);
        }

        sync_host_controls(runtime, mtm);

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

fn dispatch_presses(view: &SolorView, presses: &NSSet<UIPress>, state: KeyState) -> bool {
    let mtm = MainThreadMarker::from(view);
    let mut any_consumed = false;
    let mut should_tick = false;
    with_runtime(|runtime| {
        for press in presses.iter() {
            if let Some(key_event) = key_event_from_press(&press, state, mtm) {
                match runtime.window.event(WindowEvent::Key(key_event)) {
                    Ok(response) => {
                        any_consumed |= response.consumed;
                        if response.redraw {
                            runtime.life.request_redraw();
                        }
                        should_tick = true;
                    }
                    Err(err) => {
                        log::warn!("iOS hardware key dispatch failed: {err:#}");
                    }
                }
            }
        }
    });
    if should_tick {
        tick_runtime(None, mtm);
    }
    any_consumed
}

define_class!(
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SolorView"]
    struct SolorView;

    unsafe impl NSObjectProtocol for SolorView {}

    unsafe impl UITextInputTraits for SolorView {
        #[unsafe(method(keyboardType))]
        fn keyboard_type(&self) -> UIKeyboardType {
            let code = with_runtime(|runtime| {
                keyboard_type_code(runtime.window.text_input_purpose())
            })
            .unwrap_or(0);
            UIKeyboardType(code)
        }

        #[unsafe(method(returnKeyType))]
        fn return_key_type(&self) -> UIReturnKeyType {
            let code = with_runtime(|runtime| {
                let session = runtime.window.text_input_session();
                let action = session.and_then(|s| runtime.window.text_input_action(s));
                let mode = runtime.window.text_input_mode();
                return_key_type_code(action, mode)
            })
            .unwrap_or(0);
            UIReturnKeyType(code)
        }

        #[unsafe(method(isSecureTextEntry))]
        fn is_secure_text_entry(&self) -> bool {
            with_runtime(|runtime| runtime.window.text_input_mode() == TextInputMode::Password)
                .unwrap_or(false)
        }
    }

    unsafe impl UIKeyInput for SolorView {
        #[unsafe(method(hasText))]
        fn has_text(&self) -> bool {
            with_runtime(|runtime| {
                runtime
                    .window
                    .input_method_state()
                    .is_some_and(|state| !state.text().is_empty())
            })
            .unwrap_or(false)
        }

        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &NSString) {
            let mtm = MainThreadMarker::from(self);
            let value = text.to_string();
            with_runtime(|runtime| {
                if value == "\n" {
                    let mode = runtime.window.text_input_mode();
                    if mode != TextInputMode::Multiline {
                        if let Some(session) = runtime.window.text_input_session()
                            && let Some(action) = runtime.window.text_input_action(session)
                        {
                            let _ = runtime.window.dispatch_text_input_action(session, action);
                        } else {
                            let _ = runtime.window.event(WindowEvent::Key(KeyEvent::new(
                                Key::Named(NamedKey::Enter),
                                KeyState::Down,
                            )));
                        }
                        runtime.life.request_redraw();
                        return;
                    }
                }
                let _ = runtime
                    .window
                    .event(WindowEvent::TextInput(TextInputEvent::Commit(value)));
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                let _ = runtime.window.event(WindowEvent::Key(KeyEvent::new(
                    Key::Named(NamedKey::Backspace),
                    KeyState::Down,
                )));
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }
    }

    unsafe impl UITextInput for SolorView {
        #[unsafe(method_id(textInRange:))]
        fn text_in_range(&self, range: &UITextRange) -> Option<Retained<NSString>> {
            ime_text_in_range(range)
        }

        #[unsafe(method(replaceRange:withText:))]
        fn replace_range_with_text(&self, range: &UITextRange, text: &NSString) {
            let mtm = MainThreadMarker::from(self);
            let replacement = text.to_string();
            let offsets = range
                .downcast_ref::<SolorTextRange>()
                .map(SolorTextRange::offsets);
            with_runtime(|runtime| {
                if let Some((start_u16, end_u16)) = offsets
                    && let Some(session) = runtime.window.text_input_session()
                {
                    let (start_byte, end_byte) = with_ime_document(runtime, |doc| {
                        (
                            doc.utf16_to_utf8_offset(start_u16),
                            doc.utf16_to_utf8_offset(end_u16),
                        )
                    });
                    let _ = runtime.window.edit_text_input(session, |state| {
                        let len = state.text().len();
                        let s = start_byte.min(len);
                        let e = end_byte.min(len).max(s);
                        state.select(TextSelection { anchor: s, head: e })?;
                        Ok(true)
                    });
                }
                let _ = runtime
                    .window
                    .event(WindowEvent::TextInput(TextInputEvent::Commit(replacement)));
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method_id(selectedTextRange))]
        fn selected_text_range(&self) -> Option<Retained<UITextRange>> {
            ime_selected_text_range(MainThreadMarker::from(self))
        }

        #[unsafe(method(setSelectedTextRange:))]
        fn set_selected_text_range(&self, selected_text_range: Option<&UITextRange>) {
            let mtm = MainThreadMarker::from(self);
            let Some(range) = selected_text_range.and_then(|r| r.downcast_ref::<SolorTextRange>())
            else {
                return;
            };
            let (start_u16, end_u16) = range.offsets();
            with_runtime(|runtime| {
                if let Some(session) = runtime.window.text_input_session() {
                    let (s, e) = with_ime_document(runtime, |doc| {
                        (
                            doc.utf16_to_utf8_offset(start_u16),
                            doc.utf16_to_utf8_offset(end_u16),
                        )
                    });
                    let _ = runtime.window.edit_text_input(session, |state| {
                        let len = state.text().len();
                        let s = s.min(len);
                        let e = e.min(len).max(s);
                        state.select(TextSelection { anchor: s, head: e })?;
                        Ok(true)
                    });
                    runtime.life.request_redraw();
                }
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method_id(markedTextRange))]
        fn marked_text_range(&self) -> Option<Retained<UITextRange>> {
            ime_marked_text_range(MainThreadMarker::from(self))
        }

        #[unsafe(method_id(markedTextStyle))]
        fn marked_text_style(
            &self,
        ) -> Option<Retained<NSDictionary<NSAttributedStringKey, AnyObject>>> {
            with_runtime(|runtime| runtime.marked_text_style.clone()).flatten()
        }

        #[unsafe(method(setMarkedTextStyle:))]
        unsafe fn set_marked_text_style(
            &self,
            marked_text_style: Option<&NSDictionary<NSAttributedStringKey, AnyObject>>,
        ) {
            with_runtime(|runtime| {
                runtime.marked_text_style = marked_text_style.map(Retained::from);
            });
        }

        #[unsafe(method(setMarkedText:selectedRange:))]
        fn set_marked_text(&self, marked_text: Option<&NSString>, selected_range: NSRange) {
            let mtm = MainThreadMarker::from(self);
            let text = marked_text.map(|s| s.to_string()).unwrap_or_default();
            let selection = if text.is_empty() {
                None
            } else {
                let bytes = utf16_range_to_utf8(&text, selected_range.location, selected_range.length);
                Some(TextSelection {
                    anchor: bytes.start,
                    head: bytes.end,
                })
            };
            with_runtime(|runtime| {
                let _ = runtime
                    .window
                    .event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
                        text,
                        selection,
                    })));
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                let committed = runtime
                    .window
                    .input_method_state()
                    .and_then(|state| state.preedit())
                    .map(|p| p.text.clone());
                if let Some(text) = committed
                    && !text.is_empty()
                {
                    let _ = runtime
                        .window
                        .event(WindowEvent::TextInput(TextInputEvent::Commit(text)));
                } else {
                    let _ = runtime
                        .window
                        .event(WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
                            text: String::new(),
                            selection: None,
                        })));
                }
                runtime.life.request_redraw();
            });
            tick_runtime(None, mtm);
        }

        #[unsafe(method_id(beginningOfDocument))]
        fn beginning_of_document(&self) -> Retained<UITextPosition> {
            Retained::into_super(SolorTextPosition::new(0, MainThreadMarker::from(self)))
        }

        #[unsafe(method_id(endOfDocument))]
        fn end_of_document(&self) -> Retained<UITextPosition> {
            let len = with_runtime(|runtime| {
                with_ime_document(runtime, |doc| doc.utf16_len_total())
            })
            .unwrap_or(0);
            Retained::into_super(SolorTextPosition::new(len, MainThreadMarker::from(self)))
        }

        #[unsafe(method_id(textRangeFromPosition:toPosition:))]
        fn text_range_from_position_to_position(
            &self,
            from_position: &UITextPosition,
            to_position: &UITextPosition,
        ) -> Option<Retained<UITextRange>> {
            ime_range_from_positions(from_position, to_position, MainThreadMarker::from(self))
        }

        #[unsafe(method_id(positionFromPosition:offset:))]
        fn position_from_position_offset(
            &self,
            position: &UITextPosition,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            ime_position_offset(position, offset, MainThreadMarker::from(self))
        }

        #[unsafe(method_id(positionFromPosition:inDirection:offset:))]
        fn position_from_position_in_direction_offset(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
            offset: NSInteger,
        ) -> Option<Retained<UITextPosition>> {
            let signed = match direction {
                UITextLayoutDirection::Left | UITextLayoutDirection::Up => -offset,
                _ => offset,
            };
            ime_position_offset(position, signed, MainThreadMarker::from(self))
        }

        #[unsafe(method(comparePosition:toPosition:))]
        fn compare_position_to_position(
            &self,
            position: &UITextPosition,
            other: &UITextPosition,
        ) -> NSComparisonResult {
            let a = position
                .downcast_ref::<SolorTextPosition>()
                .map_or(0, SolorTextPosition::offset);
            let b = other
                .downcast_ref::<SolorTextPosition>()
                .map_or(0, SolorTextPosition::offset);
            match a.cmp(&b) {
                std::cmp::Ordering::Less => NSComparisonResult::Ascending,
                std::cmp::Ordering::Equal => NSComparisonResult::Same,
                std::cmp::Ordering::Greater => NSComparisonResult::Descending,
            }
        }

        #[unsafe(method(offsetFromPosition:toPosition:))]
        fn offset_from_position_to_position(
            &self,
            from: &UITextPosition,
            to_position: &UITextPosition,
        ) -> NSInteger {
            let a = from
                .downcast_ref::<SolorTextPosition>()
                .map_or(0, SolorTextPosition::offset) as isize;
            let b = to_position
                .downcast_ref::<SolorTextPosition>()
                .map_or(0, SolorTextPosition::offset) as isize;
            b.saturating_sub(a)
        }

        #[unsafe(method_id(inputDelegate))]
        fn input_delegate(&self) -> Option<Retained<ProtocolObject<dyn UITextInputDelegate>>> {
            with_runtime(|runtime| runtime.input_delegate.clone()).flatten()
        }

        #[unsafe(method(setInputDelegate:))]
        fn set_input_delegate(
            &self,
            input_delegate: Option<&ProtocolObject<dyn UITextInputDelegate>>,
        ) {
            with_runtime(|runtime| {
                runtime.input_delegate = input_delegate.map(Retained::from);
            });
        }

        #[unsafe(method_id(tokenizer))]
        fn tokenizer(&self) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
            ime_tokenizer(self, MainThreadMarker::from(self))
        }

        #[unsafe(method_id(positionWithinRange:farthestInDirection:))]
        fn position_within_range_farthest_in_direction(
            &self,
            range: &UITextRange,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextPosition>> {
            ime_position_in_range(range, direction, MainThreadMarker::from(self))
        }

        #[unsafe(method_id(characterRangeByExtendingPosition:inDirection:))]
        fn character_range_by_extending_position_in_direction(
            &self,
            position: &UITextPosition,
            direction: UITextLayoutDirection,
        ) -> Option<Retained<UITextRange>> {
            ime_extend_position(position, direction, MainThreadMarker::from(self))
        }

        #[unsafe(method(baseWritingDirectionForPosition:inDirection:))]
        fn base_writing_direction(
            &self,
            _position: &UITextPosition,
            _direction: UITextStorageDirection,
        ) -> NSWritingDirection {
            NSWritingDirection::LeftToRight
        }

        #[unsafe(method(setBaseWritingDirection:forRange:))]
        fn set_base_writing_direction(
            &self,
            _writing_direction: NSWritingDirection,
            _range: &UITextRange,
        ) {
        }

        #[unsafe(method(firstRectForRange:))]
        fn first_rect_for_range(&self, _range: &UITextRange) -> CGRect {
            caret_rect_from_runtime()
        }

        #[unsafe(method(caretRectForPosition:))]
        fn caret_rect_for_position(&self, _position: &UITextPosition) -> CGRect {
            caret_rect_from_runtime()
        }

        #[unsafe(method_id(selectionRectsForRange:))]
        fn selection_rects_for_range(
            &self,
            _range: &UITextRange,
        ) -> Retained<NSArray<UITextSelectionRect>> {
            NSArray::new()
        }

        #[unsafe(method_id(closestPositionToPoint:))]
        fn closest_position_to_point(&self, _point: CGPoint) -> Option<Retained<UITextPosition>> {
            ime_closest_position(MainThreadMarker::from(self))
        }

        #[unsafe(method_id(closestPositionToPoint:withinRange:))]
        fn closest_position_to_point_within_range(
            &self,
            _point: CGPoint,
            _range: &UITextRange,
        ) -> Option<Retained<UITextPosition>> {
            ime_closest_position(MainThreadMarker::from(self))
        }

        #[unsafe(method_id(characterRangeAtPoint:))]
        fn character_range_at_point(&self, _point: CGPoint) -> Option<Retained<UITextRange>> {
            ime_selected_text_range(MainThreadMarker::from(self))
        }
    }

    impl SolorView {
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            false
        }

        #[unsafe(method_id(accessibilityElements))]
        fn accessibility_elements(&self) -> Option<Retained<NSArray>> {
            view_accessibility_elements(MainThreadMarker::from(self))
        }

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
            let changed = with_runtime(|runtime| {
                if runtime.life.set_insets(insets) {
                    runtime.life.request_redraw();
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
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
            let accent = read_accent_color(self);
            let changed = with_runtime(|runtime| {
                let scheme_changed = runtime.life.set_color_scheme(scheme);
                let accent_changed = runtime.life.set_accent_color(accent);
                if scheme_changed || accent_changed {
                    runtime.life.request_redraw();
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if changed {
                tick_runtime(None, mtm);
            }
        }

        #[unsafe(method(tintColorDidChange))]
        fn tint_color_did_change(&self) {
            #[allow(unsafe_code)]
            // SAFETY: Forwarding `tintColorDidChange` to `UIView` superclass on the main thread.
            unsafe {
                let _: () = msg_send![super(self), tintColorDidChange];
            }
            let mtm = MainThreadMarker::from(self);
            let accent = read_accent_color(self);
            let changed = with_runtime(|runtime| {
                if runtime.life.set_accent_color(accent) {
                    runtime.life.request_redraw();
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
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

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !dispatch_presses(self, presses, KeyState::Down) {
                #[allow(unsafe_code)]
                // SAFETY: Forwarding unhandled hardware key presses to `UIResponder`.
                unsafe {
                    let _: () = msg_send![super(self), pressesBegan: presses, withEvent: event];
                }
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !dispatch_presses(self, presses, KeyState::Up) {
                #[allow(unsafe_code)]
                // SAFETY: Forwarding unhandled hardware key releases to `UIResponder`.
                unsafe {
                    let _: () = msg_send![super(self), pressesEnded: presses, withEvent: event];
                }
            }
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            let _ = dispatch_presses(self, presses, KeyState::Up);
            #[allow(unsafe_code)]
            // SAFETY: Forwarding cancelled presses to `UIResponder`.
            unsafe {
                let _: () = msg_send![super(self), pressesCancelled: presses, withEvent: event];
            }
        }
    }
);

fn ime_text_in_range(range: &UITextRange) -> Option<Retained<NSString>> {
    let (start, end) = range.downcast_ref::<SolorTextRange>()?.offsets();
    let text =
        with_runtime(|runtime| with_ime_document(runtime, |doc| doc.substring_utf16(start..end)))?;
    Some(NSString::from_str(&text))
}

fn ime_selected_text_range(mtm: MainThreadMarker) -> Option<Retained<UITextRange>> {
    let range =
        with_runtime(|runtime| with_ime_document(runtime, |doc| doc.selected_utf16_range()))?;
    Some(Retained::into_super(SolorTextRange::new(
        range.start,
        range.end,
        mtm,
    )))
}

fn ime_marked_text_range(mtm: MainThreadMarker) -> Option<Retained<UITextRange>> {
    let range = with_runtime(|runtime| with_ime_document(runtime, |doc| doc.marked_utf16_range()))
        .flatten()?;
    Some(Retained::into_super(SolorTextRange::new(
        range.start,
        range.end,
        mtm,
    )))
}

fn ime_range_from_positions(
    from_position: &UITextPosition,
    to_position: &UITextPosition,
    mtm: MainThreadMarker,
) -> Option<Retained<UITextRange>> {
    let from = from_position.downcast_ref::<SolorTextPosition>()?.offset();
    let to = to_position.downcast_ref::<SolorTextPosition>()?.offset();
    Some(Retained::into_super(SolorTextRange::new(from, to, mtm)))
}

fn ime_position_offset(
    position: &UITextPosition,
    offset: NSInteger,
    mtm: MainThreadMarker,
) -> Option<Retained<UITextPosition>> {
    let base = position.downcast_ref::<SolorTextPosition>()?.offset();
    let total = with_runtime(|runtime| with_ime_document(runtime, |doc| doc.utf16_len_total()))
        .unwrap_or(0);
    let next = base.checked_add_signed(offset)?;
    (next <= total).then(|| Retained::into_super(SolorTextPosition::new(next, mtm)))
}

fn ime_tokenizer(
    view: &SolorView,
    mtm: MainThreadMarker,
) -> Retained<ProtocolObject<dyn UITextInputTokenizer>> {
    if let Some(existing) = with_runtime(|runtime| runtime.tokenizer.clone()).flatten() {
        return existing;
    }
    #[allow(unsafe_code)]
    // SAFETY: `SolorView` inherits from `UIView` -> `UIResponder` and conforms to `UITextInput`.
    let created = unsafe { UITextInputStringTokenizer::initWithTextInput(mtm.alloc(), view) };
    let proto: Retained<ProtocolObject<dyn UITextInputTokenizer>> =
        ProtocolObject::from_retained(created);
    let stored = proto.clone();
    with_runtime(|runtime| {
        runtime.tokenizer = Some(stored);
    });
    proto
}

fn ime_position_in_range(
    range: &UITextRange,
    direction: UITextLayoutDirection,
    mtm: MainThreadMarker,
) -> Option<Retained<UITextPosition>> {
    let (start, end) = range.downcast_ref::<SolorTextRange>()?.offsets();
    let offset = match direction {
        UITextLayoutDirection::Left | UITextLayoutDirection::Up => start,
        _ => end,
    };
    Some(Retained::into_super(SolorTextPosition::new(offset, mtm)))
}

fn ime_extend_position(
    position: &UITextPosition,
    direction: UITextLayoutDirection,
    mtm: MainThreadMarker,
) -> Option<Retained<UITextRange>> {
    let offset = position.downcast_ref::<SolorTextPosition>()?.offset();
    let total = with_runtime(|runtime| with_ime_document(runtime, |doc| doc.utf16_len_total()))
        .unwrap_or(0);
    let (start, end) = match direction {
        UITextLayoutDirection::Left | UITextLayoutDirection::Up => (0, offset),
        _ => (offset, total),
    };
    Some(Retained::into_super(SolorTextRange::new(start, end, mtm)))
}

fn ime_closest_position(mtm: MainThreadMarker) -> Option<Retained<UITextPosition>> {
    let offset =
        with_runtime(|runtime| with_ime_document(runtime, |doc| doc.selected_utf16_range().end))
            .unwrap_or(0);
    Some(Retained::into_super(SolorTextPosition::new(offset, mtm)))
}

fn sync_accessibility_updates(runtime: &mut IosRuntime, mtm: MainThreadMarker) {
    if !runtime.accessibility.is_enabled() {
        return;
    }
    match runtime.window.take_semantic_updates() {
        Ok(Some(update)) => {
            runtime.accessibility.sync_update(
                &runtime.view,
                update,
                &runtime.a11y_dispatch,
                &runtime.a11y_resolve_activate,
                mtm,
            );
        }
        Ok(None) => {}
        Err(err) => {
            log::warn!("iOS semantic update sync failed: {err:#}");
        }
    }
}

fn enable_accessibility_and_sync(runtime: &mut IosRuntime, mtm: MainThreadMarker) {
    if runtime.accessibility.is_enabled() {
        return;
    }
    if let Err(err) = runtime.window.set_semantics_enabled(true) {
        log::warn!("iOS enabling semantics failed: {err:#}");
        return;
    }
    runtime.accessibility.set_enabled(true);
    match runtime.window.semantic_tree() {
        Ok(Some(tree)) => {
            runtime.accessibility.sync_tree(
                &runtime.view,
                tree,
                &runtime.a11y_dispatch,
                &runtime.a11y_resolve_activate,
                mtm,
            );
        }
        Ok(None) => {}
        Err(err) => {
            log::warn!("iOS semantic tree snapshot failed: {err:#}");
        }
    }
}

fn view_accessibility_elements(mtm: MainThreadMarker) -> Option<Retained<NSArray>> {
    with_runtime(|runtime| {
        if !runtime.accessibility.is_enabled() {
            enable_accessibility_and_sync(runtime, mtm);
        }
        runtime.accessibility.accessibility_elements_array()
    })
}

fn caret_rect_from_runtime() -> CGRect {
    with_runtime(|runtime| {
        runtime
            .window
            .caret_bounds()
            .map(|caret| {
                CGRect::new(
                    CGPoint::new(f64::from(caret.origin.x), f64::from(caret.origin.y)),
                    CGSize::new(
                        f64::from(caret.size.width).max(1.0),
                        f64::from(caret.size.height).max(16.0),
                    ),
                )
            })
            .unwrap_or(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 18.0)))
    })
    .unwrap_or(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 18.0)))
}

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

    impl SolorViewController {
        #[unsafe(method(preferredStatusBarStyle))]
        fn preferred_status_bar_style(&self) -> UIStatusBarStyle {
            let style = HOST_SLOT
                .with(|slot| {
                    slot.host()
                        .map(|handles| handles.life.system_bar_appearance().status)
                })
                .unwrap_or(SystemBarStyle::Automatic);
            match style {
                SystemBarStyle::Automatic => UIStatusBarStyle::Default,
                SystemBarStyle::Light => UIStatusBarStyle::LightContent,
                SystemBarStyle::Dark => UIStatusBarStyle::DarkContent,
            }
        }

        #[unsafe(method(supportedInterfaceOrientations))]
        fn supported_interface_orientations(&self) -> UIInterfaceOrientationMask {
            let orientation = HOST_SLOT
                .with(|slot| {
                    slot.host()
                        .map(|handles| handles.life.screen_orientation())
                })
                .unwrap_or(ScreenOrientation::Automatic);
            orientation_mask(orientation)
        }
    }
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

fn build_scene_restoration_activity() -> Option<Retained<NSUserActivity>> {
    with_runtime(|runtime| {
        let cx = runtime.window.context();
        saved_state::build_restoration_activity(&cx)
    })
    .flatten()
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
            session: &UISceneSession,
            connection_options: &UISceneConnectionOptions,
        ) {
            let mtm = MainThreadMarker::from(self);
            if let Some(activity) = session.stateRestorationActivity() {
                saved_state::load_from_restoration_activity(&activity);
            }
            #[allow(unsafe_code)]
            // SAFETY: UIKit's header annotates `URLContexts` as nonnull, but iOS can return `nil`
            // on normal launches without deep links, so receive it as `Option<Retained<_>>`.
            let launch_urls: Option<Retained<NSSet<UIOpenURLContext>>> =
                unsafe { msg_send![connection_options, URLContexts] };
            if let Some(contexts) = launch_urls {
                deliver_url_contexts(&contexts);
            }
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

        #[unsafe(method_id(stateRestorationActivityForScene:))]
        fn state_restoration_activity(&self, _scene: &UIScene) -> Option<Retained<NSUserActivity>> {
            build_scene_restoration_activity()
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn scene_open_url_contexts(
            &self,
            _scene: &UIScene,
            url_contexts: &NSSet<UIOpenURLContext>,
        ) {
            deliver_url_contexts(url_contexts);
            if let Some(mtm) = MainThreadMarker::new() {
                tick_runtime(None, mtm);
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn scene_did_become_active(&self, _scene: &UIScene) {
            let mtm = MainThreadMarker::from(self);
            with_runtime(|runtime| {
                runtime.in_background = false;
                runtime.life.set_active(true);
                let _ = runtime.window.event(WindowEvent::KeyboardFocus(true));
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
                let _ = runtime.window.event(WindowEvent::KeyboardFocus(false));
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
            close_url_requests();
            HOST_SLOT.with(HostSlot::clear);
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

fn handle_keyboard_frame_notification(note: &NSNotification, hiding: bool) {
    let overlap = if hiding {
        0.0
    } else {
        #[allow(unsafe_code)]
        // SAFETY: `UIKeyboardFrameEndUserInfoKey` is a static UIKit constant.
        let key = unsafe { UIKeyboardFrameEndUserInfoKey };
        note.userInfo()
            .and_then(|info| info.objectForKey(key))
            .and_then(|obj| obj.downcast::<NSValue>().ok())
            .map(|val| {
                #[allow(unsafe_code)]
                // SAFETY: `UIKeyboardFrameEndUserInfoKey` holds a boxed `CGRect` `NSValue`.
                let kb_rect = unsafe { val.CGRectValue() };
                with_runtime(|runtime| {
                    let view_rect = runtime.view.convertRect_toView(runtime.view.bounds(), None);
                    compute_keyboard_overlap(
                        (
                            view_rect.origin.x,
                            view_rect.origin.y,
                            view_rect.size.width,
                            view_rect.size.height,
                        ),
                        (
                            kb_rect.origin.x,
                            kb_rect.origin.y,
                            kb_rect.size.width,
                            kb_rect.size.height,
                        ),
                    )
                })
                .unwrap_or(0.0)
            })
            .unwrap_or(0.0)
    };

    let changed = with_runtime(|runtime| {
        if runtime.life.set_ime_bottom(overlap) {
            runtime.life.request_redraw();
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if changed && let Some(mtm) = MainThreadMarker::new() {
        tick_runtime(None, mtm);
    }
}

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
    native_view::attach_host_view(&view);
    view_controller.setView(Some(&view));
    ui_window.setRootViewController(Some(&view_controller));
    ui_window.makeKeyAndVisible();
    SCENE_WINDOW.with(|slot| {
        *slot.borrow_mut() = Some(ui_window);
    });

    let waker = Waker::from(wake.clone());
    let initial_scheme = read_color_scheme(&view.traitCollection());
    life.set_color_scheme(initial_scheme);
    life.set_accent_color(read_accent_color(&view));
    life.set_reduced_motion(UIAccessibilityIsReduceMotionEnabled());
    let safe = view.safeAreaInsets();
    life.set_insets(window_insets_from_safe_area(
        safe.top,
        safe.left,
        safe.bottom,
        safe.right,
    ));
    life.set_display(display_info_from_screen(
        bounds.size.width,
        bounds.size.height,
        safe.top,
        safe.left,
        safe.bottom,
        safe.right,
        scale.0,
        Some(max_fps),
    ));

    window
        .renderer_mut()
        .attach_view(&view, scale, &wake, &life)?;
    window.renderer().sync_layer_geometry(view.bounds(), scale);
    let _ = window.event(WindowEvent::KeyboardFocus(true));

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

    let center = NSNotificationCenter::defaultCenter();
    let mut observers = Vec::with_capacity(4);

    let voiceover_block = RcBlock::new(|_note: NonNull<NSNotification>| {
        let running = UIAccessibilityIsVoiceOverRunning();
        if let Some(mtm) = MainThreadMarker::new() {
            with_runtime(|runtime| {
                if running {
                    enable_accessibility_and_sync(runtime, mtm);
                } else {
                    let _ = runtime.window.set_semantics_enabled(false);
                    runtime.accessibility.set_enabled(false);
                }
            });
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: `UIAccessibilityVoiceOverStatusDidChangeNotification` is a static UIKit constant.
    observers.push(unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(UIAccessibilityVoiceOverStatusDidChangeNotification),
            None,
            None,
            &voiceover_block,
        )
    });

    let motion_block = RcBlock::new(|_note: NonNull<NSNotification>| {
        let reduced = UIAccessibilityIsReduceMotionEnabled();
        let changed = with_runtime(|runtime| {
            if runtime.life.set_reduced_motion(reduced) {
                runtime.life.request_redraw();
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
        if changed && let Some(mtm) = MainThreadMarker::new() {
            tick_runtime(None, mtm);
        }
    });
    #[allow(unsafe_code)]
    // SAFETY: Notification observer is stored in `IosRuntime` and removed in `Drop`.
    observers.push(unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(UIAccessibilityReduceMotionStatusDidChangeNotification),
            None,
            None,
            &motion_block,
        )
    });

    let kb_change_block = RcBlock::new(|note: NonNull<NSNotification>| {
        #[allow(unsafe_code)]
        // SAFETY: `note` is a valid `NSNotification` passed by `NSNotificationCenter`.
        let note = unsafe { note.as_ref() };
        handle_keyboard_frame_notification(note, false);
    });
    #[allow(unsafe_code)]
    // SAFETY: `UIKeyboardWillChangeFrameNotification` is a static UIKit constant.
    observers.push(unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(UIKeyboardWillChangeFrameNotification),
            None,
            None,
            &kb_change_block,
        )
    });

    let kb_hide_block = RcBlock::new(|note: NonNull<NSNotification>| {
        #[allow(unsafe_code)]
        // SAFETY: `note` is a valid `NSNotification` passed by `NSNotificationCenter`.
        let note = unsafe { note.as_ref() };
        handle_keyboard_frame_notification(note, true);
    });
    #[allow(unsafe_code)]
    // SAFETY: `UIKeyboardWillHideNotification` is a static UIKit constant.
    observers.push(unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(UIKeyboardWillHideNotification),
            None,
            None,
            &kb_hide_block,
        )
    });

    let gestures = GestureReceivers::attach(
        &view,
        Rc::new(move |input| {
            let mut should_tick = false;
            with_runtime(
                |runtime| match runtime.window.event(WindowEvent::Pointer(input)) {
                    Ok(response) => {
                        runtime
                            .cursor
                            .sync(runtime.window.pointer_cursor(INDIRECT_POINTER_ID));
                        if response.redraw {
                            runtime.life.request_redraw();
                        }
                        should_tick = true;
                    }
                    Err(err) => {
                        log::warn!("iOS gesture dispatch failed: {err:#}");
                    }
                },
            );
            if should_tick && let Some(mtm) = MainThreadMarker::new() {
                tick_runtime(None, mtm);
            }
        }),
        Rc::new(move |event| {
            let mut should_tick = false;
            with_runtime(|runtime| match runtime.window.dispatch_back(event) {
                Ok(handled) => {
                    if handled {
                        runtime.life.request_redraw();
                    }
                    let enabled = runtime.window.handles_back().unwrap_or(false);
                    runtime.gestures.set_back_gesture_enabled(enabled);
                    should_tick = true;
                }
                Err(err) => {
                    log::warn!("iOS back gesture dispatch failed: {err:#}");
                }
            });
            if should_tick && let Some(mtm) = MainThreadMarker::new() {
                tick_runtime(None, mtm);
            }
        }),
        mtm,
    );

    let cursor = PointerCursorBridge::attach(&view, mtm);
    let file_drop = FileDropBridge::attach(
        &view,
        FileDropCallbacks {
            target_at: Rc::new(|origin| {
                with_runtime(|runtime| runtime.window.file_drop_target(origin)).flatten()
            }),
            on_hover: Rc::new(|target, hovered| {
                let mut should_tick = false;
                with_runtime(|runtime| {
                    match runtime
                        .window
                        .event(WindowEvent::FileDropHover { target, hovered })
                    {
                        Ok(response) => {
                            if response.redraw {
                                runtime.life.request_redraw();
                            }
                            should_tick = true;
                        }
                        Err(err) => {
                            log::warn!("iOS file drop hover failed: {err:#}");
                        }
                    }
                });
                if should_tick && let Some(mtm) = MainThreadMarker::new() {
                    tick_runtime(None, mtm);
                }
            }),
            on_drop: Rc::new(|target, paths| {
                let mut should_tick = false;
                with_runtime(|runtime| match runtime.window.drop_files(target, &paths) {
                    Ok(handled) => {
                        if handled {
                            runtime.life.request_redraw();
                        }
                        should_tick = true;
                    }
                    Err(err) => {
                        log::warn!("iOS file drop delivery failed: {err:#}");
                    }
                });
                if should_tick && let Some(mtm) = MainThreadMarker::new() {
                    tick_runtime(None, mtm);
                }
            }),
        },
        mtm,
    );

    let a11y_dispatch: SemanticActionDispatcher = Rc::new(|node_id, action| {
        let handled = with_runtime(|runtime| {
            let ok = runtime
                .window
                .dispatch_semantic_action(node_id, action)
                .unwrap_or(false);
            if ok {
                runtime.life.request_redraw();
            }
            ok
        })
        .unwrap_or(false);
        if handled && let Some(mtm) = MainThreadMarker::new() {
            tick_runtime(None, mtm);
        }
        handled
    });
    let a11y_resolve_activate: Rc<dyn Fn(solor::SemanticNodeId) -> Option<solor::SemanticAction>> =
        Rc::new(|node_id| {
            with_runtime(|runtime| runtime.accessibility.resolve_activation(node_id)).flatten()
        });

    let voiceover_initially_running = UIAccessibilityIsVoiceOverRunning();
    let viewport = viewport_size_from_bounds(view.bounds().size.width, view.bounds().size.height);
    let host_handles = HostHandles {
        view_controller: view_controller.clone(),
        view: view.clone(),
        life: Rc::clone(&life),
    };
    let runtime = IosRuntime {
        life,
        wake,
        waker,
        window,
        view_controller,
        view,
        display_link,
        redraw_timer: RedrawTimer::default(),
        touches: TouchTracker::default(),
        viewport,
        scale,
        wants_animation: false,
        in_background: false,
        active_text_session: None,
        input_delegate: None,
        marked_text_style: None,
        tokenizer: None,
        accessibility: VoiceOverBridge::default(),
        a11y_dispatch,
        a11y_resolve_activate,
        gestures,
        cursor,
        _file_drop: file_drop,
        _tick_guard: tick_guard,
        observers,
    };
    HOST_SLOT.with(|slot| {
        slot.install(runtime, host_handles);
    });
    if voiceover_initially_running {
        with_runtime(|runtime| enable_accessibility_and_sync(runtime, mtm));
    }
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
    mut ui: Ui,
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

    if !ui.clipboard().is_available() {
        ui.set_clipboard(Rc::new(IosClipboard));
    }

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
