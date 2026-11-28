use super::{Command, VideoPlayer, VideoSourceId};
use anyhow::Result;
use solor_media_core::StreamInfo;

macro_rules! track {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug)]
        pub struct $name {
            source: VideoSourceId,
            stream: StreamInfo,
        }

        impl $name {
            /// Title supplied by the container.
            pub fn title(&self) -> Option<&str> { self.stream.title.as_deref() }

            /// Language code supplied by the container.
            pub fn language(&self) -> Option<&str> { self.stream.language.as_deref() }

            /// Whether the track was selected when queried.
            pub fn is_selected(&self) -> bool { self.stream.selected }
        }
    };
}

track!(
    /// A selectable audio track belonging to one opening of a video.
    AudioTrack
);
track!(
    /// An embedded subtitle track belonging to one opening of a video.
    SubtitleTrack
);

impl VideoPlayer {
    /// Queries the audio tracks of the current opening after pending playback commands.
    pub async fn audio_tracks(&self) -> Result<Vec<AudioTrack>> {
        let (source, streams) = self.session_command(None, Command::AudioTracks).await?;
        Ok(streams
            .into_iter()
            .map(|stream| AudioTrack { source, stream })
            .collect())
    }

    /// Selects a track in its original opening, preserving the transport state.
    pub async fn select_audio_track(&self, track: &AudioTrack) -> Result<()> {
        let (_, selected) = self
            .session_command(Some(track.source), |reply| {
                Command::SelectAudio(track.stream.id.clone(), reply)
            })
            .await?;
        selected
    }

    /// Queries the embedded subtitle tracks of the current opening.
    pub async fn subtitle_tracks(&self) -> Result<Vec<SubtitleTrack>> {
        let (source, streams) = self.session_command(None, Command::SubtitleTracks).await?;
        Ok(streams
            .into_iter()
            .map(|stream| SubtitleTrack { source, stream })
            .collect())
    }

    /// Displays an embedded subtitle track, or hides subtitles with `None`.
    pub async fn select_subtitle_track(&self, track: Option<&SubtitleTrack>) -> Result<()> {
        let (_, selected) = self
            .session_command(track.map(|t| t.source), |reply| {
                Command::SelectSubtitle(track.map(|t| t.stream.id.clone()), reply)
            })
            .await?;
        selected
    }
}
