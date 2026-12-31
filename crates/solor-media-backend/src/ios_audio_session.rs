//! Activates the iOS `AVAudioSession` in playback category and watches audio interruptions
//! and output-device removals (such as headphones being unplugged).

/// `AVAudioSessionInterruptionTypeBegan` value from `AVFAudio`.
pub(crate) const AV_AUDIO_SESSION_INTERRUPTION_BEGAN: usize = 1;
/// `AVAudioSessionRouteChangeReasonOldDeviceUnavailable` value from `AVFAudio`.
pub(crate) const AV_AUDIO_SESSION_ROUTE_OLD_DEVICE_UNAVAILABLE: usize = 2;

/// Returns whether an `AVAudioSessionInterruptionTypeKey` value marks the start of an interruption.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) const fn is_interruption_began(interruption_type: usize) -> bool {
    interruption_type == AV_AUDIO_SESSION_INTERRUPTION_BEGAN
}

/// Returns whether an `AVAudioSessionRouteChangeReasonKey` value means the active output device
/// became unavailable (for example, wired headphones or Bluetooth earbuds were disconnected).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) const fn is_old_device_unavailable(reason: usize) -> bool {
    reason == AV_AUDIO_SESSION_ROUTE_OLD_DEVICE_UNAVAILABLE
}

#[cfg(target_os = "ios")]
pub(crate) use native::{AudioSuspensionGuard, activate_playback_session};

