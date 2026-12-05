use anyhow::{Context, Result};
use solor::{DisplayImage, ImageAsset, ImageSurface, raster::DeviceSize};
use solor_media_core::AndroidVideoFrame;
use std::{any::Any, sync::Arc};

struct VideoImage {
    frame: AndroidVideoFrame,
    pixels: Option<ImageAsset>,
}

pub(super) fn display_image(frame: AndroidVideoFrame) -> Result<DisplayImage> {
    let pixels = frame
        .rgba
        .clone()
        .map(|bytes| ImageAsset::from_shared_rgba8(frame.width, frame.height, bytes))
        .transpose()?;
    Ok(DisplayImage::Surface(Arc::new(VideoImage {
        frame,
        pixels,
    })))
}

pub(super) fn has_pixels(image: &DisplayImage) -> bool {
    match image {
        DisplayImage::Bitmap(_) => true,
        DisplayImage::Surface(surface) => surface
            .backing()
            .and_then(|backing| backing.downcast_ref::<AndroidVideoFrame>())
            .is_none_or(|frame| frame.rgba.is_some()),
    }
}

impl ImageSurface for VideoImage {
    fn dimensions(&self) -> DeviceSize {
        DeviceSize {
            width: self.frame.width,
            height: self.frame.height,
        }
    }

    fn readback(&self) -> Result<&ImageAsset> {
        self.pixels
            .as_ref()
            .context("Android video pixels are unavailable")
    }

    fn backing(&self) -> Option<&dyn Any> {
        Some(&self.frame)
    }
}
