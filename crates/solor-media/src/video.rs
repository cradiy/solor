#[cfg(target_os = "android")]
mod android;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod browser;
mod controls;
mod thumbnail;
mod tracks;
mod view;
pub use tracks::{AudioTrack, SubtitleTrack};
pub use view::video_container;

use anyhow::{Context as _, Result, anyhow, ensure};
use event_listener::Event;
use futures_channel::oneshot;
use solor::{AsyncContext, Context, DisplayImage, ImageAsset};
use solor_media_core::{
    MediaArtwork, MediaSource, PlaybackState, PlaybackTimeline, SeekMode, StreamInfo, SubtitleCue,
    TrackMetadata, VideoBackend, VideoEvent, VideoOpenCancellation, VideoSession,
};
#[cfg(target_family = "wasm")]
use std::{cell::RefCell, rc::Rc as PlayerRef};
use std::{
    collections::VecDeque,
    num::NonZeroU64,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
#[cfg(not(target_family = "wasm"))]
use std::{sync::Arc as PlayerRef, sync::Condvar, thread};

/// Identifies one opening of a video, including a reload of the same source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoSourceId(NonZeroU64);

impl VideoSourceId {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("video source IDs exhausted");
        Self(NonZeroU64::new(id).expect("video source IDs start at one"))
    }
}

/// The latest displayable frame and transport state of a video player.
#[derive(Clone, Debug)]
pub struct VideoPlayback {
    /// The current opening, or none before the first source is selected.
    pub source_id: Option<VideoSourceId>,
    /// State reported by the selected session.
    pub state: PlaybackState,
    /// Whether playback should run as soon as enough data is available.
    pub play_requested: bool,
    /// Current refill progress (0–99), or none when the source is ready or has no report.
    pub buffering_percent: Option<u8>,
    /// Application cover selected for this opening.
    pub artwork: MediaArtwork,
    /// Media seconds per second of playback.
    pub rate: f64,
    /// Positive speeds supported by the current opening, including normal speed.
    pub rate_range: std::ops::RangeInclusive<f64>,
    /// Linear audio volume from zero to one, retained while muted.
    pub volume: f32,
    /// Whether audio output is silenced.
    pub muted: bool,
    /// The most recent frame, shared with any views displaying it.
    pub frame: Option<DisplayImage>,
    cue: Option<SubtitleCue>,
    /// Total presentation time when supplied by the session.
    pub duration: Option<Duration>,
    /// Whether the source accepts a time seek, once preparation finishes.
    pub seekable: Option<bool>,
    /// Source timestamp of the displayed frame, when available.
    pub timestamp: Option<Duration>,
}

impl VideoPlayback {
    fn session_source(&self, expected: Option<VideoSourceId>) -> Result<VideoSourceId> {
        let source = self.source_id.context("no video source is open")?;
        ensure!(
            expected.is_none_or(|id| id == source),
            "video opening changed"
        );
        if let PlaybackState::Failed(error) = &self.state {
            anyhow::bail!("{error}");
        }
        Ok(source)
    }

    /// The text subtitle visible at the displayed frame, for application-drawn captions.
    pub fn subtitle(&self) -> Option<&SubtitleCue> {
        let cue = self.cue.as_ref()?;
        let position = self.timestamp?;
        (position >= cue.start && cue.end.is_none_or(|end| position < end)).then_some(cue)
    }

    /// The gain applied to the video’s audio track, including mute.
    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

struct Status {
    #[cfg(any(target_os = "windows", target_os = "ios"))]
    output_listener: Option<Arc<solor::platform::VideoOutputListener>>,
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ))]
    output: Option<Arc<dyn solor::platform::VideoOutput>>,
    source: Option<Arc<MediaSource>>,
    preparing: Option<Arc<VideoOpenCancellation>>,
    metadata: Arc<TrackMetadata>,
    controls_revision: u64,
    timeline_revision: u64,
    clock_anchor: Duration,
    commands: VecDeque<(VideoSourceId, Command)>,
    revision: u64,
    closed: bool,
    playback: VideoPlayback,
}

struct Shared {
    status: Mutex<Status>,
    controls_changed: Event,
    changed: Event,
    #[cfg(not(target_family = "wasm"))]
    ready: Condvar,
}

enum Change {
    Presentation,
    Controls,
}

impl Shared {
    fn notify(&self, mut status: MutexGuard<'_, Status>, change: Change) {
        status.revision += 1;
        let controls = matches!(change, Change::Controls);
        if controls {
            status.controls_revision += 1;
        }
        drop(status);
        if controls {
            self.controls_changed.notify(usize::MAX);
        }
        self.changed.notify(usize::MAX);
    }

