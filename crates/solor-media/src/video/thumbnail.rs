use super::{Shared, VideoSourceId};
use image::{
    ExtendedColorType, ImageBuffer, ImageEncoder, Rgba, codecs::png::PngEncoder, imageops,
};
use solor::ImageAsset;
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
        match frame.readback().and_then(encode) {
            Ok(cover) => Arc::make_mut(&mut tags).cover = Some(cover),
            Err(error) => log::warn!("Could not encode video cover: {error}"),
        }
    }
    tags
}

fn encode(frame: &ImageAsset) -> anyhow::Result<Box<[u8]>> {
    let size = frame.dimensions();
    let scale = (384.0 / f64::from(size.width.max(size.height))).min(1.0);
    let scaled = |n| (f64::from(n) * scale).round().max(1.0) as u32;
    let pixels = ImageBuffer::<Rgba<u8>, _>::from_raw(
        size.width,
        size.height,
        frame.pixels().as_flattened(),
    )
    .expect("ImageAsset has tightly packed RGBA pixels");
    let mut thumbnail = imageops::thumbnail(&pixels, scaled(size.width), scaled(size.height));
    for pixel in thumbnail.pixels_mut() {
        let [r, g, b, a] = &mut pixel.0;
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
        thumbnail.width(),
        thumbnail.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(bytes.into_boxed_slice())
}
