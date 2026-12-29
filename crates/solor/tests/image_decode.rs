//! Encoded bitmap inputs share the same premultiplied pixel contract as raw pixels.
use anyhow::Result;
use solor::ImageAsset;

#[cfg(feature = "png")]
#[test]
fn png_preserves_translucent_pixels() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&[240, 100, 20, 128], 1, 1, ExtendedColorType::Rgba8)?;
    let asset = ImageAsset::from_bytes(&png)?;
    assert_eq!(asset.pixels(), &[[120, 50, 10, 128]]);
    assert_eq!(asset.clone(), asset);
    assert!(ImageAsset::from_bytes(&png[..12]).is_err());
    Ok(())
}

#[cfg(feature = "jpeg")]
#[test]
fn jpeg_applies_exif_orientation() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder};
    use solor::raster::DeviceSize;
    let mut jpeg = Vec::new();
    JpegEncoder::new(&mut jpeg).write_image(&[97; 6], 2, 1, ExtendedColorType::Rgb8)?;
    // An EXIF IFD with orientation 6 rotates the two-pixel scanline clockwise.
    let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let len = u16::try_from(exif.len() + 2)?.to_be_bytes();
    jpeg.splice(
        2..2,
        [0xff, 0xe1, len[0], len[1]]
            .into_iter()
            .chain(exif.iter().copied()),
    );
    let photo = ImageAsset::from_bytes(&jpeg)?;
    assert_eq!(
        photo.dimensions(),
        DeviceSize {
            width: 1,
            height: 2
        }
    );
    assert!(
        photo
            .pixels()
            .iter()
            .all(|p| p[3] == 255 && p[0].abs_diff(97) <= 1)
    );
    Ok(())
}

#[test]
fn raw_rgba_validates_pixel_count_and_premultiplies_alpha() -> Result<()> {
    assert!(ImageAsset::from_rgba8(2, 1, vec![0; 4]).is_err());
    let asset = ImageAsset::from_rgba8(1, 1, vec![32, 64, 255, 128])?;
    assert_eq!(asset.pixels(), &[[16, 32, 128, 128]]);
    Ok(())
}

#[test]
fn shared_rgba_preserves_opaque_storage_and_premultiplies_translucent_pixels() -> Result<()> {
    use bytes::Bytes;

    let opaque = Bytes::from_static(&[32, 64, 255, 255]);
    let image = ImageAsset::from_shared_rgba8(1, 1, opaque.clone())?;
    assert_eq!(image.pixels().as_flattened().as_ptr(), opaque.as_ptr());

    let translucent = Bytes::from_static(&[32, 64, 255, 128]);
    let image = ImageAsset::from_shared_rgba8(1, 1, translucent.clone())?;
    assert_eq!(image.pixels(), &[[16, 32, 128, 128]]);
    assert_eq!(&*translucent, &[32, 64, 255, 128]);

    // Exercise 32-byte blocks plus tail pixels for opaque and translucent detection.
    let mut pixels = vec![255_u8; 11 * 4];
    let opaque_wide = Bytes::from(pixels.clone());
    let shared_wide = ImageAsset::from_shared_rgba8(11, 1, opaque_wide.clone())?;
    assert_eq!(
        shared_wide.pixels().as_flattened().as_ptr(),
        opaque_wide.as_ptr()
    );

    for pos in [0, 3, 7, 8, 10] {
        pixels.fill(255);
        pixels[pos * 4] = 200;
        pixels[pos * 4 + 3] = 128;
        let tested = Bytes::from(pixels.clone());
        let converted = ImageAsset::from_shared_rgba8(11, 1, tested)?;
        assert_ne!(converted.pixels()[pos], [200, 255, 255, 128]);
        assert_eq!(converted.pixels()[pos][3], 128);
    }
    Ok(())
}

