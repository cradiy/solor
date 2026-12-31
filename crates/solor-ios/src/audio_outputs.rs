//! iOS and iPadOS audio output routing via `AVAudioSession`.
use solor::platform::{AudioOutput, AudioOutputKind, AudioOutputState};

/// Classifies an Apple `AVAudioSessionPort` identifier into a [`AudioOutputKind`].
pub(crate) fn classify_ios_port_type(port_type: &str) -> AudioOutputKind {
    match port_type {
        "Speaker" | "Receiver" | "BuiltInSpeaker" | "BuiltInReceiver" => AudioOutputKind::BuiltIn,
        "Headphones" => AudioOutputKind::Headphones,
        "BluetoothA2DPOutput" | "BluetoothHFP" | "BluetoothLE" => AudioOutputKind::Bluetooth,
        "USBAudio" => AudioOutputKind::Usb,
        "HDMI" | "DisplayPort" => AudioOutputKind::Hdmi,
        _ => AudioOutputKind::Other,
    }
}

/// Builds a deduplicated [`AudioOutputState`] from raw `(uid, name, port_type)` tuples reported
/// by `AVAudioSession.currentRoute.outputs`.
pub(crate) fn state_from_raw_outputs<I>(raw: I) -> AudioOutputState
where
    I: IntoIterator<Item = (String, String, String)>,
{
    let mut outputs = Vec::new();
    for (uid, name, port_type) in raw {
        let id = if uid.is_empty() {
            port_type.clone()
        } else {
            uid
        };
        if id.is_empty()
            || outputs
                .iter()
                .any(|existing: &AudioOutput| existing.id == id)
        {
            continue;
        }
        let label = if name.is_empty() { id.clone() } else { name };
        outputs.push(AudioOutput {
            id,
            name: label,
            kind: classify_ios_port_type(&port_type),
            selected: true,
        });
    }
    AudioOutputState {
        outputs,
        bluetooth_permission_required: false,
        failed_output: None,
    }
}

#[cfg(target_os = "ios")]
pub use native::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};

