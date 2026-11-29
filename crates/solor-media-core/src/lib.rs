//! Playback contracts for Solor media backends.
#[cfg(feature = "controls")]
mod artwork;
pub mod frame;
#[cfg(feature = "controls")]
pub use artwork::MediaArtwork;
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
#[cfg(feature = "video")]
pub use video::{
    SeekMode, StreamInfo, SubtitleCue, VideoBackend, VideoEvent, VideoFrame, VideoObserver,
    VideoOpenCancellation, VideoSession,
};