    fn publish(&self, id: VideoSourceId, event: VideoEvent) {
        match event {
            VideoEvent::State(state) => self.update(id, Change::Controls, |status| {
                let interrupted = cfg!(target_family = "wasm")
                    && state == PlaybackState::Paused
                    && status.playback.play_requested;
                if state == status.playback.state && !interrupted {
                    return false;
                }
                if interrupted {
                    status.playback.play_requested = false;
                }
                if matches!(state, PlaybackState::Ended | PlaybackState::Failed(_)) {
                    status.playback.play_requested = false;
                    status.playback.cue = None;
                    status.playback.buffering_percent = None;
                }
                status.playback.state = state;
                true
            }),
            VideoEvent::Suspended => self.update(id, Change::Controls, |status| {
                if status.playback.state == PlaybackState::Paused && !status.playback.play_requested
                {
                    return false;
                }
                status.playback.state = PlaybackState::Paused;
                status.playback.play_requested = false;
                true
            }),
            VideoEvent::Timeline(timeline) => self.update(id, Change::Controls, |status| {
                if status.playback.duration == timeline.duration
                    && status.playback.seekable == Some(timeline.seekable)
                {
                    return false;
                }
                status.playback.duration = timeline.duration;
                status.playback.seekable = Some(timeline.seekable);
                status.clock_anchor = timeline.position;
                true
            }),
            VideoEvent::Metadata(mut metadata) => self.update(id, Change::Controls, |status| {
                if metadata.cover.is_none() && status.metadata.cover.is_some() {
                    Arc::make_mut(&mut metadata)
                        .cover
                        .clone_from(&status.metadata.cover);
                }
                status.metadata = metadata;
                true
            }),
            VideoEvent::Buffering(percent) => self.update(id, Change::Presentation, |status| {
                let progress = (percent < 100).then_some(percent);
                let previous = status.playback.buffering_percent;
                if progress == previous
                    || (status.playback.state == PlaybackState::Ended
                        && !status.playback.play_requested)
                {
                    return false;
                }
                status.playback.buffering_percent = progress;
                #[cfg(not(target_family = "wasm"))]
                if status.playback.play_requested
                    && previous.is_some() != progress.is_some()
                    && !status.commands.iter().any(|(source, cmd)| {
                        *source == id && matches!(cmd, Command::ApplyBuffering)
                    })
                {
                    status.commands.push_back((id, Command::ApplyBuffering));
                    self.ready.notify_one();
                }
                true
            }),
            VideoEvent::Subtitle(cue) => self.update(id, Change::Presentation, |status| {
                if status.playback.cue == cue {
                    return false;
                }
                status.playback.cue = cue;
                true
            }),
            VideoEvent::Frame(frame) => {
                match ImageAsset::from_shared_rgba8(frame.width, frame.height, frame.rgba) {
                    Ok(image) => self.present(id, image.into(), frame.timestamp),
                    Err(error) => self.publish(
                        id,
                        VideoEvent::State(PlaybackState::Failed(error.to_string())),
                    ),
                }
            }
            #[cfg(target_os = "android")]
            VideoEvent::AndroidFrame { frame, timestamp } => match android::display_image(frame) {
                Ok(image) => self.present(id, image, timestamp),
                Err(error) => self.publish(
                    id,
                    VideoEvent::State(PlaybackState::Failed(error.to_string())),
                ),
            },
            #[cfg(target_os = "android")]
            VideoEvent::AndroidPosition(position) => {
                self.update(id, Change::Presentation, |status| {
                    if status.playback.timestamp == Some(position) {
                        return false;
                    }
                    status.playback.timestamp = Some(position);
                    true
                })
            }
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            VideoEvent::BrowserFrame { frame, timestamp } => {
                self.present(id, browser::display_image(frame), timestamp);
            }
        }
    }

    fn present(&self, id: VideoSourceId, image: DisplayImage, timestamp: Option<Duration>) {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let mut initial_cover = None;
        self.update(id, Change::Presentation, |status| {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            if status.playback.frame.is_none()
                && status.playback.artwork == MediaArtwork::Automatic
                && status.metadata.cover.is_none()
            {
                initial_cover = Some(status.metadata.clone());
            }
            #[cfg(target_os = "android")]
            if android::has_pixels(&image)
                && status
                    .playback
                    .frame
                    .as_ref()
                    .is_none_or(|frame| !android::has_pixels(frame))
                && status.playback.artwork == MediaArtwork::Automatic
                && status.metadata.cover.is_none()
            {
                status.commands.push_back((id, Command::Thumbnail));
                self.ready.notify_one();
            }
            status.playback.frame = Some(image);
            status.playback.timestamp = timestamp;
            true
        });
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        if let Some(original) = initial_cover {
            let metadata = thumbnail::with_cover(original, self, id);
            self.update(id, Change::Controls, |status| {
                if status.metadata.cover.is_some() || metadata.cover.is_none() {
                    return false;
                }
                status.metadata = metadata;
                true
            });
        }
    }

