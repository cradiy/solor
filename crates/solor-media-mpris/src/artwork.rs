use anyhow::{Result, anyhow};
use solor_media::Url;
use std::{fs::File, io::Write, path::Path};
use symphonia::core::{
    io::MediaSourceStream,
    meta::{Limit, MetadataOptions, StandardVisualKey, Visual},
    probe::Hint,
};
use tempfile::{Builder, TempPath};

const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

/// Keeps the file readable for as long as its URL is published.
pub(super) struct EmbeddedCover {
    pub url: Url,
    _file: TempPath,
}

pub(super) fn embedded_cover(path: &Path) -> Result<Option<EmbeddedCover>> {
    if !path.metadata()?.is_file() {
        return Ok(None);
    }
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let options = MetadataOptions {
        limit_visual_bytes: Limit::Maximum(MAX_COVER_BYTES),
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
    let visuals = tags
        .as_mut()
        .and_then(|tags| tags.skip_to_latest())
        .into_iter()
        .chain(container.skip_to_latest())
        .flat_map(|revision| revision.visuals());
    let cover = visuals
        .filter_map(|visual| extension(visual).map(|ext| (visual, ext)))
        .min_by_key(|(visual, _)| visual.usage != Some(StandardVisualKey::FrontCover));
    let Some((visual, ext)) = cover else {
        return Ok(None);
    };
    let mut file = Builder::new()
        .prefix("solor-cover-")
        .suffix(ext)
        .tempfile()?;
    file.write_all(&visual.data)?;
    let file = file.into_temp_path();
    let url = Url::from_file_path(&file).map_err(|()| anyhow!("invalid artwork file path"))?;
    Ok(Some(EmbeddedCover { url, _file: file }))
}

fn extension(visual: &Visual) -> Option<&'static str> {
    if visual.data.len() > MAX_COVER_BYTES {
        return None;
    }
    if visual.data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(".png")
    } else if visual.data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(".jpg")
    } else {
        None
    }
}
