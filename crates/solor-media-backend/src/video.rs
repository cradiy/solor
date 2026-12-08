mod color;
mod dma_buf;
mod extract;
mod frames;
mod subtitles;
use frames::FrameOutput;

use anyhow::{Context, Result, ensure};
use gst::prelude::*;
use solor_media_core::{
    MediaSource, PlaybackState, SeekMode, StreamInfo, TrackMetadata, VideoBackend, VideoEvent,
    VideoObserver, VideoOpenCancellation, VideoSession,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};

use crate::SystemVideoBackend;

// Each track can have its own PTS origin. Clip before conversion so a frame
// or subtitle spanning an accurate seek starts at the new presentation time.
fn stream_interval(sample: &gst::Sample) -> Option<(gst::ClockTime, Option<gst::ClockTime>)> {
    let segment = sample.segment()?.downcast_ref::<gst::ClockTime>()?;
    let buffer = sample.buffer()?;
    let pts = buffer.pts()?;
    let end = buffer
        .duration()
        .and_then(|duration| pts.checked_add(duration));
    let (start, end) = segment.clip(pts, end)?;
    Some((segment.to_stream_time(start)?, segment.to_stream_time(end)))
}

enum Preroll {
    Cancelled,
    Progress,
    Ready,
    Failed(gst::glib::Error),
}

fn wait_preroll(
    ready: &std::sync::mpsc::Receiver<Preroll>,
    transition: Result<gst::StateChangeSuccess, gst::StateChangeError>,
) -> Result<()> {
    ensure!(
        !matches!(transition, Ok(gst::StateChangeSuccess::NoPreroll)),
        "video source does not support paused preroll"
    );
    // The decoder can fail its state change before the bus reports why.
    loop {
        match ready.recv_timeout(Duration::from_secs(10)) {
            Ok(Preroll::Cancelled) => anyhow::bail!("video opening cancelled"),
            Ok(Preroll::Ready) => return Ok(()),
            Ok(Preroll::Progress) => continue,
            Ok(Preroll::Failed(error)) => return Err(error.into()),
            Err(_) => {
                transition?;
                anyhow::bail!("timed out waiting for video preroll");
            }
        }
    }
}

impl VideoBackend for SystemVideoBackend {
    fn open_frame_extractor(
        &mut self,
        source: &MediaSource,
    ) -> Result<Box<dyn solor_media_core::VideoFrameExtractor>> {
        Ok(Box::new(extract::Extractor::open(source)?))
    }

    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        self.open_session(source, notify, cancel, &[], None)
    }

    /// Offers the destination's NV12 modifiers to the decoder. Native frames arrive on
    /// the streaming thread. System-memory RGBA frames and playback events go to `notify`.
    /// Keep at most the frames needed for presentation. While three distinct native
    /// frames are held, incoming native frames are skipped until a lease is released.
    fn open_with_dma_buf(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        modifiers: &[u64],
        present: dma_buf::Presenter,
    ) -> Result<Box<dyn VideoSession>> {
        self.open_session(source, notify, cancel, modifiers, Some(present))
    }
}

fn source_uri(source: &MediaSource) -> Result<gst::glib::GString> {
    let file_uri = |path: &std::path::Path| -> Result<_> {
        let path = path
            .canonicalize()
            .with_context(|| format!("open {}", path.display()))?;
        Ok(gst::glib::filename_to_uri(path, None)?)
    };
    Ok(match source {
        MediaSource::File(path) => file_uri(path)?,
        MediaSource::Handle(file) => {
            file_uri(file.path().context("video file has no native path")?)?
        }
        #[cfg(feature = "network")]
        MediaSource::Url(request) => {
            let url = request.url();
            ensure!(
                matches!(url.scheme(), "http" | "https"),
                "expected an HTTP(S) video URL"
            );
            url.as_str().into()
        }
        #[cfg(not(feature = "network"))]
        MediaSource::Url(_) => {
            anyhow::bail!("HTTP(S) playback requires the solor-media-backend network feature")
        }
    })
}

