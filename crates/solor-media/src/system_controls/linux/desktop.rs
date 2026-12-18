use super::super::{Clock, RaiseHandler};
use super::artwork::EmbeddedCover;
use mpris_server::{
    LocalPlayerInterface, LocalRootInterface, LoopStatus, Metadata, PlaybackStatus, Time, TrackId,
    zbus::{self, fdo},
};
use solor_media_core::{
    MediaCommand, Playback, PlaybackState, PlaybackTimeline, TransportCapabilities,
};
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

pub(super) struct Desktop {
    identity: String,
    desktop_entry: String,
    on_raise: Option<RaiseHandler>,
    clock: Option<Clock>,
    on_command: Box<dyn Fn(MediaCommand) -> anyhow::Result<()>>,
    pub is_current: Box<dyn Fn(&Playback) -> bool>,
    pub source: RefCell<Option<Playback>>,
    pub metadata: RefCell<Metadata>,
    pub cover: RefCell<Option<EmbeddedCover>>,
    pub status: Cell<PlaybackStatus>,
    pub volume: Cell<f64>,
    pub capabilities: Cell<TransportCapabilities>,
}

impl Desktop {
    pub(super) fn new(
        identity: String,
        desktop_entry: String,
        on_raise: Option<RaiseHandler>,
        clock: Option<Clock>,
        on_command: impl Fn(MediaCommand) -> anyhow::Result<()> + 'static,
        is_current: impl Fn(&Playback) -> bool + 'static,
    ) -> Self {
        Self {
            identity,
            desktop_entry,
            on_raise,
            clock,
            on_command: Box::new(on_command),
            is_current: Box::new(is_current),
            source: RefCell::default(),
            metadata: RefCell::default(),
            cover: RefCell::default(),
            volume: Cell::new(1.0),
            status: Cell::new(PlaybackStatus::Stopped),
            capabilities: Cell::default(),
        }
    }

    fn dispatch(&self, command: MediaCommand) -> fdo::Result<()> {
        let caps = self.capabilities.get();
        let enabled = match command {
            MediaCommand::Rate(rate) => self
                .source
                .borrow()
                .as_ref()
                .is_some_and(|p| p.rate_range.contains(&rate)),
            MediaCommand::Play => caps.play,
            MediaCommand::Pause => caps.pause,
            MediaCommand::Toggle => {
                if self.status.get() == PlaybackStatus::Playing {
                    caps.pause
                } else {
                    caps.play
                }
            }
            MediaCommand::Stop => caps.stop,
            MediaCommand::Volume(_) | MediaCommand::Mute => caps.volume,
            MediaCommand::Next => caps.next,
            MediaCommand::Previous => caps.previous,
            MediaCommand::Seek(..) => caps.seek,
        };
        if enabled {
            (self.on_command)(command).map_err(failed)?;
        }
        Ok(())
    }

    async fn sample(&self) -> fdo::Result<Option<(Playback, PlaybackTimeline)>> {
        let Some(source) = self.source.borrow().clone() else {
            return Ok(None);
        };
        let sample = match &self.clock {
            Some(clock) => clock().await.map_err(failed)?,
            None => source.timeline_anchor(),
        };
        Ok(sample
            .filter(|_| {
                (self.is_current)(&source)
                    && self
                        .source
                        .borrow()
                        .as_ref()
                        .is_some_and(|p| p.same_source(&source))
            })
            .map(|t| (source, t)))
    }

    async fn move_to(&self, target: impl FnOnce(Time) -> Time) -> fdo::Result<()> {
        if !self.capabilities.get().seek {
            return Ok(());
        }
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
        self.dispatch(MediaCommand::Seek(
            source,
            Duration::from_micros(target.as_micros() as u64),
        ))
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

impl LocalRootInterface for Desktop {
    fixed_properties! {
        can_quit: bool = false, fullscreen: bool = false,
        can_set_fullscreen: bool = false, has_track_list: bool = false,
        supported_uri_schemes: Vec<String> = Vec::new(),
        supported_mime_types: Vec<String> = Vec::new(),
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(self.on_raise.is_some())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok(self.desktop_entry.clone())
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok(self.identity.clone())
    }
    async fn raise(&self) -> fdo::Result<()> {
        if let Some(on_raise) = &self.on_raise {
            on_raise().map_err(failed)?;
        }
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
}

impl LocalPlayerInterface for Desktop {
    async fn play(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Play)
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Pause)
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Toggle)
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Stop)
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
        Ok(self.capabilities.get().play)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(self.capabilities.get().pause)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(self.capabilities.get().seek)
    }

    fixed_properties! {
        can_control: bool = true,
        shuffle: bool = false, loop_status: LoopStatus = LoopStatus::None,
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.capabilities.get().next)
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.capabilities.get().previous)
    }
    async fn next(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Next)
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.dispatch(MediaCommand::Previous)
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Ok(())
    }
    async fn volume(&self) -> fdo::Result<f64> {
        Ok(self.volume.get())
    }
    async fn set_volume(&self, value: f64) -> zbus::Result<()> {
        if !value.is_finite() {
            return Err(fdo::Error::InvalidArgs("invalid volume".into()).into());
        }
        let result = if value <= 0.0 {
            self.dispatch(MediaCommand::Mute)
        } else {
            self.dispatch(MediaCommand::Volume(value.min(1.0) as f32))
        };
        result.map_err(Into::into)
    }
    async fn rate(&self) -> fdo::Result<f64> {
        Ok(self.source.borrow().as_ref().map_or(1.0, |p| p.rate))
    }
    async fn minimum_rate(&self) -> fdo::Result<f64> {
        Ok(self
            .source
            .borrow()
            .as_ref()
            .map_or(1.0, |p| *p.rate_range.start()))
    }
    async fn maximum_rate(&self) -> fdo::Result<f64> {
        Ok(self
            .source
            .borrow()
            .as_ref()
            .map_or(1.0, |p| *p.rate_range.end()))
    }
    async fn set_rate(&self, rate: f64) -> zbus::Result<()> {
        if !rate.is_finite() {
            return Err(fdo::Error::InvalidArgs("invalid playback rate".into()).into());
        }
        let command = if rate == 0.0 {
            MediaCommand::Pause
        } else {
            MediaCommand::Rate(rate)
        };
        self.dispatch(command).map_err(Into::into)
    }
    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }
    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_controls.rs"]
mod tests;
