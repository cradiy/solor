//! Ownership across source replacement and view changes.
use anyhow::Result;
use solor::{Ui, component, div};
use solor_media::{
    AudioBackend, AudioPlayer, AudioSession, MediaSource, PlaybackObserver, PlaybackState,
    PlaybackTimeline, TrackMetadata,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, mpsc},
    task::Waker,
    time::Duration,
};

type TimelineObserver = Box<dyn Fn(PlaybackTimeline) + Send + Sync>;
type MetadataObserver = Box<dyn Fn(Arc<TrackMetadata>) + Send + Sync>;

struct Opening {
    notify: PlaybackObserver,
    timeline: mpsc::Receiver<TimelineObserver>,
    seek_completed: mpsc::Receiver<TimelineObserver>,
    metadata: mpsc::Receiver<MetadataObserver>,
    released: mpsc::Receiver<()>,
}

struct Backend {
    opened: mpsc::Sender<Opening>,
    supports_url_sources: bool,
}
struct Session {
    closed: mpsc::Sender<()>,
    timeline: mpsc::Sender<TimelineObserver>,
    seek_completed: mpsc::Sender<TimelineObserver>,
    metadata: mpsc::Sender<MetadataObserver>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.closed.send(());
    }
}

impl AudioBackend for Backend {
    fn supports_url_sources(&self) -> bool {
        self.supports_url_sources
    }

    fn open(&mut self, _: &MediaSource, notify: PlaybackObserver) -> Result<Box<dyn AudioSession>> {
        let (closed, released) = mpsc::channel();
        let (publish_timeline, timeline) = mpsc::channel();
        let (publish_seek, seek_completed) = mpsc::channel();
        let (publish_metadata, metadata) = mpsc::channel();
        notify(PlaybackState::Paused);
        self.opened
            .send(Opening {
                notify,
                timeline,
                seek_completed,
                metadata,
                released,
            })
            .unwrap();
        Ok(Box::new(Session {
            closed,
            timeline: publish_timeline,
            seek_completed: publish_seek,
            metadata: publish_metadata,
        }))
    }
}

