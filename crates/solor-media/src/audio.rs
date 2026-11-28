//! App-owned playback with component-scoped observation.
use anyhow::{Result, anyhow, ensure};
use event_listener::Event;
use futures_channel::oneshot;

use solor::{AsyncContext, Context};
use solor_media_core::{
    AudioBackend, AudioSession, MediaArtwork, MediaCommand, MediaControls, MediaSource, Playback,
    PlaybackState, PlaybackTimeline, TransportCapabilities,
};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

struct Status {
    source: u64,
    revision: u64,
    playback: Playback,
    closed: bool,
}

struct Shared {
    status: Mutex<Status>,
    changed: Event,
}

impl Shared {
    fn report(&self, source: u64, state: PlaybackState) {
        let mut status = self.status.lock().unwrap();
        if status.source == source
            && !status.closed
            && status.playback.state != state
            && !matches!(status.playback.state, PlaybackState::Failed(_))
        {
            if matches!(state, PlaybackState::Failed(_)) {
                status.playback.timeline = None;
            }
            status.playback.capabilities =
                TransportCapabilities::for_player(&state, status.playback.timeline);
            status.playback.state = state;
            status.revision += 1;
            drop(status);
            self.changed.notify(usize::MAX);
        }
    }
}

enum Command {
    Open(Arc<MediaSource>),
    Rate(f64, Option<oneshot::Sender<Result<()>>>),
    Volume,
    Play,
    Pause,
    Toggle,
    Stop,
    Seek(Duration),
    Timeline(oneshot::Sender<Option<PlaybackTimeline>>),
}

struct Controller {
    commands: mpsc::SyncSender<(u64, Command)>,
    shared: Arc<Shared>,
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.shared.status.lock().unwrap().closed = true;
        self.shared.changed.notify(usize::MAX);
    }
}

/// A shared audio player. The last handle releases its session on the playback thread.
#[derive(Clone)]
pub struct AudioPlayer(Arc<Controller>);

impl AudioPlayer {
    /// Creates a player using an application-selected backend.
    pub fn new(backend: impl AudioBackend + Send + 'static) -> Result<Self> {
        let shared = Arc::new(Shared {
            status: Mutex::new(Status {
                source: 0,
                revision: 0,
                closed: false,
                playback: Playback {
                    capabilities: TransportCapabilities::for_player(&PlaybackState::Idle, None),
                    ..Playback::default()
                },
            }),
            changed: Event::new(),
        });
        let (commands, receiver) = mpsc::sync_channel(32);
        let worker = shared.clone();
        thread::Builder::new()
            .name("solor-playback".into())
            .spawn(move || run(backend, receiver, worker))?;
        Ok(Self(Arc::new(Controller { commands, shared })))
    }

    /// Replaces the current source and prepares it paused.
    pub fn open(&self, source: impl Into<MediaSource>) -> Result<()> {
        self.open_source(source.into(), MediaArtwork::Automatic)
    }

    /// Opens a source with an explicit cover image, such as a file or HTTPS URL.
    pub fn open_with_artwork(
        &self,
        source: impl Into<MediaSource>,
        artwork: impl TryInto<MediaArtwork, Error: Into<anyhow::Error>>,
    ) -> Result<()> {
        self.open_source(source.into(), artwork.try_into().map_err(Into::into)?)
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
        opening: &Playback,
        artwork: impl TryInto<MediaArtwork, Error: Into<anyhow::Error>>,
    ) -> Result<()> {
        self.update_artwork(Some(opening), artwork.try_into().map_err(Into::into)?)
    }

    fn update_artwork(&self, expected: Option<&Playback>, artwork: MediaArtwork) -> Result<()> {
        let mut status = self.0.shared.status.lock().unwrap();
        if expected.is_some_and(|p| !status.playback.same_source(p)) {
            return Ok(());
        }
        ensure!(status.playback.source.is_some(), "no audio source is open");
        if status.playback.artwork != artwork {
            status.playback.artwork = artwork;
            status.revision += 1;
            drop(status);
            self.0.shared.changed.notify(usize::MAX);
        }
        Ok(())
    }

    fn open_source(&self, media: MediaSource, artwork: MediaArtwork) -> Result<()> {
        if let MediaSource::Url(request) = &media {
            ensure!(
                matches!(request.url().scheme(), "http" | "https"),
                "expected an HTTP(S) audio URL"
            );
        }
        let media = Arc::new(media);
        let mut status = self.0.shared.status.lock().unwrap();
        let source = status.source + 1;
        self.send(source, Command::Open(media.clone()))?;
        status.source = source;
        status.revision += 1;
        status.playback = Playback {
            capabilities: TransportCapabilities::for_player(&PlaybackState::Loading, None),
            source: Some(media),
            metadata: Default::default(),
            rate: 1.0,
            rate_range: 1.0..=1.0,
            volume: status.playback.volume,
            muted: status.playback.muted,
            artwork,
            timeline: None,
            timeline_revision: 0,
            state: PlaybackState::Loading,
        };
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
        Ok(())
    }

