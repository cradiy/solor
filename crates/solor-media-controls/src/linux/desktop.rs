use super::artwork::EmbeddedCover;
use mpris_server::{
    LocalPlayerInterface, LocalRootInterface, LoopStatus, Metadata, PlaybackStatus, Time, TrackId,
    zbus::{self, fdo},
};
use solor_media_core::{MediaCommand, MediaControls, Playback, PlaybackState, PlaybackTimeline};
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

pub(super) fn time(duration: Duration) -> Time {
    Time::from_micros(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
}

pub(super) fn status(playback: &Playback) -> PlaybackStatus {
    match playback.state {
        PlaybackState::Playing => PlaybackStatus::Playing,
        PlaybackState::Paused => PlaybackStatus::Paused,
        _ => PlaybackStatus::Stopped,
    }
}

pub(super) fn ready(playback: &Playback) -> bool {
    matches!(
        playback.state,
        PlaybackState::Paused
            | PlaybackState::Playing
            | PlaybackState::Stopped
            | PlaybackState::Ended
    )
}

pub(super) struct Desktop<P> {
    identity: String,
    pub player: P,
    pub source: RefCell<Option<Playback>>,
    pub metadata: RefCell<Metadata>,
    pub cover: RefCell<Option<EmbeddedCover>>,
    pub status: Cell<PlaybackStatus>,
    pub volume: Cell<f64>,
    pub ready: Cell<bool>,
    pub seekable: Cell<bool>,
}

impl<P: MediaControls> Desktop<P> {
    pub fn new(player: P, identity: &str) -> Self {
        let volume = Cell::new(f64::from(player.playback().effective_volume()));
        Self {
            identity: identity.into(),
            player,
            source: RefCell::default(),
            metadata: RefCell::default(),
            cover: RefCell::default(),
            volume,
            status: Cell::new(PlaybackStatus::Stopped),
            ready: Cell::new(false),
            seekable: Cell::new(false),
        }
    }

    async fn sample(&self) -> fdo::Result<Option<(Playback, PlaybackTimeline)>> {
        let Some(source) = self.source.borrow().clone() else {
            return Ok(None);
        };
        let sample = self.player.timeline().await.map_err(failed)?;
        Ok(sample
            .filter(|_| source.same_source(&self.player.playback()))
            .map(|t| (source, t)))
    }

    async fn move_to(&self, target: impl FnOnce(Time) -> Time) -> fdo::Result<()> {
        let Some((source, timeline)) = self.sample().await? else {
            return Ok(());
        };
        let target = target(time(timeline.position));
        if !timeline.seekable
            || target.is_negative()
            || timeline.duration.is_some_and(|end| target > time(end))
        {
            return Ok(());
        }
        let Some(source) = source.source else {
            return Ok(());
        };
        self.player
            .control(MediaCommand::Seek(
                source,
                Duration::from_micros(target.as_micros() as u64),
            ))
            .map_err(failed)
    }
}

fn failed(error: anyhow::Error) -> fdo::Error {
    fdo::Error::Failed(error.to_string())
}

macro_rules! fixed_properties {
    ($($name:ident: $ty:ty = $value:expr),+ $(,)?) => {
        $(async fn $name(&self) -> fdo::Result<$ty> { Ok($value) })+
    };
}

impl<P: MediaControls> LocalRootInterface for Desktop<P> {
    fixed_properties! {
        can_quit: bool = false, can_raise: bool = false, fullscreen: bool = false,
        can_set_fullscreen: bool = false, has_track_list: bool = false,
        desktop_entry: String = String::new(), supported_uri_schemes: Vec<String> = Vec::new(),
        supported_mime_types: Vec<String> = Vec::new(),
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok(self.identity.clone())
    }
    async fn raise(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
}

impl<P: MediaControls> LocalPlayerInterface for Desktop<P> {
    async fn play(&self) -> fdo::Result<()> {
        self.player.control(MediaCommand::Play).map_err(failed)
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.player.control(MediaCommand::Pause).map_err(failed)
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.player.control(MediaCommand::Toggle).map_err(failed)
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.player.control(MediaCommand::Stop).map_err(failed)
    }
    async fn position(&self) -> fdo::Result<Time> {
        Ok(self
            .sample()
            .await?
            .map_or(Time::ZERO, |(_, t)| time(t.position)))
    }
    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        self.move_to(|current| current.saturating_add(offset).max(Time::ZERO))
            .await
    }
    async fn set_position(&self, track_id: TrackId, position: Time) -> fdo::Result<()> {
        if self.metadata.borrow().trackid().as_ref() == Some(&track_id) {
            self.move_to(|_| position).await?;
        }
        Ok(())
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.metadata.borrow().clone())
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(self.status.get())
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(self.ready.get())
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(self.ready.get())
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(self.seekable.get())
    }

    fixed_properties! {
        can_control: bool = true, can_go_next: bool = false, can_go_previous: bool = false,
        minimum_rate: f64 = 1., maximum_rate: f64 = 1., rate: f64 = 1.,
        shuffle: bool = false, loop_status: LoopStatus = LoopStatus::None,
    }
    async fn next(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn previous(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Ok(())
    }
    async fn volume(&self) -> fdo::Result<f64> {
        Ok(f64::from(self.player.playback().effective_volume()))
    }
    async fn set_volume(&self, value: f64) -> zbus::Result<()> {
        if !value.is_finite() {
            return Err(fdo::Error::InvalidArgs("invalid volume".into()).into());
        }
        let result = if value <= 0.0 {
            self.player.control(MediaCommand::Mute)
        } else {
            self.player
                .control(MediaCommand::Volume(value.min(1.0) as f32))
        };
        result.map_err(|err| failed(err).into())
    }
    async fn set_rate(&self, _: f64) -> zbus::Result<()> {
        Ok(())
    }
    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }
    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
}
