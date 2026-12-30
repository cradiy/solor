//! AppKit `NSWindow`, `NSView`, input routing, IME, file drop, and CPU presentation.
use crate::{
    accessibility::AccessibilityBridge,
    buffer::CpuLayerPresenter,
    clipboard::MacClipboard,
    cursor::CursorState,
    display_link::DisplayLink,
    drag::{
        INTERNAL_DRAG_PASTEBOARD_TYPE, SolorDragSource, build_file_drag_items,
        read_internal_drag_from_pasteboard,
    },
    events::{
        MOUSE_POINTER_ID, key_event_from_ns_event, modifier_key_transition,
        pointer_button_from_number, pointer_sample_from_event_in_view, scroll_delta_from_raw,
        view_point_to_solor,
    },
    ime::Document,
    life::{BlurRegionEntry, WindowLife},
    placement,
    pointer::PointerLockLease,
    popup::{InputRegion, compute_popup_frame, validate_popup_size},
    wake::{MacWake, invoke_main_tick},
};
use anyhow::{Context as _, Result};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject, Sel},
};
use objc2_app_kit::{
    NSAccessibilityGroupRole, NSAccessibilityRole, NSAppearanceCustomization, NSApplication,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSDragOperation,
    NSDraggingDestination, NSDraggingInfo, NSDraggingSession, NSDraggingSource, NSEvent,
    NSFloatingWindowLevel, NSImage, NSNormalWindowLevel, NSPasteboardReadingOptionKey,
    NSPasteboardTypeFileURL, NSPopUpMenuWindowLevel, NSScreen, NSTextInputClient, NSTrackingArea,
    NSTrackingAreaOptions, NSView, NSViewLayerContentsRedrawPolicy, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowButton,
    NSWindowDelegate, NSWindowLevel, NSWindowOrderingMode, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSDictionary, NSNotFound, NSNotification,
    NSObjectProtocol, NSOperatingSystemVersion, NSPoint, NSProcessInfo, NSRange, NSRangePointer,
    NSRect, NSSize, NSString, NSURL,
};
use objc2_quartz_core::CALayer;
use solor::{
    Instant, ResizeEdge,
    keyboard::KeyState,
    layout::{Origin, Size},
    platform::{
        EventResponse, PendingContentSize, PlatformWindow, PopupOptions, SurfaceRect, SystemDragId,
        WindowBackground, WindowContentSize, WindowControl, WindowEvent, WindowHandle,
        WindowHandler, WindowOptions, WindowState,
    },
    pointer::PointerInput,
    px,
    raster::{Clip, Damage, DeviceSize, RasterScale, Rgba8},
    text::{Preedit, TextInputEvent, TextSelection},
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
    task::Waker,
};

const DEFAULT_INTEGRATED_TITLEBAR_HEIGHT: f64 = 52.0;
const DEFAULT_TRAFFIC_LIGHT_LEFT_INSET: f64 = 16.0;
const IDLE_TRIM_DELAY: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrafficLightFrames {
    titlebar: NSRect,
    close: NSRect,
    minimize: NSRect,
    zoom: NSRect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrafficLightLayout {
    titlebar_frame: NSRect,
    close_origin: NSPoint,
    minimize_origin: NSPoint,
    zoom_origin: NSPoint,
}

#[derive(Clone, Copy)]
struct ResizeDrag {
    edge: ResizeEdge,
    start_mouse: NSPoint,
    start_frame: NSRect,
}

pub(crate) enum WindowView {
    Cpu(Box<dyn WindowHandler<Rgba8>>, Option<u64>),
    #[cfg(feature = "gpu")]
    Gpu {
        handler: Box<solor::platform::UiWindow<crate::gpu::Presenter>>,
        max_dimension: u32,
    },
}

macro_rules! dispatch_view_mut {
    ($self:expr, $handler:ident => $expr:expr) => {
        match $self {
            WindowView::Cpu($handler, _) => $expr,
            #[cfg(feature = "gpu")]
            WindowView::Gpu {
                handler: $handler, ..
            } => $expr,
        }
    };
}

macro_rules! dispatch_view_ref {
    ($self:expr, $handler:ident => $expr:expr) => {
        match $self {
            WindowView::Cpu($handler, _) => $expr,
            #[cfg(feature = "gpu")]
            WindowView::Gpu {
                handler: $handler, ..
            } => $expr,
        }
    };
}

impl WindowView {
    fn text_shaper(&self) -> Option<solor::TextShaper> {
        dispatch_view_ref!(self, h => h.text_shaper())
    }

    fn set_clipboard(&mut self, clipboard: Rc<dyn solor::clipboard::PlatformClipboard>) {
        dispatch_view_mut!(self, h => h.set_clipboard(clipboard));
    }

    fn set_window_resizable(&mut self, resizable: bool) -> Result<()> {
        dispatch_view_mut!(self, h => h.set_window_resizable(resizable))
    }

    fn file_drop_target(&self, pos: solor::layout::Origin) -> Option<solor::NodeId> {
        dispatch_view_ref!(self, h => h.file_drop_target(pos))
    }

    fn drop_files(&mut self, target: solor::NodeId, paths: &[PathBuf]) -> Result<bool> {
        dispatch_view_mut!(self, h => h.drop_files(target, paths))
    }

    fn text_input_session(&self) -> Option<u64> {
        dispatch_view_ref!(self, h => h.text_input_session())
    }

    fn text_input_mode(&self) -> solor::text::TextInputMode {
        dispatch_view_ref!(self, h => h.text_input_mode())
    }

    fn text_input_ime_enabled(&self) -> bool {
        dispatch_view_ref!(self, h => h.text_input_ime_enabled())
    }

    fn poll_tasks(&mut self, waker: &Waker) -> Result<()> {
        dispatch_view_mut!(self, h => h.poll_tasks(waker))
    }

    fn caret_bounds(&self) -> Option<solor::text::CaretBounds> {
        dispatch_view_ref!(self, h => h.caret_bounds())
    }

    fn event(&mut self, event: WindowEvent) -> Result<EventResponse> {
        dispatch_view_mut!(self, h => h.event(event))
    }

    fn pointer_cursor(&self, pointer: solor::pointer::PointerId) -> solor::style::Cursor {
        dispatch_view_ref!(self, h => h.pointer_cursor(pointer))
    }

    fn next_redraw(&self) -> Option<Instant> {
        dispatch_view_ref!(self, h => h.next_redraw())
    }

    fn set_semantics_enabled(&mut self, enabled: bool) -> Result<()> {
        dispatch_view_mut!(self, h => h.set_semantics_enabled(enabled))
    }

    fn semantic_tree(&mut self) -> Result<Option<solor::SemanticTree>> {
        dispatch_view_mut!(self, h => h.semantic_tree())
    }

    fn take_semantic_updates(&mut self) -> Result<Option<solor::SemanticUpdate>> {
        dispatch_view_mut!(self, h => h.take_semantic_updates())
    }

    fn dispatch_semantic_action(
        &mut self,
        target: solor::SemanticNodeId,
        action: solor::SemanticAction,
    ) -> Result<bool> {
        dispatch_view_mut!(self, h => h.dispatch_semantic_action(target, action))
    }

    fn trim_idle(&mut self) {
        dispatch_view_mut!(self, h => h.trim_idle());
    }

    fn trim_hidden(&mut self) {
        dispatch_view_mut!(self, h => h.trim_hidden());
    }
}

struct PendingPresentation {
    dimensions: PendingContentSize,
    fallback: Size,
    fraction: f32,
    parent: Option<Weak<RefCell<WindowRecord>>>,
}

pub(crate) type DismissGrabbingCallback = Rc<dyn Fn(Option<&WindowHandle>)>;
pub(crate) type InternalDragMoveCallback =
    Rc<dyn Fn(SystemDragId, &Rc<RefCell<WindowRecord>>, Origin) -> bool>;
pub(crate) type InternalDragLeaveCallback = Rc<dyn Fn(SystemDragId, &Rc<RefCell<WindowRecord>>)>;

#[derive(Clone, Default)]
pub(crate) struct AppHostHooks {
    pub(crate) active_input: Rc<RefCell<Option<WindowHandle>>>,
    pub(crate) dismiss_grabbing_popups: Rc<RefCell<Option<DismissGrabbingCallback>>>,
    pub(crate) on_internal_drag_enter: Rc<RefCell<Option<InternalDragMoveCallback>>>,
    pub(crate) on_internal_drag_move: Rc<RefCell<Option<InternalDragMoveCallback>>>,
    pub(crate) on_internal_drag_leave: Rc<RefCell<Option<InternalDragLeaveCallback>>>,
    pub(crate) on_internal_drag_drop: Rc<RefCell<Option<InternalDragMoveCallback>>>,
}

struct InputScope {
    slot: Rc<RefCell<Option<WindowHandle>>>,
    previous: Option<WindowHandle>,
}

impl InputScope {
    fn enter(slot: &Rc<RefCell<Option<WindowHandle>>>, current: WindowHandle) -> Self {
        let previous = slot.borrow_mut().replace(current);
        Self {
            slot: slot.clone(),
            previous,
        }
    }
}

impl Drop for InputScope {
    fn drop(&mut self) {
        *self.slot.borrow_mut() = self.previous.take();
    }
}

pub(crate) struct PopupState {
    pub(crate) parent: Weak<RefCell<WindowRecord>>,
    pub(crate) options: PopupOptions,
    pub(crate) grab: bool,
    pub(crate) input_region: InputRegion,
}

struct ActiveFileDrag {
    _session: Retained<NSDraggingSession>,
    source: Retained<SolorDragSource>,
    result: futures_channel::oneshot::Sender<std::io::Result<bool>>,
}

pub(crate) struct WindowRecord {
    pending_presentation: Option<PendingPresentation>,
    pending_fullscreen_restore: Option<(NSRect, bool)>,
    popup: Option<PopupState>,
    popup_child: Option<Weak<RefCell<WindowRecord>>>,
    host: AppHostHooks,
    pub(crate) life: Rc<WindowLife>,
    ns_window: Retained<SolorWindow>,
    ns_view: Retained<SolorView>,
    presenter: Option<CpuLayerPresenter>,
    display_link: Option<DisplayLink>,
    view: Option<WindowView>,
    title: String,
    background: WindowBackground,
    resizable: bool,
    min_size: Option<Size>,
    max_size: Option<Size>,
    size: Size,
    scale: RasterScale,
    dirty: bool,
    full_damage: bool,
    wants_animation: bool,
    redraw_on_tick: bool,
    idle_trim_deadline: Option<Instant>,
    hidden_trimmed: bool,
    #[cfg(feature = "gpu")]
    acquire_retry: Option<Instant>,
    failure: Option<anyhow::Error>,
    start: Instant,
    cursor: CursorState,
    cursor_inside: bool,
    last_key_equivalent: Option<solor::keyboard::KeyEvent>,
    ime_active_dispatch: bool,
    ime_consumed: bool,
    marked_input: Option<(u64, Preedit)>,
    resize_drag: Option<ResizeDrag>,
    traffic_light_frames: Option<TrafficLightFrames>,
    blur_rects: Vec<BlurRegionEntry>,
    blur_dirty: bool,
    blur_views: Vec<Retained<NSVisualEffectView>>,
    file_drop_hover: Option<solor::NodeId>,
    internal_drag_hover: Option<SystemDragId>,
    active_file_drag: Option<ActiveFileDrag>,
    pointer_lock: Option<PointerLockLease>,
    pub(crate) accessibility: AccessibilityBridge,
    presented_once: bool,
    revisit: Rc<Cell<bool>>,
    wake: Arc<MacWake>,
}

struct WindowIvars {
    record: RefCell<Weak<RefCell<WindowRecord>>>,
    can_become_key: Cell<bool>,
    can_become_main: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WindowIvars]
    struct SolorWindow;

    unsafe impl NSObjectProtocol for SolorWindow {}

    impl SolorWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            self.ivars().can_become_key.get()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            self.ivars().can_become_main.get()
        }
    }

    unsafe impl NSWindowDelegate for SolorWindow {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            let record = self.ivars().record.borrow().upgrade();
            if let Some(record) = record {
                let life = record.borrow().life.clone();
                if life.blocked() {
                    false
                } else {
                    let allowed = life.request_close();
                    if allowed {
                        invoke_main_tick();
                    }
                    allowed
                }
            } else {
                true
            }
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let life = record.borrow().life.clone();
            life.close();
            invoke_main_tick();
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let state = {
                let mut rec = record.borrow_mut();
                rec.life.sync_normal_frame_from_window();
                rec.sync_traffic_lights();
                rec.sync_geometry_from_appkit();
                rec.sync_window_state()
            };
            if let Some(state) = state {
                WindowRecord::dispatch_event(&record, WindowEvent::StateChanged(state));
            }
            WindowRecord::present_if_dirty(&record);
        }

        #[unsafe(method(windowDidMove:))]
        fn window_did_move(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let mut rec = record.borrow_mut();
            rec.life.sync_normal_frame_from_window();
            rec.sync_geometry_from_appkit();
            let _ = rec.sync_display_link();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let (state, handle, dismiss) = {
                let mut rec = record.borrow_mut();
                rec.sync_traffic_lights();
                (
                    rec.sync_window_state(),
                    rec.life.handle(),
                    rec.host.dismiss_grabbing_popups.borrow().clone(),
                )
            };
            if let Some(state) = state {
                WindowRecord::dispatch_event(&record, WindowEvent::StateChanged(state));
            }
            WindowRecord::dispatch_event(&record, WindowEvent::KeyboardFocus(true));
            WindowRecord::sync_pointer_lock(&record);
            if let Some(dismiss) = dismiss {
                dismiss(Some(&handle));
            }
            invoke_main_tick();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            WindowRecord::sync_pointer_lock(&record);
            let state = {
                let mut rec = record.borrow_mut();
                rec.resize_drag = None;
                rec.sync_traffic_lights();
                rec.sync_window_state()
            };
            if let Some(state) = state {
                WindowRecord::dispatch_event(&record, WindowEvent::StateChanged(state));
            }
            WindowRecord::dispatch_event(&record, WindowEvent::KeyboardFocus(false));
            invoke_main_tick();
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_will_enter_full_screen(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let mut rec = record.borrow_mut();
            rec.restore_traffic_lights();
            rec.apply_titlebar_appearance(rec.life.client_decorations(), true);
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let state = {
                let mut rec = record.borrow_mut();
                rec.sync_geometry_from_appkit();
                rec.sync_window_state()
            };
            if let Some(state) = state {
                WindowRecord::dispatch_event(&record, WindowEvent::StateChanged(state));
            }
            invoke_main_tick();
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let rec = record.borrow();
            rec.apply_titlebar_appearance(rec.life.client_decorations(), false);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let (restore, ns_window, resizable, life) = {
                let mut rec = record.borrow_mut();
                (
                    rec.pending_fullscreen_restore.take(),
                    rec.ns_window.clone(),
                    rec.resizable,
                    rec.life.clone(),
                )
            };
            if let Some((frame, maximized)) = restore {
                life.set_normal_frame(frame);
                ns_window.setFrame_display(frame, true);
                if maximized && resizable && !ns_window.isZoomed() {
                    ns_window.zoom(None);
                }
            }
            let state = {
                let mut rec = record.borrow_mut();
                rec.life.sync_normal_frame_from_window();
                rec.sync_traffic_lights();
                rec.sync_geometry_from_appkit();
                rec.sync_window_state()
            };
            if let Some(state) = state {
                WindowRecord::dispatch_event(&record, WindowEvent::StateChanged(state));
            }
            invoke_main_tick();
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn window_did_change_backing_properties(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let mut rec = record.borrow_mut();
            rec.sync_geometry_from_appkit();
            drop(rec);
            WindowRecord::present_if_dirty(&record);
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _notification: &NSNotification) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let visible = record.borrow_mut().sync_display_link();
            if visible {
                record.borrow_mut().hidden_trimmed = false;
            } else {
                WindowRecord::trim_if_hidden(&record);
            }
        }
    }
);

