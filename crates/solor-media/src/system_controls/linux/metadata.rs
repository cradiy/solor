use super::artwork::{EmbeddedCover, embedded_cover};
use mpris_server::{Metadata, TrackId};
use solor_media_core::{MediaArtwork, Playback};

pub(super) fn publish(snapshot: &Playback, id: TrackId) -> (Metadata, Option<EmbeddedCover>) {
    let tags = &snapshot.metadata;
    let mut metadata = Metadata::builder().trackid(id).build();
    metadata.set_title(
        tags.title
            .as_deref()
            .map(std::borrow::Cow::Borrowed)
            .or_else(|| snapshot.source.as_ref().map(|source| source.display_name())),
    );
    metadata.set_album(tags.album.as_deref());
    if !tags.artists.is_empty() {
        metadata.set_artist(Some(tags.artists.iter().map(String::as_str)));
    }
    let data = match &snapshot.artwork {
        MediaArtwork::Url(url) => {
            metadata.set_art_url(Some(url.as_str()));
            return (metadata, None);
        }
        MediaArtwork::Bytes(data) => Some(data.as_ref()),
        MediaArtwork::Automatic => tags.cover.as_deref(),
    };
    let cover = data.and_then(|bytes| {
        embedded_cover(bytes).unwrap_or_else(|error| {
            log::warn!("Could not publish cover image: {error:#}");
            None
        })
    });
    if let Some(cover) = &cover {
        metadata.set_art_url(Some(cover.url.as_str()));
    }
    (metadata, cover)
}
