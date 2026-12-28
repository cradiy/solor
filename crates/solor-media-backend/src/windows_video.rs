mod native;

use super::SystemVideoBackend;
use anyhow::{Context, Result, bail, ensure};
use native::Engine;
use solor_base::Instant;
use solor_media_core::{
    MediaSource, PlaybackState, SeekMode, Url, VideoBackend, VideoEvent, VideoObserver,
    VideoOpenCancellation, VideoSession,
};
use std::{
    ops::RangeInclusive,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

const POLL: Duration = Duration::from_millis(5);
const SEEK_FRAME_GRACE: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Completion {
    Ready,
    Seeked,
    Stepped,
}

enum Message {
    Loaded,
    Complete(Completion),
    Ended,
    Error(anyhow::Error),
    Run(Box<dyn FnOnce(&mut Worker) + Send>),
    CancelOpen,
    Close,
}

struct Worker {
    engine: Engine,
    events: Receiver<Message>,
    notify: VideoObserver,
    playing: bool,
}

impl Worker {
    fn wait(&mut self, expected: Completion) -> Result<Option<i64>> {
        let mut deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = false;
        let mut ticks = None;
        loop {
            // Frame-server seeks and steps can require a tick to complete. The
            // completion event alone may still refer to the previous bitmap.
            if complete || expected != Completion::Ready {
                ticks = self.engine.tick()?.or(ticks);
                if complete && let Some(ticks) = ticks {
                    return Ok(Some(ticks));
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if complete && expected == Completion::Seeked && !self.playing {
                    return Ok(None);
                }
                bail!("Media Foundation timed out waiting for {expected:?}");
            }
            let timeout = if !complete && expected == Completion::Ready {
                remaining
            } else {
                remaining.min(POLL)
            };
            match self.events.recv_timeout(timeout) {
                Ok(Message::Error(error)) => return Err(error),
                Ok(Message::CancelOpen) if expected == Completion::Ready => {
                    bail!("video open cancelled")
                }
                Ok(Message::Loaded) => {
                    ensure!(self.engine.has_video(), "source has no video stream")
                }
                Ok(Message::Ended) if self.engine.ended() => {
                    return Ok(None);
                }
                Ok(Message::Complete(event)) if event == expected => {
                    complete = true;
                    if expected == Completion::Seeked && !self.playing {
                        deadline = Instant::now() + SEEK_FRAME_GRACE;
                    }
                }
                Ok(Message::Close) | Err(RecvTimeoutError::Disconnected) => bail!("video closed"),
                _ => {}
            }
        }
    }

    fn present(&mut self, ticks: i64) -> Result<()> {
        (self.notify)(VideoEvent::Frame(self.engine.frame(ticks)?));
        Ok(())
    }

    fn state(&mut self, state: PlaybackState) {
        self.playing = state == PlaybackState::Playing;
        (self.notify)(VideoEvent::State(state));
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        if !self.engine.ended() {
            self.engine.seek(position, mode)?;
            if let Some(ticks) = self.wait(Completion::Seeked)? {
                return self.present(ticks);
            }
            if self.engine.ended() {
                return Ok(());
            }
        }
        // At EOS or after a paused seek with no new tick, the clock may
        // advance while the previous bitmap stays latched. Re-prime once.
        self.engine.pause()?;
        self.playing = false;
        self.engine.reload()?;
        let first = self
            .wait(Completion::Ready)?
            .context("video ended while rewinding")?;
        if position.is_zero() {
            return self.present(first);
        }
        self.engine.seek(position, mode)?;
        if let Some(ticks) = self.wait(Completion::Seeked)? {
            self.present(ticks)?;
        } else {
            ensure!(self.engine.ended(), "no video frame after seek");
        }
        Ok(())
    }

    fn run(&mut self) -> Result<()> {
        let mut poll = Instant::now();
        loop {
            let event = if self.playing {
                if Instant::now() >= poll {
                    if let Some(ticks) = self.engine.tick()? {
                        self.present(ticks)?;
                    }
                    poll = Instant::now() + POLL;
                }
                match self
                    .events
                    .recv_timeout(poll.saturating_duration_since(Instant::now()))
                {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                self.events.recv()?
            };
            match event {
                Message::Run(command) => command(self),
                Message::Error(error) => return Err(error),
                Message::Ended if self.engine.ended() => self.state(PlaybackState::Ended),
                Message::Close => break,
                _ => {}
            }
        }
        Ok(())
    }
}

struct Session {
    events: Sender<Message>,
    thread: Option<JoinHandle<()>>,
    duration: Option<Duration>,
    seekable: bool,
    rates: RangeInclusive<f64>,
}

impl VideoBackend for SystemVideoBackend {
    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        let path = match source {
            MediaSource::File(path) => path.as_path(),
            MediaSource::Handle(file) => file.path().context("video file has no native path")?,
            MediaSource::Url(_) => bail!("Windows video playback requires a local file"),
        };
        let uri = Url::from_file_path(std::path::absolute(path)?)
            .map_err(|_| anyhow::anyhow!("invalid Windows video path"))?;
        let (events, inbox) = mpsc::channel();
        let wake = events.clone();
        cancel.on_cancel(move || {
            let _ = wake.send(Message::CancelOpen);
        });
        let (ready, reply) = mpsc::channel();
        let native = events.clone();
        let thread = thread::Builder::new()
            .name("solor-media-foundation".into())
            .spawn(move || {
                let prepare = || -> Result<Worker> {
                    let engine = Engine::open(uri.as_str(), native)?;
                    let mut worker = Worker {
                        engine,
                        events: inbox,
                        notify,
                        playing: false,
                    };
                    let first = worker
                        .wait(Completion::Ready)?
                        .context("video ended before its first frame")?;
                    worker.present(first)?;
                    worker.state(PlaybackState::Paused);
                    Ok(worker)
                };
                let mut worker = match prepare() {
                    Ok(worker) => worker,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let engine = &worker.engine;
                if ready
                    .send(Ok((engine.duration(), engine.seekable(), engine.rates())))
                    .is_err()
                {
                    return;
                }
                if let Err(error) = worker.run() {
                    worker.state(PlaybackState::Failed(format!("{error:#}")));
                }
            })?;
        let (duration, seekable, rates) = reply.recv()??;
        Ok(Box::new(Session {
            events,
            thread: Some(thread),
            duration,
            seekable,
            rates,
        }))
    }
}

impl Session {
    fn call<T: Send + 'static>(
        &self,
        command: impl FnOnce(&mut Worker) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        self.events
            .send(Message::Run(Box::new(move |worker| {
                let _ = tx.send(command(worker));
            })))
            .map_err(|_| anyhow::anyhow!("Media Foundation session closed"))?;
        rx.recv()?
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.events.send(Message::Close);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl VideoSession for Session {
    fn duration(&self) -> Option<Duration> {
        self.duration
    }
    fn is_seekable(&self) -> bool {
        self.seekable
    }
    fn position(&self) -> Option<Duration> {
        self.call(|w| Ok(w.engine.position())).ok().flatten()
    }
    fn playback_rate_range(&self) -> RangeInclusive<f64> {
        self.rates.clone()
    }
    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        ensure!(
            self.rates.contains(&rate),
            "unsupported video playback rate"
        );
        self.call(move |w| w.engine.rate(rate))
    }
    fn set_volume(&mut self, volume: f32) {
        if let Err(error) = self.call(move |w| w.engine.volume(volume)) {
            log::warn!("Could not set Windows video volume: {error:#}");
        }
    }
    fn play(&mut self) -> Result<()> {
        self.call(|w| {
            if w.engine.ended() {
                w.seek(Duration::ZERO, SeekMode::Accurate)?;
            }
            w.engine.play()?;
            w.state(PlaybackState::Playing);
            Ok(())
        })
    }
    fn pause(&mut self) -> Result<()> {
        self.call(|w| {
            w.engine.pause()?;
            w.state(PlaybackState::Paused);
            Ok(())
        })
    }
    fn stop(&mut self) -> Result<()> {
        self.call(|w| {
            w.engine.pause()?;
            w.playing = false;
            w.seek(Duration::ZERO, SeekMode::Accurate)?;
            w.state(PlaybackState::Stopped);
            Ok(())
        })
    }
    fn next_frame(&mut self) -> Result<()> {
        self.call(|w| {
            w.engine.pause()?;
            w.state(PlaybackState::Paused);
            if !w.engine.ended() {
                w.engine.tick()?;
                w.engine.step()?;
                if let Some(ticks) = w.wait(Completion::Stepped)? {
                    w.present(ticks)?;
                }
            }
            Ok(())
        })
    }
    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        self.call(move |w| {
            w.seek(position, mode)?;
            if w.engine.ended() {
                w.state(PlaybackState::Ended);
            } else if !w.playing {
                w.state(PlaybackState::Paused);
            }
            Ok(())
        })
    }
}
