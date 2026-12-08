//! Independent preview frames from a seekable video source.
#![cfg(all(target_os = "linux", feature = "video"))]

use anyhow::{Context, Result};
use gst::prelude::*;
use solor_media_backend::SystemVideoBackend;
use solor_media_core::{MediaSource, SeekMode, VideoBackend, VideoEvent, VideoOpenCancellation};
use std::{sync::Arc, time::Duration};

#[test]
fn independent_decoder_seeks_forward_and_back_without_moving_playback() -> Result<()> {
    gst::glib::MainContext::new().block_on(async {
    gst::init()?;
    let (file, path) = gst::glib::file_open_tmp(Some("solor-extract-XXXXXX"))?;
    let writer = gst::parse::launch(
        "videotestsrc num-buffers=8 pattern=blink ! video/x-raw,format=BGR,width=16,height=16,framerate=2/1 ! avimux ! fdsink name=out",
    )?.downcast::<gst::Pipeline>().unwrap();
    use std::os::fd::AsRawFd;
    writer
        .by_name("out")
        .unwrap()
        .set_property("fd", file.as_raw_fd());
    writer.set_state(gst::State::Playing)?;
    let end = writer.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(10),
        &[gst::MessageType::Error, gst::MessageType::Eos],
    );
    writer.set_state(gst::State::Null)?;
    assert_eq!(
        end.context("test video encoding timed out")?.type_(),
        gst::MessageType::Eos
    );
    let source = MediaSource::File(path.clone());
    let mut backend = SystemVideoBackend::default();
    let (frames, observed) = std::sync::mpsc::channel();
    let mut playback = backend.open(
        &source,
        Arc::new(move |event| {
            if let VideoEvent::Frame(frame) = event
                && let Some(time) = frame.timestamp
            {
                let _ = frames.send(time);
            }
        }),
        &VideoOpenCancellation::default(),
    )?;
    let mut decoder = backend.open_frame_extractor(&source)?;
    std::fs::remove_file(path)?;
    let position = playback.position().context("missing playback time")?;
    let first = decoder.frame_at(Duration::ZERO, SeekMode::Accurate).await?;
    let later = decoder.frame_at(Duration::from_millis(1500), SeekMode::Accurate).await?;
    assert_ne!(first.rgba, later.rgba);
    assert_eq!(later.timestamp, Some(Duration::from_millis(1500)));
    assert!(
        decoder
            .frame_at(Duration::from_secs(9), SeekMode::Accurate).await
            .is_err()
    );
    assert_eq!(
        decoder.frame_at(Duration::ZERO, SeekMode::Accurate).await?.rgba,
        first.rgba
    );
    assert_eq!(playback.position(), Some(position));
    playback.play()?;
    decoder.frame_at(Duration::from_secs(3), SeekMode::Preview).await?;
    let next = loop {
        let timestamp = observed.recv_timeout(Duration::from_secs(4))?;
        if timestamp > position {
            break timestamp;
        }
    };
    assert!(next < Duration::from_secs(3));
    Ok(())
    })
}
