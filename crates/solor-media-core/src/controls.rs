use crate::{MediaSource, Url};
use anyhow::Result;
use std::{future::Future, sync::Arc, time::Duration};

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

/// Descriptive information supplied by the selected media track.
#[derive(Debug, Default)]
pub struct TrackMetadata {
    /// Display title, when supplied by the source.
    pub title: Option<String>,
    /// Album or collection containing this track.
    pub album: Option<String>,
    /// Credited artists in display order.
    pub artists: Vec<String>,
    /// Encoded cover image, when available.
    pub cover: Option<Box<[u8]>>,
}

/// The current source and its latest backend state.
#[derive(Clone, Debug)]
pub struct Playback {
    /// Allocate a fresh handle each time a source is opened, including replays opened as new tracks.
    pub source: Option<Arc<MediaSource>>,
    /// Linear player volume from zero to one, retained while muted.
    pub volume: f32,
    /// Whether audio output is silenced.
    pub muted: bool,
    /// Descriptive tags and embedded artwork supplied by the player.
    pub metadata: Arc<TrackMetadata>,
    /// Application-supplied cover image for this source.
    pub artwork: Option<Arc<Url>>,
    /// Clock sample at session open or the last position jump. Use
    /// [`MediaControls::timeline`] for the current position during playback.
    pub timeline: Option<PlaybackTimeline>,
    /// Changes after an explicit seek, rewind or replay completes on this source.
    pub timeline_revision: u64,
    /// The current playback state.
    pub state: PlaybackState,
}

impl Playback {
    /// Whether both snapshots refer to the same opening of a source.
    pub fn same_source(&self, other: &Self) -> bool {
        self.source
            .as_ref()
            .zip(other.source.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// The gain applied to playback, including mute.
    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

/// Transport request from a system media control.
pub enum MediaCommand {
    /// Start or resume playback.
    Play,
    /// Suspend playback at the current position.
    Pause,
    /// Toggle playback in command order.
    Toggle,
    /// Stop and return to the beginning.
    Stop,
    /// Set linear gain between zero and one.
    Volume(f32),
    /// Silence output while preserving the selected gain.
    Mute,
    /// Seek only if the identified source is still selected.
    Seek(Arc<MediaSource>, Duration),
}

/// Playback state and commands exposed to system media controls.
pub trait MediaControls: Clone + 'static {
    /// Read the current state without waiting for the player.
    fn playback(&self) -> Playback;
    /// Emit the current snapshot and subsequent updates, ending when the publisher closes.
    fn updates(&self) -> impl futures_core::Stream<Item = Playback> + 'static;
    /// Sample the current position, returning none if the source changes during the read.
    fn timeline(&self) -> impl Future<Output = Result<Option<PlaybackTimeline>>>;
    /// Submit a transport request to the player.
    fn control(&self, command: MediaCommand) -> Result<()>;
}
