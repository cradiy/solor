//! Ownership across source replacement and view changes.
use anyhow::Result;
use solor::{Ui, component, div};
use solor_media::{
    AudioBackend, AudioPlayer, AudioSession, MediaSource, PlaybackObserver, PlaybackState,
    PlaybackTimeline,
};
use std::{cell::RefCell, rc::Rc, sync::mpsc, task::Waker, time::Duration};

type TimelineObserver = Box<dyn Fn(PlaybackTimeline) + Send + Sync>;

struct Opening {
    notify: PlaybackObserver,
    timeline: mpsc::Receiver<TimelineObserver>,
    released: mpsc::Receiver<()>,
}

struct Backend(mpsc::Sender<Opening>);
struct Session {
    closed: mpsc::Sender<()>,
    timeline: mpsc::Sender<TimelineObserver>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.closed.send(());
    }
}

impl AudioBackend for Backend {
    fn open(&mut self, _: &MediaSource, notify: PlaybackObserver) -> Result<Box<dyn AudioSession>> {
        let (closed, released) = mpsc::channel();
        let (publish_timeline, timeline) = mpsc::channel();
        notify(PlaybackState::Paused);
        self.0
            .send(Opening {
                notify,
                timeline,
                released,
            })
            .unwrap();
        Ok(Box::new(Session {
            closed,
            timeline: publish_timeline,
        }))
    }
}

impl AudioSession for Session {
    fn observe_timeline(&mut self, notify: TimelineObserver) {
        let _ = self.timeline.send(notify);
    }

    fn set_volume(&mut self, _: f32) {}
    fn play(&mut self) -> Result<()> {
        Ok(())
    }
    fn pause(&mut self) -> Result<()> {
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        Ok(())
    }
    fn seek(&mut self, _: Duration) -> Result<()> {
        Ok(())
    }
}

#[test]
fn replacing_a_source_retires_its_callbacks_while_views_can_detach() -> Result<()> {
    let (opened, sessions) = mpsc::channel();
    let player = AudioPlayer::new(Backend(opened))?;
    let timeout = Duration::from_secs(2);
    let mut ui = Ui::new();
    let shown = Rc::new(RefCell::new(None));
    let mount = |ui: &mut Ui| {
        let shown = shown.clone();
        let player = player.clone();
        ui.mount(component(move |cx| {
            player.observe(cx, move |snapshot, _| {
                *shown.borrow_mut() = Some(snapshot.state.clone());
                Ok(())
            });
            div()
        }))
    };
    let view = mount(&mut ui)?;
    player.open("first.wav")?;
    let old = sessions.recv_timeout(timeout)?;
    let old_timeline = old.timeline.recv_timeout(timeout)?;
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(*shown.borrow(), Some(PlaybackState::Paused));
    ui.unmount(view)?;
    player.open("second.wav")?;
    let current = sessions.recv_timeout(timeout)?;
    let current_timeline = current.timeline.recv_timeout(timeout)?;
    old.released.recv_timeout(timeout)?;
    (current.notify)(PlaybackState::Playing);
    (old.notify)(PlaybackState::Ended);
    let timeline = PlaybackTimeline {
        position: Duration::ZERO,
        seekable: true,
        duration: Some(Duration::from_secs(10)),
    };
    old_timeline(timeline);
    assert!(!player.playback().capabilities.seek);
    current_timeline(timeline);
    assert!(player.playback().capabilities.seek);
    assert_eq!(player.playback().timeline, Some(timeline));
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(*shown.borrow(), Some(PlaybackState::Paused));
    let view = mount(&mut ui)?;
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(*shown.borrow(), Some(PlaybackState::Playing));
    ui.unmount(view)?;
    assert_eq!(player.playback().state, PlaybackState::Playing);
    drop(player);
    current.released.recv_timeout(timeout)?;
    Ok(())
}

#[test]
fn a_late_audio_cover_cannot_replace_the_next_openings_cover() -> Result<()> {
    use solor_media::{MediaArtwork, Url};
    let (opened, sessions) = mpsc::channel();
    let player = AudioPlayer::new(Backend(opened))?;
    player.open("track")?;
    drop(sessions.recv_timeout(Duration::from_secs(2))?);
    let first = player.playback();
    let cover = Url::parse("https://example.org/cover.png")?;
    player.set_artwork_if_current(&first, cover.clone())?;
    assert_eq!(player.playback().artwork, MediaArtwork::from(cover.clone()));
    player.open("track")?;
    drop(sessions.recv_timeout(Duration::from_secs(2))?);
    player.set_artwork_if_current(&first, cover.clone())?;
    assert_eq!(player.playback().artwork, MediaArtwork::Automatic);
    player.set_artwork(cover.clone())?;
    assert_eq!(player.playback().artwork, MediaArtwork::from(cover));
    Ok(())
}
