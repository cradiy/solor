//! External file drop support for iOS / iPadOS via `UIDropInteraction`.
use solor::NodeId;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static DROP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Tracks the currently hovered file-drop target and computes hover transition pairs.
pub(crate) struct DropHoverTracker<T = NodeId> {
    current: Option<T>,
}

impl<T> Default for DropHoverTracker<T> {
    fn default() -> Self {
        Self { current: None }
    }
}

impl<T: Copy + PartialEq> DropHoverTracker<T> {
    /// Updates the active drop target and returns `(target, hovered)` transitions to dispatch.
    pub(crate) fn update(&mut self, next: Option<T>) -> [Option<(T, bool)>; 2] {
        if self.current == next {
            return [None, None];
        }
        let leave = self.current.map(|old| (old, false));
        let enter = next.map(|new| (new, true));
        self.current = next;
        [leave, enter]
    }

    /// Returns the currently hovered drop target, if any.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn current(&self) -> Option<T> {
        self.current
    }
}

/// Sanitizes an optional suggested filename into a safe single path component.
pub(crate) fn sanitize_dropped_filename(
    suggested_name: Option<&str>,
    fallback_path: &Path,
) -> String {
    let raw = suggested_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| fallback_path.file_name().and_then(|n| n.to_str()))
        .unwrap_or("dropped-file");
    let cleaned: String = raw
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | '\0' => '_',
            _ => ch,
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "dropped-file".to_owned()
    } else {
        cleaned
    }
}

/// Copies a transient file delivered by `NSItemProvider` into a Solor-managed staging folder so
/// the dropped path remains readable after UIKit's completion callback returns.
pub(crate) fn stage_dropped_file(
    src: &Path,
    suggested_name: Option<&str>,
    staging_root: &Path,
) -> io::Result<PathBuf> {
    let seq = DROP_SEQ.fetch_add(1, Ordering::Relaxed);
    let item_dir = staging_root.join(format!("drop-{}-{seq}", std::process::id()));
    fs::create_dir_all(&item_dir)?;
    let filename = sanitize_dropped_filename(suggested_name, src);
    let dest = item_dir.join(filename);
    fs::copy(src, &dest)?;
    Ok(dest)
}

#[cfg(target_os = "ios")]
pub(crate) use native::{FileDropBridge, FileDropCallbacks};

