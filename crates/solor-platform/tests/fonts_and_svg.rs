//! Cross-platform system font enumeration and SVG rasterization.

use solor::{SvgAsset, raster::DeviceSize};
use solor_platform::{rasterize_svg, system_font_families};
use std::{
    future::Future,
    io::{Error, ErrorKind},
    pin::pin,
    task::{Context, Poll, Waker},
};

fn poll_ready<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("expected synchronous completion on native target"),
    }
}

#[test]
fn system_font_families_are_sorted_unique_and_non_empty_names() -> anyhow::Result<()> {
    let families = poll_ready(system_font_families())?;
    assert!(families.iter().all(|name| !name.is_empty()));
    assert!(
        families.windows(2).all(|pair| pair[0] < pair[1]),
        "font families must be strictly sorted and deduplicated"
    );
    Ok(())
}

#[test]
fn rasterize_svg_renders_opaque_and_translucent_svg_into_image_asset() -> anyhow::Result<()> {
    let opaque_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="4" height="4" fill="#1188cc"/></svg>"##;
    let image = poll_ready(rasterize_svg(opaque_svg, 4, 4))?;
    assert_eq!(
        image.dimensions(),
        DeviceSize {
            width: 4,
            height: 4
        }
    );
    assert_eq!(image.pixels().len(), 16);
    assert!(
        image
            .pixels()
            .iter()
            .all(|&px| px == [0x11, 0x88, 0xcc, 0xff]),
        "unexpected opaque pixels: {:?}",
        image.pixels()
    );

    let direct = SvgAsset::from_bytes(opaque_svg.as_bytes())?.rasterize(2, 3)?;
    assert_eq!(
        direct.dimensions(),
        DeviceSize {
            width: 2,
            height: 3
        }
    );
    assert!(
        direct
            .pixels()
            .iter()
            .all(|&px| px == [0x11, 0x88, 0xcc, 0xff])
    );

    let translucent_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
    let translucent = poll_ready(rasterize_svg(translucent_svg, 2, 2))?;
    assert_eq!(
        translucent.dimensions(),
        DeviceSize {
            width: 2,
            height: 2
        }
    );
    for &[r, g, b, a] in translucent.pixels() {
        assert!((126..=129).contains(&a), "expected ~50% alpha, got {a}");
        assert!(
            (126..=129).contains(&r),
            "expected premultiplied red, got {r}"
        );
        assert_eq!((g, b), (0, 0));
    }
    Ok(())
}

#[test]
fn rasterize_svg_rejects_empty_source_and_zero_dimensions() {
    let valid_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"/>"#;
    for (svg, width, height) in [
        ("", 4, 4),
        ("   \n\t ", 4, 4),
        (valid_svg, 0, 4),
        (valid_svg, 4, 0),
        (valid_svg, 0, 0),
    ] {
        let error = poll_ready(rasterize_svg(svg, width, height))
            .expect_err("expected invalid input error");
        assert_eq!(
            error.downcast_ref::<Error>().map(Error::kind),
            Some(ErrorKind::InvalidInput)
        );
    }

    let asset = SvgAsset::from_bytes(valid_svg.as_bytes()).expect("valid SVG");
    assert!(asset.rasterize(0, 4).is_err());
    assert!(asset.rasterize(4, 0).is_err());
    assert!(poll_ready(rasterize_svg("<not-svg", 4, 4)).is_err());
}
