//! App-owned playback with component-scoped observation.
use anyhow::{Result, ensure};
use event_listener::Event;
use futures_channel::oneshot;

use solor::{AsyncContext, Context};
use solor_media_core::{
    AudioBackend, AudioSession, MediaArtwork, MediaCommand, MediaControls, MediaOpenCancellation,
    MediaSource, Playback, PlaybackState, PlaybackTimeline, TrackMetadata, TransportCapabilities,
};
#[cfg(target_family = "wasm")]
use std::{cell::RefCell, rc::Rc as PlayerRef};
#[cfg(not(target_family = "wasm"))]
use std::{sync::Arc as PlayerRef, sync::mpsc, thread};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

struct Status {
    cancel: Option<Arc<MediaOpenCancellation>>,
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
                status.playback.duration = None;
                status.playback.seekable = None;
                status.playback.clock_anchor = None;
            }
            status.playback.capabilities =
                TransportCapabilities::for_player(&state, status.playback.seekable);
            status.playback.state = state;
            status.revision += 1;
            drop(status);
            self.changed.notify(usize::MAX);
        }
    }

    fn report_timeline(&self, source: u64, timeline: PlaybackTimeline, seek_completed: bool) {
        let mut status = self.status.lock().unwrap();
        if status.source != source
            || status.closed
            || matches!(status.playback.state, PlaybackState::Failed(_))
        {
            return;
        }
        let unchanged = if seek_completed {
            status.playback.duration == timeline.duration
                && status.playback.seekable == Some(timeline.seekable)
                && status.playback.clock_anchor == Some(timeline.position)
        } else {
            status.playback.duration == timeline.duration
                && status.playback.seekable == Some(timeline.seekable)
                && status.playback.clock_anchor.is_some()
        };
        if unchanged {
            return;
        }
        status.playback.duration = timeline.duration;
        status.playback.seekable = Some(timeline.seekable);
        status.playback.clock_anchor = if seek_completed {
            Some(timeline.position)
        } else {
            status.playback.clock_anchor.or(Some(timeline.position))
        };
        status.playback.capabilities =
            TransportCapabilities::for_player(&status.playback.state, status.playback.seekable);
        if seek_completed {
            status.playback.timeline_revision += 1;
        }
        status.revision += 1;
        drop(status);
        self.changed.notify(usize::MAX);
    }

    fn report_metadata(&self, source: u64, metadata: Arc<TrackMetadata>) {
        let mut status = self.status.lock().unwrap();
        if status.source != source
            || status.closed
            || matches!(status.playback.state, PlaybackState::Failed(_))
        {
            return;
        }
        status.playback.metadata = metadata;
        status.revision += 1;
        drop(status);
        self.changed.notify(usize::MAX);
    }
}

enum Command {
    Open(Arc<MediaSource>, Arc<MediaOpenCancellation>),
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
    #[cfg(not(target_family = "wasm"))]
    commands: mpsc::SyncSender<(u64, Command)>,
    #[cfg(target_family = "wasm")]
    worker: RefCell<Worker>,
    supports_url_sources: bool,
    shared: Arc<Shared>,
}

impl Controller {
    fn submit(
        &self,
        mut status: MutexGuard<'_, Status>,
        source: u64,
        command: Command,
        update: impl FnOnce(&mut Status) -> bool,
    ) -> Result<()> {
        #[cfg(not(target_family = "wasm"))]
        self.commands
            .try_send((source, command))
            .map_err(|err| anyhow::anyhow!("playback command: {err}"))?;
        let changed = update(&mut status);
        status.revision += u64::from(changed);
        drop(status);
        if changed {
            self.shared.changed.notify(usize::MAX);
        }
        // Invoke browser transport on the caller's stack to preserve user activation.
        #[cfg(target_family = "wasm")]
        self.worker
            .borrow_mut()
            .process(source, command, &self.shared);
        Ok(())
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        let mut status = self.shared.status.lock().unwrap();
        status.closed = true;
        let source = status.playback.source.take();
        let cancel = status.cancel.take();
        drop(status);
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        self.shared.changed.notify(usize::MAX);
        drop(source);
    }
}

