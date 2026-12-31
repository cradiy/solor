use anyhow::Result;
use solor_io::FileHandle;

/// Content offered to the system share sheet.
#[derive(Clone, Debug, Default)]
pub struct ShareOptions {
    /// Optional share sheet title.
    pub title: Option<String>,
    /// Plain text, which may contain a URL.
    pub text: Option<String>,
    /// Files offered alongside the text or on their own.
    pub files: Vec<FileHandle>,
}

/// Content received from the system share sheet.
#[derive(Clone, Debug)]
pub struct ReceivedShare {
    /// Plain text, which may contain a URL.
    pub text: Option<String>,
    /// MIME type declared by the sender, if available.
    pub mime_type: Option<String>,
    /// Read-only files supplied by the sender.
    pub files: Vec<FileHandle>,
}

/// A reader for shares delivered to the current application window.
pub struct IncomingShares {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    inner: solor_android::IncomingShares,
    #[cfg(not(all(target_os = "android", feature = "sharing")))]
    _unavailable: std::convert::Infallible,
}

impl IncomingShares {
    /// Waits for the next share. Returns `None` after the window closes.
    pub async fn next(&mut self) -> Option<Result<ReceivedShare>> {
        #[cfg(all(target_os = "android", feature = "sharing"))]
        {
            self.inner.next().await.map(|result| {
                result.map(|share| ReceivedShare {
                    text: share.text,
                    mime_type: share.mime_type,
                    files: share.files,
                })
            })
        }
        #[cfg(not(all(target_os = "android", feature = "sharing")))]
        match self._unavailable {}
    }
}

/// Opens the incoming share reader on the UI thread.
///
/// On Android this requires the `sharing` Cargo feature. Keep one reader per
/// window and poll it from an application-level UI task.
pub fn incoming_shares() -> Result<IncomingShares> {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    {
        Ok(IncomingShares {
            inner: solor_android::incoming_shares()?,
        })
    }
    #[cfg(not(all(target_os = "android", feature = "sharing")))]
    {
        Err(unsupported())
    }
}

/// Shares text and files through the system share sheet.
///
/// On Android this requires the `sharing` Cargo feature and returns after the
/// share sheet opens. On macOS this opens AppKit's sharing service picker on
/// the active window and shared files must expose local paths. On Web, first
/// poll during user activation. Browser support varies by payload and success
/// follows the browser's share result.
pub async fn share(options: ShareOptions) -> Result<()> {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    {
        solor_android::share(options.title, options.text, options.files).await
    }
    #[cfg(target_os = "macos")]
    {
        let paths = options
            .files
            .iter()
            .map(|file| {
                file.path()
                    .map(std::path::Path::to_path_buf)
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::Unsupported,
                            "sharing on macOS requires local file paths",
                        )
                    })
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        solor_macos::share(options.title, options.text, paths).await
    }
    #[cfg(target_os = "ios")]
    {
        let paths = options
            .files
            .iter()
            .map(|file| {
                file.path()
                    .map(std::path::Path::to_path_buf)
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::Unsupported,
                            "sharing on iOS requires local file paths",
                        )
                    })
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        solor_ios::share(options.title, options.text, paths).await
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        solor_web::share(options.title, options.text, options.files).await
    }
    #[cfg(not(any(
        all(target_os = "android", feature = "sharing"),
        target_os = "macos",
        target_os = "ios",
        all(target_arch = "wasm32", target_os = "unknown")
    )))]
    {
        drop(options);
        Err(unsupported())
    }
}

/// Opens a file with an installed system handler.
///
/// On Android this requires the `sharing` Cargo feature and grants temporary
/// read access. On Linux, macOS, iOS and Windows the handle must expose a local path. The
/// handler opens the original file and may edit it if it already has write access.
pub async fn open_file_with_system(file: &FileHandle) -> Result<()> {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    {
        solor_android::open_file_with_system(file).await
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows"
    ))]
    let path = file.path().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening with the system requires a local file path",
        )
    })?;
    #[cfg(target_os = "linux")]
    {
        solor_linux::open_file_with_system(path).await
    }
    #[cfg(target_os = "macos")]
    {
        solor_macos::open_file_with_system(path)
    }
    #[cfg(target_os = "ios")]
    {
        solor_ios::open_file_with_system(path).await
    }
    #[cfg(target_os = "windows")]
    {
        solor_windows::open_file_with_system(path).await
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "windows",
        all(target_os = "android", feature = "sharing")
    )))]
    {
        let _ = file;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening files with the system is unavailable in this build",
        )
        .into())
    }
}

#[cfg(not(all(target_os = "android", feature = "sharing")))]
fn unsupported() -> anyhow::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "system sharing is unavailable in this build",
    )
    .into()
}
