//! Media playback for Solor applications.
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio")]
pub use audio::{AudioPlayer, AudioUpdates};
#[cfg(feature = "audio")]
pub use solor_media_core::{AudioBackend, AudioSession, PlaybackObserver};

#[cfg(any(feature = "audio", feature = "system-controls"))]
pub use solor_media_core::{
    MediaCommand, MediaControls, MediaSource, Playback, PlaybackState, PlaybackTimeline,
    TrackMetadata, Url,
};

#[cfg(feature = "system-controls")]
pub mod system_controls;
