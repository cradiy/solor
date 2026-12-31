//! System share sheet integration via `UIActivityViewController`.
use crate::app::active_view_controller_and_view;
use anyhow::{Context as _, Result, ensure};
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_ui_kit::{UIActivityViewController, UIPopoverArrowDirection};
use std::path::PathBuf;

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

    vc.presentViewController_animated_completion(&controller, true, None);
    Ok(())
}