impl SystemVideoBackend {
    fn open_session(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
        cancel: &VideoOpenCancellation,
        modifiers: &[u64],
        present: Option<dma_buf::Presenter>,
    ) -> Result<Box<dyn VideoSession>> {
        gst::init()?;
        let uri = source_uri(source)?;
        let sink = gst_app::AppSink::builder()
            .caps(&dma_buf::output_caps(modifiers))
            .sync(true)
            // Let upstream skip late video frames before conversion backs up the audio stream.
            .qos(true)
            .max_lateness(5 * gst::ClockTime::MSECOND.nseconds() as i64)
            .max_buffers(1)
            .wait_on_eos(false)
            .build();
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .property("video-sink", &sink)
            .build()?;
        color::attach(&player);
        let cues = if self.subtitle_cues {
            Some(subtitles::CueOutput::attach(&player, notify.clone()))
        } else {
            subtitles::orient_before_overlay(&player);
            None
        };
        #[cfg(feature = "network")]
        if let MediaSource::Url(request) = source
            && !request.headers().is_empty()
        {
            configure_http_source(&player, request.clone());
        }
        let on_demand_url = matches!(source, MediaSource::Url(_));
        let bus = player.bus().context("missing video playback bus")?;
        let weak = player.downgrade();
        let ended = Arc::new(AtomicBool::new(false));
        let eos = ended.clone();
        let play_requested = Arc::new(AtomicBool::new(false));
        let video_sink = sink.downgrade();
        let session = Session(Arc::new(Mutex::new(Transport {
            player,
            ended,
            play_requested: play_requested.clone(),
            rate: 1.0,
            pending_audio: None,
            pending_subtitle: None,
            cues,
            sink: sink.clone(),
            rgba_only: modifiers.is_empty(),
        })));
        let output = Arc::new(FrameOutput::new(
            notify.clone(),
            present.filter(|_| sink.caps().is_some_and(|caps| caps.size() > 1)),
            Arc::downgrade(&session.0),
        ));
        output
            .rgba
            .watch_orientation(&sink.static_pad("sink").context("missing video sink pad")?);
        let bus_output = output.clone();
        let transport = Arc::downgrade(&session.0);
        let (startup, ready) = std::sync::mpsc::channel();
        let interrupt = startup.clone();
        cancel.on_cancel(move || {
            let _ = interrupt.send(Preroll::Cancelled);
        });
        let preroll_percent = AtomicU8::new(0);
        bus.set_sync_handler(move |_, message| {
            let state = match message.view() {
                gst::MessageView::Error(error) => {
                    let cause = error.error();
                    let negotiation = cause.matches(gst::CoreError::Negotiation)
                        || error
                            .details()
                            .and_then(|d| d.get::<i32>("flow-return").ok())
                            == Some(gst::FlowError::NotNegotiated as i32);
                    if negotiation
                        && let Some(sink) = video_sink.upgrade()
                        && bus_output.request_rgba(&sink, None, &cause)
                    {
                        let _ = startup.send(Preroll::Ready);
                        return gst::BusSyncReply::Drop;
                    }
                    let _ = startup.send(Preroll::Failed(cause.clone()));
                    Some(PlaybackState::Failed(cause.to_string()))
                }
                gst::MessageView::Buffering(update)
                    if on_demand_url && update.mode() != gst::BufferingMode::Live =>
                {
                    let percent = update.percent().clamp(0, 100) as u8;
                    if preroll_percent.fetch_max(percent, Ordering::Relaxed) < percent {
                        let _ = startup.send(Preroll::Progress);
                    }
                    notify(VideoEvent::Buffering(percent));
                    None
                }
                gst::MessageView::Eos(_) => Some(PlaybackState::Ended),
                gst::MessageView::ClockLost(_) if play_requested.load(Ordering::Acquire) => {
                    if let Some(player) = weak.upgrade() {
                        let transport = transport.clone();
                        // The posting thread may hold a streaming lock needed by set_state.
                        player.call_async(move |player| {
                            let Some(transport) = transport.upgrade() else {
                                return;
                            };
                            let result = transport.lock().unwrap().recover_clock();
                            if let Err(error) = result {
                                gst::element_error!(
                                    player,
                                    gst::CoreError::Clock,
                                    ("Could not recover playback clock: {error:#}")
                                );
                            }
                        });
                    }
                    None
                }
                gst::MessageView::StepDone(done)
                    if video_sink
                        .upgrade()
                        .is_some_and(|sink| message.src() == Some(sink.upcast_ref())) =>
                {
                    let (_, _, _, _, _, at_end) = done.get();
                    at_end.then_some(PlaybackState::Ended)
                }
                gst::MessageView::StateChanged(change)
                    if weak
                        .upgrade()
                        .is_some_and(|p| message.src() == Some(p.upcast_ref())) =>
                {
                    match change.current() {
                        gst::State::Paused
                            if !play_requested.load(Ordering::Acquire)
                                && !eos.load(Ordering::Acquire) =>
                        {
                            let _ = startup.send(Preroll::Ready);
                            Some(PlaybackState::Paused)
                        }
                        gst::State::Playing => Some(PlaybackState::Playing),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(state) = state {
                if matches!(state, PlaybackState::Ended | PlaybackState::Failed(_)) {
                    play_requested.store(false, Ordering::Release);
                }
                if state == PlaybackState::Ended {
                    eos.store(true, Ordering::Release);
                }
                notify(VideoEvent::State(state));
            }
            gst::BusSyncReply::Drop
        });
        let frames = output.clone();
        let preroll = output.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .propose_allocation_if(
                    |_, query| {
                        if !query.get().0.is_some_and(gst_video::is_dma_drm_caps) {
                            return false;
                        }
                        query.add_allocation_meta::<gst_video::VideoMeta>(None);
                        query.add_allocation_pool(
                            gst::BufferPool::NONE,
                            0,
                            frames::MAX_LEASES as u32,
                            0,
                        );
                        true
                    },
                    !modifiers.is_empty(),
                )
                .new_preroll(move |s| preroll.deliver(s, s.pull_preroll()))
                .new_sample(move |s| frames.deliver(s, s.pull_sample()))
                .build(),
        );
        {
            let mut transport = session.transport();
            let transition = transport.player.set_state(gst::State::Paused);
            wait_preroll(&ready, transition)?;
            if output.rejected() {
                transport
                    .use_rgba(&output, Some(&ready))
                    .context("preparing RGBA video output")?;
            }
            ensure!(
                transport.player.property::<i32>("n-video") > 0,
                "source has no video stream"
            );
        }
        Ok(Box::new(session))
    }
}

#[cfg(feature = "network")]
fn configure_http_source(player: &gst::Element, request: solor_media_core::MediaRequest) {
    player.connect("source-setup", false, move |args| {
        let source = args[1].get::<gst::Element>().ok()?;
        let uri = source.dynamic_cast_ref::<gst::URIHandler>()?.uri()?;
        let url = solor_media_core::Url::parse(&uri).ok()?;
        if url.origin() != request.url().origin() {
            return None;
        }

        if source.find_property("extra-headers").is_none() {
            gst::element_error!(
                source,
                gst::ResourceError::Settings,
                ("HTTP source does not accept request headers")
            );
            return None;
        }
        if source.find_property("location-trusted").is_some() {
            source.set_property("location-trusted", false);
        } else if source.find_property("automatic-redirect").is_some() {
            source.set_property("automatic-redirect", false);
        } else {
            gst::element_error!(
                source,
                gst::ResourceError::Settings,
                ("HTTP source cannot scope headers across redirects")
            );
            return None;
        }
        let mut headers = gst::Structure::new_empty("extra-headers");
        for (name, value) in request.headers() {
            if name == "user-agent" && source.find_property("user-agent").is_some() {
                source.set_property("user-agent", value);
            } else if name == "cookie" && source.find_property("cookies").is_some() {
                source.set_property("cookies", gst::glib::StrV::from([value.as_str()]));
            } else {
                headers.set(name.as_str(), value.as_str());
            }
        }
        source.set_property("extra-headers", headers);
        None
    });
}

struct StreamProperties {
    count: &'static str,
    current: &'static str,
    pad: &'static str,
    tags: &'static str,
}

const AUDIO: StreamProperties = StreamProperties {
    count: "n-audio",
    current: "current-audio",
    pad: "get-audio-pad",
    tags: "get-audio-tags",
};
const TEXT: StreamProperties = StreamProperties {
    count: "n-text",
    current: "current-text",
    pad: "get-text-pad",
    tags: "get-text-tags",
};

impl StreamProperties {
    fn ids<'a>(
        &'a self,
        player: &'a gst::Element,
    ) -> impl Iterator<Item = (i32, gst::glib::GString)> + 'a {
        (0..player.property::<i32>(self.count)).filter_map(move |index| {
            let pad = player.emit_by_name::<Option<gst::Pad>>(self.pad, &[&index])?;
            Some((index, pad.stream_id()?))
        })
    }