#[cfg(target_os = "ios")]
mod native {
    use super::{is_interruption_began, is_old_device_unavailable};
    use block2::RcBlock;
    use objc2::{
        Message as _, msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool},
    };
    use objc2_foundation::{
        NSError, NSNotification, NSNotificationCenter, NSNumber, NSString, NSUInteger,
    };
    use std::{
        ptr::NonNull,
        sync::{Arc, Mutex},
    };

    #[allow(unsafe_code)]
    #[link(name = "AVFAudio", kind = "framework")]
    unsafe extern "C" {
        static AVAudioSessionCategoryPlayback: &'static NSString;
        static AVAudioSessionInterruptionNotification: &'static NSString;
        static AVAudioSessionInterruptionTypeKey: &'static NSString;
        static AVAudioSessionRouteChangeNotification: &'static NSString;
        static AVAudioSessionRouteChangeReasonKey: &'static NSString;
        static AVAudioSessionMediaServicesWereResetNotification: &'static NSString;
    }

    static SESSION_LOCK: Mutex<()> = Mutex::new(());

    /// Configures `AVAudioSession` with `AVAudioSessionCategoryPlayback` and activates it.
    ///
    /// Failures are logged rather than fatal so environments without an active audio route
    /// (such as headless simulators) can still open media sessions.
    pub(crate) fn activate_playback_session() {
        let _guard = match SESSION_LOCK.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        #[allow(unsafe_code)]
        // SAFETY: `AVAudioSession.sharedInstance` is a thread-safe process singleton;
        // `AVAudioSessionCategoryPlayback` is an immutable system `NSString` constant from `AVFAudio`.
        unsafe {
            let session: Option<Retained<AnyObject>> =
                msg_send![objc2::class!(AVAudioSession), sharedInstance];
            let Some(session) = session else {
                log::warn!("AVAudioSession.sharedInstance returned nil");
                return;
            };

            let mut category_err: *mut NSError = std::ptr::null_mut();
            let category_ok: Bool = msg_send![
                &*session,
                setCategory: AVAudioSessionCategoryPlayback,
                error: &mut category_err
            ];
            if !category_ok.as_bool() {
                let msg = NonNull::new(category_err)
                    .map(|err| err.as_ref().localizedDescription().to_string())
                    .unwrap_or_else(|| "unknown AVAudioSession error".to_owned());
                log::warn!("Could not set iOS AVAudioSession playback category: {msg}");
            }

            let mut active_err: *mut NSError = std::ptr::null_mut();
            let active_ok: Bool = msg_send![&*session, setActive: true, error: &mut active_err];
            if !active_ok.as_bool() {
                let msg = NonNull::new(active_err)
                    .map(|err| err.as_ref().localizedDescription().to_string())
                    .unwrap_or_else(|| "unknown AVAudioSession error".to_owned());
                log::warn!("Could not activate iOS AVAudioSession: {msg}");
            }
        }
    }

    struct SendObserver(Retained<AnyObject>);

    #[allow(unsafe_code)]
    // SAFETY: `NSNotificationCenter` observer tokens are opaque thread-safe handles passed
    // only to `removeObserver:` on drop.
    unsafe impl Send for SendObserver {}

    /// Removes iOS audio interruption and route-unplug observers when a playback session drops.
    pub(crate) struct AudioSuspensionGuard {
        observers: Vec<SendObserver>,
    }

    impl AudioSuspensionGuard {
        /// Subscribes `on_suspend` to `AVAudioSessionInterruptionNotification` (Began) and
        /// `AVAudioSessionRouteChangeNotification` (`OldDeviceUnavailable`).
        pub(crate) fn new(on_suspend: impl Fn() + Send + Sync + 'static) -> Self {
            let callback: Arc<dyn Fn() + Send + Sync> = Arc::new(on_suspend);
            let center = NSNotificationCenter::defaultCenter();

            let cb_interrupt = callback.clone();
            let interrupt_block = RcBlock::new(move |notif: NonNull<NSNotification>| {
                #[allow(unsafe_code)]
                // SAFETY: Reads `AVAudioSessionInterruptionTypeKey` from `notif.userInfo`.
                let kind = unsafe { read_userinfo_uint(notif, AVAudioSessionInterruptionTypeKey) };
                if kind.is_some_and(is_interruption_began) {
                    cb_interrupt();
                }
            });

            let cb_route = callback.clone();
            let route_block = RcBlock::new(move |notif: NonNull<NSNotification>| {
                #[allow(unsafe_code)]
                // SAFETY: Reads `AVAudioSessionRouteChangeReasonKey` from `notif.userInfo`.
                let reason =
                    unsafe { read_userinfo_uint(notif, AVAudioSessionRouteChangeReasonKey) };
                if reason.is_some_and(is_old_device_unavailable) {
                    cb_route();
                }
            });

            let reset_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                log::warn!("iOS AVAudioSession media services were reset; reactivating session");
                activate_playback_session();
                callback();
            });

            #[allow(unsafe_code)]
            // SAFETY: Registers thread-safe block observers on the shared `AVAudioSession`;
            // all observer tokens are retained and removed in `Drop`.
            let observers = unsafe {
                let session: Option<Retained<AnyObject>> =
                    msg_send![objc2::class!(AVAudioSession), sharedInstance];
                let interrupt_obs = center.addObserverForName_object_queue_usingBlock(
                    Some(AVAudioSessionInterruptionNotification),
                    session.as_deref(),
                    None,
                    &interrupt_block,
                );
                let route_obs = center.addObserverForName_object_queue_usingBlock(
                    Some(AVAudioSessionRouteChangeNotification),
                    session.as_deref(),
                    None,
                    &route_block,
                );
                let reset_obs = center.addObserverForName_object_queue_usingBlock(
                    Some(AVAudioSessionMediaServicesWereResetNotification),
                    session.as_deref(),
                    None,
                    &reset_block,
                );
                let interrupt_any: &AnyObject =
                    &*(std::ptr::from_ref(&*interrupt_obs).cast::<AnyObject>());
                let route_any: &AnyObject = &*(std::ptr::from_ref(&*route_obs).cast::<AnyObject>());
                let reset_any: &AnyObject = &*(std::ptr::from_ref(&*reset_obs).cast::<AnyObject>());
                vec![
                    SendObserver(interrupt_any.retain()),
                    SendObserver(route_any.retain()),
                    SendObserver(reset_any.retain()),
                ]
            };

            Self { observers }
        }
    }

    impl Drop for AudioSuspensionGuard {
        fn drop(&mut self) {
            let center = NSNotificationCenter::defaultCenter();
            #[allow(unsafe_code)]
            // SAFETY: Unregisters both observer tokens created by `AudioSuspensionGuard::new`.
            unsafe {
                for observer in self.observers.drain(..) {
                    center.removeObserver(&observer.0);
                }
            }
        }
    }

    #[allow(unsafe_code)]
    unsafe fn read_userinfo_uint(
        notif: NonNull<NSNotification>,
        key: &'static NSString,
    ) -> Option<usize> {
        let info = unsafe { notif.as_ref().userInfo() }?;
        let obj: Option<Retained<AnyObject>> = unsafe { msg_send![&*info, objectForKey: key] };
        let num = obj?.downcast::<NSNumber>().ok()?;
        let raw: NSUInteger = num.unsignedIntegerValue();
        Some(raw)
    }
}

#[cfg(test)]
#[path = "../tests/unit/ios_audio_session.rs"]
mod tests;