/// A shared audio player. The last handle releases its playback session.
#[derive(Clone)]
pub struct AudioPlayer(PlayerRef<Controller>);

impl AudioPlayer {
    /// Creates a player using an application-selected backend.
    #[cfg(not(target_family = "wasm"))]
    pub fn with_backend(backend: impl AudioBackend + Send + 'static) -> Result<Self> {
        let supports_url_sources = backend.supports_url_sources();
        let shared = Self::initial_state();
        let (commands, receiver) = mpsc::sync_channel(32);
        let state = shared.clone();
        thread::Builder::new()
            .name("solor-playback".into())
            .spawn(move || {
                let mut worker = Worker {
                    backend: Box::new(backend),
                    session: None,
                };
                for (source, command) in receiver {
                    worker.process(source, command, &state);
                }
            })?;
        Ok(Self(PlayerRef::new(Controller {
            commands,
            supports_url_sources,
            shared,
        })))
    }

    /// Creates a player using an application-selected UI-thread backend.
    #[cfg(target_family = "wasm")]
    pub fn with_backend(backend: impl AudioBackend + 'static) -> Result<Self> {
        Ok(Self(PlayerRef::new(Controller {
            supports_url_sources: backend.supports_url_sources(),
            worker: RefCell::new(Worker {
                backend: Box::new(backend),
                session: None,
            }),
            shared: Self::initial_state(),
        })))
    }

    /// Whether the configured backend accepts plain HTTP(S) audio sources.
    pub fn supports_url_sources(&self) -> bool {
        self.0.supports_url_sources
    }

    fn initial_state() -> Arc<Shared> {
        Arc::new(Shared {
            status: Mutex::new(Status {
                cancel: None,
                source: 0,
                revision: 0,
                closed: false,
                playback: Playback {
                    capabilities: TransportCapabilities::for_player(&PlaybackState::Idle, None),
                    ..Playback::default()
                },
            }),
            changed: Event::new(),
        })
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
        let status = self.0.shared.status.lock().unwrap();
        let source = status.source + 1;
        let cancel = Arc::new(MediaOpenCancellation::default());
        let mut previous = None;
        self.0.submit(
            status,
            source,
            Command::Open(media.clone(), cancel.clone()),
            |status| {
                previous = status.cancel.replace(cancel);
                status.source = source;
                status.playback = Playback {
                    capabilities: TransportCapabilities::for_player(&PlaybackState::Loading, None),
                    source: Some(media),
                    volume: status.playback.volume,
                    muted: status.playback.muted,
                    artwork,
                    state: PlaybackState::Loading,
                    ..Playback::default()
                };
                true
            },
        )?;
        if let Some(previous) = previous {
            previous.cancel();
        }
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
        let update = |status: &mut Status| {
            status.playback.volume = volume;
            status.playback.muted = muted;
            true
        };
        if status.playback.source.is_some() {
            let source = status.source;
            return self.0.submit(status, source, Command::Volume, update);
        }
        update(&mut status);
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
            status.playback.seekable != Some(false),
            "source is not seekable"
        );
        let source = status.source;
        self.0
            .submit(status, source, Command::Seek(position), |_| false)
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
            let source = status.source;
            self.0
                .submit(status, source, Command::Seek(position), |_| false)?;
        }
        Ok(())
    }

    fn transport(&self, command: Command) -> Result<u64> {
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.playback.source.is_some(), "no audio source is open");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        let source = status.source;
        self.0.submit(status, source, command, |_| false)?;
        Ok(source)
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
            let source = status.source;
            self.0
                .submit(status, source, Command::Timeline(reply), |_| false)?;
            source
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

struct Worker {
    backend: Box<dyn AudioBackend>,
    session: Option<Box<dyn AudioSession>>,
}