struct ViewIvars {
    record: RefCell<Weak<RefCell<WindowRecord>>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewIvars]
    struct SolorView;

    unsafe impl NSObjectProtocol for SolorView {}

    impl SolorView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(_opaqueRectForWindowMoveWhenInTitlebar))]
        fn opaque_rect_for_window_move_when_in_titlebar(&self) -> NSRect {
            let owns_drag = self
                .ivars()
                .record
                .borrow()
                .upgrade()
                .is_some_and(|record| record.borrow().life.client_decorations());
            if owns_drag {
                self.bounds()
            } else {
                NSRect::ZERO
            }
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn view_did_change_effective_appearance(&self) {
            #[allow(unsafe_code)]
            // SAFETY: Calling superclass `viewDidChangeEffectiveAppearance` on `NSView`.
            unsafe {
                let _: () = msg_send![super(self), viewDidChangeEffectiveAppearance];
            }
            let record = self.ivars().record.borrow().upgrade();
            if let Some(record) = record {
                let life = {
                    let mut record = record.borrow_mut();
                    record.sync_traffic_lights();
                    record.life.clone()
                };
                life.update_color_scheme(&self.effectiveAppearance());
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            #[allow(unsafe_code)]
            // SAFETY: Calling superclass `resetCursorRects` on `NSView`.
            unsafe {
                let _: () = msg_send![super(self), resetCursorRects];
            }
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let mtm = MainThreadMarker::from(self);
            let cursor = record.borrow().cursor.current(mtm);
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Down);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Up);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Down);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Up);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Down);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.handle_mouse_button(event, KeyState::Up);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.handle_mouse_move(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.handle_mouse_move(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.handle_mouse_move(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.handle_mouse_move(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            {
                let mut rec = record.borrow_mut();
                rec.cursor_inside = false;
            }
            WindowRecord::dispatch_event(&record, WindowEvent::Pointer(PointerInput::Leave(MOUSE_POINTER_ID)));
            invoke_main_tick();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let local_point = self.convertPoint_fromView(event.locationInWindow(), None);
            let sample = {
                let rec = record.borrow();
                if rec.life.blocked() || !rec.life.is_open() {
                    return;
                }
                let sample = pointer_sample_from_event_in_view(
                    event,
                    local_point,
                    f64::from(rec.size.height),
                );
                if !rec.accepts_pointer_at(sample.position) {
                    return;
                }
                sample
            };
            let delta = scroll_delta_from_raw(
                event.scrollingDeltaX(),
                event.scrollingDeltaY(),
                event.hasPreciseScrollingDeltas(),
            );
            WindowRecord::dispatch_event(&record, WindowEvent::Pointer(PointerInput::Scroll(sample, delta)));
            invoke_main_tick();
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify_with_event(&self, event: &NSEvent) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let local_point = self.convertPoint_fromView(event.locationInWindow(), None);
            let sample = {
                let rec = record.borrow();
                if rec.life.blocked() || !rec.life.is_open() {
                    return;
                }
                let sample = pointer_sample_from_event_in_view(
                    event,
                    local_point,
                    f64::from(rec.size.height),
                );
                if !rec.accepts_pointer_at(sample.position) {
                    return;
                }
                sample
            };
            if let Some((scale, phase)) =
                crate::events::pinch_from_magnification(event.magnification(), event.phase())
            {
                WindowRecord::dispatch_event(
                    &record,
                    WindowEvent::Pointer(PointerInput::Pinch {
                        sample,
                        scale,
                        phase,
                    }),
                );
                invoke_main_tick();
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.handle_key(event, true)
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let _ = self.handle_key(event, false);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            if record.borrow().life.blocked() {
                return;
            }
            if let Some(key_event) = key_event_from_ns_event(event, KeyState::Up) {
                WindowRecord::dispatch_event(&record, WindowEvent::Key(key_event));
                invoke_main_tick();
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            if record.borrow().life.blocked() {
                return;
            }
            if let Some(key_event) = modifier_key_transition(event.keyCode(), event.modifierFlags()) {
                WindowRecord::dispatch_event(&record, WindowEvent::Key(key_event));
                invoke_main_tick();
            }
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            false
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSAccessibilityRole>> {
            #[allow(unsafe_code)]
            // SAFETY: `NSAccessibilityGroupRole` is an immutable AppKit constant.
            Some(unsafe { NSAccessibilityGroupRole }.retain())
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            self.impl_accessibility_children()
        }

        #[unsafe(method_id(accessibilityFocusedUIElement))]
        fn accessibility_focused_ui_element(&self) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_focused_ui_element()
        }

        #[unsafe(method_id(accessibilityHitTest:))]
        fn accessibility_hit_test(&self, point: NSPoint) -> Option<Retained<AnyObject>> {
            self.impl_accessibility_hit_test(point)
        }
    }

    unsafe impl NSTextInputClient for SolorView {
        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars()
                .record
                .borrow()
                .upgrade()
                .is_some_and(|record| record.borrow_mut().has_marked_text())
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return NSRange::new(NSNotFound as usize, 0);
            };
            let mut rec = record.borrow_mut();
            rec.with_ime_document(|doc| doc.marked_range())
                .flatten()
                .map_or(NSRange::new(NSNotFound as usize, 0), |r| NSRange::new(r.start, r.len()))
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return NSRange::new(NSNotFound as usize, 0);
            };
            let mut rec = record.borrow_mut();
            rec.with_ime_document(|doc| doc.selected_range())
                .map_or(NSRange::new(NSNotFound as usize, 0), |r| NSRange::new(r.start, r.len()))
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        unsafe fn attributed_substring_for_proposed_range(
            &self,
            range: NSRange,
            actual_range: NSRangePointer,
        ) -> Option<Retained<NSAttributedString>> {
            #[allow(unsafe_code)]
            // SAFETY: Caller passed a valid `actual_range` pointer or null per `NSTextInputClient`.
            unsafe {
                self.attributed_substring(range, actual_range)
            }
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        unsafe fn first_rect_for_character_range(
            &self,
            _range: NSRange,
            _actual_range: NSRangePointer,
        ) -> NSRect {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return NSRect::ZERO;
            };
            let rec = record.borrow();
            let Some(caret) = rec.view.as_ref().and_then(WindowView::caret_bounds) else {
                return NSRect::ZERO;
            };
            let view_h = f64::from(rec.size.height);
            let local_y = view_h - f64::from(caret.origin.y) - f64::from(caret.size.height);
            let view_rect = NSRect::new(
                NSPoint::new(f64::from(caret.origin.x), local_y),
                NSSize::new(f64::from(caret.size.width).max(1.0), f64::from(caret.size.height).max(1.0)),
            );
            let win_rect = self.convertRect_toView(view_rect, None);
            rec.ns_window.convertRectToScreen(win_rect)
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, _point: NSPoint) -> usize {
            NSNotFound as usize
        }

        #[unsafe(method(insertText:replacementRange:))]
        unsafe fn insert_text_replacement_range(
            &self,
            string: &AnyObject,
            _replacement_range: NSRange,
        ) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let ime_enabled = record
                .borrow()
                .view
                .as_ref()
                .is_some_and(WindowView::text_input_ime_enabled);
            if !ime_enabled {
                record.borrow_mut().marked_input = None;
                return;
            }
            let text = extract_ns_text(string);
            {
                let mut rec = record.borrow_mut();
                if rec.ime_active_dispatch {
                    rec.ime_consumed = true;
                }
                rec.marked_input = None;
            }
            WindowRecord::dispatch_event(&record, WindowEvent::TextInput(TextInputEvent::Commit(text)));
            invoke_main_tick();
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        unsafe fn set_marked_text_selected_range_replacement_range(
            &self,
            string: &AnyObject,
            selected_range: NSRange,
            _replacement_range: NSRange,
        ) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let ime_enabled = record
                .borrow()
                .view
                .as_ref()
                .is_some_and(WindowView::text_input_ime_enabled);
            if !ime_enabled {
                record.borrow_mut().marked_input = None;
                return;
            }
            let text = extract_ns_text(string);
            let selection = utf16_range_to_bytes(&text, selected_range).map(|(anchor, head)| {
                TextSelection { anchor, head }
            });
            let preedit = Preedit { text, selection };
            {
                let mut rec = record.borrow_mut();
                if rec.ime_active_dispatch {
                    rec.ime_consumed = true;
                }
                rec.marked_input = rec.view.as_mut().and_then(|view| {
                    dispatch_view_mut!(view, handler => {
                        let session = handler.text_input_session()?;
                        if preedit.text.is_empty() || handler.input_method_state().is_some() {
                            return None;
                        }
                        Some((session, Preedit { text: preedit.text.clone(), selection }))
                    })
                });
            }
            WindowRecord::dispatch_event(&record, WindowEvent::TextInput(TextInputEvent::Preedit(preedit)));
            invoke_main_tick();
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let was_marked = {
                let mut rec = record.borrow_mut();
                let active = rec.has_marked_text();
                rec.marked_input = None;
                active
            };
            if was_marked {
                WindowRecord::dispatch_event(
                    &record,
                    WindowEvent::TextInput(TextInputEvent::Preedit(Preedit {
                        text: String::new(),
                        selection: None,
                    })),
                );
                invoke_main_tick();
            }
        }

        #[unsafe(method(doCommandBySelector:))]
        unsafe fn do_command_by_selector(&self, _selector: Sel) {
            // Returning without setting `ime_consumed` lets `handle_key` route the keystroke
            // as a regular `WindowEvent::Key` without triggering an AppKit beep.
        }
    }

    unsafe impl NSDraggingDestination for SolorView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if let Some(op) = self.handle_internal_drag_motion(sender, true) {
                return op;
            }
            self.update_file_drop_hover(sender)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if let Some(op) = self.handle_internal_drag_motion(sender, false) {
                return op;
            }
            self.update_file_drop_hover(sender)
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _sender: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            let Some(record) = self.ivars().record.borrow().upgrade() else {
                return;
            };
            let (internal_id, on_leave) = {
                let mut rec = record.borrow_mut();
                (
                    rec.internal_drag_hover.take(),
                    rec.host.on_internal_drag_leave.borrow().clone(),
                )
            };
            if let Some(id) = internal_id {
                if let Some(cb) = on_leave {
                    cb(id, &record);
                }
                invoke_main_tick();
                return;
            }
            let prev = record.borrow_mut().file_drop_hover.take();
            if let Some(target) = prev {
                WindowRecord::dispatch_event(
                    &record,
                    WindowEvent::FileDropHover {
                        target,
                        hovered: false,
                    },
                );
                invoke_main_tick();
            }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            if let Some(accepted) = self.handle_internal_drag_drop(sender) {
                accepted
            } else {
                self.perform_file_drop(sender)
            }
        }
    }
);

