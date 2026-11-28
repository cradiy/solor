use anyhow::{Context, Result, ensure};
use gst::prelude::*;
use gst_video::prelude::*;
use solor_media_core::{
    AudioStream, MediaSource, PlaybackState, SeekMode, TrackMetadata, VideoBackend, VideoEvent,
    VideoFrame, VideoObserver, VideoSession,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::SystemVideoBackend;

impl VideoBackend for SystemVideoBackend {
    fn open(
        &mut self,
        source: &MediaSource,
        notify: VideoObserver,
    ) -> Result<Box<dyn VideoSession>> {
        gst::init()?;
        let uri = match source {
            MediaSource::File(path) => {
                let path = path
                    .canonicalize()
                    .with_context(|| format!("open {}", path.display()))?;
                gst::glib::filename_to_uri(path, None)?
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
        };
        let sink = gst_app::AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "RGBA")
                    .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                    .build(),
            )
            .sync(true)
            .max_buffers(1)
            .wait_on_eos(false)
            .build();
        let preroll = notify.clone();
        let frames = notify.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_preroll(move |s| deliver(s.pull_preroll(), &preroll))
                .new_sample(move |s| deliver(s.pull_sample(), &frames))
                .build(),
        );
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .property("video-sink", &sink)
            .build()?;
        #[cfg(feature = "network")]
        if let MediaSource::Url(request) = source
            && !request.headers().is_empty()
        {
            configure_http_source(&player, request.clone());
        }
        let bus = player.bus().context("missing video playback bus")?;
        let weak = player.downgrade();
        let ended = Arc::new(AtomicBool::new(false));
        let eos = ended.clone();
        let video_sink = sink.downgrade();
        bus.set_sync_handler(move |_, message| {
            let state = match message.view() {
                gst::MessageView::Error(error) => {
                    Some(PlaybackState::Failed(error.error().to_string()))
                }
                gst::MessageView::Eos(_) => Some(PlaybackState::Ended),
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
                        gst::State::Paused if !eos.load(Ordering::Acquire) => {
                            Some(PlaybackState::Paused)
                        }
                        gst::State::Playing => Some(PlaybackState::Playing),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(state) = state {
                if state == PlaybackState::Ended {
                    eos.store(true, Ordering::Release);
                }
                notify(VideoEvent::State(state));
            }
            gst::BusSyncReply::Drop
        });
        let session = Session {
            player,
            ended,
            pending_audio: None,
        };
        session.player.set_state(gst::State::Paused)?;
        session.wait_paused()?;
        ensure!(
            session.player.property::<i32>("n-video") > 0,
            "source has no video stream"
        );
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

fn deliver(
    sample: Result<gst::Sample, gst::glib::BoolError>,
    notify: &VideoObserver,
) -> Result<gst::FlowSuccess, gst::FlowError> {
    let sample = sample.map_err(|_| gst::FlowError::Eos)?;
    match decode(&sample) {
        Ok(frame) => {
            notify(VideoEvent::Frame(frame));
            Ok(gst::FlowSuccess::Ok)
        }
        Err(error) => {
            notify(VideoEvent::State(PlaybackState::Failed(error.to_string())));
            Err(gst::FlowError::Error)
        }
    }
}

fn decode(sample: &gst::Sample) -> Result<VideoFrame> {
    let info = gst_video::VideoInfo::from_caps(sample.caps().context("missing video caps")?)?;
    let buffer = sample.buffer_owned().context("missing video buffer")?;
    let timestamp = buffer.pts().map(|pts| Duration::from_nanos(pts.nseconds()));
    let frame = gst_video::VideoFrame::from_buffer_readable(buffer, &info)
        .map_err(|_| anyhow::anyhow!("failed to map video pixels"))?;
    let (width, height) = (frame.width(), frame.height());
    let row = (width as usize)
        .checked_mul(4)
        .context("invalid video width")?;
    let stride = usize::try_from(frame.plane_stride()[0])?;
    let data = frame.plane_data(0)?;
    ensure!(
        row > 0 && height > 0 && stride >= row,
        "invalid RGBA video stride"
    );
    let data = data
        .get(
            ..stride
                .checked_mul(height as usize)
                .context("invalid video height")?,
        )
        .context("incomplete RGBA video frame")?;
    let rgba = if stride == row {
        data.to_vec()
    } else {
        let mut pixels = Vec::with_capacity(row * height as usize);
        for line in data.chunks_exact(stride) {
            pixels.extend_from_slice(&line[..row]);
        }
        pixels
    };
    Ok(VideoFrame {
        width,
        height,
        timestamp,
        rgba,
    })
}

struct Session {
    player: gst::Element,
    pending_audio: Option<String>,
    ended: Arc<AtomicBool>,
}

impl Session {
    fn audio_stream_ids(&self) -> impl Iterator<Item = (i32, gst::glib::GString)> + '_ {
        (0..self.player.property::<i32>("n-audio")).filter_map(|index| {
            let pad = self
                .player
                .emit_by_name::<Option<gst::Pad>>("get-audio-pad", &[&index])?;
            Some((index, pad.stream_id()?))
        })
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
}

impl VideoSession for Session {
    fn audio_streams(&mut self) -> Vec<AudioStream> {
        let current = self.player.property::<i32>("current-audio");
        let mut streams: Vec<_> = self
            .audio_stream_ids()
            .map(|(index, id)| {
                let tags = self
                    .player
                    .emit_by_name::<Option<gst::TagList>>("get-audio-tags", &[&index]);
                AudioStream {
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
        if let Some(requested) = &self.pending_audio {
            match streams.iter().position(|track| &track.id == requested) {
                Some(index) if !streams[index].selected => {
                    // A paused pipeline can activate the requested stream on resume.
                    for (i, track) in streams.iter_mut().enumerate() {
                        track.selected = i == index;
                    }
                }
                _ => self.pending_audio = None,
            }
        }
        streams
    }

    fn select_audio_stream(&mut self, id: &str) -> Result<()> {
        let (index, _) = self
            .audio_stream_ids()
            .find(|(_, stream)| stream.as_str() == id)
            .context("audio track is no longer present")?;
        self.player.set_property("current-audio", index);
        self.pending_audio = Some(id.to_owned());
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.player.set_property("volume", f64::from(volume));
    }

    fn is_seekable(&self) -> bool {
        let mut query = gst::query::Seeking::new(gst::Format::Time);
        self.player.query(&mut query) && query.result().0
    }

    fn duration(&self) -> Option<Duration> {
        self.player
            .query_duration::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    fn position(&self) -> Option<Duration> {
        self.player
            .query_position::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    fn metadata(&self) -> Option<Arc<TrackMetadata>> {
        let index = self.player.property::<i32>("current-video");
        let tags = self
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
        if self.is_seekable() {
            self.pause()?;
            self.seek(Duration::ZERO, SeekMode::Accurate)?;
        } else {
            self.player.set_state(gst::State::Ready)?;
            self.ended.store(false, Ordering::Release);
            self.pause()?;
        }
        self.wait_paused()
    }

    fn play(&mut self) -> Result<()> {
        if self.ended.load(Ordering::Acquire) {
            if self.is_seekable() {
                self.seek(Duration::ZERO, SeekMode::Accurate)?;
            } else {
                self.player.set_state(gst::State::Ready)?;
                self.ended.store(false, Ordering::Release);
            }
        }
        self.player.set_state(gst::State::Playing)?;
        Ok(())
    }
    fn pause(&mut self) -> Result<()> {
        self.player.set_state(gst::State::Paused)?;
        Ok(())
    }
    fn next_frame(&mut self) -> Result<()> {
        if self.ended.load(Ordering::Acquire) {
            return Ok(());
        }
        self.pause()?;
        self.wait_paused()?;
        let step = gst::event::Step::new(gst::format::Buffers::from_u64(1), 1.0, true, false);
        ensure!(
            self.player.send_event(step),
            "video pipeline rejected frame step"
        );
        self.wait_paused()
    }

    fn seek(&mut self, position: Duration, mode: SeekMode) -> Result<()> {
        let time = gst::ClockTime::try_from(position)?;
        let flags = match mode {
            SeekMode::Accurate => gst::SeekFlags::ACCURATE,
            SeekMode::Preview => gst::SeekFlags::KEY_UNIT,
        };
        self.ended.store(false, Ordering::Release);
        self.player
            .seek_simple(gst::SeekFlags::FLUSH | flags, time)?;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}
