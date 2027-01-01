//! Native iOS / iPadOS file, directory, and export pickers via `UIDocumentPickerViewController`.
use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static PICK_STAGING_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_SCOPED_LEASES: usize = 64;

/// Copies a picked file or document-package directory into a unique Solor-managed staging
/// directory while preserving its original filename component.
pub(crate) fn stage_picked_item(src: &Path, staging_root: &Path) -> io::Result<PathBuf> {
    let seq = PICK_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let slot_dir = staging_root.join(format!("solor-picked-{}-{seq}", std::process::id()));
    fs::create_dir_all(&slot_dir)?;

    let raw_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .unwrap_or("picked-item");
    let safe_name: String = raw_name
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | '\0' => '_',
            _ => ch,
        })
        .collect();
    let dst = slot_dir.join(if safe_name.is_empty() {
        "picked-item"
    } else {
        &safe_name
    });

    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        copy_directory_bundle(src, &dst)?;
    } else {
        fs::copy(src, &dst)?;
    }
    Ok(dst)
}

fn copy_directory_bundle(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let child_dst = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_directory_bundle(&entry.path(), &child_dst)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), child_dst)?;
        }
    }
    Ok(())
}

/// Bounded LRU table of active security-scoped resource leases for in-place file/folder access.
pub(crate) struct ScopedLeaseRing<U> {
    capacity: usize,
    entries: VecDeque<(PathBuf, U)>,
}

impl<U> ScopedLeaseRing<U> {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: VecDeque::with_capacity(cap),
        }
    }

    /// Retains `handle` for `path`, deduplicating existing entries and evicting the oldest entry
    /// via `release` when full. Returns `true` if `handle` was stored, or `false` if `path` was
    /// already active (in which case `release` is called on the duplicate `handle`).
    pub(crate) fn retain(&mut self, path: PathBuf, handle: U, mut release: impl FnMut(U)) -> bool {
        if let Some(idx) = self.entries.iter().position(|(p, _)| *p == path) {
            if let Some(existing) = self.entries.remove(idx) {
                self.entries.push_back(existing);
            }
            release(handle);
            return false;
        }
        while self.entries.len() >= self.capacity {
            if let Some((_, evicted)) = self.entries.pop_front() {
                release(evicted);
            }
        }
        self.entries.push_back((path, handle));
        true
    }
}

#[cfg(target_os = "ios")]
pub use native::{export_file, select_directory, select_files};