    fn update(&self, id: VideoSourceId, change: Change, apply: impl FnOnce(&mut Status) -> bool) {
        let mut status = self.status.lock().unwrap();
        if status.closed
            || status.playback.source_id != Some(id)
            || matches!(status.playback.state, PlaybackState::Failed(_))
            || !apply(&mut status)
        {
            return;
        }
        self.notify(status, change);
    }
}

struct Opening {
    cancel: Arc<VideoOpenCancellation>,
    source: Arc<MediaSource>,
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ))]
    output: Option<Arc<dyn solor::platform::VideoOutput>>,
}

enum Command {
    Open(Opening),
    #[cfg(any(target_os = "windows", target_os = "ios"))]
    ReplaceOutput(Arc<dyn solor::platform::VideoOutput>),
    Thumbnail,
    Rate(f64, Option<oneshot::Sender<Result<()>>>),
    AudioTracks(futures_channel::oneshot::Sender<Vec<StreamInfo>>),
    SubtitleTracks(futures_channel::oneshot::Sender<Vec<StreamInfo>>),
    SelectSubtitle(Option<String>, futures_channel::oneshot::Sender<Result<()>>),
    SelectAudio(String, futures_channel::oneshot::Sender<Result<()>>),
    Play,
    Pause,
    Toggle,
    #[cfg(not(target_family = "wasm"))]
    ApplyBuffering,
    Stop,
    Timeline(futures_channel::oneshot::Sender<Option<PlaybackTimeline>>),
    BufferedRanges(oneshot::Sender<Option<Vec<std::ops::Range<Duration>>>>),
    NextFrame,
    Seek(Duration, SeekMode),
    Volume,
}

struct Controller {
    shared: Arc<Shared>,
    #[cfg(not(target_family = "wasm"))]
    worker: Option<thread::JoinHandle<()>>,
    #[cfg(target_family = "wasm")]
    worker: RefCell<Worker>,
}

impl Controller {
    fn dispatch(&self) {
        #[cfg(target_family = "wasm")]
        if let Ok(mut worker) = self.worker.try_borrow_mut() {
            // Keep play() on the originating browser user-activation stack.
            while worker.process(&self.shared, self.shared.status.lock().unwrap()) {}
        }
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        let mut status = self.shared.status.lock().unwrap();
        status.closed = true;
        status.commands.clear();
        let preparing = status.preparing.take();
        drop(status);
        if let Some(pending) = preparing {
            pending.cancel();
        }
        self.shared.controls_changed.notify(usize::MAX);
        self.shared.changed.notify(usize::MAX);
        // Complete native session teardown before the host releases its rendering device.
        #[cfg(not(target_family = "wasm"))]
        {
            self.shared.ready.notify_one();
            if let Some(worker) = self.worker.take()
                && worker.thread().id() != thread::current().id()
                && worker.join().is_err()
            {
                log::error!("Video worker panicked during shutdown");
            }
        }
    }
}

/// A shared video player with a single retained presentation frame.
#[derive(Clone)]
pub struct VideoPlayer(PlayerRef<Controller>);

impl VideoPlayer {
    /// Starts a playback worker using the selected video backend.
    #[cfg(not(target_family = "wasm"))]
    pub fn with_backend(backend: impl VideoBackend + Send + 'static) -> Result<Self> {
        let shared = Self::initial_state();
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("solor-video".into())
            .spawn(move || run(backend, state))?;
        Ok(Self(PlayerRef::new(Controller {
            shared,
            worker: Some(worker),
        })))
    }

    /// Creates a player with a browser-thread video backend.
    #[cfg(target_family = "wasm")]
    pub fn with_backend(backend: impl VideoBackend + 'static) -> Result<Self> {
        Ok(Self(PlayerRef::new(Controller {
            shared: Self::initial_state(),
            worker: RefCell::new(Worker::new(backend)),
        })))
    }