    fn index(&self, player: &gst::Element, id: &str) -> Result<i32> {
        self.ids(player)
            .find(|(_, stream)| stream.as_str() == id)
            .map(|(index, _)| index)
            .context("track is no longer present")
    }

    fn streams(&self, player: &gst::Element, pending: &mut Option<String>) -> Vec<StreamInfo> {
        let current = player.property::<i32>(self.current);
        let mut streams: Vec<_> = self
            .ids(player)
            .map(|(index, id)| {
                let tags = player.emit_by_name::<Option<gst::TagList>>(self.tags, &[&index]);
                StreamInfo {
                    id: id.into(),
                    selected: current == index,
                    title: tags
                        .as_ref()
                        .and_then(|tags| tags.get::<gst::tags::Title>())
                        .map(|tag| tag.get().into()),
                    language: tags
                        .as_ref()
                        .and_then(|tags| tags.get::<gst::tags::LanguageCode>())
                        .map(|tag| tag.get().into()),
                }
            })
            .collect();
        if let Some(requested) = pending.as_ref() {
            match streams.iter().position(|track| &track.id == requested) {
                Some(index) if !streams[index].selected => {
                    // A paused pipeline can activate the requested stream on resume.
                    for (i, track) in streams.iter_mut().enumerate() {
                        track.selected = i == index;
                    }
                }
                _ => *pending = None,
            }
        }
        streams
    }
}