impl SolorView {
    #[allow(unsafe_code)]
    unsafe fn attributed_substring(
        &self,
        range: NSRange,
        actual_range: NSRangePointer,
    ) -> Option<Retained<NSAttributedString>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let mut rec = record.borrow_mut();
        let end = range.location.checked_add(range.length)?;
        if range.location == NSNotFound as usize {
            return None;
        }
        let (text, actual) = rec.with_ime_document(|doc| doc.substring(range.location..end))??;
        if !actual_range.is_null() {
            // SAFETY: Caller passed a non-null `NSRangePointer` per `NSTextInputClient`.
            unsafe {
                actual_range.write(NSRange::new(actual.start, actual.len()));
            }
        }
        Some(NSAttributedString::initWithString(
            NSAttributedString::alloc(),
            &NSString::from_str(&text),
        ))
    }

    fn handle_mouse_button(&self, event: &NSEvent, state: KeyState) {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return;
        };
        if state == KeyState::Down {
            let (handle, dismiss) = {
                let rec = record.borrow();
                (
                    rec.life.handle(),
                    rec.host.dismiss_grabbing_popups.borrow().clone(),
                )
            };
            if let Some(dismiss) = dismiss {
                dismiss(Some(&handle));
            }
        } else {
            let mut rec = record.borrow_mut();
            if rec.resize_drag.take().is_some() {
                return;
            }
        }
        let Some(button) = pointer_button_from_number(event.buttonNumber()) else {
            return;
        };
        let local_point = self.convertPoint_fromView(event.locationInWindow(), None);
        let (sample, active_input, handle) = {
            let rec = record.borrow();
            if rec.life.blocked() || !rec.life.is_open() {
                return;
            }
            let sample =
                pointer_sample_from_event_in_view(event, local_point, f64::from(rec.size.height));
            if !rec.accepts_pointer_at(sample.position) {
                return;
            }
            (sample, rec.host.active_input.clone(), rec.life.handle())
        };
        let input = match state {
            KeyState::Down => PointerInput::Down(sample, button),
            KeyState::Up => PointerInput::Up(sample, button),
        };
        let _scope = InputScope::enter(&active_input, handle);
        WindowRecord::dispatch_event(&record, WindowEvent::Pointer(input));
        invoke_main_tick();
    }

    fn handle_mouse_move(&self, event: &NSEvent) {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return;
        };
        let resize_drag = record.borrow().resize_drag;
        if let Some(drag) = resize_drag {
            apply_resize_drag(&record, drag);
            return;
        }
        let locked_life = {
            let rec = record.borrow();
            rec.pointer_lock.is_some().then(|| rec.life.clone())
        };
        if let Some(life) = locked_life {
            let dx = event.deltaX();
            let dy = event.deltaY();
            if (dx != 0.0 || dy != 0.0) && dx.is_finite() && dy.is_finite() {
                life.notify_relative_pointer([dx, dy]);
                invoke_main_tick();
            }
            return;
        }
        let local_point = self.convertPoint_fromView(event.locationInWindow(), None);
        let sample = {
            let mut rec = record.borrow_mut();
            rec.cursor_inside = true;
            if rec.life.blocked() || !rec.life.is_open() {
                return;
            }
            let sample =
                pointer_sample_from_event_in_view(event, local_point, f64::from(rec.size.height));
            if !rec.accepts_pointer_at(sample.position) {
                return;
            }
            sample
        };
        WindowRecord::dispatch_event(&record, WindowEvent::Pointer(PointerInput::Move(sample)));
        invoke_main_tick();
    }

    fn handle_key(&self, event: &NSEvent, key_equivalent: bool) -> bool {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return false;
        };
        if record.borrow().life.blocked() {
            return false;
        }
        let Some(key_event) = key_event_from_ns_event(event, KeyState::Down) else {
            return false;
        };
        {
            let mut rec = record.borrow_mut();
            if key_equivalent {
                rec.last_key_equivalent = Some(key_event.clone());
            } else if rec.last_key_equivalent.take().as_ref() == Some(&key_event) {
                return false;
            }
        }

        // Let standard macOS application shortcuts (Cmd+Q / Cmd+H / Cmd+M / Cmd+W) pass to the
        // menu bar unless a handler explicitly binds them.
        let is_system_app_shortcut = key_event.modifiers.meta
            && !key_event.modifiers.control
            && !key_event.modifiers.alt
            && matches!(
                key_event.key,
                solor::keyboard::Key::Character('q' | 'h' | 'm' | 'w')
            );
        if key_equivalent && is_system_app_shortcut {
            return false;
        }

        let (has_text_session, ime_enabled, has_marked) = {
            let mut rec = record.borrow_mut();
            let has_text_session = rec
                .view
                .as_ref()
                .and_then(WindowView::text_input_session)
                .is_some();
            let ime_enabled = rec
                .view
                .as_ref()
                .is_some_and(WindowView::text_input_ime_enabled);
            let has_marked = rec.has_marked_text();
            (has_text_session, ime_enabled, has_marked)
        };
        if !ime_enabled && let Some(input_context) = self.inputContext() {
            input_context.discardMarkedText();
        }

        if should_route_key_to_ime(
            has_text_session,
            ime_enabled,
            has_marked,
            &key_event,
            key_equivalent,
        ) && let Some(input_context) = self.inputContext()
        {
            {
                let mut rec = record.borrow_mut();
                rec.ime_active_dispatch = true;
                rec.ime_consumed = false;
            }
            let handled = input_context.handleEvent(event);
            let ime_consumed = {
                let mut rec = record.borrow_mut();
                rec.ime_active_dispatch = false;
                std::mem::replace(&mut rec.ime_consumed, false)
            };
            if handled && ime_consumed {
                return true;
            }
        }

        let _input_scope = (!key_event.repeat).then(|| {
            let rec = record.borrow();
            InputScope::enter(&rec.host.active_input, rec.life.handle())
        });
        WindowRecord::dispatch_event(&record, WindowEvent::Key(key_event));
        invoke_main_tick();
        true
    }

    fn update_file_drop_hover(
        &self,
        sender: &ProtocolObject<dyn NSDraggingInfo>,
    ) -> NSDragOperation {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return NSDragOperation::None;
        };
        let (blocked, view_height, prev) = {
            let rec = record.borrow();
            (
                rec.life.blocked(),
                f64::from(rec.size.height),
                rec.file_drop_hover,
            )
        };
        if blocked || dropped_file_paths(sender).is_empty() {
            return NSDragOperation::None;
        }
        let local_point = self.convertPoint_fromView(sender.draggingLocation(), None);
        let pos = view_point_to_solor(local_point, view_height);
        let next = {
            let rec = record.borrow();
            rec.view.as_ref().and_then(|v| v.file_drop_target(pos))
        };
        if prev != next {
            if let Some(old) = prev {
                WindowRecord::dispatch_event(
                    &record,
                    WindowEvent::FileDropHover {
                        target: old,
                        hovered: false,
                    },
                );
            }
            if let Some(new) = next {
                WindowRecord::dispatch_event(
                    &record,
                    WindowEvent::FileDropHover {
                        target: new,
                        hovered: true,
                    },
                );
            }
            record.borrow_mut().file_drop_hover = next;
            invoke_main_tick();
        }
        if next.is_some() {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
        }
    }

    fn handle_internal_drag_motion(
        &self,
        sender: &ProtocolObject<dyn NSDraggingInfo>,
        enter: bool,
    ) -> Option<NSDragOperation> {
        let (pid, id) = read_internal_drag_from_pasteboard(sender)?;
        if pid != std::process::id() {
            return None;
        }
        let record = self.ivars().record.borrow().upgrade()?;
        let (blocked, view_height, cb) = {
            let mut rec = record.borrow_mut();
            let cb = if enter {
                rec.host.on_internal_drag_enter.borrow().clone()
            } else {
                rec.host.on_internal_drag_move.borrow().clone()
            };
            if rec.life.is_open() && !rec.life.blocked() {
                rec.internal_drag_hover = Some(id);
            }
            (
                rec.life.blocked() || !rec.life.is_open(),
                f64::from(rec.size.height),
                cb,
            )
        };
        if blocked {
            return Some(NSDragOperation::None);
        }
        let local_point = self.convertPoint_fromView(sender.draggingLocation(), None);
        let pos = view_point_to_solor(local_point, view_height);
        let accepted = cb.is_some_and(|cb| cb(id, &record, pos));
        invoke_main_tick();
        Some(if accepted {
            NSDragOperation::Move
        } else {
            NSDragOperation::None
        })
    }

    fn handle_internal_drag_drop(
        &self,
        sender: &ProtocolObject<dyn NSDraggingInfo>,
    ) -> Option<bool> {
        let (pid, id) = read_internal_drag_from_pasteboard(sender)?;
        if pid != std::process::id() {
            return None;
        }
        let record = self.ivars().record.borrow().upgrade()?;
        let (blocked, view_height, cb) = {
            let mut rec = record.borrow_mut();
            rec.internal_drag_hover = None;
            (
                rec.life.blocked() || !rec.life.is_open(),
                f64::from(rec.size.height),
                rec.host.on_internal_drag_drop.borrow().clone(),
            )
        };
        if blocked {
            return Some(false);
        }
        let local_point = self.convertPoint_fromView(sender.draggingLocation(), None);
        let pos = view_point_to_solor(local_point, view_height);
        let accepted = cb.is_some_and(|cb| cb(id, &record, pos));
        invoke_main_tick();
        Some(accepted)
    }

    fn perform_file_drop(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let Some(record) = self.ivars().record.borrow().upgrade() else {
            return false;
        };
        let paths = dropped_file_paths(sender);
        if paths.is_empty() {
            return false;
        }
        let pos = {
            let rec = record.borrow();
            if rec.life.blocked() {
                return false;
            }
            let local_point = self.convertPoint_fromView(sender.draggingLocation(), None);
            view_point_to_solor(local_point, f64::from(rec.size.height))
        };
        let target = {
            let rec = record.borrow();
            rec.view.as_ref().and_then(|v| v.file_drop_target(pos))
        };
        let prev = record.borrow_mut().file_drop_hover.take();
        if let Some(prev_target) = prev {
            WindowRecord::dispatch_event(
                &record,
                WindowEvent::FileDropHover {
                    target: prev_target,
                    hovered: false,
                },
            );
        }
        let Some(target) = target else {
            invoke_main_tick();
            return false;
        };
        let handled =
            WindowRecord::with_view(&record, |v| v.drop_files(target, &paths)).unwrap_or(false);
        if handled {
            record.borrow_mut().dirty = true;
        }
        invoke_main_tick();
        handled
    }

    fn impl_accessibility_children(&self) -> Option<Retained<NSArray>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let mtm = MainThreadMarker::from(self);
        WindowRecord::ensure_accessibility_enabled(&record, mtm);
        let rec = record.borrow();
        Some(rec.accessibility.root_children_array())
    }

    fn impl_accessibility_focused_ui_element(&self) -> Option<Retained<AnyObject>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let mtm = MainThreadMarker::from(self);
        WindowRecord::ensure_accessibility_enabled(&record, mtm);
        let rec = record.borrow();
        if let Some(elem) = rec.accessibility.focused_element() {
            return Some((&*elem as &AnyObject).retain());
        }
        let self_obj: &AnyObject = self;
        Some(self_obj.retain())
    }

    fn impl_accessibility_hit_test(&self, point: NSPoint) -> Option<Retained<AnyObject>> {
        let record = self.ivars().record.borrow().upgrade()?;
        let mtm = MainThreadMarker::from(self);
        WindowRecord::ensure_accessibility_enabled(&record, mtm);
        let rec = record.borrow();
        let solor_pt = rec.screen_point_to_solor(point);
        if let Some(elem) = rec.accessibility.hit_test_element(solor_pt) {
            return Some((&*elem as &AnyObject).retain());
        }
        let self_obj: &AnyObject = self;
        Some(self_obj.retain())
    }
}

