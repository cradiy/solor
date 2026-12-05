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

/// Opens the system share sheet. Success reports that the sheet opened.
///
/// On Android this requires the `sharing` Cargo feature.
pub async fn share(options: ShareOptions) -> Result<()> {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    {
        solor_android::share(options.title, options.text, options.files).await
    }
    #[cfg(not(all(target_os = "android", feature = "sharing")))]
    {
        drop(options);
        Err(unsupported())
    }
}

/// Opens a file with an installed system handler using read-only access.
///
/// On Android this requires the `sharing` Cargo feature.
pub async fn open_file_with_system(file: &FileHandle) -> Result<()> {
    #[cfg(all(target_os = "android", feature = "sharing"))]
    {
        solor_android::open_file_with_system(file).await
    }
    #[cfg(not(all(target_os = "android", feature = "sharing")))]
    {
        let _ = file;
        Err(unsupported())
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
