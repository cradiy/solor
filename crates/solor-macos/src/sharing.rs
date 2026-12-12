use std::{
    cell::{Cell, RefCell},
    io::{Error, ErrorKind},
    path::PathBuf,
    rc::Rc,
};

use anyhow::{Context, Result};
use futures_channel::oneshot;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class,
    rc::Retained,
    runtime::{AnyObject, NSObject, ProtocolObject},
};
use objc2_app_kit::{
    NSApplication, NSSharingService, NSSharingServicePicker, NSSharingServicePickerDelegate,
};
use objc2_foundation::{
    NSArray, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL,
};

#[derive(Debug)]
pub(crate) struct SharePayload {
    pub(crate) title: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) files: Vec<PathBuf>,
}

pub(crate) fn validate_share_payload(
    title: Option<String>,
    text: Option<String>,
    files: Vec<PathBuf>,
) -> Result<SharePayload> {
    let title = title.filter(|value| !value.is_empty());
    let text = text.filter(|value| !value.is_empty());
    if text.is_none() && files.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "a share requires text or files").into());
    }
    for path in &files {
        if !path.is_absolute() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "expected an absolute file path for sharing",
            )
            .into());
        }
    }
    Ok(SharePayload { title, text, files })
}

pub(crate) fn share_anchor_rect(mouse_in_view: Option<NSPoint>, view_bounds: NSRect) -> NSRect {
    let min_x = view_bounds.origin.x;
    let min_y = view_bounds.origin.y;
    let max_x = min_x + view_bounds.size.width.max(0.0);
    let max_y = min_y + view_bounds.size.height.max(0.0);
    let anchor = mouse_in_view
        .filter(|pt| {
            pt.x.is_finite()
                && pt.y.is_finite()
                && pt.x >= min_x
                && pt.x <= max_x
                && pt.y >= min_y
                && pt.y <= max_y
        })
        .unwrap_or_else(|| {
            NSPoint::new(
                min_x + view_bounds.size.width.max(0.0) * 0.5,
                min_y + view_bounds.size.height.max(0.0) * 0.5,
            )
        });
    let clamped_x = anchor.x.clamp(min_x, (max_x - 1.0).max(min_x));
    let clamped_y = anchor.y.clamp(min_y, (max_y - 1.0).max(min_y));
    NSRect::new(NSPoint::new(clamped_x, clamped_y), NSSize::new(1.0, 1.0))
}

struct SharingDelegateIvars {
    title: Option<String>,
    sender: RefCell<Option<oneshot::Sender<Result<()>>>>,
    completed: Rc<Cell<bool>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SharingDelegateIvars]
    struct SolorSharingPickerDelegate;

    unsafe impl NSObjectProtocol for SolorSharingPickerDelegate {}

    unsafe impl NSSharingServicePickerDelegate for SolorSharingPickerDelegate {
        #[unsafe(method(sharingServicePicker:didChooseSharingService:))]
        fn did_choose_sharing_service(
            &self,
            _picker: &NSSharingServicePicker,
            service: Option<&NSSharingService>,
        ) {
            self.ivars().completed.set(true);
            let result = match service {
                Some(svc) => {
                    if let Some(title) = &self.ivars().title {
                        svc.setSubject(Some(&NSString::from_str(title)));
                    }
                    Ok(())
                }
                None => Err(Error::new(ErrorKind::Interrupted, "share cancelled").into()),
            };
            if let Some(sender) = self.ivars().sender.borrow_mut().take() {
                let _ = sender.send(result);
            }
        }
    }
);

impl SolorSharingPickerDelegate {
    fn new(
        mtm: MainThreadMarker,
        title: Option<String>,
        sender: oneshot::Sender<Result<()>>,
        completed: Rc<Cell<bool>>,
    ) -> Retained<Self> {
        let allocated = mtm.alloc::<Self>().set_ivars(SharingDelegateIvars {
            title,
            sender: RefCell::new(Some(sender)),
            completed,
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes the newly allocated delegate with valid ivars.
        unsafe {
            objc2::msg_send![super(allocated), init]
        }
    }
}

struct PendingSharePicker {
    picker: Retained<NSSharingServicePicker>,
    _delegate: Retained<SolorSharingPickerDelegate>,
    completed: Rc<Cell<bool>>,
}

impl Drop for PendingSharePicker {
    fn drop(&mut self) {
        self.picker.setDelegate(None);
        if !self.completed.get() {
            self.picker.close();
        }
    }
}

/// Presents AppKit's `NSSharingServicePicker` for text and local files on the active window.
pub async fn share(title: Option<String>, text: Option<String>, files: Vec<PathBuf>) -> Result<()> {
    let payload = validate_share_payload(title, text, files)?;
    let mtm = MainThreadMarker::new().context("open the share picker on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    let window = app
        .keyWindow()
        .or_else(|| app.mainWindow())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::NotFound,
                "macOS sharing requires an active window",
            )
        })?;
    let content_view = window.contentView().ok_or_else(|| {
        Error::new(
            ErrorKind::NotFound,
            "macOS sharing requires an active content view",
        )
    })?;

    let mut objects: Vec<Retained<AnyObject>> =
        Vec::with_capacity(usize::from(payload.text.is_some()) + payload.files.len());
    if let Some(text) = &payload.text {
        let ns_text = NSString::from_str(text);
        objects.push((&*ns_text as &AnyObject).retain());
    }
    for path in &payload.files {
        let url = NSURL::from_file_path(path).with_context(|| {
            format!("cannot convert share path {} to a file URL", path.display())
        })?;
        objects.push((&*url as &AnyObject).retain());
    }
    let refs: Vec<&AnyObject> = objects.iter().map(|obj| &**obj).collect();
    let items = NSArray::from_slice(&refs);

    #[allow(unsafe_code)]
    // SAFETY: Every item in `items` is an `NSString` or file `NSURL`, both of which conform to
    // `NSPasteboardWriting` as required by `NSSharingServicePicker::initWithItems:`.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };

    let (tx, rx) = oneshot::channel();
    let completed = Rc::new(Cell::new(false));
    let delegate = SolorSharingPickerDelegate::new(mtm, payload.title, tx, completed.clone());
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let window_point = window.mouseLocationOutsideOfEventStream();
    let view_point = content_view.convertPoint_fromView(window_point, None);
    let anchor = share_anchor_rect(Some(view_point), content_view.bounds());
    let _guard = PendingSharePicker {
        picker: picker.clone(),
        _delegate: delegate,
        completed,
    };
    picker.showRelativeToRect_ofView_preferredEdge(anchor, &content_view, NSRectEdge::MinY);

    match rx.await {
        Ok(result) => result,
        Err(_) => Err(Error::new(ErrorKind::Interrupted, "share cancelled").into()),
    }
}

#[cfg(test)]
#[path = "../tests/unit/sharing.rs"]
mod tests;
