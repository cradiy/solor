use anyhow::Result;
use solor_io::{FileHandle, LocationHandle};

use super::{FilePickerOptions, PickerOptions};

/// Chooses one file as a handle. Cancelling returns `None`.
pub async fn pick_file(options: FilePickerOptions) -> Result<Option<FileHandle>> {
    Ok(select_file_handles(options, false).await?.pop())
}

/// Chooses an existing file for in-place editing. Cancelling returns `None`.
///
/// On Web, first poll during user activation. The browser must support
/// writable file selection and grant write access. A later save can still fail.
/// On Android, poll on the UI thread. The selected document needs a write
/// grant and provider support for in-place writes.
pub async fn pick_file_for_edit(options: FilePickerOptions) -> Result<Option<FileHandle>> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        let filters = options
            .filters
            .into_iter()
            .map(|filter| (filter.name, filter.extensions))
            .collect::<Vec<_>>();
        solor_io::web::pick_file_for_edit(&filters).await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_file_for_edit(options).await
    }
    #[cfg(target_os = "ios")]
    {
        Ok(solor_ios::select_files(options, false, false)
            .await?
            .pop()
            .map(FileHandle::from_path))
    }
    #[cfg(not(any(
        target_os = "android",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        pick_file(options).await
    }
}

/// Chooses files as handles. Cancelling returns an empty list.
pub async fn pick_files(options: FilePickerOptions) -> Result<Vec<FileHandle>> {
    select_file_handles(options, true).await
}

async fn select_file_handles(
    options: FilePickerOptions,
    multiple: bool,
) -> Result<Vec<FileHandle>> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        let accept = options
            .filters
            .into_iter()
            .flat_map(|filter| filter.extensions)
            .map(|extension| format!(".{extension}"))
            .collect::<Vec<_>>()
            .join(",");
        solor_io::web::pick_files(multiple, &accept).await
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_files(options, multiple).await
    }
    #[cfg(target_os = "ios")]
    {
        Ok(solor_ios::select_files(options, multiple, true)
            .await?
            .into_iter()
            .map(FileHandle::from_path)
            .collect())
    }
    #[cfg(not(any(
        target_os = "android",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        Ok(super::system::select_files(options, multiple)
            .await?
            .into_iter()
            .map(FileHandle::from_path)
            .collect())
    }
}

/// Chooses one directory. Cancelling returns `None`.
/// On Web, first poll during user activation. The handle is read-only.
/// On Android, poll on the UI thread to select a read-only document tree.
pub async fn pick_directory(options: PickerOptions) -> Result<Option<LocationHandle>> {
    select_directory(options, false).await
}

/// Chooses directories on Linux, macOS, or Windows. Cancelling returns an empty list.
/// Other targets return an unsupported error.
pub async fn pick_directories(options: PickerOptions) -> Result<Vec<LocationHandle>> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        select_local_directories(options, true).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = options;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "multiple directory selection is unavailable on this target",
        )
        .into())
    }
}

/// Chooses a directory for in-place editing. Cancelling returns `None`.
/// On Web, first poll during user activation and grant read/write access in the
/// browser picker. A subsequent operation can still fail if permission changes.
/// On Android, poll on the UI thread. The document tree needs a write grant.
pub async fn pick_directory_for_edit(options: PickerOptions) -> Result<Option<LocationHandle>> {
    select_directory(options, true).await
}

async fn select_directory(
    options: PickerOptions,
    writable: bool,
) -> Result<Option<LocationHandle>> {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        options.validate()?;
        if writable {
            solor_io::web::pick_directory_for_edit().await
        } else {
            solor_io::web::pick_directory().await
        }
    }
    #[cfg(target_os = "android")]
    {
        solor_android::pick_directory(options, writable).await
    }
    #[cfg(target_os = "ios")]
    {
        let _ = writable;
        Ok(solor_ios::select_directory(options)
            .await?
            .map(|path| LocationHandle::from_path(path, solor_io::IoExecutor::default())))
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        let _ = writable;
        Ok(select_local_directories(options, false).await?.pop())
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "windows",
        target_os = "android",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        let _ = (options, writable);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "directory selection is unavailable on this target",
        )
        .into())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
async fn select_local_directories(
    options: PickerOptions,
    multiple: bool,
) -> Result<Vec<LocationHandle>> {
    Ok(super::system::select_directories(options, multiple)
        .await?
        .into_iter()
        .map(|path| LocationHandle::from_path(path, solor_io::IoExecutor::default()))
        .collect())
}
