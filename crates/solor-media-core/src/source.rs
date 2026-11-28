use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};
use url::Url;

/// A file or URL identifying a media resource.
#[derive(Clone)]
pub enum MediaSource {
    /// A local filesystem path.
    File(PathBuf),
    /// A network resource.
    Url(Url),
}

impl MediaSource {
    /// A display label suitable for player controls.
    pub fn display_name(&self) -> Cow<'_, str> {
        match self {
            Self::File(path) => path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy(),
            Self::Url(url) => Cow::Borrowed(
                url.path_segments()
                    .and_then(|mut s| s.next_back())
                    .filter(|s| !s.is_empty())
                    .or_else(|| url.host_str())
                    .unwrap_or("Media"),
            ),
        }
    }
}

impl std::fmt::Debug for MediaSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Url(url) => f
                .debug_tuple("Url")
                .field(&url.origin().ascii_serialization())
                .finish(),
        }
    }
}

impl From<Url> for MediaSource {
    fn from(value: Url) -> Self {
        Self::Url(value)
    }
}

macro_rules! file_source {
    ($($ty:ty),+) => {$(
        impl From<$ty> for MediaSource {
            fn from(value: $ty) -> Self { Self::File(value.into()) }
        }
    )+};
}

file_source!(PathBuf, &PathBuf, &Path, String, &String, &str);