#[cfg(feature = "webp")]
#[test]
fn file_element_repaints_at_webp_deadlines_and_rests_on_the_final_frame() -> Result<()> {
    use solor::{Draw, Fill, Ui, component, image, layout::Size, px};
    use std::{path::Path, time::Duration};

    // Two passes, each with a 70 ms red frame and a 130 ms blue frame.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/red-blue.webp");
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| image(path)))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(2.),
            height: px(1.),
        },
    )?;
    let pixel = |ui: &Ui| -> Result<[u8; 4]> {
        let frame = ui.record_frame(view)?;
        assert!(!frame.requests_animation_frame());
        let [
            Draw::Fill {
                fill: Fill::Image(fill),
                ..
            },
        ] = frame.draws()
        else {
            anyhow::bail!("expected a decoded frame");
        };
        Ok(fill.asset().readback()?.pixels()[0])
    };
    assert_eq!(pixel(&ui)?, [255, 0, 0, 255]);
    let first_boundary = ui.next_redraw(view).expect("second frame scheduled");
    let last_boundary = first_boundary + Duration::from_millis(200);
    std::thread::sleep(last_boundary.saturating_duration_since(solor::Instant::now()));
    assert_eq!(pixel(&ui)?, [0, 0, 255, 255]);
    assert!(ui.next_redraw(view).is_none());
    Ok(())
}

#[cfg(feature = "png")]
#[test]
fn bad_local_assets_leave_their_boxes_and_keep_siblings_paintable() -> Result<()> {
    use solor::{Draw, Fill, Styled, Ui, component, div, image, layout::Size, px, rgb, svg};
    use std::io::Write as _;

    let directory = std::env::temp_dir();
    let corrupt = directory.join(format!("solor-invalid-image-{}.png", std::process::id()));
    std::fs::File::create_new(&corrupt)?.write_all(b"not a bitmap or an SVG")?;
    let missing = corrupt.with_extension("svg");
    let broken = corrupt.clone();
    let mut ui = Ui::new();
    let marker = rgb(0x00804a);
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(image(missing.as_path()).size(px(8.)))
            .child(image(broken.as_path()).size(px(8.)))
            .child(image(b"invalid encoded bitmap".as_slice()).size(px(8.)))
            .child(svg(missing.as_path()).size(px(8.)))
            .child(svg(broken.as_path()).size(px(8.)))
            .child(div().size(px(8.)).bg(marker))
    }));
    std::fs::remove_file(corrupt)?;
    let view = view?;
    ui.layout(
        view,
        Size {
            width: px(48.),
            height: px(8.),
        },
    )?;
    let children = ui.children(view, ui.root(view)?)?.collect::<Vec<_>>();
    assert_eq!(children.len(), 6);
    for (index, child) in children.into_iter().enumerate() {
        let geometry = ui.geometry(view, child).expect("the styled box is kept");
        assert_eq!(geometry.origin.x, px(index as f32 * 8.));
        assert_eq!(geometry.metrics.size.width, px(8.));
    }
    let frame = ui.record_frame(view)?;
    assert!(matches!(
        frame.draws(),
        [Draw::Fill { origin, fill: Fill::Solid(color), .. }]
            if origin.x == px(40.) && *color == marker
    ));
    Ok(())
}

