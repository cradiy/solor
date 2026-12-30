//! Display-synchronized frame pacing via `CADisplayLink` with ProMotion support.
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use std::{cell::Cell, rc::Rc, time::Duration};

struct TargetIvars {
    on_frame: Rc<dyn Fn(Duration)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    struct DisplayLinkTarget;

    unsafe impl NSObjectProtocol for DisplayLinkTarget {}

    impl DisplayLinkTarget {
        #[unsafe(method(onFrame:))]
        fn on_frame(&self, sender: &CADisplayLink) {
            let timestamp = Duration::from_secs_f64(sender.timestamp().max(0.0));
            (self.ivars().on_frame)(timestamp);
        }
    }
);

impl DisplayLinkTarget {
    fn new(on_frame: Rc<dyn Fn(Duration)>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars { on_frame });
        #[allow(unsafe_code)]
        // SAFETY: `NSObject::init` initializes a fresh `DisplayLinkTarget` instance.
        unsafe {
            msg_send![super(this), init]
        }
    }
}

/// Display-refresh callback source, paused when no animation frames are requested.
pub(crate) struct DisplayLink {
    link: Retained<CADisplayLink>,
    _target: Retained<DisplayLinkTarget>,
    active: Cell<bool>,
}

impl DisplayLink {
    /// Creates a paused `CADisplayLink` attached to `NSRunLoop::mainRunLoop()`.
    pub(crate) fn new(max_fps: u32, on_frame: Rc<dyn Fn(Duration)>, mtm: MainThreadMarker) -> Self {
        let target = DisplayLinkTarget::new(on_frame, mtm);
        #[allow(unsafe_code)]
        // SAFETY: `target` implements `onFrame:` and is retained alongside `link`; `link` is
        // invalidated in `Drop` before `_target` is released.
        let link = unsafe {
            let link = CADisplayLink::displayLinkWithTarget_selector(&target, sel!(onFrame:));
            link.setPaused(true);
            link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
            link
        };
        let mut this = Self {
            link,
            _target: target,
            active: Cell::new(false),
        };
        this.configure_max_fps(max_fps);
        this
    }

    /// Configures preferred frame rate range for ProMotion displays (iOS 15+).
    pub(crate) fn configure_max_fps(&mut self, max_fps: u32) {
        if max_fps <= 60 {
            return;
        }
        #[allow(unsafe_code)]
        // SAFETY: Checking `respondsToSelector:` for iOS 15+ `setPreferredFrameRateRange:`.
        let supported: bool = unsafe {
            msg_send![&*self.link, respondsToSelector: sel!(setPreferredFrameRateRange:)]
        };
        if supported {
            let high = max_fps as f32;
            self.link.setPreferredFrameRateRange(CAFrameRateRange {
                minimum: 60.0,
                maximum: high,
                preferred: high,
            });
        }
    }

    /// Enables or pauses display-refresh callbacks.
    pub(crate) fn set_active(&self, active: bool) {
        if self.active.replace(active) != active {
            self.link.setPaused(!active);
        }
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        self.link.invalidate();
    }
}
