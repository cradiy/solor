use anyhow::Result;
use std::io::{Error, ErrorKind};

/// Exports bytes under a suggested file name from a UI task.
///
/// On desktop, returns `true` after saving the file and `false` if the user
/// cancels the save dialog. On Web, poll during user activation. `true` means
/// the download was requested. The browser handles its destination and outcome.
pub async fn export_file(suggested_name: &str, contents: Vec<u8>) -> Result<bool> {
    if matches!(suggested_name, "" | "." | "..")
        || suggested_name.contains(['/', '\\', ':'])
        || suggested_name.chars().any(char::is_control)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "expected a file name without a path",
        )
        .into());
    }
    export(suggested_name, contents).await
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn export(suggested_name: &str, contents: Vec<u8>) -> Result<bool> {
    use solor_io::{FileHandle, WriteOptions};

    let Some(path) = crate::system::select_save_path(suggested_name).await? else {
        return Ok(false);
    };
    let mut writer = FileHandle::from_path(path)
        .open_write(WriteOptions::atomic_replace())
        .await?;
    writer.write_all(&contents).await?;
    writer.close().await?;
    Ok(true)
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
async fn export(suggested_name: &str, contents: Vec<u8>) -> Result<bool> {
    solor_io::web::download_file(suggested_name, &contents)?;
    Ok(true)
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    all(target_arch = "wasm32", target_os = "unknown")
)))]
async fn export(_: &str, _: Vec<u8>) -> Result<bool> {
    Err(Error::new(
        ErrorKind::Unsupported,
        "file export is unavailable on this target",
    )
    .into())
}