#[cfg(target_os = "ios")]
mod native {
    use super::state_from_raw_outputs;
    use anyhow::Result;
    use block2::RcBlock;
    use futures_channel::mpsc;
    use futures_core::Stream;
    use objc2::{
        msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool, ProtocolObject},
    };
    use objc2_foundation::{
        NSArray, NSError, NSNotification, NSNotificationCenter, NSObjectProtocol, NSString,
        NSUInteger,
    };
    use solor::platform::AudioOutputState;
    use std::{
        future::poll_fn,
        io::{Error, ErrorKind},
        pin::Pin,
        ptr::NonNull,
        sync::Mutex,
    };

    const AV_AUDIO_SESSION_PORT_OVERRIDE_NONE: NSUInteger = 0;
    const AV_AUDIO_SESSION_PORT_OVERRIDE_SPEAKER: NSUInteger =
        u32::from_be_bytes(*b"spkr") as NSUInteger;

    #[allow(unsafe_code)]
    #[link(name = "AVFAudio", kind = "framework")]
    unsafe extern "C" {
        static AVAudioSessionRouteChangeNotification: &'static NSString;
        static AVAudioSessionPortBuiltInSpeaker: &'static NSString;
        static AVAudioSessionPortBuiltInReceiver: &'static NSString;
    }

    /// Watches `AVAudioSessionRouteChangeNotification` updates on iOS / iPadOS.
    pub struct AudioOutputUpdates {
        initial: Option<AudioOutputState>,
        updates: mpsc::Receiver<()>,
        observer: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    }

    impl Drop for AudioOutputUpdates {
        fn drop(&mut self) {
            if let Some(observer) = self.observer.take() {
                let center = NSNotificationCenter::defaultCenter();
                #[allow(unsafe_code)]
                // SAFETY: Unregisters the notification token registered in `observe_audio_outputs`.
                unsafe {
                    center.removeObserver((*observer).as_ref());
                }
            }
        }
    }

    impl AudioOutputUpdates {
        /// Reads the initial snapshot or the latest route state after `AVAudioSession` notifies a change.
        pub async fn next(&mut self) -> Option<Result<AudioOutputState>> {
            if let Some(initial) = self.initial.take() {
                return Some(Ok(initial));
            }
            poll_fn(|cx| Pin::new(&mut self.updates).poll_next(cx)).await?;
            Some(snapshot_outputs())
        }
    }

    /// Opens a reader for iOS system audio output route changes.
    pub fn observe_audio_outputs() -> Result<AudioOutputUpdates> {
        let initial = snapshot_outputs()?;
        let (sender, updates) = mpsc::channel(0);
        let sender = Mutex::new(sender);
        let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
            if let Ok(mut tx) = sender.lock() {
                let _ = tx.try_send(());
            }
        });
        let center = NSNotificationCenter::defaultCenter();
        #[allow(unsafe_code)]
        // SAFETY: `AVAudioSessionRouteChangeNotification` is an immutable `AVFAudio` constant
        // and `observer` is removed via `NSNotificationCenter::removeObserver:` on `Drop`.
        let observer = unsafe {
            let session: Option<Retained<AnyObject>> =
                msg_send![objc2::class!(AVAudioSession), sharedInstance];
            center.addObserverForName_object_queue_usingBlock(
                Some(AVAudioSessionRouteChangeNotification),
                session.as_deref(),
                None,
                &block,
            )
        };
        Ok(AudioOutputUpdates {
            initial: Some(initial),
            updates,
            observer: Some(observer),
        })
    }

    /// iOS exposes active `AVAudioSession` routes without a separate Bluetooth permission prompt.
    pub async fn authorize_audio_outputs() -> Result<bool> {
        Ok(true)
    }

    /// Requests switching between the built-in speaker override and the default route on iOS.
    ///
    /// External Bluetooth, AirPlay, USB, and HDMI routes are system-managed on iOS; requesting
    /// an already-active route succeeds, while requesting an inactive external route returns
    /// [`ErrorKind::Unsupported`].
    pub fn request_audio_output(id: &str) -> Result<()> {
        if id.trim().is_empty() {
            return Err(Error::new(ErrorKind::InvalidInput, "audio output id is empty").into());
        }
        let current = snapshot_outputs()?;
        if current
            .outputs
            .iter()
            .any(|output| output.selected && output.id == id)
        {
            return Ok(());
        }

        #[allow(unsafe_code)]
        // SAFETY: `AVAudioSessionPortBuiltInSpeaker` and `AVAudioSessionPortBuiltInReceiver`
        // are immutable `AVFAudio` string constants.
        let override_port = unsafe {
            let speaker_port = AVAudioSessionPortBuiltInSpeaker.to_string();
            let receiver_port = AVAudioSessionPortBuiltInReceiver.to_string();
            if id == speaker_port || id.eq_ignore_ascii_case("speaker") {
                Some(AV_AUDIO_SESSION_PORT_OVERRIDE_SPEAKER)
            } else if id == receiver_port
                || id.eq_ignore_ascii_case("receiver")
                || id.eq_ignore_ascii_case("default")
            {
                Some(AV_AUDIO_SESSION_PORT_OVERRIDE_NONE)
            } else {
                None
            }
        };

        let Some(port_override) = override_port else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "iOS external audio route selection is managed by the system route picker",
            )
            .into());
        };

        #[allow(unsafe_code)]
        // SAFETY: Calls `-[AVAudioSession overrideOutputAudioPort:error:]` on the process singleton.
        unsafe {
            let session: Option<Retained<AnyObject>> =
                msg_send![objc2::class!(AVAudioSession), sharedInstance];
            let Some(session) = session else {
                return Err(Error::other("AVAudioSession.sharedInstance returned nil").into());
            };
            let mut err: *mut NSError = std::ptr::null_mut();
            let ok: Bool =
                msg_send![&*session, overrideOutputAudioPort: port_override, error: &mut err];
            if !ok.as_bool() {
                let message = NonNull::new(err)
                    .map(|e| e.as_ref().localizedDescription().to_string())
                    .unwrap_or_else(|| "AVAudioSession overrideOutputAudioPort failed".to_owned());
                return Err(Error::other(message).into());
            }
        }
        Ok(())
    }

    fn snapshot_outputs() -> Result<AudioOutputState> {
        let mut raw = Vec::new();
        #[allow(unsafe_code)]
        // SAFETY: Reads `AVAudioSession.sharedInstance.currentRoute.outputs` and each
        // `AVAudioSessionPortDescription`'s `UID`, `portName`, and `portType` strings.
        unsafe {
            let session: Option<Retained<AnyObject>> =
                msg_send![objc2::class!(AVAudioSession), sharedInstance];
            if let Some(session) = session {
                let route: Option<Retained<AnyObject>> = msg_send![&*session, currentRoute];
                if let Some(route) = route {
                    let outputs: Option<Retained<NSArray>> = msg_send![&*route, outputs];
                    if let Some(outputs) = outputs {
                        let count = outputs.count();
                        raw.reserve(count);
                        for idx in 0..count {
                            let port = outputs.objectAtIndex(idx);
                            let uid: Option<Retained<NSString>> = msg_send![&*port, UID];
                            let name: Option<Retained<NSString>> = msg_send![&*port, portName];
                            let port_type: Option<Retained<NSString>> = msg_send![&*port, portType];
                            raw.push((
                                uid.map(|s| s.to_string()).unwrap_or_default(),
                                name.map(|s| s.to_string()).unwrap_or_default(),
                                port_type.map(|s| s.to_string()).unwrap_or_default(),
                            ));
                        }
                    }
                }
            }
        }
        Ok(state_from_raw_outputs(raw))
    }
}

#[cfg(test)]
#[path = "../tests/unit/audio_outputs.rs"]
mod tests;
