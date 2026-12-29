use super::{Command, Status, VideoPlayer};
use anyhow::Result;
use futures_channel::oneshot;
use futures_util::{Stream, stream};
use solor_media_core::{
    MediaCommand, MediaControls, Playback, PlaybackState, PlaybackTimeline, SeekMode,
    TransportCapabilities,
};
use std::{sync::Arc, time::Duration};

impl Status {
    pub(super) fn timeline(&self, position: Option<Duration>) -> Option<PlaybackTimeline> {
        Some(PlaybackTimeline {
            position: position?,
            seekable: self.playback.seekable?,
            duration: self.playback.duration,
        })
    }

    fn controls(&self) -> Playback {
        Playback {
            kind: solor_media_core::MediaKind::Video,
            capabilities: TransportCapabilities::for_player(
                &self.playback.state,
                self.playback.seekable,
            ),
            source: self.source.clone(),
            state: self.playback.state.clone(),
            metadata: self.metadata.clone(),
            artwork: self.playback.artwork.clone(),
            rate: self.playback.rate,
            rate_range: self.playback.rate_range.clone(),
            volume: self.playback.volume,
            muted: self.playback.muted,
            duration: self.playback.duration,
            seekable: self.playback.seekable,
            clock_anchor: self
                .playback
                .seekable
                .is_some()
                .then_some(self.clock_anchor),
            timeline_revision: self.timeline_revision,
        }
    }
}

impl VideoPlayer {
    /// Samples the presentation clock after pending playback commands.
    pub async fn timeline(&self) -> Result<Option<PlaybackTimeline>> {
        let (reply, answer) = oneshot::channel();
        let id = {
            let mut status = self.0.shared.status.lock().unwrap();
            let Some(id) = status.playback.source_id else {
                return Ok(None);
            };
            if matches!(status.playback.state, PlaybackState::Failed(_)) {
                return Ok(None);
            }
            self.send(&mut status, id, Command::Timeline(reply))?;
            id
        };
        self.0.dispatch();
        let result = answer.await;
        let status = self.0.shared.status.lock().unwrap();
        if status.playback.source_id != Some(id)
            || matches!(status.playback.state, PlaybackState::Failed(_))
        {
            return Ok(None);
        }
        Ok(result?)
    }
}

impl MediaControls for VideoPlayer {
    fn playback(&self) -> Playback {
        self.0.shared.status.lock().unwrap().controls()
    }

    fn updates(&self) -> impl Stream<Item = Playback> + 'static {
        stream::unfold((self.0.shared.clone(), None), |(shared, seen)| async move {
            loop {
                let wait = shared.controls_changed.listen();
                let snapshot = {
                    let status = shared.status.lock().unwrap();
                    if status.closed {
                        return None;
                    }
                    (seen != Some(status.controls_revision))
                        .then(|| (status.controls(), status.controls_revision))
                };
                if let Some((snapshot, revision)) = snapshot {
                    return Some((snapshot, (shared, Some(revision))));
                }
                wait.await;
            }
        })
    }

    async fn timeline(&self) -> Result<Option<PlaybackTimeline>> {
        self.timeline().await
    }

    fn control(&self, command: MediaCommand) -> Result<()> {
        match command {
            MediaCommand::Next | MediaCommand::Previous => anyhow::bail!("player has no queue"),
            MediaCommand::Rate(rate) => self.transport(None, Command::Rate(rate, None)),
            MediaCommand::Play => self.play(),
            MediaCommand::Pause => self.pause(),
            MediaCommand::Toggle => self.toggle_playback(),
            MediaCommand::Stop => self.stop(),
            MediaCommand::Volume(value) => self.set_volume(value),
            MediaCommand::Mute => self.set_muted(true),
            MediaCommand::Seek(source, position) => {
                let id = {
                    let status = self.0.shared.status.lock().unwrap();
                    if !status
                        .source
                        .as_ref()
                        .is_some_and(|s| Arc::ptr_eq(s, &source))
                    {
                        return Ok(());
                    }
                    status.playback.source_id
                };
                self.transport(id, Command::Seek(position, SeekMode::Accurate))
            }
        }
    }
}