impl WindowRecord {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn create(
        options: WindowOptions<'_>,
        modal_parent: Option<&Rc<RefCell<Self>>>,
        host: AppHostHooks,
        revisit: Rc<Cell<bool>>,
        wake: Arc<MacWake>,
        mtm: MainThreadMarker,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<Rc<RefCell<Self>>> {
        let wake_clone = wake.clone();
        let life = WindowLife::new(
            revisit.clone(),
            modal_parent
                .filter(|_| options.modal)
                .map(|p| Rc::downgrade(&p.borrow().life))
                .unwrap_or_default(),
            !options.native_decorations,
            Rc::new(move || wake_clone.schedule_tick()),
        );
        life.schedule.set(options.frame_pacing);
        life.initialize_appearance(mtm);
        let handle = life.handle();
        let mut view = WindowView::Cpu(build(handle)?, options.cpu_pixel_budget);
        if let Some(shaper) = view.text_shaper() {
            let _ = life.text_shaper.set(shaper);
        }
        view.set_clipboard(Rc::new(MacClipboard));
        view.set_window_resizable(options.resizable)?;

        let backing_layer = CALayer::layer();
        let (ns_window, ns_view) = init_native_window_and_view(options, &backing_layer, mtm)?;
        let presenter = CpuLayerPresenter::new()?;
        let pending_presentation = match options.content_pixels {
            Some(WindowContentSize::Pending(dimensions)) => Some(PendingPresentation {
                dimensions: dimensions.clone(),
                fallback: options.size,
                fraction: options.content_bounds_fraction,
                parent: modal_parent.map(Rc::downgrade),
            }),
            _ => None,
        };
        Ok(Self::finalize_created(
            life,
            pending_presentation,
            None,
            modal_parent.filter(|_| options.modal),
            modal_parent.filter(|_| options.modal),
            options.title.to_owned(),
            options.background,
            options.resizable,
            options.min_size,
            options.max_size,
            host,
            revisit,
            wake,
            mtm,
            ns_window,
            ns_view,
            Some(presenter),
            view,
        ))
    }

    #[cfg(feature = "gpu")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn create_gpu<R: solor::Render>(
        gpu: &Rc<RefCell<crate::gpu::GpuContext>>,
        options: WindowOptions<'_>,
        modal_parent: Option<&Rc<RefCell<Self>>>,
        host: AppHostHooks,
        revisit: Rc<Cell<bool>>,
        wake: Arc<MacWake>,
        mtm: MainThreadMarker,
        trace_submissions: bool,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<Rc<RefCell<Self>>> {
        let wake_clone = wake.clone();
        let life = WindowLife::new(
            revisit.clone(),
            modal_parent
                .filter(|_| options.modal)
                .map(|p| Rc::downgrade(&p.borrow().life))
                .unwrap_or_default(),
            !options.native_decorations,
            Rc::new(move || wake_clone.schedule_tick()),
        );
        life.schedule.set(options.frame_pacing);
        life.initialize_appearance(mtm);
        let handle = life.handle();
        let metal_layer = objc2_quartz_core::CAMetalLayer::layer();
        let (ns_window, ns_view) = init_native_window_and_view(options, &metal_layer, mtm)?;
        metal_layer.setContentsScale(window_scale(&ns_window).0);
        let window = handle.clone();
        let hooks = solor_render_gpu::GpuRenderHooks::new(move || window.request_redraw());
        life.gpu_hooks.get_or_init(|| Rc::downgrade(&hooks));
        let presenter = crate::gpu::Presenter::new(
            hooks,
            gpu,
            metal_layer,
            options.background,
            options.frame_pacing,
            trace_submissions,
        )?;
        life.set_video_output(Some(presenter.video_output()));
        let _ = life.text_shaper.set(ui.text_shaper());
        presenter.publish();
        let max_dimension = presenter.max_dimension();
        let ui_window = solor::platform::UiWindow::with_renderer(ui, root(handle), presenter)?;
        let mut view = WindowView::Gpu {
            handler: Box::new(ui_window),
            max_dimension,
        };
        view.set_clipboard(Rc::new(MacClipboard));
        view.set_window_resizable(options.resizable)?;

        let pending_presentation = match options.content_pixels {
            Some(WindowContentSize::Pending(dimensions)) => Some(PendingPresentation {
                dimensions: dimensions.clone(),
                fallback: options.size,
                fraction: options.content_bounds_fraction,
                parent: modal_parent.map(Rc::downgrade),
            }),
            _ => None,
        };
        Ok(Self::finalize_created(
            life,
            pending_presentation,
            None,
            modal_parent.filter(|_| options.modal),
            modal_parent.filter(|_| options.modal),
            options.title.to_owned(),
            options.background,
            options.resizable,
            options.min_size,
            options.max_size,
            host,
            revisit,
            wake,
            mtm,
            ns_window,
            ns_view,
            None,
            view,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn create_popup(
        options: PopupOptions,
        frame: NSRect,
        parent: &Rc<RefCell<Self>>,
        host: AppHostHooks,
        revisit: Rc<Cell<bool>>,
        wake: Arc<MacWake>,
        mtm: MainThreadMarker,
        build: impl FnOnce(WindowHandle) -> Result<Box<dyn WindowHandler<Rgba8>>>,
    ) -> Result<Rc<RefCell<Self>>> {
        let wake_clone = wake.clone();
        let life =
            WindowLife::new_popup(revisit.clone(), Rc::new(move || wake_clone.schedule_tick()));
        life.initialize_appearance(mtm);
        let handle = life.handle();
        let mut view = WindowView::Cpu(build(handle)?, None);
        if let Some(shaper) = view.text_shaper() {
            let _ = life.text_shaper.set(shaper);
        }
        view.set_clipboard(Rc::new(MacClipboard));
        view.set_window_resizable(false)?;

        let backing_layer = CALayer::layer();
        let (ns_window, ns_view) =
            init_native_popup_window_and_view(frame, &options, &backing_layer, mtm)?;
        let presenter = CpuLayerPresenter::new()?;
        let grab = options.grab;
        let background = options.background;
        let popup_state = PopupState {
            parent: Rc::downgrade(parent),
            options,
            grab,
            input_region: InputRegion::Full,
        };
        Ok(Self::finalize_created(
            life,
            None,
            Some(popup_state),
            Some(parent),
            None,
            String::new(),
            background,
            false,
            None,
            None,
            host,
            revisit,
            wake,
            mtm,
            ns_window,
            ns_view,
            Some(presenter),
            view,
        ))
    }

    #[cfg(feature = "gpu")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn create_gpu_popup<R: solor::Render>(
        gpu: &Rc<RefCell<crate::gpu::GpuContext>>,
        options: PopupOptions,
        frame: NSRect,
        parent: &Rc<RefCell<Self>>,
        host: AppHostHooks,
        revisit: Rc<Cell<bool>>,
        wake: Arc<MacWake>,
        mtm: MainThreadMarker,
        trace_submissions: bool,
        ui: solor::Ui,
        root: impl FnOnce(WindowHandle) -> R,
    ) -> Result<Rc<RefCell<Self>>> {
        let wake_clone = wake.clone();
        let life =
            WindowLife::new_popup(revisit.clone(), Rc::new(move || wake_clone.schedule_tick()));
        life.initialize_appearance(mtm);
        let handle = life.handle();
        let metal_layer = objc2_quartz_core::CAMetalLayer::layer();
        let (ns_window, ns_view) =
            init_native_popup_window_and_view(frame, &options, &metal_layer, mtm)?;
        metal_layer.setContentsScale(window_scale(&ns_window).0);
        let window = handle.clone();
        let hooks = solor_render_gpu::GpuRenderHooks::new(move || window.request_redraw());
        life.gpu_hooks.get_or_init(|| Rc::downgrade(&hooks));
        let presenter = crate::gpu::Presenter::new(
            hooks,
            gpu,
            metal_layer,
            options.background,
            solor::platform::FramePacing::Vsync,
            trace_submissions,
        )?;
        life.set_video_output(Some(presenter.video_output()));
        let _ = life.text_shaper.set(ui.text_shaper());
        presenter.publish();
        let max_dimension = presenter.max_dimension();
        let ui_window = solor::platform::UiWindow::with_renderer(ui, root(handle), presenter)?;
        let mut view = WindowView::Gpu {
            handler: Box::new(ui_window),
            max_dimension,
        };
        view.set_clipboard(Rc::new(MacClipboard));
        view.set_window_resizable(false)?;

        let grab = options.grab;
        let background = options.background;
        let popup_state = PopupState {
            parent: Rc::downgrade(parent),
            options,
            grab,
            input_region: InputRegion::Full,
        };
        Ok(Self::finalize_created(
            life,
            None,
            Some(popup_state),
            Some(parent),
            None,
            String::new(),
            background,
            false,
            None,
            None,
            host,
            revisit,
            wake,
            mtm,
            ns_window,
            ns_view,
            None,
            view,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_created(
        life: Rc<WindowLife>,
        pending_presentation: Option<PendingPresentation>,
        popup: Option<PopupState>,
        child_parent: Option<&Rc<RefCell<Self>>>,
        modal_parent: Option<&Rc<RefCell<Self>>>,
        title: String,
        background: WindowBackground,
        resizable: bool,
        min_size: Option<Size>,
        max_size: Option<Size>,
        host: AppHostHooks,
        revisit: Rc<Cell<bool>>,
        wake: Arc<MacWake>,
        mtm: MainThreadMarker,
        ns_window: Retained<SolorWindow>,
        ns_view: Retained<SolorView>,
        presenter: Option<CpuLayerPresenter>,
        view: WindowView,
    ) -> Rc<RefCell<Self>> {
        let initial_scale = window_scale(&ns_window);
        let initial_size = view_size(&ns_view);
        let has_pending = pending_presentation.is_some();

        let record = Rc::new(RefCell::new(Self {
            pending_presentation,
            pending_fullscreen_restore: None,
            popup,
            popup_child: None,
            host,
            life: life.clone(),
            ns_window: ns_window.clone(),
            ns_view: ns_view.clone(),
            presenter,
            display_link: None,
            view: Some(view),
            title,
            background,
            resizable,
            min_size,
            max_size,
            size: initial_size,
            scale: initial_scale,
            dirty: true,
            full_damage: true,
            wants_animation: false,
            redraw_on_tick: false,
            idle_trim_deadline: None,
            hidden_trimmed: false,
            #[cfg(feature = "gpu")]
            acquire_retry: None,
            failure: None,
            start: Instant::now(),
            cursor: CursorState::default(),
            cursor_inside: false,
            last_key_equivalent: None,
            ime_active_dispatch: false,
            ime_consumed: false,
            marked_input: None,
            resize_drag: None,
            traffic_light_frames: None,
            blur_rects: Vec::new(),
            blur_dirty: false,
            blur_views: Vec::new(),
            file_drop_hover: None,
            internal_drag_hover: None,
            active_file_drag: None,
            pointer_lock: None,
            accessibility: AccessibilityBridge::default(),
            presented_once: false,
            revisit,
            wake,
        }));

        let initial_always_on_top = ns_window.level() >= NSFloatingWindowLevel;
        let base_window: &NSWindow = &ns_window;
        let base_view: &NSView = &ns_view;
        life.attach_native(
            base_window.retain(),
            base_view.retain(),
            resizable,
            initial_always_on_top,
            min_size,
            max_size,
        );
        *ns_window.ivars().record.borrow_mut() = Rc::downgrade(&record);
        *ns_view.ivars().record.borrow_mut() = Rc::downgrade(&record);
        life.update_color_scheme(&ns_view.effectiveAppearance());
        let delegate: &ProtocolObject<dyn NSWindowDelegate> = ProtocolObject::from_ref(&*ns_window);
        ns_window.setDelegate(Some(delegate));

        let weak_for_link = Rc::downgrade(&record);
        let display_link = DisplayLink::for_view(
            &ns_view,
            Rc::new(move || {
                if let Some(rec) = weak_for_link.upgrade() {
                    let elapsed = {
                        let mut window = rec.borrow_mut();
                        if !window.life.schedule.accept_tick(Instant::now()) {
                            return;
                        }
                        window.dirty |= std::mem::take(&mut window.redraw_on_tick);
                        window.start.elapsed()
                    };
                    WindowRecord::dispatch_event(&rec, WindowEvent::FrameReady(elapsed));
                    {
                        let mut window = rec.borrow_mut();
                        if !window.dirty && !window.life.redraw_requested.get() {
                            window.wants_animation = false;
                            let _ = window.sync_display_link();
                            if window.idle_trim_deadline.is_none() && !window.hidden_trimmed {
                                window.idle_trim_deadline = Some(Instant::now() + IDLE_TRIM_DELAY);
                            }
                        }
                    }
                    invoke_main_tick();
                }
            }),
            mtm,
        );
        record.borrow_mut().display_link = Some(display_link);

        if let Some(parent) = modal_parent {
            life.attach_modal(&parent.borrow().life);
        }
        if !has_pending {
            Self::show(&record, child_parent);
        }
        record
    }

    fn show(record: &Rc<RefCell<Self>>, parent: Option<&Rc<RefCell<Self>>>) {
        let (ns_window, popup_grab, input_transparent) = {
            let rec = record.borrow();
            (
                rec.ns_window.clone(),
                rec.popup.as_ref().map(|p| p.grab),
                rec.popup
                    .as_ref()
                    .is_some_and(|p| p.options.input_transparent),
            )
        };
        if let Some(parent) = parent {
            let parent_win = parent.borrow().ns_window.clone();
            #[allow(unsafe_code)]
            // SAFETY: Both windows are live AppKit windows on the main thread.
            unsafe {
                parent_win.addChildWindow_ordered(&ns_window, NSWindowOrderingMode::Above);
            }
        }

        // Present the first frame before showing the window to avoid an unrendered flash.
        WindowRecord::present_if_dirty(record);
        if record.borrow().life.visible_requested() {
            match popup_grab {
                Some(grab) if !grab || input_transparent => ns_window.orderFront(None),
                _ => ns_window.makeKeyAndOrderFront(None),
            }
        }
        let initial_state = {
            let mut rec = record.borrow_mut();
            rec.sync_traffic_lights();
            rec.sync_geometry_from_appkit();
            rec.sync_display_link();
            rec.sync_window_state()
        };
        if let Some(state) = initial_state {
            WindowRecord::dispatch_event(record, WindowEvent::StateChanged(state));
        }
        WindowRecord::present_if_dirty(record);
    }

    #[cfg(feature = "gpu")]
    fn recover_gpu(record: &Rc<RefCell<Self>>, view: &mut WindowView) -> Result<()> {
        if let WindowView::Gpu {
            handler,
            max_dimension,
        } = view
            && handler.renderer().watch.is_lost()
        {
            let life = record.borrow().life.clone();
            life.set_video_output(None);
            let presenter = handler.renderer_mut();
            presenter.recover()?;
            *max_dimension = presenter.max_dimension();
            life.set_video_output(Some(presenter.video_output()));
            presenter.publish();
            record.borrow_mut().dirty = true;
        }
        Ok(())
    }

    pub(crate) fn poll_tasks(record: &Rc<RefCell<Self>>, waker: &Waker) {
        let mut view = {
            let mut rec = record.borrow_mut();
            if rec.failure.is_some() || !rec.life.is_open() {
                return;
            }
            rec.view.take()
        };
        let Some(ref mut v) = view else {
            return;
        };
        #[cfg(feature = "gpu")]
        let result = Self::recover_gpu(record, v).and_then(|()| v.poll_tasks(waker));
        #[cfg(not(feature = "gpu"))]
        let result = v.poll_tasks(waker);
        let mut rec = record.borrow_mut();
        rec.view = view;
        if let Err(error) = result {
            rec.record_failure(error.context("polling foreground tasks"));
        }
    }

    pub(crate) fn ready_to_show(
        record: &Rc<RefCell<Self>>,
        waker: &Waker,
        mtm: MainThreadMarker,
    ) -> bool {
        let (pending, pixels, window) = {
            let mut rec = record.borrow_mut();
            let Some(pending) = &rec.pending_presentation else {
                return true;
            };
            let Some(pixels) = pending.dimensions.poll(waker) else {
                return false;
            };
            (
                rec.pending_presentation.take().unwrap(),
                pixels,
                rec.ns_window.clone(),
            )
        };
        let rect = centered_content_rect(pending.fallback, Some(pixels), pending.fraction, mtm);
        let frame = NSWindow::frameRectForContentRect_styleMask(rect, window.styleMask(), mtm);
        window.setFrame_display(frame, false);
        Self::show(
            record,
            pending.parent.and_then(|parent| parent.upgrade()).as_ref(),
        );
        true
    }

    pub(crate) fn cancel_modal_gestures(record: &Rc<RefCell<Self>>) {
        let cancel = record.borrow().life.take_pointer_cancel();
        if cancel {
            record.borrow_mut().resize_drag = None;
            Self::dispatch_event(
                record,
                WindowEvent::Pointer(PointerInput::Cancel(MOUSE_POINTER_ID)),
            );
        }
    }

    pub(crate) fn handle_activation(record: &Rc<RefCell<Self>>) {
        let ns_window = {
            let rec = record.borrow();
            (rec.life.take_activate_request() && rec.life.is_open()).then(|| rec.ns_window.clone())
        };
        if let Some(ns_window) = ns_window {
            ns_window.makeKeyAndOrderFront(None);
        }
    }

    pub(crate) fn apply_title_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, title) = {
            let mut rec = record.borrow_mut();
            let Some(title) = rec.life.take_title_request() else {
                return;
            };
            let ns_title = NSString::from_str(&title);
            rec.title = title;
            (rec.ns_window.clone(), ns_title)
        };
        ns_window.setTitle(&title);
    }

    pub(crate) fn apply_window_requests(record: &Rc<RefCell<Self>>) {
        Self::apply_visibility_request(record);
        Self::apply_always_on_top_request(record);
        Self::apply_minimize_request(record);
        Self::apply_placement_request(record);
        Self::apply_maximized_request(record);
        Self::apply_fullscreen_request(record);
        Self::apply_file_drag_request(record);
        Self::sync_pointer_lock(record);
    }

    pub(crate) fn sync_pointer_lock(record: &Rc<RefCell<Self>>) {
        let (should_lock, currently_locked, life) = {
            let rec = record.borrow();
            let mtm = MainThreadMarker::from(&*rec.ns_window);
            let active_app = NSApplication::sharedApplication(mtm).isActive();
            let should_lock = rec.life.is_open()
                && !rec.life.is_popup()
                && !rec.life.blocked()
                && rec.life.wants_pointer_lock()
                && active_app
                && rec.ns_window.isKeyWindow()
                && rec.ns_window.isVisible()
                && !rec.ns_window.isMiniaturized();
            (should_lock, rec.pointer_lock.is_some(), rec.life.clone())
        };
        if should_lock == currently_locked {
            return;
        }
        if should_lock {
            match PointerLockLease::acquire(Rc::as_ptr(record) as usize) {
                Ok(lease) => {
                    record.borrow_mut().pointer_lock = Some(lease);
                    life.confirm_pointer_locked(true);
                }
                Err(error) => {
                    log::debug!("Pointer lock unavailable on macOS: {error}");
                }
            }
        } else {
            let lease = record.borrow_mut().pointer_lock.take();
            drop(lease);
            life.confirm_pointer_locked(false);
        }
    }

    fn apply_file_drag_request(record: &Rc<RefCell<Self>>) {
        let (pending, ns_view, life) = {
            let rec = record.borrow();
            let Some(pending) = rec.life.take_file_drag_request() else {
                return;
            };
            (pending, rec.ns_view.clone(), rec.life.clone())
        };

        if !life.is_open()
            || life.is_popup()
            || life.blocked()
            || pending.result.is_canceled()
            || record.borrow().active_file_drag.is_some()
        {
            let _ = pending.result.send(Ok(false));
            return;
        }

        let pointer_view =
            ns_view.convertPoint_fromView(pending.trigger_event.locationInWindow(), None);
        let items = match build_file_drag_items(&pending.paths, pointer_view) {
            Ok(items) => items,
            Err(error) => {
                let _ = pending.result.send(Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    error,
                )));
                return;
            }
        };

        let mtm = MainThreadMarker::from(&*ns_view);
        let weak_record = Rc::downgrade(record);
        let source = SolorDragSource::new_file_copy(
            Rc::new(move |_, operation, ended_by_escape| {
                if let Some(rec_ref) = weak_record.upgrade()
                    && let Some(active) = rec_ref.borrow_mut().active_file_drag.take()
                {
                    rec_ref.borrow().life.set_file_drag_active(false);
                    active.source.clear_handlers();
                    let accepted = !ended_by_escape && operation.contains(NSDragOperation::Copy);
                    let _ = active.result.send(Ok(accepted));
                }
                invoke_main_tick();
            }),
            mtm,
        );
        let source_proto: &ProtocolObject<dyn NSDraggingSource> =
            ProtocolObject::from_ref(&*source);
        let view_ref: &NSView = &ns_view;
        let session = view_ref.beginDraggingSessionWithItems_event_source(
            &items,
            &pending.trigger_event,
            source_proto,
        );
        life.set_file_drag_active(true);
        record.borrow_mut().active_file_drag = Some(ActiveFileDrag {
            _session: session,
            source,
            result: pending.result,
        });
    }

    fn apply_visibility_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, visible) = {
            let rec = record.borrow();
            let Some(visible) = rec.life.take_visibility_request() else {
                return;
            };
            if !rec.life.is_open() {
                return;
            }
            (rec.ns_window.clone(), visible)
        };
        if visible {
            ns_window.orderFront(None);
        } else {
            ns_window.orderOut(None);
        }
        let mut rec = record.borrow_mut();
        if visible && rec.hidden_trimmed {
            rec.hidden_trimmed = false;
            rec.dirty = true;
            rec.full_damage = true;
        }
        let _ = rec.sync_display_link();
    }

