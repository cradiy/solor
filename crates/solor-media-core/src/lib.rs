//! Playback contracts shared by controllers and media backends.
use anyhow::Result;
use std::{path::Path, time::Duration};

/// Current state of a playback session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    /// No source is open.
    Idle,
    /// The source is being prepared.
    Loading,
    /// The playback clock is paused.
    Paused,
    /// The playback clock is running.
    Playing,
    /// Playback stopped at the beginning of the selected source.
    Stopped,
    /// The source reached its end.
    Ended,
    /// Playback failed with a backend diagnostic.
    Failed(String),
}

/// One reading of the source timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackTimeline {
    /// Playback position measured from the beginning of the source.
    pub position: Duration,
    /// Whether the session supports seeking on this source.
    pub seekable: bool,
    /// Total duration when known to the backend.
    pub duration: Option<Duration>,
}

/// Publishes a session's state from a backend or device callback.
pub type PlaybackObserver = Box<dyn Fn(PlaybackState) + Send + Sync>;

/// Opens local audio sources on the player's worker thread.
pub trait MediaBackend {
    /// Prepares a paused session and reports its state through `notify`.
    fn open_audio(
        &mut self,
        path: &Path,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn PlaybackSession>>;
}

/// A prepared source with its own playback clock. Dropping it releases the output.
pub trait PlaybackSession {
    /// Reads the source clock, when available.
    fn timeline(&self) -> Option<PlaybackTimeline> {
        None
    }

    /// Starts playback, restarting at the beginning after the end of the source.
    fn play(&mut self) -> Result<()>;
    /// Suspends playback at the current position.
    fn pause(&mut self) -> Result<()>;
    /// Stops playback and returns to the beginning of the source.
    fn stop(&mut self) -> Result<()>;
    /// Moves to a position measured from the beginning of the source.
    fn seek(&mut self, position: Duration) -> Result<()>;
}
