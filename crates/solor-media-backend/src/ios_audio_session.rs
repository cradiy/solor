//! Activates the iOS `AVAudioSession` in playback category before audio or video playback.
use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
};
use objc2_foundation::{NSError, NSString};
use std::{ptr::NonNull, sync::Mutex};

#[allow(unsafe_code)]
#[link(name = "AVFAudio", kind = "framework")]
unsafe extern "C" {
    static AVAudioSessionCategoryPlayback: &'static NSString;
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