struct Session(Arc<Mutex<Transport>>);

struct Transport {
    sink: gst_app::AppSink,
    rgba_only: bool,
    rate: f64,
    player: gst::Element,
    pending_audio: Option<String>,
    pending_subtitle: Option<String>,
    cues: Option<Arc<subtitles::CueOutput>>,
    ended: Arc<AtomicBool>,
    play_requested: Arc<AtomicBool>,
}

impl Transport {
    fn recover_clock(&self) -> Result<()> {
        if self.play_requested.load(Ordering::Acquire) {
            self.player
                .set_state(gst::State::Paused)
                .context("pausing to reselect the clock")?;
            self.resume_if_requested()
                .context("resuming with a new clock")?;
        }
        Ok(())
    }

    fn resume_if_requested(&self) -> Result<()> {
        if self.play_requested.load(Ordering::Acquire) {
            self.player
                .set_state(gst::State::Playing)
                .inspect_err(|_| {
                    self.play_requested.store(false, Ordering::Release);
                })?;
        }
        Ok(())
    }

    fn use_rgba(
        &mut self,
        output: &FrameOutput,
        opening: Option<&std::sync::mpsc::Receiver<Preroll>>,
    ) -> Result<()> {
        if self.rgba_only {
            return Ok(());
        }
        self.rgba_only = true;
        let caps = dma_buf::output_caps(&[]);
        if opening.is_none() && !self.is_seekable() {
            // Reopening a sequential source would lose its place.
            output.using_rgba();
            self.sink.set_caps(Some(&caps));
            let pad = self
                .sink
                .static_pad("sink")
                .context("missing video sink pad")?;
            ensure!(
                pad.push_event(gst::event::Reconfigure::new()),
                "decoder rejected RGBA renegotiation"
            );
            return Ok(());
        }
        let position = if opening.is_some() {
            gst::ClockTime::ZERO
        } else {
            self.player
                .query_position::<gst::ClockTime>()
                .or(output.rejected_position())
                .context("video position unavailable during output change")?
        };
        let audio = self.player.property::<i32>(AUDIO.current);
        let subtitle = self.player.property::<i32>(TEXT.current);
        // A failed preroll can leave children in an incomplete state transition.
        // NULL tears down that decoder and its allocation pool before renegotiation.
        self.player
            .set_state(gst::State::Null)
            .context("resetting video pipeline")?;
        output.using_rgba();
        self.sink.set_caps(Some(&caps));
        let seek = position != gst::ClockTime::ZERO || self.rate != 1.;
        output.suppress_frames(seek);
        if let Some(ready) = opening {
            // Discard messages from the native pipeline before starting the RGBA preroll.
            for message in ready.try_iter() {
                if matches!(message, Preroll::Cancelled) {
                    anyhow::bail!("video opening cancelled");
                }
            }
            let transition = self.player.set_state(gst::State::Paused);
            wait_preroll(ready, transition)?;
        } else {
            self.player
                .set_state(gst::State::Paused)
                .context("restarting video pipeline")?;
            self.wait_paused()?;
        }
        if audio >= 0 && self.player.property::<i32>(AUDIO.current) != audio {
            self.player.set_property(AUDIO.current, audio);
        }
        if subtitle >= 0 && self.player.property::<i32>(TEXT.current) != subtitle {
            self.player.set_property(TEXT.current, subtitle);
        }
        if seek {
            output.suppress_frames(false);
            self.seek_at_rate(self.rate, position, gst::SeekFlags::ACCURATE)?;
            self.wait_paused()?;
        }
        self.resume_if_requested()
    }

