use crate::{MediaOpenCancellation, MediaSource, PlaybackState, PlaybackTimeline, TrackMetadata};
use anyhow::Result;
use std::{sync::Arc, time::Duration};

/// Publishes a session's state from a backend or device callback.
pub type PlaybackObserver = Box<dyn Fn(PlaybackState) + Send + Sync>;

/// Opens audio sessions on the worker thread on native and the UI thread on Web.
pub trait AudioBackend {
    /// Whether the backend accepts plain HTTP(S) audio sources.
    /// Applications can use this before opening a source to expose URL controls.
    fn supports_url_sources(&self) -> bool {
        false
    }

    /// Prepares a source that may be superseded while the backend waits for input.
    fn open_cancellable(
        &mut self,
        source: &MediaSource,
        notify: PlaybackObserver,
        _cancel: Arc<MediaOpenCancellation>,
    ) -> Result<Box<dyn AudioSession>> {
        self.open(source, notify)
    }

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

    /// Publishes tags that become available asynchronously after opening.
    fn observe_metadata(&mut self, _notify: Box<dyn Fn(Arc<TrackMetadata>) + Send + Sync>) {}

    /// Reads the source clock, when available.
    fn timeline(&self) -> Option<PlaybackTimeline> {
        None
    }

    /// Reports timeline availability, duration or seekability changes after opening.
    /// Continuous position sampling uses `timeline` instead.
    fn observe_timeline(&mut self, _notify: Box<dyn Fn(PlaybackTimeline) + Send + Sync>) {}

    /// Reports the actual position after an asynchronously completed seek.
    fn observe_seek_completion(&mut self, _notify: Box<dyn Fn(PlaybackTimeline) + Send + Sync>) {}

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
    /// Toggles playback. Asynchronous sessions can use a pending play request.
    fn toggle_playback(&mut self, playing: bool) -> Result<()> {
        if playing { self.pause() } else { self.play() }
    }
    /// Stops playback and returns to the beginning of the source.
    fn stop(&mut self) -> Result<()>;
    /// Moves to a position measured from the beginning of the source.
    fn seek(&mut self, position: Duration) -> Result<()>;
}
