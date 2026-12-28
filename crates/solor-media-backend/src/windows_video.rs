mod native;

use super::SystemVideoBackend;
use anyhow::{Context, Result, bail, ensure};
use futures_channel::oneshot;
use native::Engine;
use solor_base::Instant;
use solor_media_core::{
    MediaSource, PlaybackState, PlaybackTimeline, SeekMode, StreamInfo, TrackMetadata, Url,
    VideoBackend, VideoEvent, VideoFrame, VideoFrameExtractor, VideoObserver,
    VideoOpenCancellation, VideoSession,
    frame::{Dx12Presenter, Dx12VideoDevice},
};
use std::{
    collections::VecDeque,
    ops::RangeInclusive,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const STALL_GRACE: Duration = Duration::from_millis(350);
const POLL: Duration = Duration::from_millis(5);
const SEEK_FRAME_GRACE: Duration = Duration::from_millis(50);

struct GpuOutput {
    device: Arc<dyn Dx12VideoDevice>,
    present: Dx12Presenter,
}

#[derive(Debug)]
struct GpuUnavailable;

impl std::fmt::Display for GpuUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DX12 video output unavailable")
    }
}

#[derive(Clone)]
enum Source {
    Uri(Url),
    #[cfg(feature = "network")]
    Stream(solor_media_core::MediaRequest),
}