    fn subtitles_enabled(&self) -> bool {
        let flags = self.player.property_value("flags");
        gst::glib::FlagsClass::with_type(flags.type_())
            .is_some_and(|class| class.is_set_by_nick(&flags, "text"))
    }

    fn seek_at_rate(
        &self,
        rate: f64,
        position: gst::ClockTime,
        flags: gst::SeekFlags,
    ) -> Result<()> {
        self.sink.seek(
            rate,
            gst::SeekFlags::FLUSH | flags,
            gst::SeekType::Set,
            position,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )?;
        Ok(())
    }

    fn wait_paused(&self) -> Result<()> {
        let (result, state, _) = self.player.state(gst::ClockTime::from_seconds(10));
        let change = result.context("wait for paused video")?;
        ensure!(
            change != gst::StateChangeSuccess::NoPreroll,
            "video source does not support paused preroll"
        );
        ensure!(
            change == gst::StateChangeSuccess::Success && state == gst::State::Paused,
            "timed out waiting for paused video"
        );
        Ok(())
    }

    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        if self.is_seekable() {
            0.25..=4.0
        } else {
            1.0..=1.0
        }
    }

    fn is_seekable(&self) -> bool {
        let mut query = gst::query::Seeking::new(gst::Format::Time);
        self.player.query(&mut query) && query.result().0
    }

    fn pause(&mut self) -> Result<()> {
        self.play_requested.store(false, Ordering::Release);
        self.player.set_state(gst::State::Paused)?;
        Ok(())
    }
    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        let time = gst::ClockTime::try_from(position)?;
        let flags = match mode {
            SeekMode::Accurate => gst::SeekFlags::ACCURATE,
            SeekMode::Preview => gst::SeekFlags::KEY_UNIT,
        };
        if !self.ended.load(Ordering::Acquire) {
            return self.seek_at_rate(self.rate, time, flags);
        }
        self.pause()?;
        self.ended.store(false, Ordering::Release);
        self.seek_at_rate(self.rate, time, flags)
            .inspect_err(|_| self.ended.store(true, Ordering::Release))
    }
}

