use super::{color, dma_buf, frames::RgbaOutput, source_uri};
use anyhow::{Context, Result, ensure};
use gst::prelude::*;
use solor_media_core::{MediaSource, SeekMode, VideoFrame, VideoFrameExtractor};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct Extractor(Arc<Mutex<Decoder>>);

struct Decoder {
    player: gst::Element,
    sink: gst_app::AppSink,
    output: Arc<RgbaOutput>,
    first: bool,
}

impl Extractor {
    pub(super) fn open(source: &MediaSource) -> Result<Self> {
        gst::init()?;
        let sink = gst_app::AppSink::builder()
            .caps(&dma_buf::output_caps(&[]))
            .max_buffers(1)
            .wait_on_eos(false)
            .build();
        let player = gst::ElementFactory::make("playbin")
            .property("uri", source_uri(source)?)
            .property_from_str("flags", "video")
            .property("video-sink", &sink)
            .build()?;
        #[cfg(feature = "network")]
        if let MediaSource::Url(request) = source
            && !request.headers().is_empty()
        {
            super::configure_http_source(&player, request.clone());
        }
        color::attach(&player);
        let output = Arc::<RgbaOutput>::default();
        output.watch_orientation(&sink.static_pad("sink").context("missing video sink pad")?);
        let extractor = Decoder {
            player,
            sink,
            output,
            first: true,
        };
        extractor.player.set_state(gst::State::Paused)?;
        extractor.wait_paused()?;
        ensure!(
            extractor.player.property::<i32>("n-video") > 0,
            "source has no video track"
        );
        Ok(Self(Arc::new(Mutex::new(extractor))))
    }
}

impl Decoder {
    fn wait_paused(&self) -> Result<()> {
        let (result, state, _) = self.player.state(gst::ClockTime::from_seconds(10));
        if let Some(message) = self
            .player
            .bus()
            .and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error]))
            && let gst::MessageView::Error(error) = message.view()
        {
            return Err(error.error().into());
        }
        ensure!(
            result? == gst::StateChangeSuccess::Success && state == gst::State::Paused,
            "video decoder did not preroll"
        );
        Ok(())
    }
}

impl Decoder {
    fn frame_at(&mut self, position: Duration, mode: SeekMode) -> Result<VideoFrame> {
        let time = gst::ClockTime::try_from(position)?;
        if !self.first || !position.is_zero() {
            if let Some(duration) = self.player.query_duration::<gst::ClockTime>() {
                ensure!(
                    time < duration,
                    "requested time is past the last video frame"
                );
            }
            let flags = match mode {
                SeekMode::Accurate => gst::SeekFlags::ACCURATE,
                SeekMode::Preview => gst::SeekFlags::KEY_UNIT,
            };
            self.player
                .seek_simple(flags | gst::SeekFlags::FLUSH, time)?;
            self.first = false;
            self.wait_paused()?;
        }
        self.first = false;
        let sample = self
            .sink
            .try_pull_preroll(gst::ClockTime::ZERO)
            .context("no frame at the requested time")?;
        self.output.frame(&sample)
    }
}

impl VideoFrameExtractor for Extractor {
    fn frame_at(
        &mut self,
        position: Duration,
        mode: SeekMode,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<VideoFrame>> + '_>> {
        let decoder = self.0.clone();
        Box::pin(async move {
            solor_io::run_blocking(move || decoder.lock().unwrap().frame_at(position, mode)).await?
        })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.player.set_state(gst::State::Null);
    }
}
