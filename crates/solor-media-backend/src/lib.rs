//! System media playback backends.
#[cfg(all(feature = "audio", not(target_family = "wasm")))]
mod audio;
#[cfg(all(feature = "audio", not(target_family = "wasm")))]
pub use audio::SystemAudioBackend;

#[cfg(all(feature = "network", not(target_family = "wasm")))]
pub mod network;

#[cfg(all(feature = "video", target_os = "linux"))]
mod video;
/// System video playback. The Linux implementation plays local files with GStreamer.
#[cfg(all(feature = "video", not(target_family = "wasm")))]
#[derive(Default)]
pub struct SystemVideoBackend;

#[cfg(all(
    feature = "video",
    not(target_family = "wasm"),
    not(target_os = "linux")
))]
impl solor_media_core::VideoBackend for SystemVideoBackend {
    fn open(
        &mut self,
        _: &solor_media_core::MediaSource,
        _: solor_media_core::VideoObserver,
    ) -> anyhow::Result<Box<dyn solor_media_core::VideoSession>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "system video playback is unavailable on this platform",
        )
        .into())
    }
}
