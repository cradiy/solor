use super::{Command, VideoPlayback, VideoPlayer, VideoSourceId};
use anyhow::{Context, Result, ensure};
use futures_channel::oneshot;
use solor_media_core::{AudioStream, PlaybackState};

/// A selectable audio track belonging to one opening of a video.
#[derive(Clone, Debug)]
pub struct AudioTrack {
    source: VideoSourceId,
    stream: AudioStream,
}

impl AudioTrack {
    /// Title supplied by the container.
    pub fn title(&self) -> Option<&str> {
        self.stream.title.as_deref()
    }
    /// Language code supplied by the container.
    pub fn language(&self) -> Option<&str> {
        self.stream.language.as_deref()
    }
    /// Whether the track was selected when queried.
    pub fn is_selected(&self) -> bool {
        self.stream.selected
    }
}

impl VideoPlayer {
    /// Queries the audio tracks of the current opening after pending playback commands.
    pub async fn audio_tracks(&self) -> Result<Vec<AudioTrack>> {
        let (reply, answer) = oneshot::channel();
        let source = {
            let mut status = self.0.shared.status.lock().unwrap();
            let id = status.playback.track_source(None)?;
            self.send(&mut status, id, Command::AudioTracks(reply))?;
            id
        };
        let tracks = answer.await;
        self.playback_source_after(source)?;
        Ok(tracks?
            .into_iter()
            .map(|stream| AudioTrack { source, stream })
            .collect())
    }

    /// Selects a track in its original opening, preserving the transport state.
    pub async fn select_audio_track(&self, track: &AudioTrack) -> Result<()> {
        let (reply, answer) = oneshot::channel();
        {
            let mut status = self.0.shared.status.lock().unwrap();
            status.playback.track_source(Some(track.source))?;
            self.send(
                &mut status,
                track.source,
                Command::SelectAudio(track.stream.id.clone(), reply),
            )?;
        }
        let result = answer.await;
        self.playback_source_after(track.source)?;
        result?
    }

    fn playback_source_after(&self, source: VideoSourceId) -> Result<()> {
        self.0
            .shared
            .status
            .lock()
            .unwrap()
            .playback
            .track_source(Some(source))?;
        Ok(())
    }
}

impl VideoPlayback {
    fn track_source(&self, expected: Option<VideoSourceId>) -> Result<VideoSourceId> {
        let source = self.source_id.context("no video source is open")?;
        ensure!(
            expected.is_none_or(|id| id == source),
            "audio track belongs to a different video opening"
        );
        if let PlaybackState::Failed(error) = &self.state {
            anyhow::bail!("{error}");
        }
        Ok(source)
    }
}
