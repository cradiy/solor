//! In-process native cross-window drag session, AppKit `NSDraggingSource`, and icon rendering.
use crate::window::WindowRecord;
use anyhow::{Result, ensure};
use block2::StackBlock;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, ProtocolObject},
};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingInfo, NSDraggingItem,
    NSDraggingItemEnumerationOptions, NSDraggingSession, NSDraggingSource, NSEvent, NSEventType,
    NSImage, NSPasteboardItem, NSPasteboardReadingOptionKey, NSPasteboardTypeFileURL, NSView,
    NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSInteger, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURL,
};
use solor::{
    layout::{Origin, Size},
    platform::{
        PlatformDragSession, SystemDragEnd, SystemDragId, SystemDragOptions, WindowBackground,
        WindowHandle, WindowHandler,
    },
    px,
    raster::{DeviceSize, RasterScale, Rgba8},
};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    rc::{Rc, Weak},
};

pub(crate) const INTERNAL_DRAG_PASTEBOARD_TYPE: &str = "org.solor.internal-drag";

type DragMovedCallback = Rc<dyn Fn()>;
type DragEndedCallback = Rc<dyn Fn(SystemDragId, NSDragOperation, bool)>;
pub(crate) type DragEndCallback = Box<dyn FnOnce(SystemDragEnd)>;

pub(crate) fn encode_internal_drag_payload(pid: u32, id: SystemDragId) -> String {
    format!("pid={pid};id={}", id.as_u64())
}

pub(crate) fn parse_internal_drag_payload(payload: &str) -> Option<(u32, SystemDragId)> {
    let (pid_part, id_part) = payload.split_once(';')?;
    let pid = pid_part.strip_prefix("pid=")?.parse::<u32>().ok()?;
    let raw_id = id_part.strip_prefix("id=")?.parse::<u64>().ok()?;
    Some((pid, SystemDragId::new(raw_id)))
}

pub(crate) fn read_internal_drag_from_pasteboard(
    dragging_info: &ProtocolObject<dyn NSDraggingInfo>,
) -> Option<(u32, SystemDragId)> {
    let pasteboard = dragging_info.draggingPasteboard();
    let payload = pasteboard.stringForType(&NSString::from_str(INTERNAL_DRAG_PASTEBOARD_TYPE))?;
    parse_internal_drag_payload(&payload.to_string())
}

pub(crate) fn validate_drag_options(options: &SystemDragOptions) -> Result<()> {
    if let Some(size) = options.icon_size {
        ensure!(
            size.width.get().is_finite()
                && size.height.get().is_finite()
                && size.width.get() > 0.0
                && size.height.get() > 0.0,
            "drag icon size must be finite and positive"
        );
    }
    ensure!(
        options.icon_hotspot.x.get().is_finite() && options.icon_hotspot.y.get().is_finite(),
        "drag icon hotspot must be finite"
    );
    Ok(())
}