#[test]
fn url_source_support_is_available_before_playback() -> Result<()> {
    for supported in [false, true] {
        let (opened, sessions) = mpsc::channel();
        let player = AudioPlayer::with_backend(Backend {
            opened,
            supports_url_sources: supported,
        })?;
        assert_eq!(player.clone().supports_url_sources(), supported);
        assert!(matches!(
            sessions.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
    }
    Ok(())
}

impl AudioSession for Session {
    fn observe_timeline(&mut self, notify: TimelineObserver) {
        let _ = self.timeline.send(notify);
    }

    fn observe_seek_completion(&mut self, notify: TimelineObserver) {
        let _ = self.seek_completed.send(notify);
    }

    fn observe_metadata(&mut self, notify: MetadataObserver) {
        let _ = self.metadata.send(notify);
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
    let player = AudioPlayer::with_backend(Backend {
        opened,
        supports_url_sources: false,
    })?;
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
    assert_eq!(player.playback().timeline_anchor(), Some(timeline));
    assert_eq!(player.playback().duration, timeline.duration);
    assert_eq!(player.playback().seekable, Some(timeline.seekable));
    assert_eq!(player.playback().clock_anchor, Some(timeline.position));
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
fn asynchronous_seek_completion_updates_the_published_clock_for_the_current_source() -> Result<()> {
    let (opened, sessions) = mpsc::channel();
    let player = AudioPlayer::with_backend(Backend {
        opened,
        supports_url_sources: false,
    })?;
    let timeout = Duration::from_secs(2);
    player.open("track.wav")?;
    let first = sessions.recv_timeout(timeout)?;
    let first_seek = first.seek_completed.recv_timeout(timeout)?;

    player.open("track.wav")?;
    let current = sessions.recv_timeout(timeout)?;
    let report_timeline = current.timeline.recv_timeout(timeout)?;
    let report_seek = current.seek_completed.recv_timeout(timeout)?;

    let start = PlaybackTimeline {
        position: Duration::ZERO,
        seekable: true,
        duration: Some(Duration::from_secs(10)),
    };
    report_timeline(start);
    let revision = player.playback().timeline_revision;
    let seeked = PlaybackTimeline {
        position: Duration::from_secs(5),
        ..start
    };
    first_seek(seeked);
    report_timeline(seeked);
    assert_eq!(player.playback().timeline_anchor(), Some(start));
    assert_eq!(player.playback().clock_anchor, Some(start.position));
    assert_eq!(player.playback().timeline_revision, revision);

    report_seek(seeked);
    assert_eq!(player.playback().timeline_anchor(), Some(seeked));
    assert_eq!(player.playback().clock_anchor, Some(seeked.position));
    assert_eq!(player.playback().timeline_revision, revision + 1);
    Ok(())
}

#[test]
fn embedded_artwork_is_published_only_for_its_opening() -> Result<()> {
    use solor_media::{MediaArtwork, Url};
    let (opened, sessions) = mpsc::channel();
    let player = AudioPlayer::with_backend(Backend {
        opened,
        supports_url_sources: false,
    })?;
    let timeout = Duration::from_secs(2);
    player.open("track.m4a")?;
    let old_metadata = sessions
        .recv_timeout(timeout)?
        .metadata
        .recv_timeout(timeout)?;

    player.open("track.m4a")?;
    let current_metadata = sessions
        .recv_timeout(timeout)?
        .metadata
        .recv_timeout(timeout)?;
    let explicit = Url::parse("file:///custom-cover.png")?;
    player.set_artwork(explicit.clone())?;
    old_metadata(Arc::new(TrackMetadata {
        cover: Some(vec![1].into_boxed_slice()),
        ..TrackMetadata::default()
    }));
    assert!(player.playback().metadata.cover.is_none());
    let current_cover = [2];
    current_metadata(Arc::new(TrackMetadata {
        title: Some("Current track".into()),
        cover: Some(current_cover.into()),
        ..TrackMetadata::default()
    }));
    let playback = player.playback();
    assert_eq!(playback.metadata.title.as_deref(), Some("Current track"));
    assert_eq!(
        playback.metadata.cover.as_deref(),
        Some(current_cover.as_slice())
    );
    assert_eq!(playback.artwork, MediaArtwork::from(explicit));
    Ok(())
}

#[test]
fn a_late_audio_cover_cannot_replace_the_next_openings_cover() -> Result<()> {
    use solor_media::{MediaArtwork, Url};
    let (opened, sessions) = mpsc::channel();
    let player = AudioPlayer::with_backend(Backend {
        opened,
        supports_url_sources: false,
    })?;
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

#[test]
fn pause_and_toggle_refresh_clock_anchor_without_bumping_timeline_revision() -> Result<()> {
    use std::sync::Mutex;

    struct LiveSession {
        notify: PlaybackObserver,
        live: Arc<Mutex<PlaybackTimeline>>,
        initial: mpsc::Sender<Box<dyn Fn(PlaybackTimeline) + Send + Sync>>,
    }

    struct LiveBackend {
        live: Arc<Mutex<PlaybackTimeline>>,
        initial: mpsc::Sender<Box<dyn Fn(PlaybackTimeline) + Send + Sync>>,
    }

    impl AudioBackend for LiveBackend {
        fn supports_url_sources(&self) -> bool {
            false
        }

        fn open(
            &mut self,
            _: &MediaSource,
            notify: PlaybackObserver,
        ) -> Result<Box<dyn AudioSession>> {
            notify(PlaybackState::Playing);
            Ok(Box::new(LiveSession {
                notify,
                live: self.live.clone(),
                initial: self.initial.clone(),
            }))
        }
    }

    impl AudioSession for LiveSession {
        fn timeline(&self) -> Option<PlaybackTimeline> {
            Some(*self.live.lock().unwrap())
        }

        fn observe_timeline(&mut self, notify: TimelineObserver) {
            let _ = self.initial.send(notify);
        }

        fn observe_seek_completion(&mut self, _: TimelineObserver) {}
        fn observe_metadata(&mut self, _: MetadataObserver) {}
        fn set_volume(&mut self, _: f32) {}

        fn play(&mut self) -> Result<()> {
            (self.notify)(PlaybackState::Playing);
            Ok(())
        }

        fn pause(&mut self) -> Result<()> {
            (self.notify)(PlaybackState::Paused);
            Ok(())
        }

        fn stop(&mut self) -> Result<()> {
            (self.notify)(PlaybackState::Stopped);
            Ok(())
        }

        fn toggle_playback(&mut self, playing: bool) -> Result<()> {
            if playing { self.pause() } else { self.play() }
        }

        fn seek(&mut self, _: Duration) -> Result<()> {
            Ok(())
        }
    }

    let start = PlaybackTimeline {
        position: Duration::ZERO,
        seekable: true,
        duration: Some(Duration::from_secs(180)),
    };
    let live = Arc::new(Mutex::new(start));
    let (tx, rx) = mpsc::channel();
    let player = AudioPlayer::with_backend(LiveBackend {
        live: live.clone(),
        initial: tx,
    })?;
    player.open("song.flac")?;
    let report_initial = rx.recv_timeout(Duration::from_secs(2))?;
    report_initial(start);
    let initial_rev = player.playback().timeline_revision;

    let wait_anchor = |target: Duration| {
        for _ in 0..200 {
            if player.playback().clock_anchor == Some(target) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    };

    // Pause refreshes clock_anchor without bumping timeline_revision.
    let paused_at = Duration::from_secs(25);
    live.lock().unwrap().position = paused_at;
    player.pause()?;
    assert!(wait_anchor(paused_at));
    let snap = player.playback();
    assert_eq!(snap.state, PlaybackState::Paused);
    assert_eq!(snap.clock_anchor, Some(paused_at));
    assert_eq!(snap.duration, start.duration);
    assert_eq!(snap.seekable, Some(true));
    assert_eq!(snap.timeline_revision, initial_rev);

    // Changing volume keeps duration, seekable, and paused clock_anchor intact.
    player.set_volume(0.4)?;
    let after_vol = player.playback();
    assert_eq!(after_vol.clock_anchor, Some(paused_at));
    assert_eq!(after_vol.duration, start.duration);
    assert_eq!(after_vol.seekable, Some(true));
    assert_eq!(after_vol.timeline_revision, initial_rev);

    // Resume and toggle pause also refreshes clock_anchor without bumping timeline_revision.
    player.play()?;
    for _ in 0..200 {
        if player.playback().state == PlaybackState::Playing {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let toggled_at = Duration::from_secs(62);
    live.lock().unwrap().position = toggled_at;
    player.toggle_playback()?;
    assert!(wait_anchor(toggled_at));
    let toggled = player.playback();
    assert_eq!(toggled.state, PlaybackState::Paused);
    assert_eq!(toggled.clock_anchor, Some(toggled_at));
    assert_eq!(toggled.timeline_revision, initial_rev);

    Ok(())
}
