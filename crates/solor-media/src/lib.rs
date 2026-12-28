//! Media playback for Solor applications.
//!
//! Enable `audio` or `video` and supply a playback backend when creating a player.
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio")]
pub use audio::{AudioPlayer, AudioUpdates};
#[cfg(feature = "audio")]
pub use solor_media_core::{AudioBackend, AudioSession, PlaybackObserver};

#[cfg(any(feature = "audio", feature = "video", feature = "system-controls"))]
pub use solor_media_core::{
    MediaArtwork, MediaCommand, MediaControls, MediaKind, MediaOpenCancellation, MediaRequest,
    MediaSource, Playback, PlaybackState, PlaybackTimeline, TrackMetadata, TransportCapabilities,
    Url,
};

#[cfg(feature = "system-controls")]
pub mod system_controls;

#[cfg(feature = "video")]
mod video;
#[cfg(feature = "video")]
pub use solor_media_core::{
    SeekMode, StreamInfo, SubtitleCue, VideoBackend, VideoEvent, VideoFrame, VideoFrameExtractor,
    VideoObserver, VideoOpenCancellation, VideoSession,
};
#[cfg(feature = "video")]
pub use video::{
    AudioTrack, SubtitleTrack, VideoPlayback, VideoPlayer, VideoSourceId, VideoUpdates,
    video_container,
};