    fn apply_always_on_top_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, enabled) = {
            let rec = record.borrow();
            let Some(enabled) = rec.life.take_always_on_top_request() else {
                return;
            };
            if !rec.life.is_open() || rec.life.is_popup() {
                return;
            }
            (rec.ns_window.clone(), enabled)
        };
        ns_window.setLevel(if enabled {
            NSFloatingWindowLevel
        } else {
            NSNormalWindowLevel
        });
    }

    fn apply_minimize_request(record: &Rc<RefCell<Self>>) {
        let ns_window = {
            let rec = record.borrow();
            if !rec.life.take_minimize_request() || !rec.life.is_open() || rec.life.is_popup() {
                return;
            }
            if rec.ns_window.isMiniaturized() {
                return;
            }
            rec.ns_window.clone()
        };
        ns_window.miniaturize(None);
    }

    fn apply_placement_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, next, min_size, max_size, resizable, is_fullscreen, life) = {
            let rec = record.borrow();
            let Some(next) = rec.life.take_placement_request() else {
                return;
            };
            if !rec.life.is_open() || rec.life.is_popup() {
                return;
            }
            (
                rec.ns_window.clone(),
                next,
                rec.min_size,
                rec.max_size,
                rec.resizable,
                rec.is_fullscreen(),
                rec.life.clone(),
            )
        };

        let mtm = MainThreadMarker::from(&*ns_window);
        let Some(screen) = placement::find_screen_by_id(&next.display_id, mtm) else {
            return;
        };
        let current_id = placement::display_for_window(&ns_window)
            .ok()
            .map(|(info, _)| info.id);
        let moving = current_id.as_deref() != Some(next.display_id.as_str());

        let Ok(clamped_size) = placement::clamp_content_size(next.size, min_size, max_size) else {
            return;
        };
        let outer_size = ns_window
            .frameRectForContentRect(NSRect::new(
                NSPoint::ZERO,
                NSSize::new(
                    f64::from(clamped_size.width),
                    f64::from(clamped_size.height),
                ),
            ))
            .size;
        let Ok(target_frame) = placement::target_appkit_frame(
            screen.visibleFrame(),
            next.position,
            outer_size,
            moving,
        ) else {
            return;
        };

        life.set_normal_frame(target_frame);
        if is_fullscreen {
            if !next.fullscreen {
                record.borrow_mut().pending_fullscreen_restore =
                    Some((target_frame, next.maximized && resizable));
                ns_window.toggleFullScreen(None);
            }
            return;
        }

        if ns_window.isZoomed() && !next.maximized {
            ns_window.zoom(None);
        }
        ns_window.setFrame_display(target_frame, true);
        if next.maximized && resizable && !next.fullscreen && !ns_window.isZoomed() {
            ns_window.zoom(None);
        }
        if next.fullscreen {
            ns_window.toggleFullScreen(None);
        }
    }

    fn apply_maximized_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, maximized, life) = {
            let rec = record.borrow();
            let Some(maximized) = rec.life.take_maximized_request() else {
                return;
            };
            if !rec.life.is_open()
                || rec.life.is_popup()
                || !rec.resizable
                || rec.is_fullscreen()
                || rec.ns_window.isZoomed() == maximized
            {
                return;
            }
            (rec.ns_window.clone(), maximized, rec.life.clone())
        };
        if maximized {
            life.sync_normal_frame_from_window();
        }
        ns_window.zoom(None);
    }

    pub(crate) fn apply_fullscreen_request(record: &Rc<RefCell<Self>>) {
        let (ns_window, requested, life) = {
            let rec = record.borrow();
            let Some(requested) = rec.life.take_fullscreen_request() else {
                return;
            };
            if !rec.life.is_open() || rec.is_fullscreen() == requested {
                return;
            }
            (rec.ns_window.clone(), requested, rec.life.clone())
        };
        if requested {
            life.sync_normal_frame_from_window();
        }
        ns_window.toggleFullScreen(None);
    }

    pub(crate) fn is_key_window(&self) -> bool {
        self.ns_window.isKeyWindow()
    }

    pub(crate) fn ns_view(&self) -> Retained<NSView> {
        let view: &NSView = &self.ns_view;
        view.retain()
    }

    pub(crate) fn ns_window(&self) -> Retained<NSWindow> {
        let window: &NSWindow = &self.ns_window;
        window.retain()
    }

    pub(crate) fn semantic_rect_to_screen(&self, rect: SurfaceRect) -> NSRect {
        let view_h = f64::from(self.size.height);
        let w = f64::from(rect.size.width).max(0.0);
        let h = f64::from(rect.size.height).max(0.0);
        let x = f64::from(rect.origin.x);
        let y = view_h - f64::from(rect.origin.y) - h;
        let view_rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let win_rect = self.ns_view.convertRect_toView(view_rect, None);
        self.ns_window.convertRectToScreen(win_rect)
    }

    pub(crate) fn screen_point_to_solor(&self, screen_point: NSPoint) -> Origin {
        let win_point = self.ns_window.convertPointFromScreen(screen_point);
        let local = self.ns_view.convertPoint_fromView(win_point, None);
        view_point_to_solor(local, f64::from(self.size.height))
    }

    pub(crate) fn ensure_accessibility_enabled(record: &Rc<RefCell<Self>>, mtm: MainThreadMarker) {
        let (already_enabled, open, mut view) = {
            let mut rec = record.borrow_mut();
            let already = rec.accessibility.is_enabled();
            let open = rec.life.is_open() && rec.failure.is_none();
            let view = if !already && open {
                rec.view.take()
            } else {
                None
            };
            (already, open, view)
        };
        if already_enabled || !open {
            return;
        }
        let Some(ref mut v) = view else {
            return;
        };
        let tree_result = v
            .set_semantics_enabled(true)
            .and_then(|()| v.semantic_tree());
        let (pending, view_obj) = {
            let mut rec = record.borrow_mut();
            rec.view = view;
            match tree_result {
                Ok(Some(tree)) => {
                    let pending =
                        rec.accessibility
                            .apply_initial(tree, &Rc::downgrade(record), mtm);
                    (Some(pending), Some(rec.ns_view()))
                }
                Ok(None) => (None, None),
                Err(error) => {
                    rec.record_failure(error.context("enabling accessibility semantics"));
                    (None, None)
                }
            }
        };
        if let (Some(pending), Some(ns_view)) = (pending, view_obj) {
            pending.post(&ns_view);
        }
    }

    pub(crate) fn sync_accessibility(record: &Rc<RefCell<Self>>, mtm: MainThreadMarker) {
        let mut view = {
            let mut rec = record.borrow_mut();
            if !rec.accessibility.is_enabled() || !rec.life.is_open() || rec.failure.is_some() {
                return;
            }
            rec.view.take()
        };
        let Some(ref mut v) = view else {
            return;
        };
        let update_result = v.take_semantic_updates();
        let (pending, view_obj) = {
            let mut rec = record.borrow_mut();
            rec.view = view;
            match update_result {
                Ok(Some(update)) => {
                    let pending =
                        rec.accessibility
                            .apply_update(update, &Rc::downgrade(record), mtm);
                    (Some(pending), Some(rec.ns_view()))
                }
                Ok(None) => (None, None),
                Err(error) => {
                    rec.record_failure(error.context("syncing accessibility updates"));
                    (None, None)
                }
            }
        };
        if let (Some(pending), Some(ns_view)) = (pending, view_obj) {
            pending.post(&ns_view);
        }
    }

    pub(crate) fn dispatch_semantic_action(
        record: &Rc<RefCell<Self>>,
        target: solor::SemanticNodeId,
        action: solor::SemanticAction,
        mtm: MainThreadMarker,
    ) -> bool {
        let mut view = {
            let mut rec = record.borrow_mut();
            if !rec.life.is_open() || rec.life.blocked() || rec.failure.is_some() {
                return false;
            }
            rec.view.take()
        };
        let Some(ref mut v) = view else {
            return false;
        };
        let result = v.dispatch_semantic_action(target, action);
        let handled = {
            let mut rec = record.borrow_mut();
            rec.view = view;
            match result {
                Ok(handled) => {
                    if handled {
                        rec.dirty = true;
                    }
                    handled
                }
                Err(error) => {
                    rec.record_failure(error.context("dispatching accessibility action"));
                    false
                }
            }
        };
        if handled {
            Self::sync_accessibility(record, mtm);
            invoke_main_tick();
        }
        handled
    }

    pub(crate) fn raster_scale(&self) -> RasterScale {
        self.scale
    }

    pub(crate) fn set_hidden_for_drag(&self, hidden: bool) {
        self.ns_window.setAlphaValue(if hidden { 0.0 } else { 1.0 });
        let ignores_mouse = hidden
            || self
                .popup
                .as_ref()
                .is_some_and(|p| p.options.input_transparent || p.input_region.is_empty());
        self.ns_window.setIgnoresMouseEvents(ignores_mouse);
    }

    pub(crate) fn is_popup(&self) -> bool {
        self.popup.is_some()
    }

    pub(crate) fn set_popup_child(&mut self, child: Option<Weak<RefCell<Self>>>) {
        self.popup_child = child;
    }

    pub(crate) fn take_popup_child(&mut self) -> Option<Rc<RefCell<Self>>> {
        self.popup_child.take().and_then(|w| w.upgrade())
    }

    pub(crate) fn popup_child_handle(&self) -> Option<Rc<RefCell<Self>>> {
        self.popup_child.as_ref().and_then(|w| w.upgrade())
    }

    pub(crate) fn content_screen_rect(&self) -> NSRect {
        self.ns_window
            .contentRectForFrameRect(self.ns_window.frame())
    }

    pub(crate) fn screen_visible_frame(&self, mtm: MainThreadMarker) -> NSRect {
        self.ns_window
            .screen()
            .or_else(|| NSScreen::mainScreen(mtm))
            .map_or(
                NSRect::new(NSPoint::ZERO, NSSize::new(1440.0, 900.0)),
                |s| s.visibleFrame(),
            )
    }

    fn accepts_pointer_at(&self, pos: solor::layout::Origin) -> bool {
        self.popup.as_ref().is_none_or(|popup| {
            !popup.options.input_transparent && popup.input_region.contains(pos)
        })
    }

    pub(crate) fn resize_popup(
        record: &Rc<RefCell<Self>>,
        size: Size,
        mtm: MainThreadMarker,
    ) -> Result<()> {
        let size = validate_popup_size(size)?;
        let (ns_window, frame) = {
            let mut rec = record.borrow_mut();
            let parent = {
                let popup = rec
                    .popup
                    .as_mut()
                    .context("window is not an anchored popup")?;
                if popup.options.size == size {
                    return Ok(());
                }
                popup.options.size = size;
                popup
                    .parent
                    .upgrade()
                    .context("popup parent window is closed")?
            };
            let parent_content_screen = parent.borrow().content_screen_rect();
            let screen_visible = parent.borrow().screen_visible_frame(mtm);
            let options = rec
                .popup
                .as_ref()
                .expect("popup verified above")
                .options
                .clone();
            let frame = compute_popup_frame(&options, parent_content_screen, screen_visible)?;
            (rec.ns_window.clone(), frame)
        };
        ns_window.setFrame_display(frame, true);
        let state = {
            let mut rec = record.borrow_mut();
            rec.sync_geometry_from_appkit();
            rec.sync_window_state()
        };
        if let Some(state) = state {
            Self::dispatch_event(record, WindowEvent::StateChanged(state));
        }
        Ok(())
    }

    pub(crate) fn set_popup_input_region(
        record: &Rc<RefCell<Self>>,
        region: InputRegion,
    ) -> Result<()> {
        let (ns_window, ignores_mouse) = {
            let mut rec = record.borrow_mut();
            let popup = rec
                .popup
                .as_mut()
                .context("window is not an anchored popup")?;
            let ignores_mouse = popup.options.input_transparent || region.is_empty();
            popup.input_region = region;
            (rec.ns_window.clone(), ignores_mouse)
        };
        ns_window.setIgnoresMouseEvents(ignores_mouse);
        Ok(())
    }

    pub(crate) fn dismiss_popup_tree(record: &Rc<RefCell<Self>>) {
        let (child, life) = {
            let mut rec = record.borrow_mut();
            (rec.take_popup_child(), rec.life.clone())
        };
        if let Some(child) = child {
            Self::dismiss_popup_tree(&child);
        }
        life.close();
    }

    pub(crate) fn next_redraw(&self) -> Option<Instant> {
        if self.failure.is_some() || !self.life.is_open() {
            return None;
        }
        #[cfg(feature = "gpu")]
        if let Some(retry) = self.acquire_retry {
            return Some(retry);
        }
        if self.dirty {
            return None;
        }
        self.view.as_ref().and_then(WindowView::next_redraw)
    }

    pub(crate) fn next_wakeup(&self) -> Option<Instant> {
        if self.failure.is_some() || !self.life.is_open() {
            return None;
        }
        let redraw = self.next_redraw();
        let idle = (!self.dirty && !self.wants_animation)
            .then_some(self.idle_trim_deadline)
            .flatten();
        match (redraw, idle) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub(crate) fn trim_if_due(record: &Rc<RefCell<Self>>) {
        let mut view = {
            let mut rec = record.borrow_mut();
            if rec.dirty
                || rec.wants_animation
                || !rec.life.is_open()
                || rec.failure.is_some()
                || !rec
                    .idle_trim_deadline
                    .is_some_and(|deadline| deadline <= Instant::now())
            {
                return;
            }
            rec.idle_trim_deadline = None;
            if let Some(presenter) = rec.presenter.as_mut() {
                presenter.trim_unused_surfaces();
            }
            rec.view.take()
        };
        if let Some(ref mut v) = view {
            v.trim_idle();
        }
        record.borrow_mut().view = view;
    }

    pub(crate) fn trim_if_hidden(record: &Rc<RefCell<Self>>) {
        let mut view = {
            let mut rec = record.borrow_mut();
            if rec.hidden_trimmed || !rec.life.is_open() || rec.failure.is_some() {
                return;
            }
            rec.hidden_trimmed = true;
            rec.idle_trim_deadline = None;
            if let Some(presenter) = rec.presenter.as_mut() {
                presenter.trim_unused_surfaces();
            }
            rec.view.take()
        };
        if let Some(ref mut v) = view {
            v.trim_hidden();
        }
        record.borrow_mut().view = view;
    }

    pub(crate) fn present_if_dirty(record: &Rc<RefCell<Self>>) {
        enum PresentOutcome {
            Presented {
                animate: bool,
                uploaded: bool,
            },
            #[cfg(feature = "gpu")]
            Retry,
        }

        let (should_present, size, scale, background, full_damage) = {
            let mut rec = record.borrow_mut();
            if rec.pending_presentation.is_some() || rec.failure.is_some() || !rec.life.is_open() {
                return;
            }
            #[cfg(feature = "gpu")]
            if let Some(retry) = rec.acquire_retry {
                if Instant::now() < retry {
                    return;
                }
                rec.acquire_retry = None;
            }
            rec.dirty |= rec.life.redraw_requested.take();
            if !rec.dirty
                && rec
                    .view
                    .as_ref()
                    .and_then(WindowView::next_redraw)
                    .is_some_and(|deadline| deadline <= Instant::now())
            {
                rec.dirty = true;
            }
            if !rec.dirty {
                return;
            }
            (true, rec.size, rec.scale, rec.background, rec.full_damage)
        };
        if !should_present {
            return;
        }

        let mut view = record.borrow_mut().view.take();
        let Some(ref mut v) = view else {
            return;
        };

        record.borrow().life.drawing.set(true);
        let present_result: Result<PresentOutcome> = (|| match v {
            WindowView::Cpu(h, budget) => {
                let (effective_scale, physical) = budgeted_raster_target(size, scale, *budget)?;
                let mut frame = h.frame(size, effective_scale)?;
                let force_upload = full_damage || !record.borrow().presented_once;
                if force_upload {
                    frame.damage = Damage::from_rect(Clip::canvas(physical));
                }
                let mut rec = record.borrow_mut();
                let layer = rec
                    .ns_view
                    .layer()
                    .context("SolorView backing CALayer missing")?;
                let presenter = rec
                    .presenter
                    .as_mut()
                    .context("CPU presenter missing on CPU window")?;
                presenter.present(
                    &layer,
                    &frame,
                    physical,
                    effective_scale,
                    background,
                    force_upload,
                )?;
                let animate = frame.request_callback;
                let uploaded = force_upload || !frame.damage.is_empty();
                drop(rec);
                h.frame_submitted()?;
                record.borrow().life.record_rendered(uploaded);
                Ok(PresentOutcome::Presented { animate, uploaded })
            }
            #[cfg(feature = "gpu")]
            WindowView::Gpu {
                handler,
                max_dimension,
            } => {
                let (effective_scale, _physical) =
                    crate::gpu::budgeted_gpu_target(size, scale, *max_dimension)?;
                let pacing = record.borrow().life.schedule.get();
                handler.renderer_mut().set_pacing(pacing);
                if full_damage || !record.borrow().presented_once {
                    handler.renderer_mut().invalidate_presented();
                }
                match handler.frame(size, effective_scale)? {
                    crate::gpu::GpuOutput::Present(crate::gpu::GpuFrame {
                        queue,
                        texture,
                        request_callback,
                    }) => {
                        queue.present(texture);
                        handler.frame_submitted()?;
                        record.borrow().life.record_rendered(true);
                        Ok(PresentOutcome::Presented {
                            animate: request_callback,
                            uploaded: true,
                        })
                    }
                    crate::gpu::GpuOutput::Skipped { request_callback } => {
                        handler.frame_submitted()?;
                        record.borrow().life.record_rendered(false);
                        Ok(PresentOutcome::Presented {
                            animate: request_callback,
                            uploaded: false,
                        })
                    }
                    crate::gpu::GpuOutput::Retry => Ok(PresentOutcome::Retry),
                }
            }
        })();

        let mut rec = record.borrow_mut();
        rec.life.drawing.set(false);
        rec.view = view;
        match present_result {
            Ok(PresentOutcome::Presented { animate, uploaded }) => {
                rec.dirty = false;
                rec.full_damage = false;
                rec.redraw_on_tick = rec.life.redraw_requested.take();
                rec.wants_animation = animate || rec.redraw_on_tick;
                rec.hidden_trimmed = false;
                if rec.wants_animation {
                    rec.idle_trim_deadline = None;
                } else if uploaded || rec.idle_trim_deadline.is_none() {
                    rec.idle_trim_deadline = Some(Instant::now() + IDLE_TRIM_DELAY);
                }
                #[cfg(feature = "gpu")]
                {
                    rec.acquire_retry = None;
                }
                if uploaded {
                    rec.presented_once = true;
                }
                let _ = rec.sync_display_link();
            }
            #[cfg(feature = "gpu")]
            Ok(PresentOutcome::Retry) => {
                rec.dirty = true;
                rec.acquire_retry = Some(Instant::now() + std::time::Duration::from_millis(16));
            }
            Err(error) => {
                rec.record_failure(error.context(format!(
                    "presenting frame ({}x{} logical @ scale {:.2})",
                    f64::from(size.width),
                    f64::from(size.height),
                    scale.0,
                )));
            }
        }
    }

    pub(crate) fn sync_blur_views(&mut self, mtm: MainThreadMarker) {
        if let Some(rects) = self.life.take_blur_region() {
            self.blur_rects = rects;
            self.blur_dirty = true;
        }
        if !self.blur_dirty || !self.life.is_open() {
            return;
        }
        self.blur_dirty = false;
        for effect_view in self.blur_views.drain(..) {
            effect_view.removeFromSuperview();
        }
        if self.blur_rects.is_empty() {
            return;
        }
        let Some(content_view) = self.ns_window.contentView() else {
            return;
        };
        let view_height = f64::from(self.size.height);
        for entry in &self.blur_rects {
            let Some(frame) = blur_rect_to_view_frame(entry.rect, view_height) else {
                continue;
            };
            let effect_view =
                NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
            effect_view.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
            effect_view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            effect_view.setState(NSVisualEffectState::FollowsWindowActiveState);
            if let Some(mask) = create_rounded_mask_image(frame.size, entry.radii, self.scale) {
                effect_view.setMaskImage(Some(&mask));
            }
            content_view.addSubview_positioned_relativeTo(
                &effect_view,
                NSWindowOrderingMode::Below,
                Some(&self.ns_view),
            );
            self.blur_views.push(effect_view);
        }
    }

    pub(crate) fn sync_cursor(&mut self, mtm: MainThreadMarker) {
        if !self.cursor_inside || !self.life.is_open() || self.pointer_lock.is_some() {
            return;
        }
        let cursor = if self.life.blocked() {
            solor::style::Cursor::Default
        } else {
            self.view
                .as_ref()
                .map_or(solor::style::Cursor::Default, |v| {
                    v.pointer_cursor(MOUSE_POINTER_ID)
                })
        };
        if self.cursor.sync(cursor, mtm) {
            self.ns_window.invalidateCursorRectsForView(&self.ns_view);
        }
    }

    pub(crate) fn take_failure(&mut self) -> Option<anyhow::Error> {
        self.failure.take()
    }

    pub(crate) fn destroy(record: &Rc<RefCell<Self>>) {
        let (
            ns_window,
            ns_view,
            view,
            display_link,
            blur_views,
            popup_child,
            popup_parent,
            active_file_drag,
            pointer_lock,
        ) = {
            let mut rec = record.borrow_mut();
            rec.life.close();
            rec.accessibility.clear();
            (
                rec.ns_window.clone(),
                rec.ns_view.clone(),
                rec.view.take(),
                rec.display_link.take(),
                std::mem::take(&mut rec.blur_views),
                rec.take_popup_child(),
                rec.popup.as_ref().and_then(|p| p.parent.upgrade()),
                rec.active_file_drag.take(),
                rec.pointer_lock.take(),
            )
        };
        drop(pointer_lock);
        if let Some(active) = active_file_drag {
            active.source.clear_handlers();
            let _ = active.result.send(Ok(false));
        }
        if let Some(child) = popup_child {
            Self::dismiss_popup_tree(&child);
        }
        if let Some(parent) = popup_parent {
            let mut parent_ref = parent.borrow_mut();
            if parent_ref
                .popup_child
                .as_ref()
                .is_some_and(|w| std::ptr::eq(w.as_ptr(), Rc::as_ptr(record)))
            {
                parent_ref.popup_child = None;
            }
        }
        for effect_view in blur_views {
            effect_view.removeFromSuperview();
        }
        drop(display_link);
        drop(view);
        ns_window.setDelegate(None);
        *ns_window.ivars().record.borrow_mut() = Weak::new();
        *ns_view.ivars().record.borrow_mut() = Weak::new();
        if let Some(parent) = ns_window.parentWindow() {
            parent.removeChildWindow(&ns_window);
        }
        ns_window.orderOut(None);
        ns_window.close();
    }

    fn dispatch_event(record: &Rc<RefCell<Self>>, event: WindowEvent) {
        let is_ready = {
            let rec = record.borrow();
            rec.failure.is_none() && rec.life.is_open()
        };
        if !is_ready {
            return;
        }
        let mut view = record.borrow_mut().view.take();
        let result = view.as_mut().map(|v| v.event(event));
        record.borrow_mut().view = view;

        let Some(result) = result else {
            return;
        };
        match result {
            Ok(EventResponse {
                redraw,
                window_control,
                ..
            }) => {
                {
                    let mut rec = record.borrow_mut();
                    rec.dirty |= redraw;
                }
                if let Some(control) = window_control
                    && !record.borrow().life.blocked()
                {
                    Self::apply_window_control(record, control);
                }
            }
            Err(error) => {
                record.borrow_mut().record_failure(error);
            }
        }
    }

    fn with_view<R>(
        record: &Rc<RefCell<Self>>,
        f: impl FnOnce(&mut WindowView) -> Result<R>,
    ) -> Option<R> {
        let mut view = record.borrow_mut().view.take()?;
        let result = f(&mut view);
        record.borrow_mut().view = Some(view);
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                record.borrow_mut().record_failure(error);
                None
            }
        }
    }

    fn apply_window_control(record: &Rc<RefCell<Self>>, control: WindowControl) {
        let (ns_window, resizable, life) = {
            let rec = record.borrow();
            (rec.ns_window.clone(), rec.resizable, rec.life.clone())
        };
        match control {
            WindowControl::Resize(_) | WindowControl::ToggleMaximize if !resizable => {}
            WindowControl::Drag => {
                let mtm = MainThreadMarker::from(&*ns_window);
                let app = NSApplication::sharedApplication(mtm);
                if let Some(event) = app.currentEvent() {
                    if event.clickCount() == 2 && resizable {
                        life.sync_normal_frame_from_window();
                        ns_window.zoom(None);
                    } else {
                        ns_window.performWindowDragWithEvent(&event);
                    }
                    Self::dispatch_event(
                        record,
                        WindowEvent::Pointer(PointerInput::Cancel(MOUSE_POINTER_ID)),
                    );
                }
            }
            WindowControl::Resize(edge) => {
                let start_mouse = NSEvent::mouseLocation();
                let start_frame = ns_window.frame();
                record.borrow_mut().resize_drag = Some(ResizeDrag {
                    edge,
                    start_mouse,
                    start_frame,
                });
            }
            WindowControl::Minimize => {
                ns_window.miniaturize(None);
            }
            WindowControl::ToggleMaximize => {
                life.sync_normal_frame_from_window();
                ns_window.zoom(None);
            }
            WindowControl::ToggleDecorations => {
                if life.is_popup()
                    || ns_window
                        .styleMask()
                        .contains(NSWindowStyleMask::FullScreen)
                {
                    return;
                }
                let currently_csd = life.client_decorations();
                let next_native = currently_csd;
                if next_native {
                    record.borrow_mut().restore_traffic_lights();
                }
                let old_frame = ns_window.frame();
                let current_content = ns_window.contentRectForFrameRect(old_frame);
                let new_mask = style_mask_for(next_native, resizable);
                let new_frame = anchor_frame_top(
                    old_frame,
                    NSWindow::frameRectForContentRect_styleMask(
                        current_content,
                        new_mask,
                        MainThreadMarker::from(&*ns_window),
                    ),
                );
                ns_window.setStyleMask(new_mask);
                apply_window_titlebar_appearance(&ns_window, !next_native, false);
                ns_window.setFrame_display(new_frame, true);
                let (title, ns_view) = {
                    let rec = record.borrow();
                    (rec.title.clone(), rec.ns_view.clone())
                };
                ns_window.setTitle(&NSString::from_str(&title));
                ns_window.makeFirstResponder(Some(&ns_view));
                life.set_client_decorations(!next_native);
                let state = {
                    let mut rec = record.borrow_mut();
                    rec.sync_traffic_lights();
                    rec.sync_geometry_from_appkit();
                    rec.dirty = true;
                    rec.full_damage = true;
                    rec.sync_window_state()
                };
                if let Some(state) = state {
                    Self::dispatch_event(record, WindowEvent::StateChanged(state));
                }
            }
            WindowControl::Close => {
                life.request_close();
            }
        }
    }

    fn is_fullscreen(&self) -> bool {
        self.ns_window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen)
    }

    fn apply_titlebar_appearance(&self, integrated: bool, fullscreen: bool) {
        apply_window_titlebar_appearance(&self.ns_window, integrated, fullscreen);
    }

    fn traffic_light_buttons(
        &self,
    ) -> Option<(Retained<NSButton>, Retained<NSButton>, Retained<NSButton>)> {
        Some((
            self.ns_window
                .standardWindowButton(NSWindowButton::CloseButton)?,
            self.ns_window
                .standardWindowButton(NSWindowButton::MiniaturizeButton)?,
            self.ns_window
                .standardWindowButton(NSWindowButton::ZoomButton)?,
        ))
    }

    fn titlebar_container(close: &NSButton) -> Option<Retained<NSView>> {
        #[allow(unsafe_code)]
        // SAFETY: `close` is a live `standardWindowButton` managed by AppKit on the main thread;
        // walking its two parent containers accesses AppKit's titlebar view hierarchy.
        unsafe {
            let button_container = close.superview()?;
            button_container.superview()
        }
    }

    fn sync_traffic_lights(&mut self) {
        if !self.life.client_decorations() || self.is_fullscreen() {
            self.restore_traffic_lights();
            return;
        }
        let Some((close, minimize, zoom)) = self.traffic_light_buttons() else {
            return;
        };
        let Some(titlebar_container) = Self::titlebar_container(&close) else {
            return;
        };
        if self.traffic_light_frames.is_none() {
            self.traffic_light_frames = Some(TrafficLightFrames {
                titlebar: titlebar_container.frame(),
                close: close.frame(),
                minimize: minimize.frame(),
                zoom: zoom.frame(),
            });
        }
        let window_height = self.ns_window.frame().size.height;
        let Some(layout) = compute_traffic_light_layout(
            window_height,
            close.frame(),
            minimize.frame(),
            titlebar_container.frame(),
            DEFAULT_INTEGRATED_TITLEBAR_HEIGHT,
            DEFAULT_TRAFFIC_LIGHT_LEFT_INSET,
        ) else {
            return;
        };

        titlebar_container.setFrame(layout.titlebar_frame);
        close.setFrameOrigin(layout.close_origin);
        minimize.setFrameOrigin(layout.minimize_origin);
        zoom.setFrameOrigin(layout.zoom_origin);

        titlebar_container.updateTrackingAreas();
        close.updateTrackingAreas();
        minimize.updateTrackingAreas();
        zoom.updateTrackingAreas();
    }

    fn restore_traffic_lights(&mut self) {
        let Some(frames) = self.traffic_light_frames.take() else {
            return;
        };
        let Some((close, minimize, zoom)) = self.traffic_light_buttons() else {
            return;
        };
        let Some(titlebar_container) = Self::titlebar_container(&close) else {
            return;
        };
        close.setFrame(frames.close);
        minimize.setFrame(frames.minimize);
        zoom.setFrame(frames.zoom);
        titlebar_container.setFrame(frames.titlebar);

        titlebar_container.updateTrackingAreas();
        close.updateTrackingAreas();
        minimize.updateTrackingAreas();
        zoom.updateTrackingAreas();
    }

    fn sync_geometry_from_appkit(&mut self) {
        let new_size = view_size(&self.ns_view);
        let new_scale = window_scale(&self.ns_window);
        if new_size != self.size || new_scale != self.scale {
            if !self.blur_rects.is_empty() {
                self.blur_dirty = true;
            }
            self.size = new_size;
            self.scale = new_scale;
            self.dirty = true;
            self.full_damage = true;
            #[cfg(feature = "gpu")]
            {
                self.acquire_retry = None;
            }
        }
    }

    fn sync_window_state(&self) -> Option<WindowState> {
        let style_mask = self.ns_window.styleMask();
        let state = WindowState {
            active: self.ns_window.isKeyWindow(),
            maximized: self.ns_window.isZoomed(),
            fullscreen: style_mask.contains(NSWindowStyleMask::FullScreen),
        };
        self.life.confirm_state(state).then_some(state)
    }

    fn sync_display_link(&mut self) -> bool {
        let visible = self
            .ns_window
            .occlusionState()
            .contains(objc2_app_kit::NSWindowOcclusionState::Visible);
        if let Some(link) = self.display_link.as_mut() {
            link.set_active(visible && self.wants_animation);
        }
        visible
    }

    fn has_marked_text(&mut self) -> bool {
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        let (ime_enabled, has_marked) = dispatch_view_mut!(view, handler => {
            if !handler.text_input_ime_enabled() {
                (false, false)
            } else if let Some(input) = handler.input_method_state() {
                (true, input.preedit().is_some())
            } else {
                let marked = self.marked_input.as_ref().is_some_and(|(session, _)| {
                    handler.text_input_session() == Some(*session)
                });
                (true, marked)
            }
        });
        if !ime_enabled {
            self.marked_input = None;
        }
        has_marked
    }

    fn with_ime_document<T>(&mut self, read: impl FnOnce(Document<'_>) -> T) -> Option<T> {
        let view = self.view.as_mut()?;
        if view.text_input_mode() == solor::text::TextInputMode::Password
            || !view.text_input_ime_enabled()
        {
            return None;
        }
        dispatch_view_mut!(view, handler => {
            if let Some(input) = handler.input_method_state() {
                let parts = input.display_segments();
                let selection = input.display_selection().unwrap_or_else(|| {
                    TextSelection::caret(parts[0].len() + parts[1].len())
                });
                Some(read(Document { parts, selection: selection.range() }))
            } else {
                let session = handler.text_input_session()?;
                let context = handler.surrounding_text(usize::MAX)?;
                let range = context.selection().range();
                let text = context.text();
                if let Some((_, preedit)) = self.marked_input.as_ref().filter(|(id, _)| *id == session) {
                    let selected = preedit.selection.unwrap_or_else(|| TextSelection::caret(preedit.text.len())).range();
                    Some(read(Document {
                        parts: [&text[..range.start], &preedit.text, &text[range.end..]],
                        selection: range.start + selected.start..range.start + selected.end,
                    }))
                } else {
                    Some(read(Document { parts: [text, "", ""], selection: range }))
                }
            }
        })
    }

    fn record_failure(&mut self, error: anyhow::Error) {
        self.failure.get_or_insert(error);
        self.revisit.set(true);
        self.wake.schedule_tick();
    }
}

