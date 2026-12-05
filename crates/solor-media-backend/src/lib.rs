//! System media playback backends.
#[cfg(any(
    all(
        feature = "audio",
        not(target_family = "wasm"),
        not(target_os = "android")
    ),
    all(
        any(feature = "audio", feature = "video"),
        target_arch = "wasm32",
        target_os = "unknown"
    ),
    all(feature = "video", target_os = "linux")
))]
const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

#[cfg(any(
    all(
        feature = "audio",
        not(target_family = "wasm"),
        not(target_os = "android")
    ),
    all(
        any(feature = "audio", feature = "video"),
        target_arch = "wasm32",
        target_os = "unknown"
    )
))]
#[path = "audio/metadata.rs"]
mod audio_metadata;

#[cfg(all(
    any(feature = "audio", feature = "video"),
    target_arch = "wasm32",
    target_os = "unknown"
))]
mod browser_metadata;

#[cfg(all(
    feature = "audio",
    not(target_family = "wasm"),
    not(target_os = "android")
))]
mod audio;
#[cfg(all(
    feature = "audio",
    not(target_family = "wasm"),
    not(target_os = "android")
))]
pub use audio::SystemAudioBackend;

#[cfg(all(feature = "audio", target_os = "android"))]
pub use solor_android::SystemAudioBackend;

#[cfg(all(feature = "audio", target_arch = "wasm32", target_os = "unknown"))]
mod browser_audio;
#[cfg(all(feature = "audio", target_arch = "wasm32", target_os = "unknown"))]
pub use browser_audio::SystemAudioBackend;

#[cfg(all(feature = "network", not(target_family = "wasm")))]
pub mod network;

#[cfg(all(feature = "video", target_arch = "wasm32", target_os = "unknown"))]
mod browser_video;
#[cfg(all(feature = "video", target_os = "linux"))]
mod video;
#[cfg(all(feature = "video", target_os = "android"))]
pub use solor_android::SystemVideoBackend;
/// Video playback through GStreamer on Linux or the browser's media element on Web.
#[cfg(all(feature = "video", not(target_os = "android")))]
#[derive(Default)]
pub struct SystemVideoBackend {
    #[cfg(target_os = "linux")]
    subtitle_cues: bool,
}

#[cfg(all(
    feature = "video",
    not(target_family = "wasm"),
    not(target_os = "android")
))]
impl SystemVideoBackend {
    /// Delivers embedded text as timed cues for application rendering. The default
    /// backend composites subtitles directly into its video frames.
    pub fn with_subtitle_cues() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            subtitle_cues: true,
        }
    }
}

#[cfg(all(
    feature = "video",
    not(target_family = "wasm"),
    not(any(target_os = "linux", target_os = "android"))
))]
impl solor_media_core::VideoBackend for SystemVideoBackend {
    fn open(
        &mut self,
        _: &solor_media_core::MediaSource,
        _: solor_media_core::VideoObserver,
        _: &solor_media_core::VideoOpenCancellation,
    ) -> anyhow::Result<Box<dyn solor_media_core::VideoSession>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "system video playback is unavailable on this platform",
        )
        .into())
    }
}