#[cfg(target_os = "ios")]
mod native {
    use super::{MAX_SCOPED_LEASES, ScopedLeaseRing, stage_picked_item};
    use crate::app::{active_view_controller_and_view, present_modal_when_ready};
    use anyhow::{Context as _, Result};
    use futures_channel::oneshot;
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
        runtime::ProtocolObject,
    };
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
    use objc2_ui_kit::{
        UIDocumentPickerDelegate, UIDocumentPickerViewController, UIViewController,
    };
    use objc2_uniform_type_identifiers::UTType;
    use solor::platform::{FilePickerOptions, PickerOptions};
    use std::{
        cell::{Cell, RefCell},
        path::PathBuf,
        rc::Rc,
        sync::atomic::{AtomicU64, Ordering},
    };

    static EXPORT_STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        static SCOPED_LEASES: RefCell<ScopedLeaseRing<(Retained<NSURL>, bool)>> =
            RefCell::new(ScopedLeaseRing::with_capacity(MAX_SCOPED_LEASES));
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PickAccessMode {
        /// Stage an owned copy in `temp_dir()` and immediately stop security-scoped access.
        StageCopy,
        /// Retain a bounded security-scoped `NSURL` lease for in-place read/write or folder listing.
        InPlaceScoped,
        /// Return picked URLs without staging or retaining security-scoped resources (export mode).
        ExportStatus,
    }

    fn start_security_scope(url: &NSURL) -> bool {
        #[allow(unsafe_code)]
        // SAFETY: `url` is a live `NSURL` delivered on the main thread by `UIDocumentPickerDelegate`.
        unsafe {
            msg_send![url, startAccessingSecurityScopedResource]
        }
    }

    fn stop_security_scope(url: &NSURL) {
        #[allow(unsafe_code)]
        // SAFETY: Balances a prior `startAccessingSecurityScopedResource` returning `true` on `url`.
        unsafe {
            let _: () = msg_send![url, stopAccessingSecurityScopedResource];
        }
    }

    struct SecurityScopeGuard<'a> {
        url: &'a NSURL,
        active: bool,
    }

    impl<'a> SecurityScopeGuard<'a> {
        fn enter(url: &'a NSURL) -> Self {
            Self {
                url,
                active: start_security_scope(url),
            }
        }
    }

    impl Drop for SecurityScopeGuard<'_> {
        fn drop(&mut self) {
            if self.active {
                stop_security_scope(self.url);
            }
        }
    }

    struct DelegateIvars {
        sender: RefCell<Option<oneshot::Sender<Vec<PathBuf>>>>,
        mode: PickAccessMode,
    }

    impl DelegateIvars {
        fn complete(&self, paths: Vec<PathBuf>) {
            if let Some(tx) = self.sender.borrow_mut().take() {
                let _ = tx.send(paths);
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = DelegateIvars]
        #[name = "SolorDocumentPickerDelegate"]
        struct SolorDocumentPickerDelegate;

        unsafe impl NSObjectProtocol for SolorDocumentPickerDelegate {}

        unsafe impl UIDocumentPickerDelegate for SolorDocumentPickerDelegate {
            #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
            fn did_pick_documents(
                &self,
                _controller: &UIDocumentPickerViewController,
                urls: &NSArray<NSURL>,
            ) {
                let mode = self.ivars().mode;
                let temp_root = std::env::temp_dir();
                let mut paths = Vec::with_capacity(urls.count());

                for url in urls.iter() {
                    match mode {
                        PickAccessMode::StageCopy => {
                            let _scope = SecurityScopeGuard::enter(&url);
                            let Some(ns_path) = url.path() else {
                                continue;
                            };
                            let src = PathBuf::from(ns_path.to_string());
                            match stage_picked_item(&src, &temp_root) {
                                Ok(staged) => paths.push(staged),
                                Err(err) => {
                                    log::warn!(
                                        "Could not stage picked iOS document {}: {err:#}",
                                        src.display()
                                    );
                                }
                            }
                        }
                        PickAccessMode::InPlaceScoped => {
                            let active = start_security_scope(&url);
                            let Some(ns_path) = url.path() else {
                                if active {
                                    stop_security_scope(&url);
                                }
                                continue;
                            };
                            let path = PathBuf::from(ns_path.to_string());
                            SCOPED_LEASES.with(|ring| {
                                ring.borrow_mut().retain(
                                    path.clone(),
                                    (url.clone(), active),
                                    |(old_url, was_active)| {
                                        if was_active {
                                            stop_security_scope(&old_url);
                                        }
                                    },
                                );
                            });
                            paths.push(path);
                        }
                        PickAccessMode::ExportStatus => {
                            if let Some(ns_path) = url.path() {
                                paths.push(PathBuf::from(ns_path.to_string()));
                            }
                        }
                    }
                }
                self.ivars().complete(paths);
            }

            #[unsafe(method(documentPickerWasCancelled:))]
            fn was_cancelled(&self, _controller: &UIDocumentPickerViewController) {
                self.ivars().complete(Vec::new());
            }
        }
    );

    impl SolorDocumentPickerDelegate {
        fn new(
            sender: oneshot::Sender<Vec<PathBuf>>,
            mode: PickAccessMode,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(DelegateIvars {
                sender: RefCell::new(Some(sender)),
                mode,
            });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a fresh `SolorDocumentPickerDelegate`.
            unsafe {
                msg_send![super(this), init]
            }
        }

        fn finish_empty(&self) {
            self.ivars().complete(Vec::new());
        }
    }

    struct PickerFutureGuard {
        picker: Retained<UIViewController>,
        cancelled: Rc<Cell<bool>>,
        completed: bool,
    }

    impl Drop for PickerFutureGuard {
        fn drop(&mut self) {
            if self.completed {
                return;
            }
            self.cancelled.set(true);
            if self.picker.presentingViewController().is_some() && !self.picker.isBeingDismissed() {
                self.picker
                    .dismissViewControllerAnimated_completion(false, None);
            }
        }
    }

    async fn run_document_picker(
        root_vc: Retained<UIViewController>,
        picker: Retained<UIDocumentPickerViewController>,
        mode: PickAccessMode,
        mtm: MainThreadMarker,
    ) -> Vec<PathBuf> {
        let (tx, rx) = oneshot::channel();
        let delegate = SolorDocumentPickerDelegate::new(tx, mode, mtm);
        let picker_proto: &ProtocolObject<dyn UIDocumentPickerDelegate> =
            ProtocolObject::from_ref(&*delegate);
        picker.setDelegate(Some(picker_proto));

        // Do not replace `picker.presentationController().delegate`: `UIDocumentPickerViewController`
        // installs itself as its own adaptive presentation delegate and forwards swipe-to-dismiss
        // to `documentPickerWasCancelled:`.
        let modal_vc: Retained<UIViewController> = Retained::into_super(picker);

        let cancelled = Rc::new(Cell::new(false));
        let mut guard = PickerFutureGuard {
            picker: modal_vc.clone(),
            cancelled: Rc::clone(&cancelled),
            completed: false,
        };

        let delegate_on_abort = delegate.clone();
        present_modal_when_ready(
            root_vc,
            modal_vc,
            Some(cancelled),
            Some(Rc::new(move || {
                delegate_on_abort.finish_empty();
            })),
        );

        let paths = rx.await.unwrap_or_default();
        guard.completed = true;
        drop(guard);
        drop(delegate);
        paths
    }

    fn content_types_for_filters(options: &FilePickerOptions) -> Retained<NSArray<UTType>> {
        let mut types: Vec<Retained<UTType>> = Vec::new();
        for filter in &options.filters {
            for ext in &filter.extensions {
                let cleaned = ext.trim_start_matches('.');
                if !cleaned.is_empty()
                    && let Some(ut) =
                        UTType::typeWithFilenameExtension(&NSString::from_str(cleaned))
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
        let mtm = MainThreadMarker::new()
            .context("file selection must be invoked on the main UI thread")?;
        let (vc, _view) = active_view_controller_and_view()
            .context("no active iOS view controller to present document picker")?;

        let content_types = content_types_for_filters(&options);
        // Open with security-scoped URLs and stage our own copy when `as_copy` is requested;
        // UIKit's `asCopy: true` cross-process `NSFileCoordinator` `-Inbox` copy can block for 60s
        // when FrontBoard suspends `DocumentManagerUICore.Service` immediately after dismissal.
        let picker =
            UIDocumentPickerViewController::initForOpeningContentTypes(mtm.alloc(), &content_types);
        picker.setAllowsMultipleSelection(multiple);

        let mode = if as_copy {
            PickAccessMode::StageCopy
        } else {
            PickAccessMode::InPlaceScoped
        };
        Ok(run_document_picker(vc, picker, mode, mtm).await)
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

        let mut paths = run_document_picker(vc, picker, PickAccessMode::InPlaceScoped, mtm).await;
        Ok(paths.pop())
    }

    /// Exports bytes via `UIDocumentPickerViewController::initForExportingURLs:asCopy:`.
    /// Returns `true` when the user completes export, or `false` if cancelled.
    pub async fn export_file(suggested_name: &str, contents: Vec<u8>) -> Result<bool> {
        let mtm =
            MainThreadMarker::new().context("file export must be invoked on the main UI thread")?;
        let (vc, _view) = active_view_controller_and_view()
            .context("no active iOS view controller to present export picker")?;

        let seq = EXPORT_STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
        let staging_dir =
            std::env::temp_dir().join(format!("solor-export-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&staging_dir)?;
        let staged_path = staging_dir.join(suggested_name);
        std::fs::write(&staged_path, contents)?;

        let url = match NSURL::from_file_path(&staged_path).context("invalid staging file path") {
            Ok(url) => url,
            Err(err) => {
                let _ = std::fs::remove_file(&staged_path);
                let _ = std::fs::remove_dir(&staging_dir);
                return Err(err);
            }
        };
        let urls = NSArray::from_slice(&[&*url]);
        let picker =
            UIDocumentPickerViewController::initForExportingURLs_asCopy(mtm.alloc(), &urls, true);

        let picked = run_document_picker(vc, picker, PickAccessMode::ExportStatus, mtm).await;
        let _ = std::fs::remove_file(&staged_path);
        let _ = std::fs::remove_dir(&staging_dir);
        Ok(!picked.is_empty())
    }
}

#[cfg(test)]
#[path = "../tests/unit/file_picker.rs"]
mod tests;