fn alloc_solor_window(
    content_rect: NSRect,
    style_mask: NSWindowStyleMask,
    can_become_key: bool,
    can_become_main: bool,
    background: WindowBackground,
    mtm: MainThreadMarker,
) -> Retained<SolorWindow> {
    let ns_window = mtm.alloc::<SolorWindow>().set_ivars(WindowIvars {
        record: RefCell::new(Weak::new()),
        can_become_key: Cell::new(can_become_key),
        can_become_main: Cell::new(can_become_main),
    });
    #[allow(unsafe_code)]
    // SAFETY: Valid `NSWindow` initializer with `Buffered` backing store on main thread.
    let ns_window: Retained<SolorWindow> = unsafe {
        msg_send![
            super(ns_window),
            initWithContentRect: content_rect,
            styleMask: style_mask,
            backing: NSBackingStoreType::Buffered,
            defer: false
        ]
    };
    #[allow(unsafe_code)]
    // SAFETY: `SolorWindow` retains ownership via `Retained`; prevent AppKit double-release on close.
    unsafe {
        ns_window.setReleasedWhenClosed(false);
    }
    ns_window.setAcceptsMouseMovedEvents(true);
    if background == WindowBackground::Transparent {
        ns_window.setOpaque(false);
        ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
    } else {
        ns_window.setOpaque(true);
        ns_window.setBackgroundColor(Some(&NSColor::whiteColor()));
    }
    ns_window
}