impl Worker {
    fn process(&mut self, source: u64, command: Command, shared: &Arc<Shared>) {
        let (playing, ended, volume) = {
            let status = shared.status.lock().unwrap();
            if status.closed
                || source != status.source
                || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                return;
            }
            (
                status.playback.state == PlaybackState::Playing,
                status.playback.state == PlaybackState::Ended,
                status.playback.effective_volume(),
            )
        };
        let opening = matches!(command, Command::Open(..));
        let clock_reset = matches!(command, Command::Seek(_) | Command::Stop)
            || ended && matches!(command, Command::Play | Command::Toggle);
        let pausing =
            matches!(command, Command::Pause) || (playing && matches!(command, Command::Toggle));
        let result = match (command, self.session.as_mut()) {
            (Command::Open(path, cancel), _) => {
                drop(self.session.take());
                let publisher = shared.clone();
                self.backend
                    .open_cancellable(
                        &path,
                        Box::new(move |state| publisher.report(source, state)),
                        cancel,
                    )
                    .map(|mut opened| {
                        opened.set_volume(volume);
                        let publisher = shared.clone();
                        opened.observe_timeline(Box::new(move |timeline| {
                            publisher.report_timeline(source, timeline, false);
                        }));
                        let publisher = shared.clone();
                        opened.observe_seek_completion(Box::new(move |timeline| {
                            publisher.report_timeline(source, timeline, true);
                        }));
                        let publisher = shared.clone();
                        opened.observe_metadata(Box::new(move |metadata| {
                            publisher.report_metadata(source, metadata);
                        }));
                        self.session = Some(opened);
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
                return;
            }
            (Command::Volume, Some(active)) => {
                active.set_volume(volume);
                Ok(())
            }
            (Command::Seek(_), Some(active)) if active.timeline().is_some_and(|t| !t.seekable) => {
                return;
            }
            (Command::Timeline(reply), active) => {
                let _ = reply.send(active.and_then(|session| session.timeline()));
                Ok(())
            }
            (Command::Play, Some(active)) => active.play(),
            (Command::Stop, Some(active)) => active.stop(),
            (Command::Toggle, Some(active)) => active.toggle_playback(playing),
            (Command::Pause, Some(active)) => active.pause(),
            (Command::Seek(time), Some(active)) => active.seek(time),
            (_, None) => return,
        };
        if let Err(err) = result {
            shared.report(source, PlaybackState::Failed(format!("{err:#}")));
            drop(self.session.take());
        } else if opening || clock_reset || pausing {
            let sample = self.session.as_ref().and_then(|s| s.timeline());
            let mut status = shared.status.lock().unwrap();
            if status.source == source && !matches!(status.playback.state, PlaybackState::Failed(_))
            {
                let mut changed = opening || clock_reset;
                if opening {
                    if let Some(t) = sample {
                        status.playback.duration = status.playback.duration.or(t.duration);
                        status.playback.seekable = status.playback.seekable.or(Some(t.seekable));
                        status.playback.clock_anchor =
                            status.playback.clock_anchor.or(Some(t.position));
                    }
                    if let Some(active) = &self.session {
                        status.playback.rate_range = active.playback_rate_range();
                        if let Some(metadata) = active.metadata() {
                            status.playback.metadata = metadata;
                        }
                    }
                } else if clock_reset {
                    status.playback.duration = sample.and_then(|t| t.duration);
                    status.playback.seekable = sample.map(|t| t.seekable);
                    status.playback.clock_anchor = sample.map(|t| t.position);
                    status.playback.timeline_revision += 1;
                } else if let Some(t) = sample
                    && (
                        status.playback.duration,
                        status.playback.seekable,
                        status.playback.clock_anchor,
                    ) != (t.duration, Some(t.seekable), Some(t.position))
                {
                    status.playback.duration = t.duration;
                    status.playback.seekable = Some(t.seekable);
                    status.playback.clock_anchor = Some(t.position);
                    changed = true;
                }
                if changed {
                    status.playback.capabilities = TransportCapabilities::for_player(
                        &status.playback.state,
                        status.playback.seekable,
                    );
                    status.revision += 1;
                    drop(status);
                    shared.changed.notify(usize::MAX);
                }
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