    /// Changes speed in the current opening. Returns when the backend accepts the change.
    pub async fn set_playback_rate(&self, rate: f64) -> Result<()> {
        let (reply, result) = oneshot::channel();
        let source = self.request_rate(rate, Some(reply))?;
        let result = result.await;
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.source == source, "audio opening changed");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        result?
    }

    fn request_rate(&self, rate: f64, reply: Option<oneshot::Sender<Result<()>>>) -> Result<u64> {
        ensure!(
            rate.is_finite() && rate > 0.0,
            "playback rate must be finite and positive"
        );
        self.transport(Command::Rate(rate, reply))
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
        if status.playback.source.is_some() {
            self.send(status.source, Command::Volume)?;
        }
        status.playback.volume = volume;
        status.playback.muted = muted;
        status.revision += 1;
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
        Ok(())
    }

    /// Requests playback of the selected source.
    pub fn play(&self) -> Result<()> {
        self.transport(Command::Play).map(|_| ())
    }

    /// Requests a pause at the current playback position.
    pub fn pause(&self) -> Result<()> {
        self.transport(Command::Pause).map(|_| ())
    }

    /// Switches between playing and paused in command submission order.
    pub fn toggle_playback(&self) -> Result<()> {
        self.transport(Command::Toggle).map(|_| ())
    }

    /// Stops playback and rewinds the selected source.
    pub fn stop(&self) -> Result<()> {
        self.transport(Command::Stop).map(|_| ())
    }

    /// Requests an absolute position on the source timeline.
    pub fn seek(&self, position: Duration) -> Result<()> {
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.playback.source.is_some(), "no audio source is open");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        ensure!(
            status.playback.timeline.is_none_or(|t| t.seekable),
            "source is not seekable"
        );
        self.send(status.source, Command::Seek(position))
    }

    /// Applies a seek only while the source from the supplied snapshot is still open.
    pub fn seek_if_current(&self, snapshot: &Playback, position: Duration) -> Result<()> {
        if let Some(source) = &snapshot.source {
            self.seek_source(source, position)?;
        }
        Ok(())
    }

    fn seek_source(&self, source: &Arc<MediaSource>, position: Duration) -> Result<()> {
        let status = self.0.shared.status.lock().unwrap();
        if status
            .playback
            .source
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(source, current))
            && !matches!(status.playback.state, PlaybackState::Failed(_))
        {
            self.send(status.source, Command::Seek(position))?;
        }
        Ok(())
    }

    fn transport(&self, command: Command) -> Result<u64> {
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.playback.source.is_some(), "no audio source is open");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        self.send(status.source, command)?;
        Ok(status.source)
    }

    fn send(&self, source: u64, command: Command) -> Result<()> {
        self.0
            .commands
            .try_send((source, command))
            .map_err(|err| anyhow!("playback command: {err}"))
    }

    /// Samples the backend clock after previously queued commands. Returns
    /// `None` when the source has no clock or changes before the read completes.
    pub async fn timeline(&self) -> Result<Option<PlaybackTimeline>> {
        let (reply, answer) = oneshot::channel();
        let source = {
            let status = self.0.shared.status.lock().unwrap();
            if status.playback.source.is_none()
                || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                return Ok(None);
            }
            self.send(status.source, Command::Timeline(reply))?;
            status.source
        };
        let sample = answer.await;
        let status = self.0.shared.status.lock().unwrap();
        if source != status.source || matches!(status.playback.state, PlaybackState::Failed(_)) {
            return Ok(None);
        }
        Ok(sample?)
    }

    /// Reads the latest playback snapshot.
    pub fn playback(&self) -> Playback {
        self.0.shared.status.lock().unwrap().playback.clone()
    }

    /// Subscribes to the latest playback snapshot without requiring a mounted view.
    pub fn subscribe(&self) -> AudioUpdates {
        AudioUpdates {
            shared: self.0.shared.clone(),
            seen: None,
        }
    }

    /// Delivers the current snapshot and subsequent changes to a foreground task
    /// scoped to `cx`. Several changes before a UI turn produce one update.
    pub fn observe(
        &self,
        cx: &mut Context<'_>,
        mut changed: impl FnMut(&Playback, &AsyncContext) -> Result<()> + 'static,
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

/// A coalescing subscription that ends when the last player handle is dropped.
pub struct AudioUpdates {
    shared: Arc<Shared>,
    seen: Option<u64>,
}

impl AudioUpdates {
    /// Returns the current snapshot on first use, then waits for changes.
    pub async fn next(&mut self) -> Option<Playback> {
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
    mut backend: impl AudioBackend,
    commands: mpsc::Receiver<(u64, Command)>,
    shared: Arc<Shared>,
) {
    let mut session: Option<Box<dyn AudioSession>> = None;
    for (source, command) in commands {
        let (playing, ended, volume) = {
            let status = shared.status.lock().unwrap();
            if status.closed {
                break;
            }
            if source != status.source || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                continue;
            }
            (
                status.playback.state == PlaybackState::Playing,
                status.playback.state == PlaybackState::Ended,
                status.playback.effective_volume(),
            )
        };
        let opening = matches!(command, Command::Open(_));
        let clock_reset = matches!(command, Command::Seek(_) | Command::Stop)
            || ended && matches!(command, Command::Play | Command::Toggle);
        let result = match (command, session.as_mut()) {
            (Command::Open(path), _) => {
                drop(session.take());
                let publisher = shared.clone();
                backend
                    .open(
                        &path,
                        Box::new(move |state| publisher.report(source, state)),
                    )
                    .map(|mut opened| {
                        opened.set_volume(volume);
                        session = Some(opened);
                    })
            }
            (Command::Rate(rate, reply), Some(active)) => {
                let result = active.set_playback_rate(rate);
                if result.is_ok() {
                    let mut status = shared.status.lock().unwrap();
                    if status.source == source && status.playback.rate != rate {
                        status.playback.rate = rate;
                        status.revision += 1;
                        drop(status);
                        shared.changed.notify(usize::MAX);
                    }
                }
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                } else if let Err(error) = result {
                    log::warn!("Could not set audio playback rate: {error:#}");
                }
                continue;
            }
            (Command::Volume, Some(active)) => {
                active.set_volume(volume);
                Ok(())
            }
            (Command::Seek(_), Some(active)) if active.timeline().is_some_and(|t| !t.seekable) => {
                continue;
            }
            (Command::Timeline(reply), active) => {
                let _ = reply.send(active.and_then(|session| session.timeline()));
                Ok(())
            }
            (Command::Play, Some(active)) => active.play(),
            (Command::Stop, Some(active)) => active.stop(),
            (Command::Toggle, Some(active)) if playing => active.pause(),
            (Command::Toggle, Some(active)) => active.play(),
            (Command::Pause, Some(active)) => active.pause(),
            (Command::Seek(time), Some(active)) => active.seek(time),
            (_, None) => continue,
        };
        if let Err(err) = result {
            shared.report(source, PlaybackState::Failed(format!("{err:#}")));
            drop(session.take());
        } else if opening || clock_reset {
            let sample = session.as_ref().and_then(|s| s.timeline());
            let mut status = shared.status.lock().unwrap();
            if status.source == source && !matches!(status.playback.state, PlaybackState::Failed(_))
            {
                status.playback.timeline = sample;
                status.playback.capabilities =
                    TransportCapabilities::for_player(&status.playback.state, sample);
                if opening && let Some(active) = &session {
                    status.playback.rate_range = active.playback_rate_range();
                    if let Some(metadata) = active.metadata() {
                        status.playback.metadata = metadata;
                    }
                }
                if clock_reset {
                    status.playback.timeline_revision += 1;
                }
                status.revision += 1;
                drop(status);
                shared.changed.notify(usize::MAX);
            }
        }
    }
}

impl MediaControls for AudioPlayer {
    fn playback(&self) -> Playback {
        self.playback()
    }

    fn updates(&self) -> impl futures_util::Stream<Item = Playback> + 'static {
        futures_util::stream::unfold(self.subscribe(), |mut updates| async move {
            updates.next().await.map(|snapshot| (snapshot, updates))
        })
    }

    async fn timeline(&self) -> Result<Option<PlaybackTimeline>> {
        self.timeline().await
    }

    fn control(&self, command: MediaCommand) -> Result<()> {
        match command {
            MediaCommand::Next | MediaCommand::Previous => anyhow::bail!("player has no queue"),
            MediaCommand::Rate(rate) => self.request_rate(rate, None).map(|_| ()),
            MediaCommand::Play => self.play(),
            MediaCommand::Pause => self.pause(),
            MediaCommand::Toggle => self.toggle_playback(),
            MediaCommand::Stop => self.stop(),
            MediaCommand::Volume(gain) => self.set_volume(gain),
            MediaCommand::Mute => self.set_muted(true),
            MediaCommand::Seek(source, position) => self.seek_source(&source, position),
        }
    }
}
