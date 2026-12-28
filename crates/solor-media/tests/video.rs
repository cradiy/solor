//! Late decoder output during source replacement.
use anyhow::Result;
use solor_media::{
    MediaControls, MediaSource, PlaybackState, SeekMode, TrackMetadata, VideoBackend, VideoEvent,
    VideoFrame, VideoObserver, VideoOpenCancellation, VideoPlayer, VideoSession,
};
use std::{sync::mpsc, time::Duration};

#[derive(Debug, PartialEq)]
enum Output {
    Play,
    Pause,
    Gain(f32),
    Seek(Duration, SeekMode),
    NextFrame,
}

struct Backend(mpsc::SyncSender<(VideoObserver, mpsc::Receiver<Output>)>);
struct Session(mpsc::Sender<Output>);

impl VideoBackend for Backend {
    fn open(
        &mut self,
        _: &MediaSource,
        notify: VideoObserver,
        _: &VideoOpenCancellation,
    ) -> Result<Box<dyn VideoSession>> {
        let (output, gain) = mpsc::channel();
        self.0
            .send((notify, gain))
            .map_err(|_| anyhow::anyhow!("session receiver closed"))?;
        Ok(Box::new(Session(output)))
    }
}

impl VideoSession for Session {
    fn set_volume(&mut self, gain: f32) {
        let _ = self.0.send(Output::Gain(gain));
    }
    fn play(&mut self) -> Result<()> {
        self.0.send(Output::Play)?;
        Ok(())
    }
    fn pause(&mut self) -> Result<()> {
        self.0.send(Output::Pause)?;
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        Ok(())
    }
    fn next_frame(&mut self) -> Result<()> {
        self.0.send(Output::NextFrame)?;
        Ok(())
    }
    fn seek(&mut self, time: Duration, mode: SeekMode) -> Result<()> {
        self.0.send(Output::Seek(time, mode))?;
        Ok(())
    }
}

#[test]
fn replacing_an_open_interrupts_preroll_even_with_a_full_command_queue() -> Result<()> {
    struct DelayedBackend {
        started: mpsc::Sender<()>,
        register: mpsc::Receiver<()>,
        next: Backend,
    }
    impl VideoBackend for DelayedBackend {
        fn open(
            &mut self,
            source: &MediaSource,
            notify: VideoObserver,
            cancel: &VideoOpenCancellation,
        ) -> Result<Box<dyn VideoSession>> {
            if matches!(source, MediaSource::File(path) if path == std::path::Path::new("delayed"))
            {
                self.started.send(())?;
                self.register.recv_timeout(Duration::from_secs(3))?;
                let (wake, wait) = mpsc::channel();
                cancel.on_cancel(move || {
                    let _ = wake.send(());
                });
                wait.recv_timeout(Duration::from_secs(3))?;
                anyhow::bail!("superseded");
            }
            self.next.open(source, notify, cancel)
        }
    }

    let (started, pending) = mpsc::channel();
    let (register, registration) = mpsc::channel();
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(DelayedBackend {
        started,
        register: registration,
        next: Backend(opened),
    })?;
    let timeout = Duration::from_secs(2);
    player.open("delayed")?;
    pending.recv_timeout(timeout)?;
    for _ in 0..32 {
        player.next_frame()?;
    }
    player.open("latest")?;
    register.send(())?;
    let (_, output) = sessions.recv_timeout(timeout)?;
    assert_eq!(output.recv_timeout(timeout)?, Output::Gain(1.0));
    Ok(())
}

#[test]
fn pausing_during_a_refill_overrides_automatic_resume() -> Result<()> {
    let (opened, sessions) = mpsc::sync_channel(0);
    let wait = Duration::from_secs(3);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("clip")?;
    let (notify, output) = sessions.recv_timeout(wait)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(1.0));
    notify(VideoEvent::Buffering(20));
    player.play()?;
    assert_eq!(output.recv_timeout(wait)?, Output::Pause);
    assert!(player.playback().play_requested);
    notify(VideoEvent::Buffering(100));
    assert_eq!(output.recv_timeout(wait)?, Output::Play);

    notify(VideoEvent::Buffering(0));
    assert_eq!(output.recv_timeout(wait)?, Output::Pause);
    player.pause()?;
    assert_eq!(output.recv_timeout(wait)?, Output::Pause);
    notify(VideoEvent::Buffering(100));
    player.set_volume(0.5)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(0.5));
    assert!(!player.playback().play_requested);
    assert_eq!(player.playback().buffering_percent, None);
    Ok(())
}

