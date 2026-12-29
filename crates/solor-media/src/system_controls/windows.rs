use super::MediaSession;
use ::windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, Playback::MediaPlayer,
        PlaybackPositionChangeRequestedEventArgs, PlaybackRateChangeRequestedEventArgs,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    core::{HSTRING, Ref},
};
use anyhow::{Result, ensure};
use futures_channel::mpsc;
use futures_util::{
    FutureExt, Stream, StreamExt,
    future::{Either, select},
};
use solor_media_core::{
    MediaArtwork, MediaCommand, MediaKind, Playback, PlaybackState, PlaybackTimeline,
};
use std::{
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

enum Request {
    Button(Button),
    Position(TimeSpan),
    Rate(f64),
}

impl Request {
    fn resolve(self, snapshot: &Playback) -> Option<MediaCommand> {
        let caps = snapshot.capabilities;
        Some(match self {
            Self::Button(Button::Play) if caps.play => MediaCommand::Play,
            Self::Button(Button::Pause) if caps.pause => MediaCommand::Pause,
            Self::Button(Button::Stop) if caps.stop => MediaCommand::Stop,
            Self::Button(Button::Next) if caps.next => MediaCommand::Next,
            Self::Button(Button::Previous) if caps.previous => MediaCommand::Previous,
            Self::Position(time) if caps.seek => {
                let ticks = u64::try_from(time.Duration).ok()?;
                let position = Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);
                MediaCommand::Seek(
                    snapshot.source.clone()?,
                    snapshot.duration.map_or(position, |end| position.min(end)),
                )
            }
            Self::Rate(rate) if snapshot.rate_range.contains(&rate) => MediaCommand::Rate(rate),
            _ => return None,
        })
    }
}

fn time(value: Duration) -> TimeSpan {
    TimeSpan {
        Duration: (value.as_nanos() / 100).min(i64::MAX as u128) as i64,
    }
}

async fn thumbnail(snapshot: &Playback) -> Result<Option<RandomAccessStreamReference>> {
    let bytes = match &snapshot.artwork {
        MediaArtwork::Url(url) => {
            let uri = Uri::CreateUri(&HSTRING::from(url.as_str()))?;
            return Ok(Some(RandomAccessStreamReference::CreateFromUri(&uri)?));
        }
        MediaArtwork::Bytes(bytes) => bytes.as_ref(),
        MediaArtwork::Automatic => match snapshot.metadata.cover.as_deref() {
            Some(bytes) => bytes,
            None => return Ok(None),
        },
    };
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    let written = stream.WriteAsync(&writer.DetachBuffer()?)?.await?;
    ensure!(
        written as usize == bytes.len(),
        "incomplete Windows media thumbnail"
    );
    stream.Seek(0)?;
    Ok(Some(RandomAccessStreamReference::CreateFromStream(
        &stream,
    )?))
}

struct Transport {
    player: MediaPlayer,
    controls: SystemMediaTransportControls,
    buttons: Option<i64>,
    position: Option<i64>,
    rate: Option<i64>,
    sender: Arc<Mutex<mpsc::Sender<Request>>>,
    requests: mpsc::Receiver<Request>,
    current: Playback,
}

