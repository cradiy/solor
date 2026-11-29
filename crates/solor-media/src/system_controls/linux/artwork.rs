use anyhow::{Result, anyhow};
use solor_media_core::Url;
use std::io::Write;
use tempfile::{Builder, TempPath};

/// Keeps the file readable for as long as its URL is published.
pub(super) struct EmbeddedCover {
    pub url: Url,
    _file: TempPath,
}

pub(super) fn embedded_cover(data: &[u8]) -> Result<Option<EmbeddedCover>> {
    let ext = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ".png"
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        ".jpg"
    } else {
        return Ok(None);
    };
    let mut file = Builder::new()
        .prefix("solor-cover-")
        .suffix(ext)
        .tempfile()?;
    file.write_all(data)?;
    let file = file.into_temp_path();
    let url = Url::from_file_path(&file).map_err(|()| anyhow!("invalid artwork file path"))?;
    Ok(Some(EmbeddedCover { url, _file: file }))
}