#[test]
fn host_suspension_leaves_the_next_toggle_ready_to_play() -> Result<()> {
    let (opened, sessions) = mpsc::sync_channel(0);
    let wait = Duration::from_secs(3);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("clip")?;
    let (notify, output) = sessions.recv_timeout(wait)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(1.0));
    player.play()?;
    assert_eq!(output.recv_timeout(wait)?, Output::Play);
    notify(VideoEvent::State(PlaybackState::Playing));

    notify(VideoEvent::Suspended);
    assert_eq!(player.playback().state, PlaybackState::Paused);
    assert!(!player.playback().play_requested);
    player.toggle_playback()?;
    assert_eq!(output.recv_timeout(wait)?, Output::Play);
    Ok(())
}

#[test]
fn mute_survives_source_replacement_and_restores_the_selected_gain() -> Result<()> {
    let wait = Duration::from_secs(3);
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.set_volume(0.35)?;
    player.open("first")?;
    let (_, output) = sessions.recv_timeout(wait)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(0.35));
    player.set_muted(true)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(0.0));

    player.open("second")?;
    let (_, output) = sessions.recv_timeout(wait)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(0.0));
    assert_eq!(player.playback().volume, 0.35);
    player.set_muted(false)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(0.35));
    Ok(())
}

#[test]
fn timeline_during_open_controls_seek_availability_and_limits() -> Result<()> {
    use solor_media::PlaybackTimeline;

    struct Live(Backend);
    impl VideoBackend for Live {
        fn open(
            &mut self,
            source: &MediaSource,
            notify: VideoObserver,
            cancel: &VideoOpenCancellation,
        ) -> Result<Box<dyn VideoSession>> {
            notify(VideoEvent::Timeline(PlaybackTimeline {
                position: Duration::ZERO,
                duration: None,
                seekable: false,
            }));
            self.0.open(source, notify, cancel)
        }
    }

    let wait = Duration::from_secs(3);
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Live(Backend(opened)))?;
    player.open("stream")?;
    let (notify, output) = sessions.recv_timeout(wait)?;
    player.play()?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(1.0));
    assert_eq!(output.recv_timeout(wait)?, Output::Play);
    notify(VideoEvent::State(PlaybackState::Playing));
    assert!(player.seek(Duration::from_secs(3)).is_err());
    assert!(!MediaControls::playback(&player).capabilities.seek);

    let end = Duration::from_secs(5);
    notify(VideoEvent::Timeline(PlaybackTimeline {
        position: Duration::from_secs(1),
        duration: Some(end),
        seekable: true,
    }));
    assert!(MediaControls::playback(&player).capabilities.seek);
    player.seek(Duration::from_secs(8))?;
    assert_eq!(
        output.recv_timeout(wait)?,
        Output::Seek(end, SeekMode::Accurate)
    );
    Ok(())
}

#[test]
fn queued_scrubs_keep_the_latest_preview_and_preserve_the_release_position() -> Result<()> {
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("clip")?;
    let id = player.playback().source_id.unwrap();
    let release = Duration::from_secs(2);
    for ms in 0..1000 {
        player.seek_if_current(id, Duration::from_millis(ms), SeekMode::Preview)?;
    }
    player.seek_if_current(id, release, SeekMode::Accurate)?;
    player.next_frame()?;
    for ms in 0..1000 {
        player.seek_if_current(id, Duration::from_millis(ms), SeekMode::Preview)?;
    }

    // Accept the session only after both gestures have reached the playback queue.
    let wait = Duration::from_secs(3);
    let (_, output) = sessions.recv_timeout(wait)?;
    assert_eq!(output.recv_timeout(wait)?, Output::Gain(1.0));
    assert_eq!(
        output.recv_timeout(wait)?,
        Output::Seek(release, SeekMode::Accurate)
    );
    assert_eq!(output.recv_timeout(wait)?, Output::NextFrame);
    assert_eq!(
        output.recv_timeout(wait)?,
        Output::Seek(Duration::from_millis(999), SeekMode::Preview)
    );
    Ok(())
}