impl Source {
    fn resolve(source: &MediaSource) -> Result<Self> {
        let path = match source {
            MediaSource::File(path) => path.as_path(),
            MediaSource::Handle(file) => file.path().context("video file has no native path")?,
            #[cfg(feature = "network")]
            MediaSource::Url(request) => {
                ensure!(
                    matches!(request.url().scheme(), "http" | "https"),
                    "expected an HTTP(S) video URL"
                );
                return Ok(Self::Stream(request.clone()));
            }
            #[cfg(not(feature = "network"))]
            MediaSource::Url(_) => {
                bail!("HTTP(S) playback requires the solor-media-backend network feature")
            }
        };
        Url::from_file_path(std::path::absolute(path)?)
            .map(Self::Uri)
            .map_err(|_| anyhow::anyhow!("invalid Windows video path"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Completion {
    Ready,
    Seeked,
    Stepped,
}

// Commands belong to the session. Native callbacks belong to just one engine.
#[derive(Clone)]
struct Events {
    tx: Sender<(usize, Message)>,
    generation: usize,
}

impl Events {
    fn send(&self, message: Message) -> Result<()> {
        self.tx
            .send((self.generation, message))
            .map_err(|_| anyhow::anyhow!("Media Foundation session closed"))
    }
}

enum Message {
    Loaded,
    Subtitle(native::SubtitleEvent),
    Complete(Completion),
    Ended,
    TimeUpdate,
    TimelineChanged,
    Buffering(bool),
    Stalled,
    Progress,
    Error(anyhow::Error),
    Run(Box<dyn FnOnce(&mut Worker) + Send>),
    CancelOpen,
    Close,
}

enum Output {
    Playback(VideoObserver),
    Preview(Option<i64>),
}

#[derive(Default, PartialEq)]
struct Timeline {
    duration: Option<Duration>,
    seekable: bool,
}

struct Worker {
    engine: Engine,
    timeline: Arc<Mutex<Timeline>>,
    events: Receiver<(usize, Message)>,
    native: Events,
    deferred: VecDeque<Message>,
    output: Output,
    playing: bool,
    closed: bool,
    preroll: Option<i64>,
    selected_audio: Option<u32>,
    buffering: bool,
    stalled: bool,
}

impl Worker {
    fn refresh_timeline(&self) {
        let duration = self.engine.duration();
        let seekable = self.engine.seekable();
        let next = Timeline { duration, seekable };
        {
            let mut current = self.timeline.lock().unwrap();
            if *current == next {
                return;
            }
            *current = next;
        }
        if let Output::Playback(notify) = &self.output {
            let position = self.engine.position().unwrap_or_default();
            notify(VideoEvent::Timeline(PlaybackTimeline {
                position: duration.map_or(position, |end| position.min(end)),
                duration,
                seekable,
            }));
        }
    }

    fn receive(&self, timeout: Option<Duration>) -> Option<Message> {
        let event = match timeout {
            Some(timeout) => self.events.recv_timeout(timeout),
            None => self
                .events
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        match event {
            Ok((generation, message))
                if generation == 0 || generation == self.native.generation =>
            {
                Some(message)
            }
            Err(RecvTimeoutError::Disconnected) => Some(Message::Close),
            _ => None,
        }
    }

    fn wait(&mut self, expected: Completion) -> Result<Option<i64>> {
        let mut deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = false;
        let mut ticks = None;
        let mut timeline_changed = expected == Completion::Ready;
        let frame = loop {
            // Frame-server seeks and steps can require a tick to complete. The
            // completion event alone may still refer to the previous bitmap.
            if complete || expected != Completion::Ready {
                ticks = self.engine.tick()?.or(ticks);
                if complete && let Some(time) = ticks {
                    if expected == Completion::Ready {
                        self.preroll = Some(time);
                    }
                    // HTTP seeks can signal completion while still serving the
                    // preroll frame. Wait for the new timeline before publishing.
                    if expected == Completion::Seeked
                        && Some(time) == self.preroll
                        && time >= 0
                        && self
                            .engine
                            .position()
                            .is_some_and(|clock| clock.as_nanos() / 100 > time as u128)
                    {
                        ticks = None;
                    } else {
                        break Some(time);
                    }
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if complete && expected == Completion::Seeked && !self.playing {
                    break None;
                }
                bail!("Media Foundation timed out waiting for {expected:?}");
            }
            let timeout = if !complete && expected == Completion::Ready {
                remaining
            } else {
                remaining.min(POLL)
            };
            let Some(message) = self.receive(Some(timeout)) else {
                continue;
            };
            match message {
                command @ Message::Run(_) => self.deferred.push_back(command),
                Message::Error(error) => return Err(error),
                Message::CancelOpen if expected == Completion::Ready => {
                    bail!("video open cancelled")
                }
                Message::Buffering(active) => self.set_buffering(active),
                Message::TimelineChanged | Message::Progress => timeline_changed = true,
                Message::Subtitle(event) => self.subtitle(event),
                Message::Loaded => {
                    ensure!(self.engine.has_video(), "source has no video stream")
                }
                Message::Ended if self.engine.ended() => break None,
                Message::Complete(event) if event == expected => {
                    complete = true;
                    if expected == Completion::Seeked && !self.playing {
                        deadline = Instant::now() + SEEK_FRAME_GRACE;
                    }
                }
                Message::Close => {
                    self.closed = true;
                    bail!("video closed")
                }
                _ => {}
            }
        };
        // Reloads can expose transient durations before the first frame is ready.
        if timeline_changed {
            self.refresh_timeline();
        }
        Ok(frame)
    }

    fn subtitle(&mut self, event: native::SubtitleEvent) {
        if let (Output::Playback(notify), Some(subtitles)) =
            (&self.output, &mut self.engine.subtitles)
        {
            subtitles.handle(event, notify);
        }
    }

    fn set_buffering(&mut self, active: bool) {
        if self.buffering != active
            && self.engine.is_network()
            && let Output::Playback(notify) = &self.output
        {
            self.buffering = active;
            notify(VideoEvent::Buffering(if active { 0 } else { 100 }));
        }
    }

    fn present(&mut self, ticks: i64) -> Result<()> {
        match self.deliver(ticks) {
            Err(error) if error.is::<GpuUnavailable>() => {
                log::warn!("{error:#}, switching video playback to WIC");
                self.rebuild(None)
            }
            result => result,
        }
    }

    fn rebuild(&mut self, gpu: Option<GpuOutput>) -> Result<()> {
        let position = self.engine.position().unwrap_or_default();
        let (volume, rate) = self.engine.settings();
        let subtitle = self.engine.subtitles.as_ref().and_then(|s| s.selected());
        self.subtitle(native::SubtitleEvent::Clear);
        let resume = std::mem::take(&mut self.playing);
        if resume {
            let _ = self.engine.pause();
        }
        // Keep the original clock and selections even if the new GPU fails
        // before it has reached the requested position.
        let mut restore = |gpu| -> Result<()> {
            self.native.generation += 1;
            self.engine = Engine::open(self.engine.source.clone(), self.native.clone(), true, gpu)?;
            self.preroll = None;
            self.stalled = false;
            let first = self
                .wait(Completion::Ready)?
                .context("video ended during output recovery")?;
            self.engine.volume(volume)?;
            self.engine.rate(rate)?;
            if let Some(index) = self.selected_audio {
                self.engine.select_audio(index)?;
            }
            if let Some(subtitles) = &mut self.engine.subtitles {
                subtitles.select(subtitle)?;
            }
            let sample = if !position.is_zero() && self.engine.seekable() {
                self.seek_frame(position, SeekMode::Accurate)?
            } else {
                Some(first)
            };
            if let Some(ticks) = sample {
                self.deliver(ticks)?;
            }
            Ok(())
        };
        let replacing = gpu.is_some();
        match restore(gpu) {
            Err(error) if replacing && error.is::<GpuUnavailable>() => {
                log::warn!("{error:#}, switching video playback to WIC");
                restore(None)?;
            }
            result => result?,
        }
        if resume {
            self.engine.play()?;
            self.playing = true;
        }
        Ok(())
    }

    fn deliver(&mut self, ticks: i64) -> Result<()> {
        self.set_buffering(false);
        match &mut self.output {
            Output::Playback(notify) => self.engine.present(ticks, notify)?,
            Output::Preview(ready) => *ready = Some(ticks),
        }
        Ok(())
    }

    fn state(&mut self, state: PlaybackState) {
        self.playing = state == PlaybackState::Playing;
        let finished = matches!(state, PlaybackState::Ended | PlaybackState::Stopped);
        if let Output::Playback(notify) = &self.output {
            notify(VideoEvent::State(state));
        }
        if finished {
            self.stalled = false;
            self.set_buffering(false);
        }
    }

    fn extract(&mut self, position: Duration, mode: SeekMode) -> Result<VideoFrame> {
        let preroll = self.take_preview();
        let ticks = if position.is_zero()
            && let Some(first) = preroll
        {
            first
        } else {
            self.seek(position, mode)?;
            self.take_preview()
                .context("no video frame at the requested time")?
        };
        self.engine.frame(ticks)
    }

    fn take_preview(&mut self) -> Option<i64> {
        match &mut self.output {
            Output::Preview(ticks) => ticks.take(),
            Output::Playback(_) => None,
        }
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        self.stalled = false;
        if self.engine.ended() {
            self.engine.pause()?;
            self.playing = false;
            self.engine.reload(false)?;
            let first = self
                .wait(Completion::Ready)?
                .context("video ended while rewinding")?;
            if let Some(index) = self.selected_audio {
                self.engine.select_audio(index)?;
            }
            if let Some(subtitles) = &mut self.engine.subtitles {
                subtitles.restore()?;
            }
            if position.is_zero() {
                return self.present(first);
            }
        }
        if let Some(ticks) = self.seek_frame(position, mode)? {
            self.present(ticks)?;
        }
        Ok(())
    }

    fn seek_frame(&mut self, position: Duration, mode: SeekMode) -> Result<Option<i64>> {
        self.engine.seek(position, mode)?;
        let ticks = self.wait(Completion::Seeked)?;
        if ticks.is_some() || self.engine.ended() {
            return Ok(ticks);
        }
        // A paused seek may advance the clock without delivering a sample.
        self.engine.step()?;
        self.wait(Completion::Stepped)
    }

    fn step(&mut self) -> Result<()> {
        self.engine.step()?;
        if let Some(ticks) = self.wait(Completion::Stepped)? {
            self.present(ticks)?;
        }
        Ok(())
    }

    fn run(&mut self) -> Result<()> {
        loop {
            match self.process_events() {
                Err(error) if !self.closed && self.engine.device_removed() => {
                    log::warn!("DX12 device removed: {error:#}, switching video playback to WIC");
                    self.rebuild(None)?;
                }
                result => return result,
            }
        }
    }

    fn process_events(&mut self) -> Result<()> {
        let mut poll = Instant::now();
        let mut pending = None;
        let mut since = poll;
        while !self.closed {
            if self.playing && Instant::now() >= poll {
                if let Some(ticks) = self.engine.tick()? {
                    self.present(ticks)?;
                    pending = None;
                    since = Instant::now();
                } else {
                    // Decoded frames can outlast a stalled download. Require a
                    // sustained gap in both delivery and transport progress.
                    let read = self.engine.pending_read();
                    if read != pending || (read.is_none() && !self.stalled) {
                        if pending.is_some() {
                            self.set_buffering(false);
                        }
                        since = Instant::now();
                        pending = read;
                    } else if since.elapsed() >= STALL_GRACE {
                        self.set_buffering(true);
                    }
                }
                poll = Instant::now() + POLL;
            }

            let timeout = if self.playing {
                Some(poll.saturating_duration_since(Instant::now()))
            } else if self.buffering && pending.is_some() {
                // Our IStream has no native resume callback once playback pauses.
                if self.engine.pending_read() != pending {
                    pending = None;
                    self.set_buffering(false);
                    continue;
                }
                Some(Duration::from_millis(50))
            } else {
                pending = None;
                None
            };
            let Some(event) = self.deferred.pop_front().or_else(|| self.receive(timeout)) else {
                continue;
            };
            match event {
                Message::Run(command) => command(self),
                Message::Stalled => {
                    self.stalled = true;
                    since = Instant::now();
                }
                Message::TimelineChanged => self.refresh_timeline(),
                Message::Progress => {
                    self.refresh_timeline();
                    if self.stalled {
                        self.stalled = false;
                        self.set_buffering(false);
                    }
                }
                Message::Buffering(active) => {
                    self.stalled = false;
                    self.set_buffering(active);
                }
                Message::Subtitle(event) => self.subtitle(event),
                Message::Error(error) => return Err(error),
                Message::Ended if self.engine.ended() => self.state(PlaybackState::Ended),
                // After switching in-band tracks, the clock can run past the
                // finite presentation without an ENDED event.
                Message::TimeUpdate if self.playing && self.engine.past_end() => {
                    self.engine.pause()?;
                    self.state(PlaybackState::Ended);
                }
                Message::Close => break,
                _ => {}
            }
        }
        Ok(())
    }
}

struct Session {
    events: Events,
    thread: Option<JoinHandle<()>>,
    timeline: Arc<Mutex<Timeline>>,
    rates: RangeInclusive<f64>,
    metadata: Option<Arc<TrackMetadata>>,
}

impl VideoBackend for SystemVideoBackend {
    fn open_frame_extractor(
        &mut self,
        source: &MediaSource,
    ) -> Result<Box<dyn VideoFrameExtractor>> {
        Ok(Box::new(Extractor {
            session: Session::open(source, Output::Preview(None), None, false, None)?,
            pending: None,
        }))
    }

    fn open_with_dx12(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        device: Arc<dyn Dx12VideoDevice>,
        present: Dx12Presenter,
    ) -> Result<Box<dyn VideoSession>> {
        match Session::open(
            source,
            Output::Playback(notify.clone()),
            Some(cancel),
            self.subtitle_cues,
            Some(GpuOutput { device, present }),
        ) {
            Ok(session) => Ok(Box::new(session)),
            Err(error) if error.is::<GpuUnavailable>() => {
                log::warn!("{error:#}, retrying with WIC");
                self.open(source, notify, cancel)
            }
            Err(error) => Err(error),
        }
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        Ok(Box::new(Session::open(
            source,
            Output::Playback(notify),
            Some(cancel),
            self.subtitle_cues,
            None,
        )?))
    }
}

impl Session {
    fn open(
        source: &MediaSource,
        output: Output,
        cancel: Option<&VideoOpenCancellation>,
        subtitle_cues: bool,
        gpu: Option<GpuOutput>,
    ) -> Result<Self> {
        let resolved = Source::resolve(source)?;
        let playback = matches!(output, Output::Playback(_));
        let (tx, inbox) = mpsc::channel();
        let events = Events {
            tx: tx.clone(),
            generation: 0,
        };
        let native = Events { tx, generation: 1 };
        let (ready, reply) = mpsc::channel();
        let ready = Arc::new(Mutex::new(Some(ready)));
        if let Some(cancel) = cancel {
            let wake = events.clone();
            let pending = Arc::downgrade(&ready);
            cancel.on_cancel(move || {
                // The worker may still be blocked opening an HTTP response.
                if let Some(pending) = pending.upgrade()
                    && let Some(reply) = pending.lock().unwrap().take()
                {
                    let _ = wake.send(Message::CancelOpen);
                    let _ = reply.send(Err(anyhow::anyhow!("video open cancelled")));
                }
            });
        }
        let thread = thread::Builder::new()
            .name("solor-media-foundation".into())
            .spawn(move || {
                let prepare = || -> Result<Worker> {
                    let engine = Engine::open(resolved, native.clone(), playback, gpu)?;
                    let mut worker = Worker {
                        engine,
                        timeline: Arc::default(),
                        events: inbox,
                        native,
                        deferred: VecDeque::new(),
                        output,
                        playing: false,
                        closed: false,
                        preroll: None,
                        selected_audio: None,
                        buffering: false,
                        stalled: false,
                    };
                    let first = worker
                        .wait(Completion::Ready)?
                        .context("video ended before its first frame")?;
                    if subtitle_cues
                        && let Some(subtitles) = &mut worker.engine.subtitles
                        && let Err(error) = subtitles.select_first()
                    {
                        log::warn!("Could not select Windows subtitles: {error:#}");
                    }
                    worker.deliver(first)?;
                    worker.state(PlaybackState::Paused);
                    Ok(worker)
                };
                if ready.lock().unwrap().is_none() {
                    return;
                }
                let result = prepare();
                let Some(ready) = ready.lock().unwrap().take() else {
                    return;
                };
                let mut worker = match result {
                    Ok(worker) => worker,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready
                    .send(Ok((
                        worker.timeline.clone(),
                        worker.engine.rates(),
                        worker.engine.take_metadata(),
                    )))
                    .is_err()
                {
                    return;
                }
                if let Err(error) = worker.run() {
                    worker.state(PlaybackState::Failed(format!("{error:#}")));
                }
            })?;
        let (timeline, rates, network_tags) = reply.recv()??;
        let metadata = if playback {
            network_tags
                .or_else(|| solor_media_core::metadata::video(source))
                .map(Arc::new)
        } else {
            None
        };
        Ok(Self {
            events,
            thread: Some(thread),
            timeline,
            rates,
            metadata,
        })
    }

    fn dispatch(&self, command: impl FnOnce(&mut Worker) + Send + 'static) -> Result<()> {
        self.events.send(Message::Run(Box::new(command)))
    }

    fn call<T: Send + 'static>(
        &self,
        command: impl FnOnce(&mut Worker) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        self.dispatch(move |worker| {
            let _ = tx.send(command(worker));
        })?;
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

struct Extractor {
    session: Session,
    pending: Option<oneshot::Receiver<Result<VideoFrame>>>,
}

impl VideoFrameExtractor for Extractor {
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>> {
        Box::pin(async move {
            ensure!(
                self.session.duration().is_none_or(|end| position < end),
                "requested time is past the last video frame"
            );
            // Dropping a future doesn't stop an in-flight Media Foundation seek.
            if let Some(previous) = &mut self.pending {
                let _ = previous.await;
                self.pending = None;
            }
            let (tx, rx) = oneshot::channel();
            self.session.dispatch(move |worker| {
                let _ = tx.send(worker.extract(position, mode));
            })?;
            let frame = self.pending.insert(rx).await;
            self.pending = None;
            frame?
        })
    }
}

impl VideoSession for Session {
    fn set_dx12_output(
        &mut self,
        device: Arc<dyn Dx12VideoDevice>,
        present: Dx12Presenter,
    ) -> Result<()> {
        self.call(move |w| w.rebuild(Some(GpuOutput { device, present })))
    }

    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        self.metadata.clone()
    }

    fn audio_streams(&mut self) -> Vec<StreamInfo> {
        self.call(|w| w.engine.audio_streams())
            .unwrap_or_else(|error| {
                log::warn!("Could not list Windows audio streams: {error:#}");
                Vec::new()
            })
    }
    fn select_audio_stream(&mut self, id: &str) -> Result<()> {
        let index = id.parse().context("invalid audio stream identifier")?;
        self.call(move |w| {
            w.engine.select_audio(index)?;
            w.selected_audio = Some(index);
            Ok(())
        })
    }
    fn subtitle_streams(&mut self) -> Vec<StreamInfo> {
        self.call(|w| match &w.engine.subtitles {
            Some(subtitles) => subtitles.streams(),
            None => Ok(Vec::new()),
        })
        .unwrap_or_else(|error| {
            log::warn!("Could not list Windows subtitles: {error:#}");
            Vec::new()
        })
    }
    fn select_subtitle_stream(&mut self, id: Option<&str>) -> Result<()> {
        let index = id
            .map(str::parse)
            .transpose()
            .context("invalid subtitle identifier")?;
        self.call(move |w| {
            if let Some(subtitles) = &mut w.engine.subtitles {
                if subtitles.select(index)? {
                    w.subtitle(native::SubtitleEvent::Clear);
                }
            } else {
                ensure!(index.is_none(), "subtitles unavailable");
            }
            Ok(())
        })
    }
    fn duration(&self) -> Option<Duration> {
        self.timeline.lock().unwrap().duration
    }
    fn is_seekable(&self) -> bool {
        self.timeline.lock().unwrap().seekable
    }
    fn position(&self) -> Option<Duration> {
        let position = self.call(|w| Ok(w.engine.position())).ok()??;
        Some(self.duration().map_or(position, |end| position.min(end)))
    }
    fn buffered_ranges(&self) -> Option<Vec<std::ops::Range<Duration>>> {
        self.call(|w| Ok(w.engine.buffered_ranges())).ok()?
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
                w.step()?;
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
