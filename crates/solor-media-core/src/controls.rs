use crate::{MediaArtwork, MediaSource};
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
#[derive(Clone, Debug, Default)]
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

/// Transport actions currently accepted by the application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransportCapabilities {
    /// Start or resume the current item.
    pub play: bool,
    /// Pause playback.
    pub pause: bool,
    /// Stop playback.
    pub stop: bool,
    /// Change playback position.
    pub seek: bool,
    /// Change the output gain or mute it.
    pub volume: bool,
    /// Advance through the application's queue.
    pub next: bool,
    /// Return to the preceding item.
    pub previous: bool,
}

impl TransportCapabilities {
    /// Available actions for a single source at this stage of playback.
    pub fn for_player(state: &PlaybackState, seekable: Option<bool>) -> Self {
        let ready = matches!(
            state,
            PlaybackState::Playing
                | PlaybackState::Paused
                | PlaybackState::Ended
                | PlaybackState::Stopped
        );
        Self {
            play: ready,
            pause: ready,
            stop: ready,
            seek: ready && seekable.unwrap_or(false),
            volume: true,
            ..Self::default()
        }
    }
}

/// The kind of media reported to system transport controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaKind {
    /// Music and other audio-only content.
    #[default]
    Audio,
    /// Video with or without sound.
    Video,
}

/// The current source and its latest backend state.
#[derive(Clone, Debug)]
pub struct Playback {
    /// Presentation category for this source.
    pub kind: MediaKind,
    /// Actions the application offers with this snapshot.
    pub capabilities: TransportCapabilities,
    /// Allocate a fresh handle each time a source is opened, including replays opened as new tracks.
    pub source: Option<Arc<MediaSource>>,
    /// Media seconds per second of playback.
    pub rate: f64,
    /// Positive speeds supported by the current opening, including normal speed.
    pub rate_range: std::ops::RangeInclusive<f64>,
    /// Linear player volume from zero to one, retained while muted.
    pub volume: f32,
    /// Whether audio output is silenced.
    pub muted: bool,
    /// Descriptive tags and cover image supplied by the player.
    pub metadata: Arc<TrackMetadata>,
    /// Application-supplied cover image for this source.
    pub artwork: MediaArtwork,
    /// Total duration when known to the backend.
    pub duration: Option<Duration>,
    /// Whether the session supports seeking on this source, once known.
    pub seekable: Option<bool>,
    /// Position sampled at session open, pause, or the last explicit seek, rewind, or replay.
    /// Use [`MediaControls::timeline`] for the live position during playback.
    pub clock_anchor: Option<Duration>,
    /// Changes after an explicit seek, rewind or replay completes on this source.
    pub timeline_revision: u64,
    /// The current playback state.
    pub state: PlaybackState,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            kind: MediaKind::Audio,
            capabilities: TransportCapabilities::default(),
            source: None,
            rate: 1.0,
            rate_range: 1.0..=1.0,
            volume: 1.0,
            muted: false,
            metadata: Arc::default(),
            artwork: MediaArtwork::Automatic,
            duration: None,
            seekable: None,
            clock_anchor: None,
            timeline_revision: 0,
            state: PlaybackState::Idle,
        }
    }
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

    /// Combines the snapshot's `clock_anchor`, `seekable`, and `duration` into a
    /// [`PlaybackTimeline`] when both `clock_anchor` and `seekable` are known.
    ///
    /// This reflects the last recorded anchor (open, pause, or explicit seek/rewind/replay),
    /// not the live playback clock. Use [`MediaControls::timeline`] during playback.
    pub fn timeline_anchor(&self) -> Option<PlaybackTimeline> {
        Some(PlaybackTimeline {
            position: self.clock_anchor?,
            seekable: self.seekable?,
            duration: self.duration,
        })
    }
}

/// Transport request from a system media control.
pub enum MediaCommand {
    /// Advance to the next item in the application queue.
    Next,
    /// Return to the previous item in the application queue.
    Previous,
    /// Start or resume playback.
    Play,
    /// Suspend playback at the current position.
    Pause,
    /// Toggle playback in command order.
    Toggle,
    /// Stop and return to the beginning.
    Stop,
    /// Set the playback speed in media seconds per second.
    Rate(f64),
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