    fn initial_state() -> Arc<Shared> {
        Arc::new(Shared {
            status: Mutex::new(Status {
                #[cfg(any(
                    target_os = "linux",
                    target_os = "macos",
                    target_os = "ios",
                    target_os = "windows"
                ))]
                output: None,
                #[cfg(any(target_os = "windows", target_os = "ios"))]
                output_listener: None,
                source: None,
                preparing: None,
                metadata: Default::default(),
                controls_revision: 0,
                timeline_revision: 0,
                clock_anchor: Duration::ZERO,
                commands: VecDeque::new(),
                revision: 0,
                closed: false,
                playback: VideoPlayback {
                    source_id: None,
                    artwork: MediaArtwork::Automatic,
                    state: PlaybackState::Idle,
                    play_requested: false,
                    buffering_percent: None,
                    rate: 1.0,
                    rate_range: 1.0..=1.0,
                    volume: 1.0,
                    muted: false,
                    frame: None,
                    cue: None,
                    timestamp: None,
                    duration: None,
                    seekable: None,
                },
            }),
            controls_changed: Event::new(),
            changed: Event::new(),
            #[cfg(not(target_family = "wasm"))]
            ready: Condvar::new(),
        })
    }

    /// Selects the rendering device used when opening or reloading a source.
    pub fn set_output_window(&self, window: &solor::platform::WindowHandle) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.0.shared.status.lock().unwrap().output = window.video_output();
        }
        #[cfg(target_os = "ios")]
        {
            let shared = Arc::downgrade(&self.0.shared);
            let listener: Arc<solor::platform::VideoOutputListener> = Arc::new(move |next| {
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let mut status = shared.status.lock().unwrap();
                status.output = Some(next.clone());
                if let Some(id) = status.playback.source_id {
                    status
                        .commands
                        .retain(|(_, cmd)| !matches!(cmd, Command::ReplaceOutput(_)));
                    status
                        .commands
                        .push_back((id, Command::ReplaceOutput(next)));
                    shared.ready.notify_one();
                }
            });
            let output = window.video_output();
            let mut status = self.0.shared.status.lock().unwrap();
            status.output = output;
            status.output_listener = Some(listener.clone());
            drop(status);
            window.observe_video_output(&listener);
        }
        #[cfg(target_os = "windows")]
        {
            let shared = Arc::downgrade(&self.0.shared);
            let listener: Arc<solor::platform::VideoOutputListener> = Arc::new(move |next| {
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let mut status = shared.status.lock().unwrap();
                status.output = Some(next.clone());
                if let Some(id) = status.playback.source_id {
                    status
                        .commands
                        .retain(|(_, cmd)| !matches!(cmd, Command::ReplaceOutput(_)));
                    status
                        .commands
                        .push_back((id, Command::ReplaceOutput(next)));
                    shared.ready.notify_one();
                }
            });
            let output = window.video_output();
            let mut status = self.0.shared.status.lock().unwrap();
            status.output = output;
            status.output_listener = Some(listener.clone());
            drop(status);
            window.observe_video_output(&listener);
        }
        #[cfg(not(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "ios",
            target_os = "windows"
        )))]
        let _ = window;
    }

    /// Replaces the displayed source and prepares its first frame paused.
    pub fn open(&self, source: impl Into<MediaSource>) -> Result<()> {
        self.prepare(Some((source.into(), MediaArtwork::Automatic)))
    }

    /// Opens a video with an application-supplied cover for system media controls.
    pub fn open_with_artwork(
        &self,
        source: impl Into<MediaSource>,
        artwork: impl TryInto<MediaArtwork, Error: Into<anyhow::Error>>,
    ) -> Result<()> {
        self.prepare(Some((
            source.into(),
            artwork.try_into().map_err(Into::into)?,
        )))
    }

    /// Replaces the current cover without changing playback. Use `MediaArtwork::Automatic` to restore the source cover.
    pub fn set_artwork(
        &self,
        artwork: impl TryInto<MediaArtwork, Error: Into<anyhow::Error>>,
    ) -> Result<()> {
        self.update_artwork(None, artwork.try_into().map_err(Into::into)?)
    }

    /// Applies a cover only if the opening that requested it is still selected.
    pub fn set_artwork_if_current(
        &self,
        source: VideoSourceId,
        artwork: impl TryInto<MediaArtwork, Error: Into<anyhow::Error>>,
    ) -> Result<()> {
        self.update_artwork(Some(source), artwork.try_into().map_err(Into::into)?)
    }

    fn update_artwork(&self, expected: Option<VideoSourceId>, artwork: MediaArtwork) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        if expected.is_some() && expected != status.playback.source_id {
            return Ok(());
        }
        let id = status
            .playback
            .source_id
            .ok_or_else(|| anyhow!("no video source is open"))?;
        if status.playback.artwork != artwork {
            if artwork == MediaArtwork::Automatic && status.metadata.cover.is_none() {
                self.send(&mut status, id, Command::Thumbnail)?;
            }
            status.playback.artwork = artwork;
            self.0.shared.notify(status, Change::Controls);
            self.0.dispatch();
        }
        Ok(())
    }

    /// Reopens the current source with its original request and pauses at the first frame.
    pub fn reload(&self) -> Result<()> {
        self.prepare(None)
    }

    fn prepare(&self, source: Option<(MediaSource, MediaArtwork)>) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        let (source, artwork) = match source {
            Some(opening) => opening,
            None => (
                status
                    .source
                    .as_deref()
                    .cloned()
                    .ok_or_else(|| anyhow!("no video source is open"))?,
                status.playback.artwork.clone(),
            ),
        };
        let source = Arc::new(source);
        let id = VideoSourceId::new();
        let cancel = Arc::<VideoOpenCancellation>::default();
        let opening = Opening {
            cancel: cancel.clone(),
            source: source.clone(),
            #[cfg(any(
                target_os = "linux",
                target_os = "macos",
                target_os = "ios",
                target_os = "windows"
            ))]
            output: status.output.clone(),
        };
        self.send(&mut status, id, Command::Open(opening))?;
        let previous = status.preparing.replace(cancel);
        status.source = Some(source);
        status.metadata = Default::default();
        status.clock_anchor = Duration::ZERO;
        status.timeline_revision = 0;
        status.playback = VideoPlayback {
            source_id: Some(id),
            artwork,
            state: PlaybackState::Loading,
            play_requested: false,
            buffering_percent: None,
            rate: 1.0,
            rate_range: 1.0..=1.0,
            volume: status.playback.volume,
            muted: status.playback.muted,
            frame: None,
            cue: None,
            timestamp: None,
            duration: None,
            seekable: None,
        };
        self.0.shared.notify(status, Change::Controls);
        if let Some(previous) = previous {
            previous.cancel();
        }
        self.0.dispatch();
        Ok(())
    }

    /// Starts or resumes the selected video.
    pub fn play(&self) -> Result<()> {
        self.transport(None, Command::Play)
    }
    /// Pauses on the current frame.
    pub fn pause(&self) -> Result<()> {
        self.transport(None, Command::Pause)
    }
    /// Toggles playback in command order.
    pub fn toggle_playback(&self) -> Result<()> {
        self.transport(None, Command::Toggle)
    }

    /// Stops the video and returns it to the beginning.
    pub fn stop(&self) -> Result<()> {
        self.transport(None, Command::Stop)
    }

    /// Pauses playback and advances to the next decoded video frame.
    pub fn next_frame(&self) -> Result<()> {
        self.transport(None, Command::NextFrame)
    }

    /// Requests a new presentation time, including while paused.
    pub fn seek(&self, position: Duration) -> Result<()> {
        self.transport(None, Command::Seek(position, SeekMode::Accurate))
    }

    /// Seeks only if this opening is still current when the command is submitted.
    pub fn seek_if_current(
        &self,
        source: VideoSourceId,
        position: Duration,
        mode: SeekMode,
    ) -> Result<()> {
        self.transport(Some(source), Command::Seek(position, mode))
    }

    /// Changes speed in the current opening. Returns when the backend accepts the change.
    pub async fn set_playback_rate(&self, rate: f64) -> Result<()> {
        ensure!(
            rate.is_finite() && rate > 0.0,
            "playback rate must be finite and positive"
        );
        let (_, result) = self
            .session_command(None, |reply| Command::Rate(rate, Some(reply)))
            .await?;
        result
    }

    async fn session_command<T>(
        &self,
        expected: Option<VideoSourceId>,
        command: impl FnOnce(oneshot::Sender<T>) -> Command,
    ) -> Result<(VideoSourceId, T)> {
        let (reply, answer) = oneshot::channel();
        let source = {
            let mut status = self.0.shared.status.lock().unwrap();
            let id = status.playback.session_source(expected)?;
            self.send(&mut status, id, command(reply))?;
            id
        };
        self.0.dispatch();
        let result = answer.await;
        self.0
            .shared
            .status
            .lock()
            .unwrap()
            .playback
            .session_source(Some(source))?;
        Ok((source, result?))
    }

    /// Queries buffered intervals for the current opening. An empty list means
    /// no media is buffered. `None` means the decoder cannot report coverage.
    pub async fn buffered_ranges(&self) -> Result<Option<Vec<std::ops::Range<Duration>>>> {
        let (_, ranges) = self.session_command(None, Command::BufferedRanges).await?;
        Ok(ranges)
    }

    /// Sets linear volume from zero to one and unmutes the player.
    pub fn set_volume(&self, volume: f32) -> Result<()> {
        ensure!(
            (0.0..=1.0).contains(&volume),
            "volume must be between zero and one"
        );
        self.output(Some(volume), false)
    }

    /// Silences or restores output while preserving the chosen volume.
    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.output(None, muted)
    }

    fn output(&self, volume: Option<f32>, muted: bool) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        let volume = volume.unwrap_or(status.playback.volume);
        if (volume, muted) == (status.playback.volume, status.playback.muted) {
            return Ok(());
        }
        if let Some(id) = status.playback.source_id
            && !matches!(status.playback.state, PlaybackState::Failed(_))
        {
            self.send(&mut status, id, Command::Volume)?;
        }
        status.playback.volume = volume;
        status.playback.muted = muted;
        self.0.shared.notify(status, Change::Controls);
        self.0.dispatch();
        Ok(())
    }

    fn transport(&self, expected: Option<VideoSourceId>, command: Command) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        if expected.is_some() && expected != status.playback.source_id {
            return Ok(());
        }
        let id = status
            .playback
            .source_id
            .ok_or_else(|| anyhow!("no video source is open"))?;
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        if matches!(command, Command::Seek(..)) {
            ensure!(
                status.playback.seekable != Some(false),
                "source is not seekable"
            );
        }
        self.send(&mut status, id, command)?;
        drop(status);
        self.0.dispatch();
        Ok(())
    }

    fn send(&self, status: &mut Status, id: VideoSourceId, command: Command) -> Result<()> {
        #[cfg(not(target_family = "wasm"))]
        ensure!(
            self.0
                .worker
                .as_ref()
                .is_some_and(|worker| !worker.is_finished()),
            "video playback worker stopped"
        );
        if matches!(command, Command::Open(_)) {
            status.commands.clear();
        }
        if matches!(command, Command::Seek(..))
            && let Some((source, tail @ Command::Seek(_, SeekMode::Preview))) =
                status.commands.back_mut()
            && *source == id
        {
            *tail = command;
            return Ok(());
        }
        ensure!(status.commands.len() < 32, "video command queue is full");
        status.commands.push_back((id, command));
        #[cfg(not(target_family = "wasm"))]
        self.0.shared.ready.notify_one();
        Ok(())
    }

    /// Reads the latest frame and transport state.
    pub fn playback(&self) -> VideoPlayback {
        self.0.shared.status.lock().unwrap().playback.clone()
    }

    /// Subscribes to current and subsequent presentation updates.
    pub fn subscribe(&self) -> VideoUpdates {
        VideoUpdates {
            shared: self.0.shared.clone(),
            seen: None,
        }
    }

    /// Delivers the latest snapshot on the UI thread while the component is mounted.
    pub fn observe(
        &self,
        cx: &mut Context<'_>,
        mut changed: impl FnMut(&VideoPlayback, &AsyncContext) -> Result<()> + 'static,
    ) {
        let mut updates = self.subscribe();
        cx.spawn(move |cx| async move {
            while let Some(snapshot) = updates.next().await {
                changed(&snapshot, &cx)?;
            }
            Ok(())
        });
    }
}