impl Transport {
    fn open() -> Result<Self> {
        let (sender, requests) = mpsc::channel(32);
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        let controls = player.SystemMediaTransportControls()?;
        let mut host = Self {
            player,
            controls,
            buttons: None,
            position: None,
            rate: None,
            sender: Arc::new(Mutex::new(sender)),
            requests,
            current: Playback::default(),
        };
        let dispatch = || {
            let sender = host.sender.clone();
            move |request| {
                if let Ok(mut tx) = sender.lock() {
                    let _ = tx.try_send(request);
                }
            }
        };
        let send = dispatch();
        host.buttons = Some(host.controls.ButtonPressed(&TypedEventHandler::new(
            move |_, args: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                send(Request::Button(args.ok()?.Button()?));
                Ok(())
            },
        ))?);
        let send = dispatch();
        host.position = Some(host.controls.PlaybackPositionChangeRequested(
            &TypedEventHandler::new(
                move |_, args: Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                    send(Request::Position(args.ok()?.RequestedPlaybackPosition()?));
                    Ok(())
                },
            ),
        )?);
        let send = dispatch();
        host.rate = Some(
            host.controls
                .PlaybackRateChangeRequested(&TypedEventHandler::new(
                    move |_, args: Ref<'_, PlaybackRateChangeRequestedEventArgs>| {
                        send(Request::Rate(args.ok()?.RequestedPlaybackRate()?));
                        Ok(())
                    },
                ))?,
        );
        Ok(host)
    }

    fn set_source(&mut self) -> Result<()> {
        if self.current.source.is_none() {
            self.controls.SetIsEnabled(true)?;
        } else {
            // Discard pending commands for the previous track, keeping the same SMTC session.
            let (tx, rx) = mpsc::channel(32);
            *self
                .sender
                .lock()
                .map_err(|_| anyhow::anyhow!("Windows media command queue poisoned"))? = tx;
            self.requests = rx;
        }
        Ok(())
    }

    fn metadata(
        &self,
        session: &MediaSession,
        snapshot: &Playback,
        cover: Option<&RandomAccessStreamReference>,
    ) -> Result<()> {
        let display = self.controls.DisplayUpdater()?;
        display.SetType(match snapshot.kind {
            MediaKind::Audio => MediaPlaybackType::Music,
            MediaKind::Video => MediaPlaybackType::Video,
        })?;
        display.SetAppMediaId(&HSTRING::from(&session.id))?;
        let tags = &snapshot.metadata;
        let title = tags
            .title
            .as_deref()
            .map(Into::into)
            .or_else(|| snapshot.source.as_ref().map(|s| s.display_name()))
            .unwrap_or_else(|| session.name.as_str().into());
        let title = HSTRING::from(title.as_ref());
        let artists = HSTRING::from(tags.artists.join(", "));
        match snapshot.kind {
            MediaKind::Audio => {
                let music = display.MusicProperties()?;
                music.SetTitle(&title)?;
                music.SetArtist(&artists)?;
                music.SetAlbumTitle(&HSTRING::from(tags.album.as_deref().unwrap_or_default()))?;
            }
            MediaKind::Video => {
                let video = display.VideoProperties()?;
                video.SetTitle(&title)?;
                video.SetSubtitle(&artists)?;
            }
        }
        display.SetThumbnail(cover)?;
        display.Update()?;
        Ok(())
    }

    fn state(&self, snapshot: &Playback, sample: Option<PlaybackTimeline>) -> Result<()> {
        let controls = &self.controls;
        let caps = snapshot.capabilities;
        controls.SetIsPlayEnabled(caps.play)?;
        controls.SetIsPauseEnabled(caps.pause)?;
        controls.SetIsStopEnabled(caps.stop)?;
        controls.SetIsNextEnabled(caps.next)?;
        controls.SetIsPreviousEnabled(caps.previous)?;
        controls.SetPlaybackRate(snapshot.rate)?;
        controls.SetPlaybackStatus(match snapshot.state {
            PlaybackState::Playing => MediaPlaybackStatus::Playing,
            PlaybackState::Paused => MediaPlaybackStatus::Paused,
            PlaybackState::Loading => MediaPlaybackStatus::Changing,
            _ => MediaPlaybackStatus::Stopped,
        })?;
        let duration = sample.and_then(|s| s.duration).or(snapshot.duration);
        let position = sample
            .map(|s| s.position)
            .or(snapshot.clock_anchor)
            .unwrap_or_default();
        let end = duration.unwrap_or(position);
        let position = position.min(end);
        let seek = caps.seek && duration.is_some() && sample.is_none_or(|s| s.seekable);
        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetStartTime(time(Duration::ZERO))?;
        timeline.SetEndTime(time(end))?;
        timeline.SetMinSeekTime(time(if seek { Duration::ZERO } else { position }))?;
        timeline.SetMaxSeekTime(time(if seek { end } else { position }))?;
        timeline.SetPosition(time(position))?;
        controls.UpdateTimelineProperties(&timeline)?;
        Ok(())
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.controls.SetIsEnabled(false);
        if let Some(token) = self.buttons {
            let _ = self.controls.RemoveButtonPressed(token);
        }
        if let Some(token) = self.position {
            let _ = self.controls.RemovePlaybackPositionChangeRequested(token);
        }
        if let Some(token) = self.rate {
            let _ = self.controls.RemovePlaybackRateChangeRequested(token);
        }
        let _ = self.player.Close();
    }
}

