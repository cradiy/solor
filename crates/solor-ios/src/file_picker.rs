//! Native iOS / iPadOS file, directory, and export pickers via `UIDocumentPickerViewController`.
use crate::app::active_view_controller_and_view;
use anyhow::{Context as _, Result};
use futures_channel::oneshot;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::ProtocolObject,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};
use objc2_uniform_type_identifiers::UTType;
use solor::platform::{FilePickerOptions, PickerOptions};
use std::{cell::RefCell, path::PathBuf};

struct DelegateIvars {
    sender: RefCell<Option<oneshot::Sender<Vec<PathBuf>>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct SolorDocumentPickerDelegate;

    unsafe impl NSObjectProtocol for SolorDocumentPickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for SolorDocumentPickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick_documents(
            &self,
            _controller: &UIDocumentPickerViewController,
            urls: &NSArray<NSURL>,
        ) {
            let mut paths = Vec::with_capacity(urls.count());
            for url in urls.iter() {
                if let Some(path) = url.path() {
                    paths.push(PathBuf::from(path.to_string()));
                }
            }
            if let Some(tx) = self.ivars().sender.borrow_mut().take() {
                let _ = tx.send(paths);
            }
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn was_cancelled(&self, _controller: &UIDocumentPickerViewController) {
            if let Some(tx) = self.ivars().sender.borrow_mut().take() {
                let _ = tx.send(Vec::new());
            }
        }
    }
);

impl SolorDocumentPickerDelegate {
    fn new(sender: oneshot::Sender<Vec<PathBuf>>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DelegateIvars {
            sender: RefCell::new(Some(sender)),
        });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a fresh `SolorDocumentPickerDelegate`.
        unsafe {
            msg_send![super(this), init]
        }
    }
}

fn content_types_for_filters(options: &FilePickerOptions) -> Retained<NSArray<UTType>> {
    let mut types: Vec<Retained<UTType>> = Vec::new();
    for filter in &options.filters {
        for ext in &filter.extensions {
            let cleaned = ext.trim_start_matches('.');
            if !cleaned.is_empty()
                && let Some(ut) = UTType::typeWithFilenameExtension(&NSString::from_str(cleaned))
            {
                types.push(ut);
            }
        }
    }
    if types.is_empty()
        && let Some(item) = UTType::typeWithIdentifier(&NSString::from_str("public.item"))
    {
        types.push(item);
    }
    let refs: Vec<&UTType> = types.iter().map(|t| &**t).collect();
    NSArray::from_slice(&refs)
}

/// Presents `UIDocumentPickerViewController` to pick one or more files.
pub async fn select_files(
    options: FilePickerOptions,
    multiple: bool,
    as_copy: bool,
) -> Result<Vec<PathBuf>> {
    options.validate()?;
    let mtm =
        MainThreadMarker::new().context("file selection must be invoked on the main UI thread")?;
    let (vc, _view) = active_view_controller_and_view()
        .context("no active iOS view controller to present document picker")?;

    let content_types = content_types_for_filters(&options);
    let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(
        mtm.alloc(),
        &content_types,
        as_copy,
    );
    picker.setAllowsMultipleSelection(multiple);

    let (tx, rx) = oneshot::channel();
    let delegate = SolorDocumentPickerDelegate::new(tx, mtm);
    let proto: &ProtocolObject<dyn UIDocumentPickerDelegate> = ProtocolObject::from_ref(&*delegate);
    picker.setDelegate(Some(proto));

    vc.presentViewController_animated_completion(&picker, true, None);
    let paths = rx.await.unwrap_or_default();
    drop(delegate);
    Ok(paths)
}

/// Presents `UIDocumentPickerViewController` to select a folder.
pub async fn select_directory(options: PickerOptions) -> Result<Option<PathBuf>> {
    options.validate()?;
    let mtm = MainThreadMarker::new()
        .context("directory selection must be invoked on the main UI thread")?;
    let (vc, _view) = active_view_controller_and_view()
        .context("no active iOS view controller to present folder picker")?;

    let folder = UTType::typeWithIdentifier(&NSString::from_str("public.folder"))
        .context("could not resolve public.folder UTType")?;
    let content_types = NSArray::from_slice(&[&*folder]);
    let picker =
        UIDocumentPickerViewController::initForOpeningContentTypes(mtm.alloc(), &content_types);
    picker.setAllowsMultipleSelection(false);

    let (tx, rx) = oneshot::channel();
    let delegate = SolorDocumentPickerDelegate::new(tx, mtm);
    let proto: &ProtocolObject<dyn UIDocumentPickerDelegate> = ProtocolObject::from_ref(&*delegate);
    picker.setDelegate(Some(proto));

    vc.presentViewController_animated_completion(&picker, true, None);
    let mut paths = rx.await.unwrap_or_default();
    drop(delegate);
    Ok(paths.pop())
}

/// Exports bytes via `UIDocumentPickerViewController::initForExportingURLs:asCopy:`.
/// Returns `true` when the user completes export, or `false` if cancelled.
pub async fn export_file(suggested_name: &str, contents: Vec<u8>) -> Result<bool> {
    let mtm =
        MainThreadMarker::new().context("file export must be invoked on the main UI thread")?;
    let (vc, _view) = active_view_controller_and_view()
        .context("no active iOS view controller to present export picker")?;

    let staging_dir = std::env::temp_dir().join(format!(
        "solor-export-{}",
        solor::Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&staging_dir)?;
    let staged_path = staging_dir.join(suggested_name);
    std::fs::write(&staged_path, contents)?;

    let url = NSURL::from_file_path(&staged_path).context("invalid staging file path")?;
    let urls = NSArray::from_slice(&[&*url]);
    let picker =
        UIDocumentPickerViewController::initForExportingURLs_asCopy(mtm.alloc(), &urls, true);

    let (tx, rx) = oneshot::channel();
    let delegate = SolorDocumentPickerDelegate::new(tx, mtm);
    let proto: &ProtocolObject<dyn UIDocumentPickerDelegate> = ProtocolObject::from_ref(&*delegate);
    picker.setDelegate(Some(proto));

    vc.presentViewController_animated_completion(&picker, true, None);
    let picked = rx.await.unwrap_or_default();
    drop(delegate);
    let _ = std::fs::remove_file(&staged_path);
    let _ = std::fs::remove_dir(&staging_dir);
    Ok(!picked.is_empty())
}
