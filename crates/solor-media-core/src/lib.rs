//! Playback contracts for Solor media backends.
#[cfg(feature = "controls")]
mod artwork;
#[cfg(all(
    feature = "browser-frame",
    target_arch = "wasm32",
    target_os = "unknown"
))]
mod browser;
pub mod frame;
#[cfg(all(feature = "symphonia-metadata", not(target_os = "android")))]
pub mod metadata;
#[cfg(feature = "controls")]
pub use artwork::MediaArtwork;
#[cfg(all(
    feature = "browser-frame",
    target_arch = "wasm32",
    target_os = "unknown"
))]
pub use browser::BrowserVideoFrame;
#[cfg(feature = "controls")]
mod controls;
#[cfg(feature = "controls")]
mod source;
#[cfg(feature = "controls")]
pub use controls::{
    MediaCommand, MediaControls, Playback, PlaybackState, PlaybackTimeline, TrackMetadata,
    TransportCapabilities,
};
#[cfg(feature = "controls")]
pub use source::{MediaRequest, MediaSource};
#[cfg(feature = "controls")]
pub use url::Url;
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio")]
pub use audio::{AudioBackend, AudioSession, PlaybackObserver};

#[cfg(feature = "video")]
mod video;
#[cfg(all(feature = "video", target_os = "android"))]
pub use video::AndroidVideoFrame;
#[cfg(feature = "video")]
pub use video::{
    SeekMode, StreamInfo, SubtitleCue, VideoBackend, VideoEvent, VideoFrame, VideoFrameExtractor,
    VideoObserver, VideoOpenCancellation, VideoSession,
};
