use crate::{MediaSource, PlaybackState, PlaybackTimeline, TrackMetadata};
use anyhow::Result;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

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

/// Identifies a video output surface and its optional CPU snapshot on Android.
#[cfg(target_os = "android")]
pub struct AndroidVideoFrame {
    /// The opening's session identity in the Android host.
    pub session: i64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Whether the Android decoder can present live video for this snapshot.
    pub live: bool,
    /// Optional top-to-bottom straight-alpha RGBA8 pixels.
    pub rgba: Option<bytes::Bytes>,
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
    /// A video surface backed by the Android media decoder.
    #[cfg(target_os = "android")]
    AndroidFrame {
        /// The output surface and any available CPU pixels.
        frame: AndroidVideoFrame,
        /// A sample of the presentation clock.
        timestamp: Option<Duration>,
    },
    /// A fresh video clock sample independent of CPU frame delivery.
    #[cfg(target_os = "android")]
    AndroidPosition(Duration),
    /// A frame retained in the browser's decoder or GPU memory.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    BrowserFrame {
        /// The immutable source frame.
        frame: crate::BrowserVideoFrame,
        /// Presentation timestamp on the source timeline.
        timestamp: Option<Duration>,
    },
    /// A timed text cue for application composition, or a reset on a discontinuity.
    Subtitle(Option<SubtitleCue>),
    /// On-demand playback should wait below 100 percent and may resume at 100.
    Buffering(u8),
    /// Duration and seekability became available or changed.
    Timeline(PlaybackTimeline),
    /// Track tags that became available after opening.
    Metadata(Arc<TrackMetadata>),
    /// The session changed playback state.
    State(PlaybackState),
    /// The host interrupted the user's playback request, for example after losing audio focus.
    Suspended,
}

/// Delivers events from the backend's streaming threads.
pub type VideoObserver = Arc<dyn Fn(VideoEvent) + Send + Sync>;

/// Interrupts backend preparation when a video opening is superseded or its player closes.
#[derive(Default)]
pub struct VideoOpenCancellation(Mutex<OpenState>);

#[derive(Default)]
struct OpenState {
    cancelled: bool,
    wake: Option<Box<dyn FnOnce() + Send>>,
}

impl VideoOpenCancellation {
    /// Replaces the wake-up for the current wait, or runs it immediately if already cancelled.
    /// Use a nonblocking callback so cancellation can be requested from the UI thread.
    pub fn on_cancel(&self, wake: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock().unwrap();
        if state.cancelled {
            drop(state);
            wake();
        } else {
            state.wake = Some(Box::new(wake));
        }
    }

    /// Wakes the pending open and marks future waits as cancelled.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        state.cancelled = true;
        let wake = state.wake.take();
        drop(state);
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// An independent decoder for preview frames. Requests on a decoder are serialized.
pub trait VideoFrameExtractor: Send {
    /// Reads RGBA pixels at the requested time, yielding while the backend decodes.
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>>;
}

/// Opens a paused video session on the playback worker.
pub trait VideoBackend {
    /// Opens a reusable frame decoder. Opening and extracting can block.
    fn open_frame_extractor(
        &mut self,
        _source: &MediaSource,
    ) -> Result<Box<dyn VideoFrameExtractor>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "independent video frame extraction is unavailable",
        )
        .into())
    }

    /// Offers decoder-native NV12 output to a compatible destination. Backends with
    /// system-memory output deliver their usual RGBA frames to the observer.
    #[cfg(target_os = "linux")]
    fn open_with_dma_buf(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        _modifiers: &[u64],
        _present: Arc<dyn Fn(crate::frame::DmaBufVideoFrame) -> Result<()> + Send + Sync>,
    ) -> Result<Box<dyn VideoSession>> {
        self.open(source, notify, cancel)
    }

    /// Offers decoder-native `IOSurface` BGRA8 output to a compatible Metal destination.
    /// Backends without `IOSurface` support deliver standard RGBA frames to the observer.
    #[cfg(target_os = "macos")]
    fn open_with_iosurface(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        _present: Arc<dyn Fn(crate::frame::IoSurfaceVideoFrame) -> Result<()> + Send + Sync>,
    ) -> Result<Box<dyn VideoSession>> {
        self.open(source, notify, cancel)
    }

    /// Offers a Direct3D device and queue for playback into GPU textures.
    #[cfg(target_os = "windows")]
    fn open_with_dx12(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        _device: Arc<dyn crate::frame::Dx12VideoDevice>,
        _present: crate::frame::Dx12Presenter,
    ) -> Result<Box<dyn VideoSession>> {
        self.open(source, notify, cancel)
    }

    /// Prepares the source and delivers its first displayable frame while paused.
    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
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
    /// Replaces a lost Direct3D output while preserving the playback timeline.
    #[cfg(target_os = "windows")]
    fn set_dx12_output(
        &mut self,
        _device: Arc<dyn crate::frame::Dx12VideoDevice>,
        _present: crate::frame::Dx12Presenter,
    ) -> Result<()> {
        Ok(())
    }

    /// Whether the session can report its initial timeline immediately.
    fn timeline_ready(&self) -> bool {
        true
    }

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

    /// Buffered intervals on the media timeline, or none when the decoder cannot report them.
    fn buffered_ranges(&self) -> Option<Vec<std::ops::Range<Duration>>> {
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