/// Converts a top-left logical pointer coordinate in an AppKit `NSView` into an `NSDraggingItem`
/// frame aligned by `hotspot` (also top-left logical relative to the drag icon).
pub(crate) fn drag_frame_in_view(pointer_view: NSPoint, size: Size, hotspot: Origin) -> NSRect {
    let width = f64::from(size.width).max(1.0);
    let height = f64::from(size.height).max(1.0);
    let x = pointer_view.x - f64::from(hotspot.x);
    let y = pointer_view.y + f64::from(hotspot.y) - height;
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

pub(crate) fn resolve_drag_end(
    operation: NSDragOperation,
    dropped_target: Option<(WindowHandle, Origin)>,
    last_target_accepted: bool,
    ended_by_escape: bool,
    cancelled_by_app: bool,
) -> SystemDragEnd {
    if cancelled_by_app {
        return SystemDragEnd::Cancelled;
    }
    if let Some((target, position)) = dropped_target {
        return SystemDragEnd::Dropped { target, position };
    }
    if ended_by_escape || (operation == NSDragOperation::None && last_target_accepted) {
        return SystemDragEnd::Cancelled;
    }
    SystemDragEnd::Unaccepted
}

pub(crate) struct MacDragSession {
    id: SystemDragId,
    active: Cell<bool>,
    icon_size: Cell<Size>,
    icon_hotspot: Cell<Origin>,
    icon_visible: Cell<bool>,
    icon_dirty: Cell<bool>,
    cancel_requested: Cell<bool>,
    revisit: Rc<Cell<bool>>,
    on_wake: Rc<dyn Fn()>,
}

impl MacDragSession {
    pub(crate) fn new(
        id: SystemDragId,
        options: &SystemDragOptions,
        revisit: Rc<Cell<bool>>,
        on_wake: Rc<dyn Fn()>,
    ) -> Rc<Self> {
        let icon_size = options.icon_size.unwrap_or(Size {
            width: px(160.0),
            height: px(48.0),
        });
        Rc::new(Self {
            id,
            active: Cell::new(true),
            icon_size: Cell::new(icon_size),
            icon_hotspot: Cell::new(options.icon_hotspot),
            icon_visible: Cell::new(true),
            icon_dirty: Cell::new(true),
            cancel_requested: Cell::new(false),
            revisit,
            on_wake,
        })
    }

    pub(crate) fn deactivate(&self) {
        self.active.set(false);
    }

    pub(crate) fn handle(self: &Rc<Self>) -> solor::platform::SystemDragSession {
        let weak: Weak<dyn PlatformDragSession> =
            Rc::downgrade(self) as Weak<dyn PlatformDragSession>;
        solor::platform::SystemDragSession::new(self.id, weak)
    }

    pub(crate) fn icon_size(&self) -> Size {
        self.icon_size.get()
    }

    pub(crate) fn icon_hotspot(&self) -> Origin {
        self.icon_hotspot.get()
    }

    pub(crate) fn icon_visible(&self) -> bool {
        self.icon_visible.get()
    }

    pub(crate) fn take_icon_dirty(&self) -> bool {
        self.icon_dirty.replace(false)
    }

    pub(crate) fn cancel_requested(&self) -> bool {
        self.cancel_requested.get()
    }

    fn mark_revisit(&self) {
        self.revisit.set(true);
        (self.on_wake)();
    }
}

impl PlatformDragSession for MacDragSession {
    fn id(&self) -> SystemDragId {
        self.id
    }

    fn is_active(&self) -> bool {
        self.active.get()
    }

    fn update_icon(&self, size: Size, hotspot: Origin) -> std::io::Result<()> {
        if !self.active.get() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "drag session ended",
            ));
        }
        if self.icon_size.get() != size || self.icon_hotspot.get() != hotspot {
            self.icon_size.set(size);
            self.icon_hotspot.set(hotspot);
            self.icon_dirty.set(true);
            self.mark_revisit();
        }
        Ok(())
    }

    fn set_icon_visible(&self, visible: bool) -> std::io::Result<()> {
        if !self.active.get() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "drag session ended",
            ));
        }
        if self.icon_visible.replace(visible) != visible {
            self.icon_dirty.set(true);
            self.mark_revisit();
        }
        Ok(())
    }

    fn request_icon_redraw(&self) {
        if self.active.get() {
            self.icon_dirty.set(true);
            self.mark_revisit();
        }
    }

    fn cancel(&self) {
        if self.active.get() {
            self.cancel_requested.set(true);
            self.mark_revisit();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragOperationMode {
    InternalWithinApplication,
    ExternalFileCopy,
}

pub(crate) struct DragSourceIvars {
    drag_id: Cell<SystemDragId>,
    mode: Cell<DragOperationMode>,
    on_moved: RefCell<Option<DragMovedCallback>>,
    on_ended: RefCell<Option<DragEndedCallback>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DragSourceIvars]
    pub(crate) struct SolorDragSource;

    unsafe impl NSObjectProtocol for SolorDragSource {}

    unsafe impl NSDraggingSource for SolorDragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_session_source_operation_mask_for_dragging_context(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            match self.ivars().mode.get() {
                DragOperationMode::InternalWithinApplication => {
                    if context == NSDraggingContext::WithinApplication {
                        NSDragOperation::Move
                    } else {
                        NSDragOperation::None
                    }
                }
                DragOperationMode::ExternalFileCopy => NSDragOperation::Copy,
            }
        }

        #[unsafe(method(draggingSession:movedToPoint:))]
        fn dragging_session_moved_to_point(
            &self,
            _session: &NSDraggingSession,
            _screen_point: NSPoint,
        ) {
            let cb = self.ivars().on_moved.borrow().clone();
            if let Some(cb) = cb {
                cb();
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_session_ended_at_point_operation(
            &self,
            _session: &NSDraggingSession,
            _screen_point: NSPoint,
            operation: NSDragOperation,
        ) {
            let mtm = MainThreadMarker::from(self);
            let ended_by_escape = NSApplication::sharedApplication(mtm)
                .currentEvent()
                .is_some_and(|event| {
                    event.r#type() == NSEventType::KeyDown && event.keyCode() == 53
                });
            let id = self.ivars().drag_id.get();
            let cb = self.ivars().on_ended.borrow().clone();
            if let Some(cb) = cb {
                cb(id, operation, ended_by_escape);
            }
        }
    }
);

impl SolorDragSource {
    pub(crate) fn new(
        drag_id: SystemDragId,
        on_moved: DragMovedCallback,
        on_ended: DragEndedCallback,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        Self::with_mode(
            drag_id,
            DragOperationMode::InternalWithinApplication,
            on_moved,
            on_ended,
            mtm,
        )
    }

    pub(crate) fn new_file_copy(
        on_ended: DragEndedCallback,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        Self::with_mode(
            SystemDragId::new(0),
            DragOperationMode::ExternalFileCopy,
            Rc::new(|| {}),
            on_ended,
            mtm,
        )
    }

    fn with_mode(
        drag_id: SystemDragId,
        mode: DragOperationMode,
        on_moved: DragMovedCallback,
        on_ended: DragEndedCallback,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let allocated = mtm.alloc::<Self>().set_ivars(DragSourceIvars {
            drag_id: Cell::new(drag_id),
            mode: Cell::new(mode),
            on_moved: RefCell::new(Some(on_moved)),
            on_ended: RefCell::new(Some(on_ended)),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated `SolorDragSource`.
        unsafe {
            msg_send![super(allocated), init]
        }
    }

    pub(crate) fn clear_handlers(&self) {
        *self.ivars().on_moved.borrow_mut() = None;
        *self.ivars().on_ended.borrow_mut() = None;
    }
}

pub(crate) fn is_pointer_drag_event(event: &NSEvent) -> bool {
    matches!(
        event.r#type(),
        NSEventType::LeftMouseDown
            | NSEventType::LeftMouseDragged
            | NSEventType::RightMouseDown
            | NSEventType::RightMouseDragged
            | NSEventType::OtherMouseDown
            | NSEventType::OtherMouseDragged
    )
}

pub(crate) fn build_file_drag_items(
    paths: &[std::path::PathBuf],
    pointer_view: NSPoint,
) -> Result<Retained<NSArray<NSDraggingItem>>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let mut items = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        let Some(path_str) = path.to_str() else {
            anyhow::bail!("file path is not valid UTF-8");
        };
        let ns_path = NSString::from_str(path_str);
        let file_url = NSURL::fileURLWithPath(&ns_path);
        let url_string = file_url
            .absoluteString()
            .ok_or_else(|| anyhow::anyhow!("could not construct file URL"))?;

        let pasteboard_item = NSPasteboardItem::new();
        #[allow(unsafe_code)]
        // SAFETY: `NSPasteboardTypeFileURL` is an immutable AppKit constant.
        let ok = unsafe { pasteboard_item.setString_forType(&url_string, NSPasteboardTypeFileURL) };
        ensure!(ok, "could not write file URL to drag pasteboard item");

        let icon = workspace.iconForFile(&ns_path);
        let icon_size = Size {
            width: px(32.0),
            height: px(32.0),
        };
        icon.setSize(NSSize::new(32.0, 32.0));
        let offset = (index as f64) * 6.0;
        let frame = drag_frame_in_view(
            NSPoint::new(pointer_view.x + offset, pointer_view.y - offset),
            icon_size,
            Origin {
                x: px(16.0),
                y: px(16.0),
            },
        );
        let dragging_item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::from_ref(&*pasteboard_item),
        );
        let contents: &AnyObject = &icon;
        #[allow(unsafe_code)]
        // SAFETY: `contents` is a retained `NSImage` valid for setting the dragging item image.
        unsafe {
            dragging_item.setDraggingFrame_contents(frame, Some(contents));
        }
        items.push(dragging_item);
    }
    let refs: Vec<&NSDraggingItem> = items.iter().map(|item| &**item).collect();
    Ok(NSArray::from_slice(&refs))
}

pub(crate) struct PendingSystemDrag {
    pub(crate) id: SystemDragId,
    pub(crate) source: WindowHandle,
    pub(crate) options: SystemDragOptions,
    pub(crate) trigger_event: Retained<NSEvent>,
    pub(crate) icon: Option<Box<dyn WindowHandler<Rgba8>>>,
    pub(crate) session: Rc<MacDragSession>,
    pub(crate) on_end: DragEndCallback,
}

pub(crate) struct ActiveNativeDrag {
    pub(crate) id: SystemDragId,
    pub(crate) source_handle: WindowHandle,
    pub(crate) source_record: Weak<RefCell<WindowRecord>>,
    pub(crate) hidden_source: bool,
    pub(crate) ns_session: Retained<NSDraggingSession>,
    pub(crate) ns_source: Retained<SolorDragSource>,
    pub(crate) icon: Option<Box<dyn WindowHandler<Rgba8>>>,
    pub(crate) scale: RasterScale,
    pub(crate) session: Rc<MacDragSession>,
    pub(crate) hovered_target: Option<Weak<RefCell<WindowRecord>>>,
    pub(crate) last_target_accepted: bool,
    pub(crate) dropped_target: Option<(WindowHandle, Origin)>,
    pub(crate) on_end: Option<DragEndCallback>,
}

pub(crate) fn transparent_placeholder_image() -> Result<Retained<NSImage>> {
    let size = DeviceSize {
        width: 1,
        height: 1,
    };
    let cg_image =
        crate::buffer::create_cg_image(&[0, 0, 0, 0], size, WindowBackground::Transparent)?;
    Ok(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &cg_image,
        NSSize::new(1.0, 1.0),
    ))
}