#[cfg(target_os = "ios")]
mod native {
    use super::{DropHoverTracker, stage_dropped_file};
    use block2::RcBlock;
    use dispatch2::DispatchQueue;
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
        runtime::ProtocolObject,
    };
    use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL};
    use objc2_ui_kit::{
        UIDragDropSession, UIDropInteraction, UIDropInteractionDelegate, UIDropOperation,
        UIDropProposal, UIDropSession, UIView,
    };
    use solor::{NodeId, layout::Origin, px};
    use std::{
        cell::RefCell,
        path::PathBuf,
        ptr::NonNull,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    /// Callbacks bridging `UIDropInteraction` events to the mounted Solor window.
    pub(crate) struct FileDropCallbacks {
        pub(crate) target_at: Rc<dyn Fn(Origin) -> Option<NodeId>>,
        pub(crate) on_hover: Rc<dyn Fn(NodeId, bool)>,
        pub(crate) on_drop: Rc<dyn Fn(NodeId, Vec<PathBuf>)>,
    }

    struct DelegateIvars {
        view: Retained<UIView>,
        callbacks: FileDropCallbacks,
        hover: RefCell<DropHoverTracker>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = DelegateIvars]
        struct DropDelegate;

        unsafe impl NSObjectProtocol for DropDelegate {}

        unsafe impl UIDropInteractionDelegate for DropDelegate {
            #[unsafe(method(dropInteraction:canHandleSession:))]
            fn can_handle_session(
                &self,
                _interaction: &UIDropInteraction,
                session: &ProtocolObject<dyn UIDropSession>,
            ) -> bool {
                can_handle_drop_session(session)
            }

            #[unsafe(method_id(dropInteraction:sessionDidUpdate:))]
            fn session_did_update(
                &self,
                _interaction: &UIDropInteraction,
                session: &ProtocolObject<dyn UIDropSession>,
            ) -> Retained<UIDropProposal> {
                self.handle_session_update(session, MainThreadMarker::from(self))
            }

            #[unsafe(method(dropInteraction:sessionDidExit:))]
            fn session_did_exit(
                &self,
                _interaction: &UIDropInteraction,
                _session: &ProtocolObject<dyn UIDropSession>,
            ) {
                self.clear_hover();
            }

            #[unsafe(method(dropInteraction:sessionDidEnd:))]
            fn session_did_end(
                &self,
                _interaction: &UIDropInteraction,
                _session: &ProtocolObject<dyn UIDropSession>,
            ) {
                self.clear_hover();
            }

            #[unsafe(method(dropInteraction:performDrop:))]
            fn perform_drop(
                &self,
                _interaction: &UIDropInteraction,
                session: &ProtocolObject<dyn UIDropSession>,
            ) {
                self.handle_perform_drop(session);
            }
        }
    );

    fn can_handle_drop_session(session: &ProtocolObject<dyn UIDropSession>) -> bool {
        let items = session.items();
        let count = items.count();
        for idx in 0..count {
            let item = items.objectAtIndex(idx);
            let provider = item.itemProvider();
            if !provider.registeredTypeIdentifiers().is_empty() {
                return true;
            }
        }
        false
    }

    impl DropDelegate {
        fn new(
            view: Retained<UIView>,
            callbacks: FileDropCallbacks,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = mtm.alloc::<Self>().set_ivars(DelegateIvars {
                view,
                callbacks,
                hover: RefCell::new(DropHoverTracker::default()),
            });
            #[allow(unsafe_code)]
            // SAFETY: `NSObject::init` initializes a freshly allocated `DropDelegate`.
            unsafe {
                msg_send![super(this), init]
            }
        }

        fn update_hover(&self, next: Option<NodeId>) {
            let transitions = self.ivars().hover.borrow_mut().update(next);
            for (target, hovered) in transitions.into_iter().flatten() {
                (self.ivars().callbacks.on_hover)(target, hovered);
            }
        }

        fn clear_hover(&self) {
            self.update_hover(None);
        }

        fn handle_session_update(
            &self,
            session: &ProtocolObject<dyn UIDropSession>,
            mtm: MainThreadMarker,
        ) -> Retained<UIDropProposal> {
            let loc = session.locationInView(&self.ivars().view);
            let origin = Origin {
                x: px(if loc.x.is_finite() { loc.x as f32 } else { 0.0 }),
                y: px(if loc.y.is_finite() { loc.y as f32 } else { 0.0 }),
            };
            let target = (self.ivars().callbacks.target_at)(origin);
            self.update_hover(target);
            let operation = if target.is_some() {
                UIDropOperation::Copy
            } else {
                UIDropOperation::Cancel
            };
            UIDropProposal::initWithDropOperation(mtm.alloc(), operation)
        }

        fn handle_perform_drop(&self, session: &ProtocolObject<dyn UIDropSession>) {
            let loc = session.locationInView(&self.ivars().view);
            let origin = Origin {
                x: px(if loc.x.is_finite() { loc.x as f32 } else { 0.0 }),
                y: px(if loc.y.is_finite() { loc.y as f32 } else { 0.0 }),
            };
            let target = self
                .ivars()
                .hover
                .borrow()
                .current()
                .or_else(|| (self.ivars().callbacks.target_at)(origin));
            self.clear_hover();
            let Some(target) = target else {
                return;
            };

            let items = session.items();
            let count = items.count();
            if count == 0 {
                return;
            }

            struct DropBatch {
                remaining: usize,
                paths: Vec<PathBuf>,
            }

            let batch = Arc::new(Mutex::new(DropBatch {
                remaining: count,
                paths: Vec::with_capacity(count),
            }));
            let staging_root = std::env::temp_dir().join("solor-ios-drops");
            let deliver = self.ivars().callbacks.on_drop.clone();

            // Dispatch delivery back onto the main queue via `MainThreadBound` so `Rc` never
            // touches a worker thread.
            let deliver = Arc::new(dispatch2::MainThreadBound::new(
                deliver,
                MainThreadMarker::new().expect("performDrop runs on main thread"),
            ));

            let fallback_type = NSString::from_str("public.item");
            for idx in 0..count {
                let item = items.objectAtIndex(idx);
                let provider = item.itemProvider();
                let type_id = {
                    let registered = provider.registeredTypeIdentifiers();
                    if !registered.is_empty() {
                        registered.objectAtIndex(0)
                    } else {
                        fallback_type.clone()
                    }
                };
                let suggested = provider.suggestedName().map(|s| s.to_string());
                let batch_cb = batch.clone();
                let staging_cb = staging_root.clone();
                let deliver_cb = deliver.clone();
                let block = RcBlock::new(move |url: *mut NSURL, err: *mut NSError| {
                    let staged = if let Some(url_ptr) = NonNull::new(url) {
                        #[allow(unsafe_code)]
                        // SAFETY: `NSURL*` is valid for the duration of this completion callback.
                        let url_ref = unsafe { url_ptr.as_ref() };
                        url_ref.to_file_path().and_then(|src| {
                            stage_dropped_file(&src, suggested.as_deref(), &staging_cb)
                                .map_err(|e| {
                                    log::warn!("Could not stage dropped iOS file: {e}");
                                })
                                .ok()
                        })
                    } else {
                        if let Some(err_ptr) = NonNull::new(err) {
                            #[allow(unsafe_code)]
                            // SAFETY: `NSError*` is valid during this completion callback.
                            let msg = unsafe { err_ptr.as_ref().localizedDescription() };
                            log::warn!("iOS file drop item failed to load: {msg}");
                        }
                        None
                    };

                    let finished = {
                        let Ok(mut guard) = batch_cb.lock() else {
                            return;
                        };
                        if let Some(path) = staged {
                            guard.paths.push(path);
                        }
                        guard.remaining = guard.remaining.saturating_sub(1);
                        if guard.remaining == 0 {
                            Some(std::mem::take(&mut guard.paths))
                        } else {
                            None
                        }
                    };

                    if let Some(paths) = finished
                        && !paths.is_empty()
                    {
                        let deliver_main = deliver_cb.clone();
                        DispatchQueue::main().exec_async(move || {
                            if let Some(mtm) = MainThreadMarker::new() {
                                (deliver_main.get(mtm))(target, paths);
                            }
                        });
                    }
                });

                #[allow(unsafe_code)]
                // SAFETY: `loadFileRepresentationForTypeIdentifier:completionHandler:` retains
                // `block` and invokes it with a temporary `NSURL*` valid during the callback.
                let _ = unsafe {
                    provider
                        .loadFileRepresentationForTypeIdentifier_completionHandler(&type_id, &block)
                };
            }
        }
    }

    /// Owns the `UIDropInteraction` attached to `SolorView`.
    pub(crate) struct FileDropBridge {
        _delegate: Retained<DropDelegate>,
        _interaction: Retained<UIDropInteraction>,
    }

    impl FileDropBridge {
        /// Attaches a `UIDropInteraction` to `view`.
        pub(crate) fn attach(
            view: &UIView,
            callbacks: FileDropCallbacks,
            mtm: MainThreadMarker,
        ) -> Self {
            let delegate = DropDelegate::new(Retained::from(view), callbacks, mtm);
            let proto: &ProtocolObject<dyn UIDropInteractionDelegate> =
                ProtocolObject::from_ref(&*delegate);
            let interaction = UIDropInteraction::initWithDelegate(mtm.alloc(), proto);
            view.addInteraction(ProtocolObject::from_ref(&*interaction));
            Self {
                _delegate: delegate,
                _interaction: interaction,
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/drop.rs"]
mod tests;
