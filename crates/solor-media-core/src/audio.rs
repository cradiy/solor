use crate::{MediaSource, PlaybackState, PlaybackTimeline, TrackMetadata};
use anyhow::Result;
use std::{sync::Arc, time::Duration};

/// Publishes a session's state from a backend or device callback.
pub type PlaybackObserver = Box<dyn Fn(PlaybackState) + Send + Sync>;

/// Opens audio sessions on the audio player's worker thread.
pub trait AudioBackend {
    /// Prepares a paused session and reports its state through `notify`.
    fn open(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
    ) -> Result<Box<dyn AudioSession>>;
}

/// A prepared source with its own playback clock. Dropping it releases the output.
pub trait AudioSession {
    /// Tags and embedded artwork for this source, when available.
    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        None
    }

    /// Reads the source clock, when available.
    fn timeline(&self) -> Option<PlaybackTimeline> {
        None
    }

    /// Positive playback speeds supported by this opening, including normal speed.
    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        1.0..=1.0
    }

    /// Changes playback speed at the current position without starting or pausing playback.
    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        anyhow::ensure!(rate == 1.0, "playback rate is fixed");
        Ok(())
    }

    /// Sets linear output gain (zero is silence, one is unity).
    fn set_volume(&mut self, volume: f32);

    /// Starts playback, restarting at the beginning after the end of the source.
    fn play(&mut self) -> Result<()>;
    /// Suspends playback at the current position.
    fn pause(&mut self) -> Result<()>;
    /// Stops playback and returns to the beginning of the source.
    fn stop(&mut self) -> Result<()>;
    /// Moves to a position measured from the beginning of the source.
    fn seek(&mut self, position: Duration) -> Result<()>;
}