fn frame(red: u8) -> VideoEvent {
    VideoEvent::Frame(VideoFrame {
        width: 1,
        height: 1,
        timestamp: None,
        rgba: vec![red, 0, 0, 255].into(),
    })
}

#[test]
fn media_controls_sleep_through_frames_and_wake_on_pause() -> Result<()> {
    use futures_util::{FutureExt, StreamExt};

    let wait = Duration::from_secs(3);
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("clip")?;
    let (notify, output) = sessions.recv_timeout(wait)?;
    player.set_volume(0.5)?;
    while output.recv_timeout(wait)? != Output::Gain(0.5) {}
    notify(VideoEvent::State(PlaybackState::Playing));
    let mut updates = std::pin::pin!(player.updates());
    assert_eq!(
        updates.next().now_or_never().flatten().unwrap().state,
        PlaybackState::Playing
    );
    for red in 0..120 {
        notify(frame(red));
    }
    assert!(updates.next().now_or_never().is_none());
    notify(VideoEvent::State(PlaybackState::Paused));
    assert_eq!(
        updates.next().now_or_never().flatten().unwrap().state,
        PlaybackState::Paused
    );
    Ok(())
}

#[test]
fn replacement_retires_frames_metadata_and_errors_from_the_previous_decoder() -> Result<()> {
    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("first")?;
    let (first, _) = sessions.recv_timeout(Duration::from_secs(3))?;
    first(frame(40));
    let retained = player.playback().frame.unwrap();

    player.open("second")?;
    first(frame(100));
    assert!(player.playback().frame.is_none());
    let (second, output) = sessions.recv_timeout(Duration::from_secs(3))?;
    player.set_volume(0.5)?;
    while output.recv_timeout(Duration::from_secs(3))? != Output::Gain(0.5) {}
    let metadata = |title: &str| {
        VideoEvent::Metadata(
            TrackMetadata {
                title: Some(title.into()),
                ..Default::default()
            }
            .into(),
        )
    };
    second(metadata("Current title"));
    first(metadata("Previous title"));
    second(frame(180));
    second(VideoEvent::State(PlaybackState::Paused));
    first(VideoEvent::State(PlaybackState::Failed(
        "late error".into(),
    )));
    first(frame(100));

    let current = player.playback();
    assert_eq!(current.state, PlaybackState::Paused);
    assert_eq!(
        MediaControls::playback(&player).metadata.title.as_deref(),
        Some("Current title")
    );
    assert_eq!(
        current.frame.unwrap().readback()?.pixels(),
        &[[180, 0, 0, 255]]
    );
    assert_eq!(retained.readback()?.pixels(), &[[40, 0, 0, 255]]);
    Ok(())
}

#[test]
fn mounted_player_updates_beneath_an_overlay_that_spans_the_letterbox() -> Result<()> {
    use solor::{Draw, Fill, Styled, Ui, component, div, layout::Size, px, rgb};
    use solor_media::video_container;
    use std::{cell::Cell, rc::Rc, task::Waker};

    let (opened, sessions) = mpsc::sync_channel(0);
    let player = VideoPlayer::with_backend(Backend(opened))?;
    player.open("clip")?;
    let (notify, _) = sessions.recv_timeout(Duration::from_secs(3))?;
    let size = Size {
        width: px(80.),
        height: px(40.),
    };
    let paints = Rc::new(Cell::new(0));
    let overlay_paints = paints.clone();
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        video_container(player).child(div().w_full().h_full().paint(move |cx| {
            assert_eq!(cx.size, size);
            overlay_paints.set(overlay_paints.get() + 1);
            cx.fill_rect(
                Default::default(),
                Size {
                    width: px(4.),
                    height: px(4.),
                },
                rgb(0xffffff),
            )
        }))
    }))?;

    for red in [40, 180] {
        notify(frame(red));
        ui.poll_tasks(Waker::noop())?;
        ui.flush()?;
        ui.layout(view, size)?;
        let recorded = ui.record_frame(view)?;
        let [
            Draw::Fill {
                fill: Fill::Image(image),
                size: bounds,
                ..
            },
            Draw::Fill {
                fill: Fill::Solid(_),
                ..
            },
        ] = recorded.draws()
        else {
            anyhow::bail!(
                "expected the video followed by the overlay: {:?}",
                recorded.draws()
            );
        };
        assert_eq!(image.asset().readback()?.pixels(), &[[red, 0, 0, 255]]);
        let (offset, fitted) = image.bounds(*bounds)?;
        assert_eq!(
            (offset.x, fitted.width, fitted.height),
            (px(20.), px(40.), px(40.))
        );
    }
    assert_eq!(paints.get(), 1);
    Ok(())
}

