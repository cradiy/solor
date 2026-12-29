//! Tag and artwork extraction for Symphonia-backed media sources.
#[cfg(feature = "symphonia-metadata")]
mod id3;
#[cfg(feature = "symphonia-metadata")]
pub use id3::PROBE;
#[cfg(all(
    feature = "symphonia-metadata",
    target_arch = "wasm32",
    target_os = "unknown"
))]
pub mod browser;

mod mp4;
pub use mp4::Mp4Metadata;

/// Maximum embedded picture size considered during metadata probing.
pub const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

use crate::TrackMetadata;
use symphonia::core::{
    common::Limit,
    formats::TrackType,
    io::{MediaSource, MediaSourceStream},
    meta::{Metadata, MetadataOptions, StandardTag, StandardVisualKey},
};

/// Merges tags and artwork for the selected track into its playback metadata.
pub fn read(mut log: Metadata<'_>, track: Option<u32>, metadata: &mut TrackMetadata) {
    let previous: Vec<_> = std::iter::from_fn(|| log.pop()).collect();
    let containers = previous.iter().chain(log.current()).flat_map(|revision| {
        revision
            .per_track
            .iter()
            .filter(|t| Some(t.track_id) == track.map(u64::from))
            .map(|t| &t.metadata)
            .chain(std::iter::once(&revision.media))
    });

    for tag in containers.clone().flat_map(|container| &container.tags) {
        let Some(standard) = &tag.std else { continue };
        let text = match standard {
            StandardTag::TrackTitle(text)
            | StandardTag::Album(text)
            | StandardTag::Artist(text) => text,
            _ => continue,
        };
        for value in text
            .split('\0')
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match standard {
                StandardTag::TrackTitle(_) if metadata.title.is_none() => {
                    metadata.title = Some(value.into())
                }
                StandardTag::Album(_) if metadata.album.is_none() => {
                    metadata.album = Some(value.into())
                }
                StandardTag::Artist(_) if !metadata.artists.iter().any(|s| s == value) => {
                    metadata.artists.push(value.into())
                }
                _ => {}
            }
        }
    }
    metadata.cover = containers
        .flat_map(|c| &c.visuals)
        .filter(|v| {
            v.data.len() <= MAX_COVER_BYTES
                && (v.data.starts_with(b"\x89PNG\r\n\x1a\n")
                    || v.data.starts_with(&[0xff, 0xd8, 0xff]))
        })
        .min_by_key(|v| v.usage != Some(StandardVisualKey::FrontCover))
        .map(|v| v.data.clone());
}

/// Reads embedded tags from a local video without fetching network sources.
#[cfg(not(target_family = "wasm"))]
pub fn video(source: &crate::MediaSource) -> Option<TrackMetadata> {
    let path = match source {
        crate::MediaSource::File(path) => path.as_path(),
        crate::MediaSource::Handle(file) => file.path()?,
        crate::MediaSource::Url(_) => return None,
    };
    probe(Box::new(std::fs::File::open(path).ok()?), TrackType::Video)
}

/// Reads container and default-track tags from a synchronous media source.
pub fn probe(source: Box<dyn MediaSource + '_>, track_type: TrackType) -> Option<TrackMetadata> {
    let stream = MediaSourceStream::new(source, Default::default());
    let options = MetadataOptions::default().limit_visual_bytes(Limit::Maximum(MAX_COVER_BYTES));
    #[cfg(feature = "symphonia-metadata")]
    let probe = &*PROBE;
    #[cfg(not(feature = "symphonia-metadata"))]
    let probe = symphonia::default::get_probe();
    let mut format = probe
        .probe(&Default::default(), stream, Default::default(), options)
        .ok()?;
    let track = format.default_track(track_type).map(|track| track.id);
    selected_tags(format.metadata(), track)
}

fn selected_tags(metadata: Metadata<'_>, track: Option<u32>) -> Option<TrackMetadata> {
    let mut tags = TrackMetadata::default();
    read(metadata, track, &mut tags);
    (tags.title.is_some()
        || tags.album.is_some()
        || !tags.artists.is_empty()
        || tags.cover.is_some())
    .then_some(tags)
}
