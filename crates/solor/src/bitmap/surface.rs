//! Images whose storage may live on a rendering device.
use super::ImageAsset;
use crate::raster::DeviceSize;
use anyhow::Result;
use std::{
    any::Any,
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Immutable renderer-owned image. CPU consumers can request its premultiplied pixels.
pub trait ImageSurface: Any + Send + Sync {
    /// Size of the full image in pixels.
    fn dimensions(&self) -> DeviceSize;
    /// Shares a CPU copy of this snapshot, reading back from its device on demand.
    fn readback(&self) -> Result<&ImageAsset>;

    /// Reads a reduced snapshot at the requested pixel size, if supported.
    /// Each extent must be positive and at most the corresponding source extent.
    fn readback_thumbnail(&self, _size: DeviceSize) -> Result<Option<ImageAsset>> {
        Ok(None)
    }

    /// Optional native backing that a compatible renderer can consume without CPU readback.
    fn backing(&self) -> Option<&dyn Any> {
        None
    }
}

/// A shared drawable image in host or renderer memory.
#[derive(Clone)]
pub enum DisplayImage {
    /// A decoded bitmap in host memory.
    Bitmap(ImageAsset),
    /// An immutable renderer-owned surface.
    Surface(Arc<dyn ImageSurface>),
}

impl DisplayImage {
    /// Intrinsic pixel size, available without reading pixels.
    pub fn dimensions(&self) -> DeviceSize {
        match self {
            Self::Bitmap(b) => b.dimensions(),
            Self::Surface(s) => s.dimensions(),
        }
    }

    /// Resolves CPU pixels, performing a device readback only for a surface.
    pub fn readback(&self) -> Result<&ImageAsset> {
        match self {
            Self::Bitmap(b) => Ok(b),
            Self::Surface(surface) => {
                let image = surface.readback()?;
                anyhow::ensure!(
                    image.dimensions() == surface.dimensions(),
                    "surface readback dimensions changed"
                );
                Ok(image)
            }
        }
    }
}
impl From<ImageAsset> for DisplayImage {
    fn from(asset: ImageAsset) -> Self {
        Self::Bitmap(asset)
    }
}
impl PartialEq for DisplayImage {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bitmap(a), Self::Bitmap(b)) => a == b,
            (Self::Surface(a), Self::Surface(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
impl Eq for DisplayImage {}
impl Hash for DisplayImage {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Bitmap(b) => b.hash(state),
            Self::Surface(s) => (Arc::as_ptr(s) as *const ()).hash(state),
        }
    }
}
impl fmt::Debug for DisplayImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DisplayImage")
            .field(&self.dimensions())
            .finish()
    }
}