pub(super) async fn publish(
    session: MediaSession,
    updates: impl Stream<Item = Playback>,
    on_command: impl Fn(MediaCommand) -> Result<()> + 'static,
    is_current: impl Fn(&Playback) -> bool + 'static,
) -> Result<()> {
    let mut updates = pin!(updates.peekable());
    let mut active: Option<Transport> = None;
    loop {
        let next = if let Some(host) = &mut active {
            match select(updates.next(), host.requests.next()).await {
                Either::Left((next, _)) => next,
                Either::Right((Some(request), _)) => {
                    if is_current(&host.current)
                        && let Some(command) = request.resolve(&host.current)
                        && let Err(error) = on_command(command)
                    {
                        log::warn!("Could not apply Windows media command: {error:#}");
                    }
                    continue;
                }
                Either::Right((None, _)) => break,
            }
        } else {
            updates.next().await
        };
        let Some(snapshot) = next else { break };
        if !is_current(&snapshot) {
            continue;
        }
        if snapshot.source.is_none() {
            active = None;
            continue;
        }
        if active.is_none()
            && session.clock.is_some()
            && snapshot.state == PlaybackState::Loading
            && snapshot.artwork == MediaArtwork::Automatic
            && snapshot.metadata.cover.is_none()
        {
            continue;
        }
        let previous = active
            .as_ref()
            .map(|host| &host.current)
            .filter(|p| snapshot.same_source(p));
        let metadata_changed = previous.is_none_or(|old| {
            snapshot.kind != old.kind
                || !Arc::ptr_eq(&snapshot.metadata, &old.metadata)
                || snapshot.artwork != old.artwork
        });
        let state_changed = previous.is_none_or(|old| {
            snapshot.state != old.state
                || snapshot.capabilities != old.capabilities
                || snapshot.rate != old.rate
                || snapshot.duration != old.duration
                || snapshot.seekable != old.seekable
                || snapshot.timeline_revision != old.timeline_revision
                || snapshot.clock_anchor != old.clock_anchor
        });
        let cover = if metadata_changed {
            thumbnail(&snapshot).await.unwrap_or_else(|error| {
                log::warn!("Could not prepare Windows media artwork: {error:#}");
                None
            })
        } else {
            None
        };
        let mut sample = snapshot.timeline_anchor();
        if state_changed
            && matches!(
                snapshot.state,
                PlaybackState::Playing | PlaybackState::Paused | PlaybackState::Ended
            )
            && let Some(clock) = &session.clock
        {
            match clock().await {
                Ok(reading) => sample = reading.or(sample),
                Err(error) => log::warn!("Could not read the Windows media clock: {error:#}"),
            }
        }
        if !is_current(&snapshot) {
            continue;
        }
        // Opening SMTC without artwork can lose a cover published during activation.
        // A first clock sample can take until the player has finished preparing.
        if active.is_none()
            && cover.is_none()
            && let Some(Some(next)) = updates.as_mut().peek().now_or_never()
            && (next.metadata.cover.is_some() || next.artwork != MediaArtwork::Automatic)
        {
            continue;
        }
        let new_source = previous.is_none();
        let host = match &mut active {
            Some(host) => host,
            None => active.insert(Transport::open()?),
        };
        if metadata_changed {
            host.metadata(&session, &snapshot, cover.as_ref())?;
        }
        if state_changed {
            host.state(&snapshot, sample)?;
        }
        if new_source {
            host.set_source()?;
        }
        host.current = snapshot;
    }
    Ok(())
}
