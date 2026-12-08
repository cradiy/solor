//! Tag and artwork extraction for Symphonia-backed media sources.
#[path = "id3.rs"]
mod id3;
pub use id3::PROBE;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod browser;

/// Maximum embedded picture size considered during metadata probing.
pub const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

use crate::TrackMetadata;
use symphonia::core::meta::{Metadata, StandardTag, StandardVisualKey};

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
