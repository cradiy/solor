mod view;
pub use view::video_container;

use anyhow::{Result, anyhow, ensure};
use event_listener::Event;
use solor::{AsyncContext, Context, ImageAsset};
use solor_media_core::{
    MediaSource, PlaybackState, SeekMode, VideoBackend, VideoEvent, VideoSession,
};
use std::{
    collections::VecDeque,
    num::NonZeroU64,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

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
    /// Linear audio volume from zero to one, retained while muted.
    pub volume: f32,
    /// Whether audio output is silenced.
    pub muted: bool,
    /// The most recent frame, shared with any views displaying it.
    pub frame: Option<ImageAsset>,
    /// Total presentation time when supplied by the session.
    pub duration: Option<Duration>,
    /// Whether the source accepts a time seek, once preparation finishes.
    pub seekable: Option<bool>,
    /// Source timestamp of the displayed frame, when available.
    pub timestamp: Option<Duration>,
}

impl VideoPlayback {
    /// The gain applied to the video’s audio track, including mute.
    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

struct Status {
    source: Option<Arc<MediaSource>>,
    commands: VecDeque<(VideoSourceId, Command)>,
    revision: u64,
    closed: bool,
    playback: VideoPlayback,
}

struct Shared {
    status: Mutex<Status>,
    changed: Event,
    ready: Condvar,
}

impl Shared {
    fn publish(&self, id: VideoSourceId, event: VideoEvent) {
        match event {
            VideoEvent::State(state) => self.update(id, |snapshot| {
                if state == snapshot.state {
                    return false;
                }
                snapshot.state = state;
                true
            }),
            VideoEvent::Frame(frame) => {
                match ImageAsset::from_rgba8(frame.width, frame.height, frame.rgba) {
                    Ok(image) => self.update(id, |snapshot| {
                        snapshot.frame = Some(image);
                        snapshot.timestamp = frame.timestamp;
                        true
                    }),
                    Err(error) => self.publish(
                        id,
                        VideoEvent::State(PlaybackState::Failed(error.to_string())),
                    ),
                }
            }
        }
    }

    fn update(&self, id: VideoSourceId, apply: impl FnOnce(&mut VideoPlayback) -> bool) {
        let mut status = self.status.lock().unwrap();
        if status.closed
            || status.playback.source_id != Some(id)
            || matches!(status.playback.state, PlaybackState::Failed(_))
            || !apply(&mut status.playback)
        {
            return;
        }
        status.revision += 1;
        drop(status);
        self.changed.notify(usize::MAX);
    }
}

enum Command {
    Open(Arc<MediaSource>),
    Play,
    Pause,
    NextFrame,
    Seek(Duration, SeekMode),
    Volume,
}

struct Controller {
    shared: Arc<Shared>,
    worker: thread::JoinHandle<()>,
}

impl Drop for Controller {
    fn drop(&mut self) {
        let mut status = self.shared.status.lock().unwrap();
        status.closed = true;
        status.commands.clear();
        drop(status);
        self.shared.ready.notify_one();
        self.shared.changed.notify(usize::MAX);
    }
}

/// A shared video player with a single retained presentation frame.
#[derive(Clone)]
pub struct VideoPlayer(Arc<Controller>);

impl VideoPlayer {
    /// Starts a playback worker using the selected video backend.
    pub fn new(backend: impl VideoBackend + Send + 'static) -> Result<Self> {
        let shared = Arc::new(Shared {
            status: Mutex::new(Status {
                source: None,
                commands: VecDeque::new(),
                revision: 0,
                closed: false,
                playback: VideoPlayback {
                    source_id: None,
                    state: PlaybackState::Idle,
                    volume: 1.0,
                    muted: false,
                    frame: None,
                    timestamp: None,
                    duration: None,
                    seekable: None,
                },
            }),
            changed: Event::new(),
            ready: Condvar::new(),
        });
        let state = shared.clone();
        let worker = thread::Builder::new()
            .name("solor-video".into())
            .spawn(move || run(backend, state))?;
        Ok(Self(Arc::new(Controller { shared, worker })))
    }

    /// Replaces the displayed source and prepares its first frame paused.
    pub fn open(&self, source: impl Into<MediaSource>) -> Result<()> {
        self.prepare(Some(Arc::new(source.into())))
    }

    /// Reopens the current source with its original request and pauses at the first frame.
    pub fn reload(&self) -> Result<()> {
        self.prepare(None)
    }

    fn prepare(&self, source: Option<Arc<MediaSource>>) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        let source = source
            .or_else(|| status.source.clone())
            .ok_or_else(|| anyhow!("no video source is open"))?;
        let id = VideoSourceId::new();
        self.send(&mut status, id, Command::Open(source.clone()))?;
        status.source = Some(source);
        status.playback = VideoPlayback {
            source_id: Some(id),
            state: PlaybackState::Loading,
            volume: status.playback.volume,
            muted: status.playback.muted,
            frame: None,
            timestamp: None,
            duration: None,
            seekable: None,
        };
        status.revision += 1;
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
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
        status.revision += 1;
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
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
        self.send(&mut status, id, command)
    }

    fn send(&self, status: &mut Status, id: VideoSourceId, command: Command) -> Result<()> {
        ensure!(
            !self.0.worker.is_finished(),
            "video playback worker stopped"
        );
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

fn run(mut backend: impl VideoBackend, shared: Arc<Shared>) {
    let mut session: Option<Box<dyn VideoSession>> = None;
    loop {
        let (id, command, volume) = {
            let status = shared.status.lock().unwrap();
            let mut status = shared
                .ready
                .wait_while(status, |s| s.commands.is_empty() && !s.closed)
                .unwrap();
            if status.closed {
                break;
            }
            let (id, command) = status
                .commands
                .pop_front()
                .expect("worker woke with a command");
            if status.playback.source_id != Some(id)
                || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                continue;
            }
            (id, command, status.playback.effective_volume())
        };
        let result = match (command, session.as_mut()) {
            (Command::Open(source), _) => {
                drop(session.take());
                let target = shared.clone();
                backend
                    .open(&source, Arc::new(move |event| target.publish(id, event)))
                    .map(|mut opened| {
                        opened.set_volume(volume);
                        let duration = opened.duration();
                        let seekable = opened.is_seekable();
                        shared.update(id, |snapshot| {
                            snapshot.duration = duration;
                            snapshot.seekable = Some(seekable);
                            true
                        });
                        session = Some(opened);
                    })
            }
            (Command::Volume, Some(s)) => {
                s.set_volume(volume);
                Ok(())
            }
            (Command::Play, Some(s)) => s.play(),
            (Command::Pause, Some(s)) => s.pause(),
            (Command::NextFrame, Some(s)) => s.next_frame(),
            (Command::Seek(position, mode), Some(s)) if s.is_seekable() => s.seek(position, mode),
            (Command::Seek(..), Some(_)) => continue,
            (_, None) => continue,
        };
        if let Err(error) = result {
            shared.publish(
                id,
                VideoEvent::State(PlaybackState::Failed(format!("{error:#}"))),
            );
            drop(session.take());
        }
    }
}
