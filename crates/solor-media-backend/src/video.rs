use anyhow::{Context, Result, ensure};
use gst::prelude::*;
use gst_video::prelude::*;
use solor_media_core::{
    MediaSource, PlaybackState, VideoBackend, VideoEvent, VideoFrame, VideoObserver, VideoSession,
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
        let MediaSource::File(path) = source else {
            anyhow::bail!("expected a local video file")
        };
        let path = path
            .canonicalize()
            .with_context(|| format!("open {}", path.display()))?;
        gst::init()?;
        let uri = gst::glib::filename_to_uri(path, None)?;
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
        let bus = player.bus().context("missing video playback bus")?;
        let weak = player.downgrade();
        let ended = Arc::new(AtomicBool::new(false));
        let eos = ended.clone();
        bus.set_sync_handler(move |_, message| {
            let state = match message.view() {
                gst::MessageView::Error(error) => {
                    Some(PlaybackState::Failed(error.error().to_string()))
                }
                gst::MessageView::Eos(_) => {
                    eos.store(true, Ordering::Release);
                    Some(PlaybackState::Ended)
                }
                gst::MessageView::StateChanged(change)
                    if weak
                        .upgrade()
                        .is_some_and(|p| message.src() == Some(p.upcast_ref())) =>
                {
                    match change.current() {
                        gst::State::Paused => Some(PlaybackState::Paused),
                        gst::State::Playing => Some(PlaybackState::Playing),
                        _ => None,
                    }
                }
                _ => None,
            };
            if let Some(state) = state {
                notify(VideoEvent::State(state));
            }
            gst::BusSyncReply::Drop
        });
        let session = Session { player, ended };
        session.player.set_state(gst::State::Paused)?;
        let (result, state, _) = session.player.state(gst::ClockTime::from_seconds(10));
        result.context("prepare video")?;
        ensure!(state == gst::State::Paused, "timed out preparing video");
        ensure!(
            session.player.property::<i32>("n-video") > 0,
            "source has no video stream"
        );
        Ok(Box::new(session))
    }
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
    ended: Arc<AtomicBool>,
}

impl VideoSession for Session {
    fn duration(&self) -> Option<Duration> {
        self.player
            .query_duration::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    fn play(&mut self) -> Result<()> {
        if self.ended.load(Ordering::Acquire) {
            self.seek(Duration::ZERO)?;
        }
        self.player.set_state(gst::State::Playing)?;
        Ok(())
    }
    fn pause(&mut self) -> Result<()> {
        self.player.set_state(gst::State::Paused)?;
        Ok(())
    }
    fn seek(&mut self, position: Duration) -> Result<()> {
        let time = gst::ClockTime::try_from(position)?;
        self.player
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, time)?;
        self.ended.store(false, Ordering::Release);
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}