#[test]
fn pause_refreshes_controls_clock_anchor_without_bumping_timeline_revision() -> Result<()> {
    use solor_media::PlaybackTimeline;
    use std::sync::{Arc, Mutex};

    struct ClockSession {
        notify: VideoObserver,
        live_pos: Arc<Mutex<Duration>>,
    }

    struct ClockBackend {
        live_pos: Arc<Mutex<Duration>>,
    }

    impl VideoBackend for ClockBackend {
        fn open(
            &mut self,
            _: &MediaSource,
            notify: VideoObserver,
            _: &VideoOpenCancellation,
        ) -> Result<Box<dyn VideoSession>> {
            notify(VideoEvent::State(PlaybackState::Playing));
            notify(VideoEvent::Timeline(PlaybackTimeline {
                position: Duration::ZERO,
                seekable: true,
                duration: Some(Duration::from_secs(120)),
            }));
            Ok(Box::new(ClockSession {
                notify,
                live_pos: self.live_pos.clone(),
            }))
        }
    }

    impl VideoSession for ClockSession {
        fn timeline_ready(&self) -> bool {
            true
        }
        fn is_seekable(&self) -> bool {
            true
        }
        fn duration(&self) -> Option<Duration> {
            Some(Duration::from_secs(120))
        }
        fn position(&self) -> Option<Duration> {
            Some(*self.live_pos.lock().unwrap())
        }
        fn set_volume(&mut self, _: f32) {}
        fn play(&mut self) -> Result<()> {
            (self.notify)(VideoEvent::State(PlaybackState::Playing));
            Ok(())
        }
        fn pause(&mut self) -> Result<()> {
            (self.notify)(VideoEvent::State(PlaybackState::Paused));
            Ok(())
        }
        fn stop(&mut self) -> Result<()> {
            (self.notify)(VideoEvent::State(PlaybackState::Stopped));
            Ok(())
        }
        fn next_frame(&mut self) -> Result<()> {
            Ok(())
        }
        fn seek(&mut self, position: Duration, _: SeekMode) -> Result<()> {
            *self.live_pos.lock().unwrap() = position;
            Ok(())
        }
    }

    let live_pos = Arc::new(Mutex::new(Duration::ZERO));
    let player = VideoPlayer::with_backend(ClockBackend {
        live_pos: live_pos.clone(),
    })?;
    player.open("clip.mp4")?;
    for _ in 0..200 {
        if MediaControls::playback(&player).seekable == Some(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let initial = MediaControls::playback(&player);
    assert_eq!(initial.clock_anchor, Some(Duration::ZERO));
    assert_eq!(initial.timeline_revision, 0);

    // Explicitly play so Worker's play_requested state is true before pausing.
    player.play()?;
    let paused_at = Duration::from_secs(37);
    *live_pos.lock().unwrap() = paused_at;
    player.pause()?;
    for _ in 0..200 {
        if MediaControls::playback(&player).clock_anchor == Some(paused_at) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let paused = MediaControls::playback(&player);
    assert_eq!(paused.state, PlaybackState::Paused);
    assert_eq!(paused.clock_anchor, Some(paused_at));
    assert_eq!(paused.duration, Some(Duration::from_secs(120)));
    assert_eq!(paused.seekable, Some(true));
    assert_eq!(paused.timeline_revision, 0);

    let seek_at = Duration::from_secs(75);
    player.seek(seek_at)?;
    for _ in 0..200 {
        if MediaControls::playback(&player).timeline_revision == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let seeked = MediaControls::playback(&player);
    assert_eq!(seeked.clock_anchor, Some(seek_at));
    assert_eq!(seeked.timeline_revision, 1);
    Ok(())
}
