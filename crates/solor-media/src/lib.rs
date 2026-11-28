//! Media playback for Solor applications.
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio")]
pub use audio::{
    AudioBackend, AudioPlayer, AudioSession, AudioUpdates, MediaSource, Playback, PlaybackObserver,
    PlaybackState, PlaybackTimeline, Url,
};