impl Session {
    fn transport(&self) -> std::sync::MutexGuard<'_, Transport> {
        self.0.lock().unwrap()
    }
}

impl VideoSession for Session {
    fn audio_streams(&mut self) -> Vec<StreamInfo> {
        let transport = &mut *self.transport();
        AUDIO.streams(&transport.player, &mut transport.pending_audio)
    }

    fn select_audio_stream(&mut self, id: &str) -> Result<()> {
        let transport = &mut *self.transport();
        transport
            .player
            .set_property(AUDIO.current, AUDIO.index(&transport.player, id)?);
        transport.pending_audio = Some(id.to_owned());
        Ok(())
    }

    fn subtitle_streams(&mut self) -> Vec<StreamInfo> {
        let transport = &mut *self.transport();
        let mut streams = TEXT.streams(&transport.player, &mut transport.pending_subtitle);
        if !transport.subtitles_enabled() {
            for stream in &mut streams {
                stream.selected = false;
            }
        }
        streams
    }

    fn select_subtitle_stream(&mut self, id: Option<&str>) -> Result<()> {
        let transport = &mut *self.transport();
        if id.is_none() && transport.player.property::<i32>(TEXT.count) == 0 {
            return Ok(());
        }
        let index = id.map(|id| TEXT.index(&transport.player, id)).transpose()?;
        let flags = transport.player.property_value("flags");
        let class =
            gst::glib::FlagsClass::with_type(flags.type_()).context("missing playbin flags")?;
        let toggle = class.is_set_by_nick(&flags, "text") != id.is_some();
        let already_selected = match (id, transport.pending_subtitle.as_deref()) {
            (Some(id), Some(pending)) => id == pending,
            (Some(_), None) => index == Some(transport.player.property::<i32>(TEXT.current)),
            (None, _) => true,
        };
        if !toggle && already_selected {
            return Ok(());
        }
        let updated_flags = if toggle {
            let flags = if id.is_some() {
                class.set_by_nick(flags, "text")
            } else {
                class.unset_by_nick(flags, "text")
            }
            .map_err(|_| anyhow::anyhow!("playbin does not support subtitle output"))?;
            Some(flags)
        } else {
            None
        };
        let pending = transport.player.pending_state();
        let paused = (pending == gst::State::Paused
            || (pending == gst::State::VoidPending
                && transport.player.current_state() == gst::State::Paused))
            && !transport.ended.load(Ordering::Acquire)
            && transport.is_seekable();
        let position = if paused {
            transport.wait_paused()?;
            transport.player.query_position::<gst::ClockTime>()
        } else {
            None
        };
        // Release blocked preroll pads before switching and rebuilding the paused frame.
        if position.is_some() && !transport.player.send_event(gst::event::FlushStart::new()) {
            transport
                .player
                .send_event(gst::event::FlushStop::new(false));
            anyhow::bail!("video pipeline could not flush the paused frame");
        }
        if let Some(cues) = &transport.cues {
            cues.select(id);
        }
        if let Some(index) = index {
            transport.player.set_property(TEXT.current, index);
        }
        if let Some(flags) = updated_flags {
            transport.player.set_property_from_value("flags", &flags);
        }
        transport.pending_subtitle = id.map(str::to_owned);
        if let Some(position) = position {
            transport
                .player
                .send_event(gst::event::FlushStop::new(false));
            transport.seek_at_rate(transport.rate, position, gst::SeekFlags::ACCURATE)?;
        }
        Ok(())
    }