pub(crate) fn render_drag_icon_image(
    icon: Option<&mut Box<dyn WindowHandler<Rgba8>>>,
    size: Size,
    scale: RasterScale,
    visible: bool,
) -> Result<Retained<NSImage>> {
    let Some(view) = icon.filter(|_| visible) else {
        return transparent_placeholder_image();
    };
    let physical = scale.buffer_size(size)?;
    let cg_image = {
        let frame = view.frame(size, scale)?;
        crate::buffer::create_cg_image(frame.rgba, physical, WindowBackground::Transparent)?
    };
    view.frame_submitted()?;
    Ok(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &cg_image,
        NSSize::new(
            f64::from(size.width).max(1.0),
            f64::from(size.height).max(1.0),
        ),
    ))
}

pub(crate) fn update_session_icon_image(
    ns_session: &NSDraggingSession,
    source_view: &NSView,
    image: &NSImage,
    size: Size,
    hotspot: Origin,
) {
    let Some(window) = source_view.window() else {
        return;
    };
    let win_point = window.convertPointFromScreen(NSEvent::mouseLocation());
    let view_point = source_view.convertPoint_fromView(win_point, None);
    let frame = drag_frame_in_view(view_point, size, hotspot);

    let classes: Retained<NSArray<AnyClass>> =
        NSArray::from_slice(&[objc2::class!(NSPasteboardItem)]);
    let options: Retained<NSDictionary<NSPasteboardReadingOptionKey, AnyObject>> =
        NSDictionary::new();
    let contents: &AnyObject = image;
    let block = StackBlock::new(
        |item: NonNull<NSDraggingItem>, _index: NSInteger, _stop: NonNull<Bool>| {
            #[allow(unsafe_code)]
            // SAFETY: AppKit passes a valid `NSDraggingItem` during synchronous enumeration and
            // copies/retains `image` as the `NSDraggingItem` contents.
            unsafe {
                item.as_ref()
                    .setDraggingFrame_contents(frame, Some(contents));
            }
        },
    );
    #[allow(unsafe_code)]
    // SAFETY: `classes` contains `NSPasteboardItem` class object matching `enumerateDraggingItemsWithOptions`.
    unsafe {
        ns_session.enumerateDraggingItemsWithOptions_forView_classes_searchOptions_usingBlock(
            NSDraggingItemEnumerationOptions::empty(),
            Some(source_view),
            &classes,
            &options,
            &block,
        );
    }
}

#[cfg(test)]
#[path = "../tests/unit/drag.rs"]
mod tests;
