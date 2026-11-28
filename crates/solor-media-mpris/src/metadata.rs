use crate::artwork::{EmbeddedCover, MAX_COVER_BYTES, embedded_cover};
use anyhow::Result;
use mpris_server::{Metadata, TrackId};
use solor_media::Url;
use std::{fs::File, path::Path};
use symphonia::core::{
    io::MediaSourceStream,
    meta::{Limit, MetadataOptions, StandardTagKey, Value},
    probe::Hint,
};

pub(super) fn read(
    path: &Path,
    id: TrackId,
    artwork: Option<&Url>,
) -> (Metadata, Option<EmbeddedCover>) {
    let mut metadata = Metadata::builder().trackid(id).build();
    let cover = match read_file(path, &mut metadata, artwork.is_none()) {
        Ok(cover) => cover,
        Err(error) => {
            log::debug!(
                "Could not read track metadata for {}: {error:#}",
                path.display()
            );
            None
        }
    };
    if metadata.title().is_none() {
        metadata.set_title(Some(
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
        ));
    }
    if let Some(url) = artwork.or_else(|| cover.as_ref().map(|cover| &cover.url)) {
        metadata.set_art_url(Some(url.as_str()));
    }
    (metadata, cover)
}

fn read_file(
    path: &Path,
    metadata: &mut Metadata,
    read_cover: bool,
) -> Result<Option<EmbeddedCover>> {
    if !path.metadata()?.is_file() {
        return Ok(None);
    }
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let options = MetadataOptions {
        limit_visual_bytes: Limit::Maximum(if read_cover { MAX_COVER_BYTES } else { 0 }),
        ..Default::default()
    };
    let mut probe = symphonia::default::get_probe().format(
        &Hint::new(),
        stream,
        &Default::default(),
        &options,
    )?;
    let mut tags = probe.metadata.get();
    let mut container = probe.format.metadata();
    let revisions = tags
        .as_mut()
        .and_then(|tags| tags.skip_to_latest())
        .into_iter()
        .chain(container.skip_to_latest());
    let mut artists = Vec::new();
    for tag in revisions.clone().flat_map(|r| r.tags()) {
        let Value::String(text) = &tag.value else {
            continue;
        };
        for value in text
            .split('\0')
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) if metadata.title().is_none() => {
                    metadata.set_title(Some(value))
                }
                Some(StandardTagKey::Album) if metadata.album().is_none() => {
                    metadata.set_album(Some(value))
                }
                Some(StandardTagKey::Artist) if !artists.contains(&value) => artists.push(value),
                _ => {}
            }
        }
    }
    if !artists.is_empty() {
        metadata.set_artist(Some(artists));
    }
    if read_cover {
        embedded_cover(revisions.flat_map(|r| r.visuals()))
    } else {
        Ok(None)
    }
}