fn create_backing_view(
    ns_window: &NSWindow,
    backing_layer: &CALayer,
    register_drag: bool,
    mtm: MainThreadMarker,
) -> Result<Retained<SolorView>> {
    let content_view = ns_window
        .contentView()
        .context("NSWindow created without a contentView")?;
    let bounds = content_view.bounds();
    let ns_view = mtm.alloc::<SolorView>().set_ivars(ViewIvars {
        record: RefCell::new(Weak::new()),
    });
    #[allow(unsafe_code)]
    // SAFETY: Calling `NSView::initWithFrame:` on a freshly allocated `SolorView`.
    let ns_view: Retained<SolorView> = unsafe { msg_send![super(ns_view), initWithFrame: bounds] };
    ns_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    ns_view.setLayer(Some(backing_layer));
    ns_view.setWantsLayer(true);
    ns_view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);

    let tracking_options = NSTrackingAreaOptions::MouseEnteredAndExited
        | NSTrackingAreaOptions::MouseMoved
        | NSTrackingAreaOptions::ActiveAlways
        | NSTrackingAreaOptions::InVisibleRect;
    #[allow(unsafe_code)]
    // SAFETY: `ns_view` owns the tracking area and outlives it.
    let tracking = unsafe {
        NSTrackingArea::initWithRect_options_owner_userInfo(
            NSTrackingArea::alloc(),
            NSRect::ZERO,
            tracking_options,
            Some(&ns_view),
            None,
        )
    };
    ns_view.addTrackingArea(&tracking);

    let internal_drag_type = NSString::from_str(INTERNAL_DRAG_PASTEBOARD_TYPE);
    if register_drag {
        #[allow(unsafe_code)]
        // SAFETY: `NSPasteboardTypeFileURL` is a static AppKit constant.
        let file_url_type = unsafe { NSPasteboardTypeFileURL };
        let dragged_types = NSArray::from_slice(&[&*internal_drag_type, file_url_type]);
        ns_view.registerForDraggedTypes(&dragged_types);
    } else {
        let dragged_types = NSArray::from_slice(&[&*internal_drag_type]);
        ns_view.registerForDraggedTypes(&dragged_types);
    }

    content_view.addSubview(&ns_view);
    ns_window.makeFirstResponder(Some(&ns_view));

    Ok(ns_view)
}

fn init_native_window_and_view(
    options: WindowOptions<'_>,
    backing_layer: &CALayer,
    mtm: MainThreadMarker,
) -> Result<(Retained<SolorWindow>, Retained<SolorView>)> {
    let style_mask = style_mask_for(options.native_decorations, options.resizable);
    let pixels = match options.content_pixels {
        Some(WindowContentSize::Known(pixels)) => Some(pixels),
        _ => None,
    };
    let content_rect =
        centered_content_rect(options.size, pixels, options.content_bounds_fraction, mtm);

    let ns_window = alloc_solor_window(
        content_rect,
        style_mask,
        true,
        true,
        options.background,
        mtm,
    );
    ns_window.setTitle(&NSString::from_str(options.title));
    apply_window_titlebar_appearance(&ns_window, !options.native_decorations, false);
    if let Some(min) = options.min_size {
        ns_window.setContentMinSize(NSSize::new(f64::from(min.width), f64::from(min.height)));
    }
    if let Some(max) = options.max_size {
        ns_window.setContentMaxSize(NSSize::new(f64::from(max.width), f64::from(max.height)));
    }
    let level: NSWindowLevel = if options.always_on_top {
        NSFloatingWindowLevel
    } else {
        NSNormalWindowLevel
    };
    ns_window.setLevel(level);

    let ns_view = create_backing_view(&ns_window, backing_layer, true, mtm)?;
    Ok((ns_window, ns_view))
}

