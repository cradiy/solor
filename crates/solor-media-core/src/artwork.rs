use crate::Url;
use anyhow::{Result, ensure};
#[cfg(any(
    unix,
    windows,
    target_os = "redox",
    target_os = "wasi",
    target_os = "hermit"
))]
use std::path::{Path, PathBuf};
use std::{fmt, sync::Arc};

/// Application cover for one opening of a media source.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum MediaArtwork {
    /// Use the source's embedded cover or a video thumbnail.
    #[default]
    Automatic,
    /// An image accessible to the system media controls.
    Url(Arc<Url>),
    /// Encoded PNG or JPEG data.
    Bytes(Arc<[u8]>),
}

impl fmt::Debug for MediaArtwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Automatic => f.write_str("Automatic"),
            Self::Url(url) => f.debug_tuple("Url").field(url).finish(),
            Self::Bytes(bytes) => f.debug_struct("Bytes").field("len", &bytes.len()).finish(),
        }
    }
}

impl From<Url> for MediaArtwork {
    fn from(url: Url) -> Self {
        Self::Url(Arc::new(url))
    }
}

#[cfg(any(
    unix,
    windows,
    target_os = "redox",
    target_os = "wasi",
    target_os = "hermit"
))]
impl TryFrom<&Path> for MediaArtwork {
    type Error = anyhow::Error;

    fn try_from(path: &Path) -> Result<Self> {
        Ok(Url::from_file_path(path)
            .map_err(|()| anyhow::anyhow!("cover path must be absolute"))?
            .into())
    }
}

#[cfg(any(
    unix,
    windows,
    target_os = "redox",
    target_os = "wasi",
    target_os = "hermit"
))]
impl TryFrom<PathBuf> for MediaArtwork {
    type Error = anyhow::Error;

    fn try_from(path: PathBuf) -> Result<Self> {
        path.as_path().try_into()
    }
}

#[cfg(any(
    unix,
    windows,
    target_os = "redox",
    target_os = "wasi",
    target_os = "hermit"
))]
impl TryFrom<&PathBuf> for MediaArtwork {
    type Error = anyhow::Error;

    fn try_from(path: &PathBuf) -> Result<Self> {
        path.as_path().try_into()
    }
}

fn check_format(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "cover bytes must be PNG or JPEG"
    );
    Ok(())
}

macro_rules! encoded_artwork {
    ($($ty:ty),+ $(,)?) => {$(
        impl TryFrom<$ty> for MediaArtwork {
            type Error = anyhow::Error;
            fn try_from(bytes: $ty) -> Result<Self> {
                check_format(bytes.as_ref())?;
                Ok(Self::Bytes(bytes.into()))
            }
        }
    )+};
}
encoded_artwork!(Vec<u8>, &[u8], Box<[u8]>, Arc<[u8]>);

impl<const N: usize> TryFrom<&[u8; N]> for MediaArtwork {
    type Error = anyhow::Error;

    fn try_from(bytes: &[u8; N]) -> Result<Self> {
        bytes.as_slice().try_into()
    }
}
