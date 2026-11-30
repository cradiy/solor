use super::DOWNLOAD_TIMEOUT;
use crate::{ImageAsset, Url, bitmap::decode::ENCODED_LIMIT};
use anyhow::{Result, ensure};
use std::{
    io::Read,
    sync::{LazyLock, Weak},
};

pub(super) fn download(url: Url, lifetime: Weak<()>) -> Result<ImageAsset> {
    static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(DOWNLOAD_TIMEOUT))
            .build()
            .into()
    });
    ensure!(lifetime.strong_count() != 0, "image was released");
    let mut response = HTTP.get(url.as_str()).call()?;
    ensure!(
        response.status().is_success(),
        "HTTP status {}",
        response.status()
    );
    ensure!(
        response
            .body()
            .content_length()
            .is_none_or(|n| n <= ENCODED_LIMIT),
        "encoded image exceeds 64 MiB"
    );
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(ENCODED_LIMIT)
        .reader();
    let mut bytes = Vec::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        ensure!(lifetime.strong_count() != 0, "image was released");
        let count = reader.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    ensure!(lifetime.strong_count() != 0, "image was released");
    ImageAsset::from_download(&bytes)
}
