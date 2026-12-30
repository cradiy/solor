//! Visible-region rasterization shared by CPU and GPU SVG draws.
#![cfg(feature = "svg-raster")]

use anyhow::Result;
use solor::{
    SvgAsset,
    layout::{Origin, Size},
    px,
    raster::{
        Clip, DeviceSize, RasterScale,
        svg::{SvgRaster, SvgRegion},
    },
};

#[test]
fn large_zoom_preview_covers_moving_edges_without_rebuilding_the_raster() -> Result<()> {
    let asset = SvgAsset::from_bytes(
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="12"><rect width="16" height="12"/></svg>"#,
    )?.with_zoom_preview(true);
    let target = DeviceSize {
        width: 3840,
        height: 2160,
    };
    let scale = RasterScale(2.);
    let select = |zoom: f32, right: f32| {
        let size = Size {
            width: px(16. * zoom),
            height: px(12. * zoom),
        };
        let origin = Origin {
            x: px(right / 2.) - size.width,
            y: px(1080.) - size.height,
        };
        let visible = scale.bounds(origin, size).intersect(Clip::canvas(target));
        SvgRegion::select(
            &asset,
            (origin, size),
            scale,
            visible,
            target,
            512 * 1024,
            900,
        )
    };
    let a = select(1024., 3840.)?;
    let b = select(1028., 3824.)?;
    assert!(a.raster == b.raster);
    let size = b.raster.size();
    assert!(size.width.max(size.height) <= 900 && size.width * size.height <= 512 * 1024);
    for (axis, pixels, edge) in [(0, size.width, 3824.), (1, size.height, 2160.)] {
        assert!(b.origin[axis] <= 0.);
        let end = b.origin[axis] + f64::from(pixels) / b.density[axis];
        assert!((end - edge).abs() < 0.001);
    }
    let center = select(1450., 25120.)?;
    let mut nearby = select(1450., 25670.)?;
    let visible = Clip::canvas(target);
    assert!(nearby.reuse_preview(&center.raster, visible));
    assert!((nearby.origin[0] - center.origin[0] - 550.).abs() < 0.001);
    let mut far = select(1450., 27620.)?;
    assert!(!far.reuse_preview(&center.raster, visible));
    Ok(())
}

#[test]
fn cropped_gradient_preserves_a_one_pixel_hole_and_foreground_paint() -> Result<()> {
    let asset = SvgAsset::from_bytes(
        br##"
        <svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">
          <defs><linearGradient id="g">
            <stop stop-color="red"/><stop offset="1" stop-color="blue"/>
          </linearGradient></defs>
          <rect width="1024" height="1024" fill="lime"/>
          <path fill="url(#g)" fill-rule="evenodd" d="M0 0H1024V1024H0Z M265 267h1v1h-1Z"/>
          <rect y="300" width="1024" height="3" fill="white"/>
        </svg>"##,
    )?;
    let viewport = Clip {
        left: 0,
        top: 0,
        right: 1024,
        bottom: 1024,
    };
    let full = SvgRaster::new(&asset, viewport, viewport)?.rgba()?;
    for left in [256, 512] {
        let crop = Clip {
            left,
            top: 256,
            right: left + 256,
            bottom: 512,
        };
        let rgba = SvgRaster::new(&asset, viewport, crop)?.rgba()?;
        for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let x = left as usize + i % 256;
            let y = 256 + i / 256;
            let start = (y * 1024 + x) * 4;
            assert_eq!(pixel, &full[start..start + 4], "at ({x}, {y})");
        }
    }
    Ok(())
}

#[test]
fn zoomed_region_preserves_nested_opacity_clip_and_horizontal_strokes() -> Result<()> {
    let asset = SvgAsset::from_bytes(
        br##"
        <svg xmlns="http://www.w3.org/2000/svg" width="320" height="240">
          <clipPath id="left"><path d="M0 0H144V224H0Z"/></clipPath>
          <g opacity=".5" clip-path="url(#left)" transform="translate(16 8)">
            <g opacity=".5"><g opacity=".5">
              <rect width="288" height="224" fill="red"/>
              <path d="M0 112H288" stroke="lime" stroke-width="2"/>
            </g></g>
          </g>
        </svg>"##,
    )?;
    let viewport = Clip {
        left: -1268,
        top: -948,
        right: 1292,
        bottom: 972,
    };
    let visible = Clip {
        left: 0,
        top: 0,
        right: 24,
        bottom: 24,
    };
    let raster = SvgRaster::new(&asset, viewport, visible)?;
    let pixels = raster.rgba()?;
    for (i, &pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % 24, i / 24);
        let expected = if x >= 12 {
            [0; 4]
        } else if (4..20).contains(&y) {
            [0, 32, 0, 32]
        } else {
            [32, 0, 0, 32]
        };
        assert_eq!(pixel, expected, "at ({x}, {y})");
    }
    Ok(())
}
