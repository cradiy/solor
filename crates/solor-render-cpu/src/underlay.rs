use solor::{DisplayImage, Fill, ImageAsset, ImageFill, ImageSurface, raster::DeviceSize};
use std::sync::{Arc, LazyLock};

struct Cutout;

impl ImageSurface for Cutout {
    fn dimensions(&self) -> DeviceSize {
        DeviceSize {
            width: 1,
            height: 1,
        }
    }

    fn readback(&self) -> anyhow::Result<&ImageAsset> {
        anyhow::bail!("an underlay cutout has no image pixels")
    }
}

static CUTOUT: LazyLock<DisplayImage> = LazyLock::new(|| DisplayImage::Surface(Arc::new(Cutout)));

/// Clears a rectangular command's pixels before painting subsequent commands.
pub fn fill() -> Fill {
    ImageFill::from(&*CUTOUT).into()
}

pub(crate) fn is_cutout(fill: &Fill) -> bool {
    matches!(fill, Fill::Image(image) if image.asset() == &*CUTOUT)
}
