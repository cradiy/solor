mod view;
pub use view::video_container;

use anyhow::{Result, anyhow, ensure};
use event_listener::Event;
use solor::{AsyncContext, Context, ImageAsset};
use solor_media_core::{MediaSource, PlaybackState, VideoBackend, VideoEvent, VideoSession};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

/// The latest displayable frame and transport state of a video player.
#[derive(Clone, Debug)]
pub struct VideoPlayback {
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
    generation: u64,
    revision: u64,
    closed: bool,
    playback: VideoPlayback,
}

struct Shared {
    status: Mutex<Status>,
    changed: Event,
}

impl Shared {
    fn publish(&self, generation: u64, event: VideoEvent) {
        match event {
            VideoEvent::State(state) => self.update(generation, |snapshot| {
                if state == snapshot.state {
                    return false;
                }
                snapshot.state = state;
                true
            }),
            VideoEvent::Frame(frame) => {
                match ImageAsset::from_rgba8(frame.width, frame.height, frame.rgba) {
                    Ok(image) => self.update(generation, |snapshot| {
                        snapshot.frame = Some(image);
                        snapshot.timestamp = frame.timestamp;
                        true
                    }),
                    Err(error) => self.publish(
                        generation,
                        VideoEvent::State(PlaybackState::Failed(error.to_string())),
                    ),
                }
            }
        }
    }

    fn update(&self, generation: u64, apply: impl FnOnce(&mut VideoPlayback) -> bool) {
        let mut status = self.status.lock().unwrap();
        if status.closed
            || status.generation != generation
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
    Open(MediaSource),
    Play,
    Pause,
    Seek(Duration),
    Volume,
}

struct Controller {
    shared: Arc<Shared>,
    commands: mpsc::SyncSender<(u64, Command)>,
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.shared.status.lock().unwrap().closed = true;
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
                generation: 0,
                revision: 0,
                closed: false,
                playback: VideoPlayback {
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
        });
        let (commands, receiver) = mpsc::sync_channel(32);
        let worker = shared.clone();
        thread::Builder::new()
            .name("solor-video".into())
            .spawn(move || run(backend, receiver, worker))?;
        Ok(Self(Arc::new(Controller { shared, commands })))
    }

    /// Replaces the displayed source and prepares its first frame paused.
    pub fn open(&self, source: impl Into<MediaSource>) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        let generation = status.generation + 1;
        self.send(generation, Command::Open(source.into()))?;
        status.generation = generation;
        status.playback = VideoPlayback {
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
        self.transport(Command::Play)
    }
    /// Pauses on the current frame.
    pub fn pause(&self) -> Result<()> {
        self.transport(Command::Pause)
    }
    /// Requests a new presentation time, including while paused.
    pub fn seek(&self, position: Duration) -> Result<()> {
        self.transport(Command::Seek(position))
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
        if status.generation != 0 && !matches!(status.playback.state, PlaybackState::Failed(_)) {
            self.send(status.generation, Command::Volume)?;
        }
        status.playback.volume = volume;
        status.playback.muted = muted;
        status.revision += 1;
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
        Ok(())
    }

    fn transport(&self, command: Command) -> Result<()> {
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.generation != 0, "no video source is open");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        if matches!(command, Command::Seek(_)) {
            ensure!(
                status.playback.seekable != Some(false),
                "source is not seekable"
            );
        }
        self.send(status.generation, command)
    }

    fn send(&self, generation: u64, command: Command) -> Result<()> {
        self.0
            .commands
            .try_send((generation, command))
            .map_err(|err| anyhow!("video command: {err}"))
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

fn run(
    mut backend: impl VideoBackend,
    commands: mpsc::Receiver<(u64, Command)>,
    shared: Arc<Shared>,
) {
    let mut session: Option<Box<dyn VideoSession>> = None;
    for (generation, command) in commands {
        let volume = {
            let status = shared.status.lock().unwrap();
            if status.closed {
                break;
            }
            if status.generation != generation
                || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                continue;
            }
            status.playback.effective_volume()
        };
        let result = match (command, session.as_mut()) {
            (Command::Open(source), _) => {
                drop(session.take());
                let target = shared.clone();
                backend
                    .open(
                        &source,
                        Arc::new(move |event| target.publish(generation, event)),
                    )
                    .map(|mut opened| {
                        opened.set_volume(volume);
                        let duration = opened.duration();
                        let seekable = opened.is_seekable();
                        shared.update(generation, |snapshot| {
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
            (Command::Seek(position), Some(s)) if s.is_seekable() => s.seek(position),
            (Command::Seek(_), Some(_)) => continue,
            (_, None) => continue,
        };
        if let Err(error) = result {
            shared.publish(
                generation,
                VideoEvent::State(PlaybackState::Failed(format!("{error:#}"))),
            );
            drop(session.take());
        }
    }
}
