use crate::{MediaSource, PlaybackState, TrackMetadata};
use anyhow::Result;
use std::{sync::Arc, time::Duration};

/// A decoded frame in presentation order, with tightly packed straight-alpha RGBA8 pixels.
pub struct VideoFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Presentation timestamp on the source timeline, when supplied.
    pub timestamp: Option<Duration>,
    /// Top-to-bottom pixel rows.
    pub rgba: bytes::Bytes,
}

/// Plain text for one interval on the video presentation timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleCue {
    /// Inclusive start of the cue.
    pub start: Duration,
    /// Exclusive end, when supplied by the stream.
    pub end: Option<Duration>,
    /// Decoded text, including line breaks.
    pub text: Arc<str>,
}

/// Output from a video session.
pub enum VideoEvent {
    /// A frame due for presentation on the backend's playback clock.
    Frame(VideoFrame),
    /// A timed text cue for application composition, or a reset on a discontinuity.
    Subtitle(Option<SubtitleCue>),
    /// On-demand playback should wait below 100 percent and may resume at 100.
    Buffering(u8),
    /// The session changed playback state.
    State(PlaybackState),
}

/// Delivers events from the backend's streaming threads.
pub type VideoObserver = Arc<dyn Fn(VideoEvent) + Send + Sync>;

/// Opens a paused video session on the playback worker.
pub trait VideoBackend {
    /// Offers decoder-native NV12 output to a compatible destination. Backends with
    /// system-memory output deliver their usual RGBA frames to the observer.
    #[cfg(target_os = "linux")]
    fn open_with_dma_buf(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        _modifiers: &[u64],
        _present: Arc<dyn Fn(crate::frame::DmaBufVideoFrame) -> Result<()> + Send + Sync>,
    ) -> Result<Box<dyn VideoSession>> {
        self.open(source, notify)
    }

    /// Prepares the source and delivers its first displayable frame while paused.
    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
    ) -> Result<Box<dyn VideoSession>>;
}

/// How a video seek chooses the frame to display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekMode {
    /// Decode to the requested presentation time.
    Accurate,
    /// Use a nearby keyframe for interactive scrubbing.
    Preview,
}

/// An audio or subtitle stream reported by a video decoder.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    /// Backend identifier stable for the lifetime of this stream in the session.
    pub id: String,
    /// Track title supplied by the container.
    pub title: Option<String>,
    /// Language code supplied by the container.
    pub language: Option<String>,
    /// Whether this stream is selected for playback.
    pub selected: bool,
}

/// Controls one video source and its accompanying audio on a common clock.
pub trait VideoSession {
    /// Whether this source accepts time-based seeks.
    fn is_seekable(&self) -> bool {
        true
    }

    /// Total presentation time when known after preparation.
    fn duration(&self) -> Option<Duration> {
        None
    }

    /// Reads the current presentation clock, when supplied by the backend.
    fn position(&self) -> Option<Duration> {
        None
    }

    /// Tags and embedded artwork of the prepared source.
    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        None
    }

    /// Lists selectable audio streams in presentation order.
    fn audio_streams(&mut self) -> Vec<StreamInfo> {
        Vec::new()
    }

    /// Switches audio within this session. A rejected selection leaves playback usable.
    fn select_audio_stream(&mut self, _id: &str) -> Result<()> {
        anyhow::bail!("audio stream selection is unavailable")
    }

    /// Lists embedded subtitle streams in presentation order.
    fn subtitle_streams(&mut self) -> Vec<StreamInfo> {
        Vec::new()
    }

    /// Selects an embedded subtitle stream, or disables subtitles with `None`.
    fn select_subtitle_stream(&mut self, id: Option<&str>) -> Result<()> {
        anyhow::ensure!(id.is_none(), "subtitle selection is unavailable");
        Ok(())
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

    /// Sets the linear gain of the accompanying audio from zero to one.
    fn set_volume(&mut self, volume: f32);

    /// Starts or resumes playback.
    fn play(&mut self) -> Result<()>;
    /// Pauses at the current position.
    fn pause(&mut self) -> Result<()>;
    /// Stops playback and prepares the source to play again from the beginning.
    fn stop(&mut self) -> Result<()>;
    /// Pauses and advances to the next decoded video frame, retaining the last frame at end of stream.
    fn next_frame(&mut self) -> Result<()>;
    /// Seeks to a presentation time, updating the displayed frame even while paused.
    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()>;
}
