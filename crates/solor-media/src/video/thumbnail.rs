use super::{Shared, VideoSourceId};
use image::{
    ExtendedColorType, ImageBuffer, ImageEncoder, Rgba, codecs::png::PngEncoder, imageops,
};
use solor::{DisplayImage, raster::DeviceSize};
use solor_media_core::{MediaArtwork, TrackMetadata};
use std::sync::Arc;

pub(super) fn with_cover(
    mut tags: Arc<TrackMetadata>,
    shared: &Shared,
    id: VideoSourceId,
) -> Arc<TrackMetadata> {
    if tags.cover.is_some() {
        return tags;
    }
    let frame = {
        let status = shared.status.lock().unwrap();
        if status.closed
            || status.playback.source_id != Some(id)
            || status.playback.artwork != MediaArtwork::Automatic
        {
            return tags;
        }
        status.playback.frame.clone()
    };
    if let Some(frame) = frame {
        #[cfg(target_os = "android")]
        if !super::android::has_pixels(&frame) {
            return tags;
        }
        match encode(&frame) {
            Ok(cover) => Arc::make_mut(&mut tags).cover = Some(cover),
            Err(error) => log::warn!("Could not encode video cover: {error}"),
        }
    }
    tags
}

fn encode(frame: &DisplayImage) -> anyhow::Result<Box<[u8]>> {
    let size = frame.dimensions();
    let scale = (384.0 / f64::from(size.width.max(size.height))).min(1.0);
    let scaled = |n| (f64::from(n) * scale).round().max(1.0) as u32;
    let target = DeviceSize {
        width: scaled(size.width),
        height: scaled(size.height),
    };
    let preview = match frame {
        DisplayImage::Surface(surface) if target != size => surface.readback_thumbnail(target)?,
        _ => None,
    };
    let image = match &preview {
        Some(image) => {
            anyhow::ensure!(
                image.dimensions() == target,
                "incorrect surface thumbnail dimensions"
            );
            image
        }
        None => frame.readback()?,
    };
    let size = image.dimensions();
    let pixels = ImageBuffer::<Rgba<u8>, _>::from_raw(
        size.width,
        size.height,
        image.pixels().as_flattened(),
    )
    .expect("ImageAsset has tightly packed RGBA pixels");
    let mut thumbnail = if size == target {
        pixels.to_vec()
    } else {
        imageops::thumbnail(&pixels, target.width, target.height).into_raw()
    };
    for [r, g, b, a] in thumbnail.as_chunks_mut::<4>().0 {
        if *a != 0 && *a != 255 {
            for channel in [r, g, b] {
                *channel = ((u16::from(*channel) * 255 + u16::from(*a / 2)) / u16::from(*a))
                    .min(255) as u8;
            }
        }
    }
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes).write_image(
        &thumbnail,
        target.width,
        target.height,
        ExtendedColorType::Rgba8,
    )?;
    Ok(bytes.into_boxed_slice())
}
