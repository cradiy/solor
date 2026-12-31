use anyhow::Result;
use solor::platform::AudioOutputState;

/// Reads confirmed system audio routing changes.
pub struct AudioOutputUpdates {
    #[cfg(all(target_os = "android", feature = "audio-routing"))]
    inner: solor_android::AudioOutputUpdates,
    #[cfg(target_os = "macos")]
    inner: solor_macos::AudioOutputUpdates,
    #[cfg(target_os = "ios")]
    inner: solor_ios::AudioOutputUpdates,
    #[cfg(not(any(
        all(target_os = "android", feature = "audio-routing"),
        target_os = "macos",
        target_os = "ios"
    )))]
    _unavailable: std::convert::Infallible,
}

impl AudioOutputUpdates {
    /// Reads the initial snapshot or the latest state after a route changes.
    /// Returns `None` when the window closes.
    pub async fn next(&mut self) -> Option<Result<AudioOutputState>> {
        #[cfg(any(
            all(target_os = "android", feature = "audio-routing"),
            target_os = "macos",
            target_os = "ios"
        ))]
        {
            self.inner.next().await
        }
        #[cfg(not(any(
            all(target_os = "android", feature = "audio-routing"),
            target_os = "macos",
            target_os = "ios"
        )))]
        match self._unavailable {}
    }
}

/// Reads audio outputs on the UI thread. Android requires API 30 and the
/// `audio-routing` Cargo feature. macOS reads CoreAudio output routes directly,
/// and iOS observes `AVAudioSession` output routes.
/// Returns `ErrorKind::Unsupported` when audio routing is unavailable.
pub fn observe_audio_outputs() -> Result<AudioOutputUpdates> {
    #[cfg(all(target_os = "android", feature = "audio-routing"))]
    {
        Ok(AudioOutputUpdates {
            inner: solor_android::observe_audio_outputs()?,
        })
    }
    #[cfg(target_os = "macos")]
    {
        Ok(AudioOutputUpdates {
            inner: solor_macos::observe_audio_outputs()?,
        })
    }
    #[cfg(target_os = "ios")]
    {
        Ok(AudioOutputUpdates {
            inner: solor_ios::observe_audio_outputs()?,
        })
    }
    #[cfg(not(any(
        all(target_os = "android", feature = "audio-routing"),
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        Err(unsupported())
    }
}

/// Requests any runtime authorization needed to expose Bluetooth outputs.
/// Returns whether the required access is now available.
pub async fn authorize_audio_outputs() -> Result<bool> {
    #[cfg(all(target_os = "android", feature = "audio-routing"))]
    {
        solor_android::authorize_audio_outputs().await
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::authorize_audio_outputs().await
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::authorize_audio_outputs().await
    }
    #[cfg(not(any(
        all(target_os = "android", feature = "audio-routing"),
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        Err(unsupported())
    }
}

/// Asks the system to route audio to the given output.
/// Observe the resulting state to confirm that the system switched.
pub fn request_audio_output(id: &str) -> Result<()> {
    #[cfg(all(target_os = "android", feature = "audio-routing"))]
    {
        solor_android::request_audio_output(id)
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::request_audio_output(id)
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::request_audio_output(id)
    }
    #[cfg(not(any(
        all(target_os = "android", feature = "audio-routing"),
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        let _ = id;
        Err(unsupported())
    }
}

#[cfg(not(any(
    all(target_os = "android", feature = "audio-routing"),
    target_os = "macos",
    target_os = "ios"
)))]
fn unsupported() -> anyhow::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "audio routing is unavailable in this build",
    )
    .into()
}
