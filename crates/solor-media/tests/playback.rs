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
    assert_eq!(player.playback().timeline, Some(start));
    assert_eq!(player.playback().timeline_revision, revision);

    report_seek(seeked);
    assert_eq!(player.playback().timeline, Some(seeked));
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