/// A coalescing subscription that does not keep its player alive.
pub struct VideoUpdates {
    shared: Arc<Shared>,
    seen: Option<u64>,
}

impl VideoUpdates {
    /// Waits for a new snapshot, or returns none after the last player handle is released.
    pub async fn next(&mut self) -> Option<VideoPlayback> {
        loop {
            let wait = self.shared.changed.listen();
            {
                let status = self.shared.status.lock().unwrap();
                if status.closed {
                    return None;
                }
                if self.seen != Some(status.revision) {
                    self.seen = Some(status.revision);
                    return Some(status.playback.clone());
                }
            }
            wait.await;
        }
    }
}

#[cfg(target_os = "windows")]
fn dx12_presenter(
    target: Arc<Shared>,
    id: VideoSourceId,
    output: Arc<dyn solor::platform::VideoOutput>,
) -> solor_media_core::frame::Dx12Presenter {
    Arc::new(move |frame, timestamp| {
        target.present(id, output.import(frame)?, timestamp);
        Ok(())
    })
}

fn open_session(
    backend: &mut dyn VideoBackend,
    opening: Opening,
    shared: &Arc<Shared>,
    id: VideoSourceId,
) -> Result<Box<dyn VideoSession>> {
    let target = shared.clone();
    let notify: solor_media_core::VideoObserver = Arc::new(move |event| target.publish(id, event));
    #[cfg(target_os = "linux")]
    if let Some(output) = opening.output {
        let sink = output.clone();
        let target = shared.clone();
        return backend.open_with_dma_buf(
            &opening.source,
            notify,
            &opening.cancel,
            output.modifiers(),
            Arc::new(move |frame| {
                let timestamp = frame.timestamp;
                let image = sink.import(frame)?;
                target.present(id, image, timestamp);
                Ok(())
            }),
        );
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Some(output) = opening.output {
        let sink = output.clone();
        let target = shared.clone();
        return backend.open_with_iosurface(
            &opening.source,
            notify,
            &opening.cancel,
            Arc::new(move |frame| {
                let timestamp = frame.timestamp;
                let image = sink.import(frame)?;
                target.present(id, image, timestamp);
                Ok(())
            }),
        );
    }
    #[cfg(target_os = "windows")]
    if let Some(output) = opening.output {
        let target = shared.clone();
        return backend.open_with_dx12(
            &opening.source,
            notify,
            &opening.cancel,
            output.clone(),
            dx12_presenter(target, id, output),
        );
    }
    backend.open(&opening.source, notify, &opening.cancel)
}

#[cfg(not(target_family = "wasm"))]
fn run(backend: impl VideoBackend + 'static, shared: Arc<Shared>) {
    let mut worker = Worker::new(backend);
    loop {
        let status = shared.status.lock().unwrap();
        let status = shared
            .ready
            .wait_while(status, |s| s.commands.is_empty() && !s.closed)
            .unwrap();
        if !worker.process(&shared, status) {
            return;
        }
    }
}

struct Worker {
    backend: Box<dyn VideoBackend>,
    session: Option<Box<dyn VideoSession>>,
}

impl Worker {
    fn new(backend: impl VideoBackend + 'static) -> Self {
        Self {
            backend: Box::new(backend),
            session: None,
        }
    }

    fn process(&mut self, shared: &Arc<Shared>, mut status: MutexGuard<'_, Status>) -> bool {
        if status.closed {
            return false;
        }
        let Some((id, mut command)) = status.commands.pop_front() else {
            return false;
        };
        let (volume, should_play, replay) = {
            if status.playback.source_id != Some(id)
                || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                return true;
            }
            let was_requested = status.playback.play_requested;
            match command {
                Command::Play => status.playback.play_requested = true,
                Command::Toggle => status.playback.play_requested = !status.playback.play_requested,
                Command::Pause | Command::Stop | Command::NextFrame => {
                    status.playback.play_requested = false
                }
                Command::Seek(ref mut target, _)
                    if let Some(duration) = status.playback.duration =>
                {
                    *target = (*target).min(duration);
                }
                _ => {}
            }
            let replay = matches!(command, Command::Play | Command::Toggle)
                && status.playback.play_requested
                && status.playback.state == PlaybackState::Ended;
            #[cfg(not(target_family = "wasm"))]
            if matches!(command, Command::ApplyBuffering) && !status.playback.play_requested {
                return true;
            }
            let volume = status.playback.effective_volume();
            let should_play = status.playback.play_requested
                && (cfg!(target_family = "wasm") || status.playback.buffering_percent.is_none());
            if was_requested != status.playback.play_requested {
                shared.notify(status, Change::Presentation);
            } else {
                drop(status);
            }
            (volume, should_play, replay)
        };
        let jump = match &command {
            Command::Seek(t, SeekMode::Accurate) => Some(Some(*t)),
            Command::NextFrame => Some(None),
            Command::Stop => Some(Some(Duration::ZERO)),
            _ if replay => Some(Some(Duration::ZERO)),
            _ => None,
        };
        let pausing = matches!(command, Command::Pause | Command::Toggle) && !should_play;
        let stopped = matches!(command, Command::Stop);
        let result = match (command, self.session.as_mut()) {
            (Command::Open(opening), _) => {
                drop(self.session.take());
                let result = open_session(self.backend.as_mut(), opening, shared, id);
                {
                    let mut status = shared.status.lock().unwrap();
                    if status.closed || status.playback.source_id != Some(id) {
                        return true;
                    }
                    status.preparing = None;
                }
                result.map(|mut opened| {
                    opened.set_volume(volume);
                    let duration = opened.duration();
                    let seekable = opened.timeline_ready().then(|| opened.is_seekable());
                    let rates = opened.playback_rate_range();
                    let metadata =
                        thumbnail::with_cover(opened.metadata().unwrap_or_default(), shared, id);
                    shared.update(id, Change::Controls, |status| {
                        status.metadata = metadata;
                        status.playback.rate_range = rates;
                        if status.playback.seekable.is_none()
                            && let Some(seekable) = seekable
                        {
                            status.playback.duration = duration;
                            status.playback.seekable = Some(seekable);
                        }
                        true
                    });
                    self.session = Some(opened);
                })
            }
            #[cfg(target_os = "windows")]
            (Command::ReplaceOutput(output), Some(s)) => {
                s.set_dx12_output(output.clone(), dx12_presenter(shared.clone(), id, output))
            }
            #[cfg(target_os = "ios")]
            (Command::ReplaceOutput(output), Some(s)) => {
                let sink = output;
                let target = shared.clone();
                s.set_iosurface_output(Arc::new(move |frame| {
                    let timestamp = frame.timestamp;
                    let image = sink.import(frame)?;
                    target.present(id, image, timestamp);
                    Ok(())
                }))
            }
            (Command::Rate(rate, reply), Some(s)) => {
                let result = s.set_playback_rate(rate);
                if result.is_ok() {
                    shared.update(id, Change::Controls, |status| {
                        if status.playback.rate == rate {
                            return false;
                        }
                        status.playback.rate = rate;
                        true
                    });
                }
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                } else if let Err(error) = result {
                    log::warn!("Could not set video playback rate: {error:#}");
                }
                return true;
            }
            (Command::AudioTracks(reply), Some(s)) => {
                let _ = reply.send(s.audio_streams());
                return true;
            }
            (Command::SelectAudio(stream, reply), Some(s)) => {
                let _ = reply.send(s.select_audio_stream(&stream));
                return true;
            }
            (Command::SubtitleTracks(reply), Some(s)) => {
                let _ = reply.send(s.subtitle_streams());
                return true;
            }
            (Command::SelectSubtitle(stream, reply), Some(s)) => {
                let _ = reply.send(s.select_subtitle_stream(stream.as_deref()));
                return true;
            }
            (Command::Thumbnail, Some(_)) => {
                let original = shared.status.lock().unwrap().metadata.clone();
                let metadata = thumbnail::with_cover(original.clone(), shared, id);
                if !Arc::ptr_eq(&original, &metadata) {
                    shared.update(id, Change::Controls, |s| {
                        s.metadata = metadata;
                        true
                    });
                }
                return true;
            }
            (Command::Volume, Some(s)) => {
                s.set_volume(volume);
                Ok(())
            }
            #[cfg(not(target_family = "wasm"))]
            (Command::ApplyBuffering, Some(s)) => {
                if should_play {
                    s.play()
                } else {
                    s.pause()
                }
            }
            (Command::Play | Command::Toggle | Command::Pause, Some(s)) => {
                if should_play {
                    s.play()
                } else {
                    s.pause()
                }
            }
            (Command::Stop, Some(s)) => s.stop(),
            (Command::BufferedRanges(reply), Some(s)) => {
                let _ = reply.send(s.buffered_ranges());
                return true;
            }
            (Command::Timeline(reply), Some(s)) => {
                let position = s.position();
                let status = shared.status.lock().unwrap();
                let _ = reply.send(status.timeline(position.or(status.playback.timestamp)));
                return true;
            }
            (Command::NextFrame, Some(s)) => match s.next_frame() {
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::Unsupported) =>
                {
                    log::warn!("Could not advance video frame: {error:#}");
                    s.pause()
                }
                result => result,
            },
            (Command::Seek(position, mode), Some(s)) if s.is_seekable() => s.seek(position, mode),
            (Command::Seek(..), Some(_)) => return true,
            (_, None) => return true,
        };
        if let Err(error) = result {
            shared.publish(
                id,
                VideoEvent::State(PlaybackState::Failed(format!("{error:#}"))),
            );
            drop(self.session.take());
        } else if let Some(target) = jump {
            shared.update(id, Change::Controls, |status| {
                if stopped {
                    status.playback.state = PlaybackState::Stopped;
                }
                status.clock_anchor = target.or(status.playback.timestamp).unwrap_or_default();
                status.timeline_revision += 1;
                true
            });
        } else if pausing {
            let sampled = self.session.as_ref().and_then(|s| s.position());
            shared.update(id, Change::Controls, |status| {
                let Some(pos) = sampled.or(status.playback.timestamp) else {
                    return false;
                };
                if status.clock_anchor == pos {
                    return false;
                }
                status.clock_anchor = pos;
                true
            });
        }
        true
    }
}