fn init_native_popup_window_and_view(
    content_rect: NSRect,
    options: &PopupOptions,
    backing_layer: &CALayer,
    mtm: MainThreadMarker,
) -> Result<(Retained<SolorWindow>, Retained<SolorView>)> {
    let can_become_key = options.grab && !options.input_transparent;
    let ns_window = alloc_solor_window(
        content_rect,
        NSWindowStyleMask::Borderless,
        can_become_key,
        false,
        options.background,
        mtm,
    );
    ns_window.setLevel(NSPopUpMenuWindowLevel);
    ns_window.setHasShadow(options.background != WindowBackground::Transparent);
    ns_window.setIgnoresMouseEvents(options.input_transparent);

    let ns_view = create_backing_view(&ns_window, backing_layer, false, mtm)?;
    Ok((ns_window, ns_view))
}

fn blur_rect_to_view_frame(rect: SurfaceRect, view_height: f64) -> Option<NSRect> {
    let width = f64::from(rect.size.width);
    let height = f64::from(rect.size.height);
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let x = f64::from(rect.origin.x);
    let y = view_height - f64::from(rect.origin.y) - height;
    Some(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)))
}

fn has_rounded_corners(radii: solor::style::Corners<solor::Pixels>) -> bool {
    radii.top_left.get() > 0.0
        || radii.top_right.get() > 0.0
        || radii.bottom_right.get() > 0.0
        || radii.bottom_left.get() > 0.0
}

fn render_rounded_mask_rgba(
    width_pt: f64,
    height_pt: f64,
    radii: solor::style::Corners<solor::Pixels>,
    scale: RasterScale,
) -> Option<(DeviceSize, Vec<u8>)> {
    if !has_rounded_corners(radii) || width_pt <= 0.0 || height_pt <= 0.0 {
        return None;
    }
    let scale_f = scale.0.clamp(1.0, 4.0);
    let w = (width_pt * scale_f).round().clamp(1.0, 4096.0) as u32;
    let h = (height_pt * scale_f).round().clamp(1.0, 4096.0) as u32;
    let wf = width_pt as f32;
    let hf = height_pt as f32;
    let mut tl = radii.top_left.get().max(0.0);
    let mut tr = radii.top_right.get().max(0.0);
    let mut br = radii.bottom_right.get().max(0.0);
    let mut bl = radii.bottom_left.get().max(0.0);
    let factor = [
        if tl + tr > 0.0 { wf / (tl + tr) } else { 1.0 },
        if bl + br > 0.0 { wf / (bl + br) } else { 1.0 },
        if tl + bl > 0.0 { hf / (tl + bl) } else { 1.0 },
        if tr + br > 0.0 { hf / (tr + br) } else { 1.0 },
    ]
    .into_iter()
    .fold(1.0_f32, f32::min);
    tl *= factor;
    tr *= factor;
    br *= factor;
    bl *= factor;

    let half_w = wf * 0.5;
    let half_h = hf * 0.5;
    let inv_scale = 1.0 / (scale_f as f32);
    let aa_scale = scale_f as f32;
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for py in 0..h {
        let ly = (py as f32 + 0.5) * inv_scale - half_h;
        let row = (py as usize) * (w as usize) * 4;
        for px_i in 0..w {
            let lx = (px_i as f32 + 0.5) * inv_scale - half_w;
            let r = match (lx >= 0.0, ly >= 0.0) {
                (false, false) => tl,
                (true, false) => tr,
                (true, true) => br,
                (false, true) => bl,
            };
            let qx = lx.abs() - (half_w - r);
            let qy = ly.abs() - (half_h - r);
            let outside = qx.max(0.0).hypot(qy.max(0.0));
            let inside = qx.max(qy).min(0.0);
            let sdf = outside + inside - r;
            let alpha = ((0.5 - sdf * aa_scale).clamp(0.0, 1.0) * 255.0).round() as u8;
            let idx = row + (px_i as usize) * 4;
            rgba[idx] = alpha;
            rgba[idx + 1] = alpha;
            rgba[idx + 2] = alpha;
            rgba[idx + 3] = alpha;
        }
    }
    Some((
        DeviceSize {
            width: w,
            height: h,
        },
        rgba,
    ))
}

fn create_rounded_mask_image(
    size: NSSize,
    radii: solor::style::Corners<solor::Pixels>,
    scale: RasterScale,
) -> Option<Retained<NSImage>> {
    let (physical, rgba) = render_rounded_mask_rgba(size.width, size.height, radii, scale)?;
    let cg_image =
        crate::buffer::create_cg_image(&rgba, physical, WindowBackground::Transparent).ok()?;
    Some(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &cg_image,
        size,
    ))
}

fn style_mask_for(native_decorations: bool, resizable: bool) -> NSWindowStyleMask {
    let mut mask =
        NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
    if !native_decorations {
        mask |= NSWindowStyleMask::FullSizeContentView;
    }
    if resizable {
        mask |= NSWindowStyleMask::Resizable;
    }
    mask
}

fn is_macos_version_at_least(major: isize, minor: isize, patch: isize) -> bool {
    NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
        majorVersion: major,
        minorVersion: minor,
        patchVersion: patch,
    })
}

fn apply_window_titlebar_appearance(window: &NSWindow, integrated: bool, fullscreen: bool) {
    if integrated {
        // On macOS 15.3+, keeping `titlebarAppearsTransparent` enabled inside fullscreen
        // leaves an artifact strip at the top; restore transparency when exiting fullscreen.
        let transparent = !(fullscreen && is_macos_version_at_least(15, 3, 0));
        window.setTitlebarAppearsTransparent(transparent);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    } else {
        window.setTitlebarAppearsTransparent(false);
        window.setTitleVisibility(NSWindowTitleVisibility::Visible);
    }
}

fn compute_traffic_light_layout(
    window_height: f64,
    close_frame: NSRect,
    minimize_frame: NSRect,
    titlebar_frame: NSRect,
    target_titlebar_height: f64,
    left_inset: f64,
) -> Option<TrafficLightLayout> {
    if close_frame.size.width <= 0.0
        || close_frame.size.height <= 0.0
        || minimize_frame.origin.x <= close_frame.origin.x
        || window_height <= 0.0
    {
        return None;
    }
    let button_width = close_frame.size.width;
    let button_height = close_frame.size.height;
    let button_gap = (minimize_frame.origin.x - close_frame.origin.x - button_width).max(0.0);
    let pos_y = ((target_titlebar_height - button_height) * 0.5).max(0.0);
    let container_height = button_height + pos_y * 2.0;

    Some(TrafficLightLayout {
        titlebar_frame: NSRect::new(
            NSPoint::new(titlebar_frame.origin.x, window_height - container_height),
            NSSize::new(titlebar_frame.size.width, container_height),
        ),
        close_origin: NSPoint::new(left_inset, pos_y),
        minimize_origin: NSPoint::new(left_inset + button_width + button_gap, pos_y),
        zoom_origin: NSPoint::new(left_inset + (button_width + button_gap) * 2.0, pos_y),
    })
}

fn anchor_frame_top(old_frame: NSRect, mut new_frame: NSRect) -> NSRect {
    let old_top = old_frame.origin.y + old_frame.size.height;
    new_frame.origin.x = old_frame.origin.x;
    new_frame.origin.y = old_top - new_frame.size.height;
    new_frame
}

fn centered_content_rect(
    preferred: Size,
    pixels: Option<DeviceSize>,
    fraction: f32,
    mtm: MainThreadMarker,
) -> NSRect {
    if let Some(screen) = NSScreen::mainScreen(mtm) {
        let visible = screen.visibleFrame();
        let size = pixels.map_or(preferred, |pixels| {
            pixels.fit_within(
                Size {
                    width: px(visible.size.width as f32) * fraction,
                    height: px(visible.size.height as f32) * fraction,
                },
                RasterScale(screen.backingScaleFactor()),
            )
        });
        let width = f64::from(size.width).max(1.0);
        let height = f64::from(size.height).max(1.0);
        let x = visible.origin.x + (visible.size.width - width).max(0.0) * 0.5;
        let y = visible.origin.y + (visible.size.height - height).max(0.0) * 0.5;
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    } else {
        let size = pixels.map_or(preferred, |pixels| {
            pixels.fit_within(
                Size {
                    width: preferred.width * fraction,
                    height: preferred.height * fraction,
                },
                RasterScale::ONE,
            )
        });
        let width = f64::from(size.width).max(1.0);
        let height = f64::from(size.height).max(1.0);
        NSRect::new(NSPoint::new(100.0, 100.0), NSSize::new(width, height))
    }
}

fn view_size(view: &NSView) -> Size {
    let bounds = view.bounds().size;
    Size {
        width: px((bounds.width as f32).max(1.0)),
        height: px((bounds.height as f32).max(1.0)),
    }
}

fn window_scale(window: &NSWindow) -> RasterScale {
    let factor = window.backingScaleFactor();
    if factor.is_finite() && factor > 0.0 {
        RasterScale(factor)
    } else {
        RasterScale(2.0)
    }
}

fn budgeted_raster_target(
    size: Size,
    preferred: RasterScale,
    budget: Option<u64>,
) -> Result<(RasterScale, DeviceSize)> {
    let physical = preferred.buffer_size(size)?;
    let Some(limit) = budget else {
        return Ok((preferred, physical));
    };
    anyhow::ensure!(limit > 0, "CPU pixel budget must allow a nonempty surface");
    let fits = |s: DeviceSize| u64::from(s.width) * u64::from(s.height) <= limit;
    if fits(physical) {
        return Ok((preferred, physical));
    }
    let mut low = preferred.0 / f64::from(physical.width.max(physical.height));
    let mut high = preferred.0;
    for _ in 0..48 {
        let mid = (low + high) * 0.5;
        if fits(RasterScale(mid).buffer_size(size)?) {
            low = mid;
        } else {
            high = mid;
        }
    }
    let scale = RasterScale(low);
    Ok((scale, scale.buffer_size(size)?))
}

fn apply_resize_drag(record: &Rc<RefCell<WindowRecord>>, drag: ResizeDrag) {
    let mouse = NSEvent::mouseLocation();
    let dx = mouse.x - drag.start_mouse.x;
    let dy = mouse.y - drag.start_mouse.y;

    let (ns_window, min_size, max_size) = {
        let rec = record.borrow();
        (rec.ns_window.clone(), rec.min_size, rec.max_size)
    };
    let min_w = min_size.map_or(120.0, |s| f64::from(s.width).max(1.0));
    let min_h = min_size.map_or(80.0, |s| f64::from(s.height).max(1.0));
    let max_w = max_size.map_or(f64::INFINITY, |s| f64::from(s.width).max(min_w));
    let max_h = max_size.map_or(f64::INFINITY, |s| f64::from(s.height).max(min_h));

    let mut frame = drag.start_frame;
    let right = frame.origin.x + frame.size.width;
    let top = frame.origin.y + frame.size.height;

    match drag.edge {
        ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft => {
            let w = (frame.size.width - dx).clamp(min_w, max_w);
            frame.origin.x = right - w;
            frame.size.width = w;
        }
        ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight => {
            frame.size.width = (frame.size.width + dx).clamp(min_w, max_w);
        }
        ResizeEdge::Top | ResizeEdge::Bottom => {}
    }

    match drag.edge {
        ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight => {
            frame.size.height = (frame.size.height + dy).clamp(min_h, max_h);
        }
        ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight => {
            let h = (frame.size.height - dy).clamp(min_h, max_h);
            frame.origin.y = top - h;
            frame.size.height = h;
        }
        ResizeEdge::Left | ResizeEdge::Right => {}
    }

    ns_window.setFrame_display(frame, true);
}

fn extract_ns_text(object: &AnyObject) -> String {
    if let Some(attributed) = object.downcast_ref::<NSAttributedString>() {
        attributed.string().to_string()
    } else if let Some(string) = object.downcast_ref::<NSString>() {
        string.to_string()
    } else {
        String::new()
    }
}

fn utf16_range_to_bytes(text: &str, range: NSRange) -> Option<(usize, usize)> {
    if range.location == NSNotFound as usize {
        return None;
    }
    let start_u16 = range.location;
    let end_u16 = start_u16.saturating_add(range.length);
    let mut u16_pos = 0usize;
    let mut start_byte = None;
    let mut end_byte = None;
    for (idx, ch) in text.char_indices() {
        if u16_pos >= start_u16 && start_byte.is_none() {
            start_byte = Some(idx);
        }
        if u16_pos >= end_u16 && end_byte.is_none() {
            end_byte = Some(idx);
            break;
        }
        u16_pos += ch.len_utf16();
    }
    let start = start_byte.unwrap_or(text.len());
    let end = end_byte.unwrap_or(text.len()).max(start);
    Some((start, end))
}

fn dropped_file_paths(dragging_info: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    let pasteboard = dragging_info.draggingPasteboard();
    let classes = NSArray::from_slice(&[objc2::class!(NSURL)]);
    let options: Retained<NSDictionary<NSPasteboardReadingOptionKey, AnyObject>> =
        NSDictionary::new();
    #[allow(unsafe_code)]
    // SAFETY: `classes` contains `NSURL` class object matching `NSPasteboard::readObjectsForClasses_options`.
    let objects = unsafe { pasteboard.readObjectsForClasses_options(&classes, Some(&options)) };
    let Some(objects) = objects else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for i in 0..objects.count() {
        let obj = objects.objectAtIndex(i);
        if let Some(url) = obj.downcast_ref::<NSURL>()
            && url.isFileURL()
            && let Some(path) = url.path()
        {
            paths.push(PathBuf::from(path.to_string()));
        }
    }
    paths
}

fn should_route_key_to_ime(
    has_text_session: bool,
    ime_enabled: bool,
    has_marked: bool,
    key_event: &solor::keyboard::KeyEvent,
    key_equivalent: bool,
) -> bool {
    let printable_for_ime = !key_event.modifiers.control
        && !key_event.modifiers.meta
        && matches!(
            key_event.key,
            solor::keyboard::Key::Character(_) | solor::keyboard::Key::Text(_)
        );
    !key_equivalent && has_text_session && ime_enabled && (has_marked || printable_for_ime)
}

#[cfg(test)]
#[path = "../tests/unit/titlebar.rs"]
mod titlebar_tests;

#[cfg(test)]
#[path = "../tests/unit/ime.rs"]
mod ime_tests;
