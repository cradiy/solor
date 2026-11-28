//! Late decoder output during source replacement.
use anyhow::Result;
use solor_media::{
    MediaSource, PlaybackState, VideoBackend, VideoEvent, VideoFrame, VideoObserver, VideoPlayer,
    VideoSession,
};
use std::{sync::mpsc, time::Duration};

struct Backend(mpsc::Sender<VideoObserver>);
struct Session;

impl VideoBackend for Backend {
    fn open(&mut self, _: &MediaSource, notify: VideoObserver) -> Result<Box<dyn VideoSession>> {
        self.0.send(notify)?;
        Ok(Box::new(Session))
    }
}

impl VideoSession for Session {
    fn play(&mut self) -> Result<()> {
        Ok(())
    }
    fn pause(&mut self) -> Result<()> {
        Ok(())
    }
    fn seek(&mut self, _: Duration) -> Result<()> {
        Ok(())
    }
}

fn frame(red: u8) -> VideoEvent {
    VideoEvent::Frame(VideoFrame {
        width: 1,
        height: 1,
        timestamp: None,
        rgba: vec![red, 0, 0, 255],
    })
}

#[test]
fn replacement_retires_frames_and_errors_from_the_previous_decoder() -> Result<()> {
    let (opened, sessions) = mpsc::channel();
    let player = VideoPlayer::new(Backend(opened))?;
    player.open("first")?;
    let first = sessions.recv_timeout(Duration::from_secs(3))?;
    first(frame(40));
    let retained = player.playback().frame.unwrap();

    player.open("second")?;
    first(frame(100));
    assert!(player.playback().frame.is_none());
    let second = sessions.recv_timeout(Duration::from_secs(3))?;
    second(frame(180));
    second(VideoEvent::State(PlaybackState::Paused));
    first(VideoEvent::State(PlaybackState::Failed(
        "late error".into(),
    )));
    first(frame(100));

    let current = player.playback();
    assert_eq!(current.state, PlaybackState::Paused);
    assert_eq!(current.frame.unwrap().pixels(), &[[180, 0, 0, 255]]);
    assert_eq!(retained.pixels(), &[[40, 0, 0, 255]]);
    Ok(())
}
