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
        "this build does not support sharing or opening files with system handlers",
    )
    .into()
}