    fn playback_rate_range(&self) -> std::ops::RangeInclusive<f64> {
        self.transport().playback_rate_range()
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<()> {
        let transport = &mut *self.transport();
        if rate == transport.rate {
            return Ok(());
        }
        ensure!(
            transport.playback_rate_range().contains(&rate),
            "unsupported playback rate {rate}"
        );
        if !transport.ended.load(Ordering::Acquire) {
            let (result, _, _) = transport.player.state(gst::ClockTime::from_seconds(10));
            ensure!(
                result? != gst::StateChangeSuccess::Async,
                "timed out waiting for video playback"
            );
            let position = transport
                .player
                .query_position::<gst::ClockTime>()
                .context("video position is unavailable")?;
            transport.seek_at_rate(rate, position, gst::SeekFlags::ACCURATE)?;
        }
        transport.rate = rate;
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        let transport = self.transport();
        transport.player.set_property("volume", f64::from(volume));
    }

    fn is_seekable(&self) -> bool {
        self.transport().is_seekable()
    }

    fn duration(&self) -> Option<Duration> {
        let transport = self.transport();
        transport
            .player
            .query_duration::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    fn position(&self) -> Option<Duration> {
        let transport = self.transport();
        transport
            .player
            .query_position::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        let transport = self.transport();
        let index = transport.player.property::<i32>("current-video");
        let tags = transport
            .player
            .emit_by_name::<Option<gst::TagList>>("get-video-tags", &[&index])?;
        let read_cover = |sample: &gst::Sample| {
            let buffer = sample.buffer()?;
            if buffer.size() > crate::MAX_COVER_BYTES {
                return None;
            }
            let bytes = buffer.map_readable().ok()?;
            let data = bytes.as_slice();
            (data.starts_with(b"\x89PNG\r\n\x1a\n") || data.starts_with(&[0xff, 0xd8, 0xff]))
                .then(|| data.into())
        };
        let cover = tags
            .get::<gst::tags::Image>()
            .and_then(|tag| read_cover(&tag.get()))
            .or_else(|| {
                tags.get::<gst::tags::PreviewImage>()
                    .and_then(|tag| read_cover(&tag.get()))
            });
        Some(Arc::new(TrackMetadata {
            title: tags.get::<gst::tags::Title>().map(|v| v.get().into()),
            album: tags.get::<gst::tags::Album>().map(|v| v.get().into()),
            artists: tags
                .iter_tag::<gst::tags::Artist>()
                .map(|v| v.get().into())
                .collect(),
            cover,
        }))
    }

    fn stop(&mut self) -> Result<()> {
        let transport = &mut *self.transport();
        if transport.is_seekable() {
            transport.pause()?;
            transport.seek(Duration::ZERO, SeekMode::Accurate)?;
        } else {
            transport.player.set_state(gst::State::Ready)?;
            transport.ended.store(false, Ordering::Release);
            transport.pause()?;
        }
        transport.wait_paused()
    }

    fn play(&mut self) -> Result<()> {
        let transport = &mut *self.transport();
        if transport.ended.load(Ordering::Acquire) {
            if transport.is_seekable() {
                transport.seek(Duration::ZERO, SeekMode::Accurate)?;
            } else {
                transport.player.set_state(gst::State::Ready)?;
                transport.ended.store(false, Ordering::Release);
            }
        }
        transport.play_requested.store(true, Ordering::Release);
        transport.resume_if_requested()
    }
    fn pause(&mut self) -> Result<()> {
        self.transport().pause()
    }

    fn next_frame(&mut self) -> Result<()> {
        let transport = &mut *self.transport();
        if transport.ended.load(Ordering::Acquire) {
            return Ok(());
        }
        transport.pause()?;
        transport.wait_paused()?;
        let step = gst::event::Step::new(gst::format::Buffers::from_u64(1), 1.0, true, false);
        ensure!(
            transport.player.send_event(step),
            "video pipeline rejected frame step"
        );
        transport.wait_paused()
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        self.transport().seek(position, mode)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut transport = self.transport();
        transport.play_requested.store(false, Ordering::Release);
        transport.rgba_only = true;
        let _ = transport.player.set_state(gst::State::Null);
    }
}