#[cfg(feature = "png")]
#[test]
fn lazy_decode_failure_skips_only_the_fill_and_a_new_source_can_retry() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use solor::{
        Draw, Fill, ImageCache, ImageFile, Styled, Ui, component, div, image, layout::Size, px, rgb,
    };
    use std::io::Write as _;

    let path =
        std::env::temp_dir().join(format!("solor-image-replaced-{}.png", std::process::id()));
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&[20, 128, 72, 255], 1, 1, ExtendedColorType::Rgba8)?;
    std::fs::File::create_new(&path)?.write_all(&png)?;

    let file = ImageFile::new(path.clone());
    let fill = Fill::from(file.clone());
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(image(file).size(px(8.)))
            .child(div().size(px(8.)).bg(rgb(0x297c40)))
    }))?;
    ui.layout(
        view,
        Size {
            width: px(16.),
            height: px(8.),
        },
    )?;
    std::fs::remove_file(&path)?;

    let frame = ui.record_frame(view)?;
    let [
        Draw::Fill { fill: image, .. },
        Draw::Fill { fill: sibling, .. },
    ] = frame.draws()
    else {
        anyhow::bail!("expected the lazy image and its painted sibling");
    };
    let mut cache = ImageCache::default();
    assert!(cache.resolve_for_paint(image).is_none());
    assert!(cache.resolve_for_paint(&fill).is_none());
    assert!(matches!(
        cache.resolve_for_paint(sibling).as_deref(),
        Some(Fill::Solid(_))
    ));
    assert!(cache.resolve(image).is_err());

    std::fs::File::create_new(&path)?.write_all(&png)?;
    let fresh = Fill::from(ImageFile::new(path.clone()));
    let pixels = cache.resolve_for_paint(&fresh);
    std::fs::remove_file(path)?;
    let Some(Fill::Image(bitmap)) = pixels.as_deref() else {
        anyhow::bail!("a fresh image source should find its replacement");
    };
    assert_eq!(bitmap.asset().readback()?.pixels(), &[[20, 128, 72, 255]]);
    Ok(())
}

#[cfg(feature = "webp")]
#[test]
fn removed_animated_file_leaves_the_sibling_frame_and_does_not_request_animation() -> Result<()> {
    use solor::{Draw, Fill, Styled, Ui, component, div, image, layout::Size, px, rgb};
    use std::io::Write as _;

    let path = std::env::temp_dir().join(format!(
        "solor-animation-removed-{}.webp",
        std::process::id()
    ));
    std::fs::File::create_new(&path)?.write_all(include_bytes!("fixtures/red-blue.webp"))?;
    let animation = path.clone();
    let mut ui = Ui::new();
    let marker = rgb(0x00804a);
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(image(animation).size(px(8.)))
            .child(div().size(px(8.)).bg(marker))
    }))?;
    ui.layout(
        view,
        Size {
            width: px(16.),
            height: px(8.),
        },
    )?;
    std::fs::remove_file(path)?;
    for _ in 0..2 {
        let frame = ui.record_frame(view)?;
        assert!(matches!(
            frame.draws(),
            [Draw::Fill { fill: Fill::Solid(color), .. }] if *color == marker
        ));
        assert!(ui.next_redraw(view).is_none());
    }
    Ok(())
}

#[cfg(feature = "png")]
#[test]
fn image_cache_clear_releases_decoded_entries_and_reloads_on_demand() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use solor::{Fill, ImageCache, ImageFile};
    use std::io::Write as _;

    let path = std::env::temp_dir().join(format!(
        "solor-image-cache-clear-{}.png",
        std::process::id()
    ));
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&[12, 34, 56, 255], 1, 1, ExtendedColorType::Rgba8)?;
    std::fs::File::create_new(&path)?.write_all(&png)?;

    let fill = Fill::from(ImageFile::new(path.clone()));
    let mut cache = ImageCache::default();
    assert_eq!(cache.usage(), (0, 0));
    let resolved = cache.resolve(&fill)?;
    assert!(matches!(resolved.as_ref(), Fill::Image(_)));
    assert_eq!(cache.usage(), (1, 4));

    cache.clear();
    assert_eq!(cache.usage(), (0, 0));

    let reloaded = cache.resolve(&fill)?;
    std::fs::remove_file(path)?;
    let Fill::Image(bitmap) = reloaded.as_ref() else {
        anyhow::bail!("expected decoded image fill after cache clear");
    };
    assert_eq!(bitmap.asset().readback()?.pixels(), &[[12, 34, 56, 255]]);
    assert_eq!(cache.usage(), (1, 4));
    Ok(())
}
