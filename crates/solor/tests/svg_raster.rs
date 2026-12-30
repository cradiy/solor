//! Visible-region rasterization shared by CPU and GPU SVG draws.
#![cfg(feature = "svg-raster")]

use anyhow::Result;
use solor::{
    SvgAsset,
    raster::{Clip, svg::SvgRaster},
};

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
