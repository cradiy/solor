//! System share sheet (`UIActivityViewController`) and file preview/open-in
//! (`UIDocumentInteractionController`) integration for iOS / iPadOS.
use crate::app::{active_view_controller_and_view, present_modal_when_ready};
use anyhow::{Context as _, Result, ensure};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{
    UIActivityViewController, UIDocumentInteractionController,
    UIDocumentInteractionControllerDelegate, UIPopoverArrowDirection, UIViewController,
};
use std::{
    cell::RefCell,
    io::{Error, ErrorKind},
    path::{Path, PathBuf},
};

/// Presents the native iOS / iPadOS share sheet (`UIActivityViewController`) for text and files.
pub async fn share(
    _title: Option<String>,
    text: Option<String>,
    files: Vec<PathBuf>,
) -> Result<()> {
    let mtm = MainThreadMarker::new().context("sharing must be invoked on the main UI thread")?;
    ensure!(
        text.as_ref().is_some_and(|t| !t.is_empty()) || !files.is_empty(),
        "share requires text or at least one file"
    );
    let (vc, view) = active_view_controller_and_view()
        .context("no active iOS view controller to present share sheet")?;

    let mut owned_items: Vec<Retained<AnyObject>> = Vec::new();
    if let Some(text) = text
        && !text.is_empty()
    {
        let ns_text = NSString::from_str(&text);
        owned_items.push(Retained::into_super(Retained::into_super(ns_text)));
    }
    for path in files {
        let abs = std::path::absolute(&path)?;
        let url = NSURL::from_file_path(&abs).context("invalid local file path to share")?;
        owned_items.push(Retained::into_super(Retained::into_super(url)));
    }
    let refs: Vec<&AnyObject> = owned_items.iter().map(|obj| &**obj).collect();
    let activity_items = NSArray::from_slice(&refs);

    #[allow(unsafe_code)]
    // SAFETY: `activity_items` contains valid `NSString` and `NSURL` objects on the main thread.
    let controller = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            mtm.alloc(),
            &activity_items,
            None,
        )
    };

    // Configure popover anchor for iPad so UIKit never raises an invalid popover exception.
    if let Some(popover) = controller.popoverPresentationController() {
        let bounds = view.bounds();
        let center_rect = CGRect::new(
            CGPoint::new(bounds.size.width * 0.5, bounds.size.height * 0.5),
            CGSize::new(1.0, 1.0),
        );
        popover.setSourceView(Some(&view));
        popover.setSourceRect(center_rect);
        popover.setPermittedArrowDirections(UIPopoverArrowDirection::empty());
    }

    present_modal_when_ready(vc, Retained::into_super(controller), None, None);
    Ok(())
}

struct ActiveDocumentInteraction {
    _delegate: Retained<DocumentInteractionDelegate>,
    _controller: Retained<UIDocumentInteractionController>,
}

thread_local! {
    static ACTIVE_DOCUMENT_INTERACTION: RefCell<Option<ActiveDocumentInteraction>> =
        const { RefCell::new(None) };
}

struct DelegateIvars {
    vc: Retained<UIViewController>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct DocumentInteractionDelegate;

    unsafe impl NSObjectProtocol for DocumentInteractionDelegate {}

    unsafe impl UIDocumentInteractionControllerDelegate for DocumentInteractionDelegate {
        #[unsafe(method_id(documentInteractionControllerViewControllerForPreview:))]
        fn view_controller_for_preview(
            &self,
            _controller: &UIDocumentInteractionController,
        ) -> Retained<UIViewController> {
            self.ivars().vc.clone()
        }

        #[unsafe(method(documentInteractionControllerDidEndPreview:))]
        fn did_end_preview(&self, _controller: &UIDocumentInteractionController) {
            clear_active_document_interaction();
        }

        #[unsafe(method(documentInteractionControllerDidDismissOpenInMenu:))]
        fn did_dismiss_open_in_menu(&self, _controller: &UIDocumentInteractionController) {
            clear_active_document_interaction();
        }

        #[unsafe(method(documentInteractionControllerDidDismissOptionsMenu:))]
        fn did_dismiss_options_menu(&self, _controller: &UIDocumentInteractionController) {
            clear_active_document_interaction();
        }
    }
);

impl DocumentInteractionDelegate {
    fn new(vc: Retained<UIViewController>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DelegateIvars { vc });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a freshly allocated delegate on the main thread.
        unsafe {
            msg_send![super(this), init]
        }
    }
}

fn clear_active_document_interaction() {
    ACTIVE_DOCUMENT_INTERACTION.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Opens a local file with iOS Quick Look preview or the system Open-In sheet via
/// `UIDocumentInteractionController`.
pub async fn open_file_with_system(path: &Path) -> Result<()> {
    let mtm = MainThreadMarker::new()
        .context("opening files with the system must be invoked on the main UI thread")?;
    let abs = std::path::absolute(path)?;
    if !abs.exists() {
        return Err(Error::new(
            ErrorKind::NotFound,
            format!("file not found: {}", abs.display()),
        )
        .into());
    }
    let url = NSURL::from_file_path(&abs).context("invalid local file path to open")?;
    let (vc, view) = active_view_controller_and_view()
        .context("no active iOS view controller to present document interaction")?;

    let controller = UIDocumentInteractionController::interactionControllerWithURL(&url, mtm);
    let delegate = DocumentInteractionDelegate::new(vc, mtm);
    controller.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let bounds = view.bounds();
    let center_rect = CGRect::new(
        CGPoint::new(bounds.size.width * 0.5, bounds.size.height * 0.5),
        CGSize::new(1.0, 1.0),
    );
    let presented = controller.presentPreviewAnimated(true)
        || controller.presentOpenInMenuFromRect_inView_animated(center_rect, &view, true)
        || controller.presentOptionsMenuFromRect_inView_animated(center_rect, &view, true);
    if !presented {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "no iOS preview or application handler is available for this file",
        )
        .into());
    }

    ACTIVE_DOCUMENT_INTERACTION.with(|slot| {
        *slot.borrow_mut() = Some(ActiveDocumentInteraction {
            _delegate: delegate,
            _controller: controller,
        });
    });
    Ok(())
}
