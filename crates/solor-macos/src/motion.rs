use crate::life::WindowLife;
use block2::RcBlock;
use dispatch2::MainThreadBound;
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSSystemColorsDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSOperationQueue};
use std::{ptr::NonNull, rc::Rc};

pub(crate) struct MotionObserver {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl MotionObserver {
    pub(crate) fn new(life: &Rc<WindowLife>, main: MainThreadMarker) -> Self {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let life = MainThreadBound::new(Rc::downgrade(life), main);
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(main) = MainThreadMarker::new()
                && let Some(life) = life.get(main).upgrade()
            {
                life.refresh_reduced_motion();
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: The notification name is a framework constant. AppKit copies
        // the block, which captures a Send + Sync main-thread-bound weak window.
        // The main operation queue delivers callbacks on the UI thread.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &callback,
            )
        };
        Self { center, token }
    }
}

impl Drop for MotionObserver {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: This token was registered on this notification center and is
        // retained until its observer is removed.
        unsafe {
            self.center.removeObserver((*self.token).as_ref());
        }
    }
}

pub(crate) struct AccentObserver {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl AccentObserver {
    pub(crate) fn new(life: &Rc<WindowLife>, main: MainThreadMarker) -> Self {
        let center = NSNotificationCenter::defaultCenter();
        let life = MainThreadBound::new(Rc::downgrade(life), main);
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(main) = MainThreadMarker::new()
                && let Some(life) = life.get(main).upgrade()
            {
                life.refresh_accent_color(main);
            }
        });
        #[allow(unsafe_code)]
        // SAFETY: The notification name is a framework constant. AppKit copies
        // the block, which captures a Send + Sync main-thread-bound weak window.
        // The main operation queue delivers callbacks on the UI thread.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSSystemColorsDidChangeNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &callback,
            )
        };
        Self { center, token }
    }
}

impl Drop for AccentObserver {
    fn drop(&mut self) {
        #[allow(unsafe_code)]
        // SAFETY: This token was registered on this notification center and is
        // retained until its observer is removed.
        unsafe {
            self.center.removeObserver((*self.token).as_ref());
        }
    }
}
