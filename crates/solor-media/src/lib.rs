//! App-owned playback with component-scoped observation.
use anyhow::{Result, anyhow, ensure};
use event_listener::Event;
pub use solor::Url;
use solor::{AsyncContext, Context};
pub use solor_media_core::{MediaBackend, PlaybackObserver, PlaybackSession, PlaybackState};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

/// The current source and its latest backend state.
#[derive(Clone, Debug)]
pub struct Playback {
    /// The selected local file.
    pub path: Option<Arc<Path>>,
    /// Application-supplied cover image for this source.
    pub artwork: Option<Arc<Url>>,
    /// The current playback state.
    pub state: PlaybackState,
}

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
            status.playback.state = state;
            status.revision += 1;
            drop(status);
            self.changed.notify(usize::MAX);
        }
    }
}

enum Command {
    Open(Arc<Path>),
    Play,
    Pause,
    Toggle,
    Stop,
    Seek(Duration),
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

/// A shared player. The last handle releases its session on the playback thread.
#[derive(Clone)]
pub struct Player(Arc<Controller>);

impl Player {
    /// Creates a player using an application-selected backend.
    pub fn new(backend: impl MediaBackend + Send + 'static) -> Result<Self> {
        let shared = Arc::new(Shared {
            status: Mutex::new(Status {
                source: 0,
                revision: 0,
                closed: false,
                playback: Playback {
                    path: None,
                    artwork: None,
                    state: PlaybackState::Idle,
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

    /// Replaces the current source and prepares the new file paused.
    pub fn open(&self, path: impl Into<PathBuf>) -> Result<()> {
        self.open_source(path.into(), None)
    }

    /// Opens a source with an explicit cover image, such as a file or HTTPS URL.
    pub fn open_with_artwork(&self, path: impl Into<PathBuf>, artwork: Url) -> Result<()> {
        self.open_source(path.into(), Some(Arc::new(artwork)))
    }

    fn open_source(&self, path: PathBuf, artwork: Option<Arc<Url>>) -> Result<()> {
        let path: Arc<Path> = Arc::from(path);
        let mut status = self.0.shared.status.lock().unwrap();
        let source = status.source + 1;
        self.send(source, Command::Open(path.clone()))?;
        status.source = source;
        status.revision += 1;
        status.playback = Playback {
            path: Some(path),
            artwork,
            state: PlaybackState::Loading,
        };
        drop(status);
        self.0.shared.changed.notify(usize::MAX);
        Ok(())
    }

    /// Requests playback of the selected source.
    pub fn play(&self) -> Result<()> {
        self.control(Command::Play)
    }

    /// Requests a pause at the current playback position.
    pub fn pause(&self) -> Result<()> {
        self.control(Command::Pause)
    }

    /// Switches between playing and paused in command submission order.
    pub fn toggle_playback(&self) -> Result<()> {
        self.control(Command::Toggle)
    }

    /// Stops playback and rewinds the selected source.
    pub fn stop(&self) -> Result<()> {
        self.control(Command::Stop)
    }

    /// Requests an absolute position on the source timeline.
    pub fn seek(&self, position: Duration) -> Result<()> {
        self.control(Command::Seek(position))
    }

    fn control(&self, command: Command) -> Result<()> {
        let status = self.0.shared.status.lock().unwrap();
        ensure!(status.playback.path.is_some(), "no audio source is open");
        if let PlaybackState::Failed(error) = &status.playback.state {
            anyhow::bail!("{error}");
        }
        self.send(status.source, command)
    }

    fn send(&self, source: u64, command: Command) -> Result<()> {
        self.0
            .commands
            .try_send((source, command))
            .map_err(|err| anyhow!("playback command: {err}"))
    }

    /// Reads the latest playback snapshot.
    pub fn playback(&self) -> Playback {
        self.0.shared.status.lock().unwrap().playback.clone()
    }

    /// Subscribes to the latest playback snapshot without requiring a mounted view.
    pub fn subscribe(&self) -> PlaybackUpdates {
        PlaybackUpdates {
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
pub struct PlaybackUpdates {
    shared: Arc<Shared>,
    seen: Option<u64>,
}

impl PlaybackUpdates {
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
    mut backend: impl MediaBackend,
    commands: mpsc::Receiver<(u64, Command)>,
    shared: Arc<Shared>,
) {
    let mut session: Option<Box<dyn PlaybackSession>> = None;
    for (source, command) in commands {
        let playing = {
            let status = shared.status.lock().unwrap();
            if status.closed {
                break;
            }
            if source != status.source || matches!(status.playback.state, PlaybackState::Failed(_))
            {
                continue;
            }
            status.playback.state == PlaybackState::Playing
        };
        let result = match (command, session.as_mut()) {
            (Command::Open(path), _) => {
                drop(session.take());
                let publisher = shared.clone();
                backend
                    .open_audio(
                        &path,
                        Box::new(move |state| publisher.report(source, state)),
                    )
                    .map(|opened| session = Some(opened))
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
        }
    }
}
