use super::ffi::{
    CMTIME_FLAGS_VALID, CMTime, CMTimeRange, bgra_rows_to_rgba, build_url_asset,
    cg_image_to_video_frame, cmtime_range_to_duration_range, cmtime_to_duration,
    duration_to_cmtime, unpremultiply_rgba_in_place,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
};
use solor_media_core::{MediaRequest, MediaSource, Url};
use std::{path::PathBuf, time::Duration};

#[test]
fn cmtime_duration_round_trips_and_rejects_non_numeric() {
    let d = Duration::from_millis(1250);
    let cm = duration_to_cmtime(d);
    assert!(cm.is_numeric());
    let back = cmtime_to_duration(cm).expect("numeric CMTime should convert");
    assert!((back.as_secs_f64() - d.as_secs_f64()).abs() < 1e-5);

    let invalid = CMTime {
        value: 0,
        timescale: 1,
        flags: 0,
        epoch: 0,
    };
    assert!(!invalid.is_numeric());
    assert_eq!(cmtime_to_duration(invalid), None);

    let indefinite = CMTime {
        value: 0,
        timescale: 1,
        flags: CMTIME_FLAGS_VALID | (1 << 4),
        epoch: 0,
    };
    assert!(!indefinite.is_numeric());
    assert_eq!(cmtime_to_duration(indefinite), None);

    let negative = CMTime {
        value: -600,
        timescale: 600,
        flags: CMTIME_FLAGS_VALID,
        epoch: 0,
    };
    assert_eq!(cmtime_to_duration(negative), None);

    let span = cmtime_range_to_duration_range(CMTimeRange {
        start: duration_to_cmtime(Duration::from_secs(2)),
        duration: duration_to_cmtime(Duration::from_secs(5)),
    })
    .expect("valid CMTimeRange converts");
    assert!((span.start.as_secs_f64() - 2.0).abs() < 1e-5);
    assert!((span.end.as_secs_f64() - 7.0).abs() < 1e-5);
    assert_eq!(
        cmtime_range_to_duration_range(CMTimeRange {
            start: duration_to_cmtime(Duration::from_secs(2)),
            duration: CMTime::ZERO,
        }),
        None
    );
    assert_eq!(
        cmtime_range_to_duration_range(CMTimeRange {
            start: invalid,
            duration: duration_to_cmtime(Duration::from_secs(1)),
        }),
        None
    );
}

#[test]
fn bgra_rows_to_rgba_swizzles_padded_rows_and_validates_bounds() {
    // 2x2 image with 12-byte stride (8 pixel bytes + 4 padding bytes per row).
    let src = [
        10, 20, 30, 255, 40, 50, 60, 128, 99, 99, 99, 99, // row 0: [B,G,R,A] x2 + pad
        70, 80, 90, 64, 1, 2, 3, 0, 88, 88, 88, 88, // row 1: [B,G,R,A] x2 + pad
    ];
    let rgba = bgra_rows_to_rgba(&src, 2, 2, 12).expect("padded BGRA should convert");
    assert_eq!(
        rgba.as_ref(),
        &[
            30, 20, 10, 255, 60, 50, 40, 128, // row 0 RGBA
            90, 80, 70, 64, 3, 2, 1, 0, // row 1 RGBA
        ]
    );

    assert!(bgra_rows_to_rgba(&src, 0, 2, 12).is_err());
    assert!(bgra_rows_to_rgba(&src, 2, 2, 4).is_err());
    assert!(bgra_rows_to_rgba(&src[..10], 2, 2, 8).is_err());
}

#[test]
fn bgra_rows_to_rgba_swizzles_tight_wide_rows() {
    let width = 16;
    let height = 3;
    let mut src = Vec::with_capacity(width * height * 4);
    let mut expected = Vec::with_capacity(width * height * 4);
    for i in 0..(width * height) {
        let b = (i % 251) as u8;
        let g = ((i * 3) % 251) as u8;
        let r = ((i * 7) % 251) as u8;
        let a = if i % 5 == 0 { 255 } else { 180 };
        src.extend_from_slice(&[b, g, r, a]);
        expected.extend_from_slice(&[r, g, b, a]);
    }
    let rgba = bgra_rows_to_rgba(&src, width, height, width * 4).expect("tight BGRA converts");
    assert_eq!(rgba.as_ref(), expected.as_slice());
}

#[test]
fn unpremultiply_rgba_in_place_restores_straight_alpha() {
    let mut pixels = [
        64, 32, 0, 128, // ~50% alpha premultiplied (128, 64, 0)
        99, 77, 55, 0, // zero alpha should zero RGB
        12, 34, 56, 255, // opaque unchanged
    ];
    unpremultiply_rgba_in_place(&mut pixels);
    assert_eq!(pixels[0], 128);
    assert_eq!(pixels[1], 64);
    assert_eq!(pixels[2], 0);
    assert_eq!(pixels[3], 128);
    assert_eq!(&pixels[4..8], &[0, 0, 0, 0]);
    assert_eq!(&pixels[8..12], &[12, 34, 56, 255]);
}

#[test]
fn cg_image_to_video_frame_converts_opaque_bitmap_to_rgba8() {
    let mut backing: [u8; 16] = [
        255, 10, 20, 255, // (0,0) RGBA
        30, 200, 40, 255, // (1,0) RGBA
        50, 60, 220, 255, // (0,1) RGBA
        90, 110, 130, 255, // (1,1) RGBA
    ];
    let space = CGColorSpace::new_device_rgb().expect("device RGB color space");
    #[allow(unsafe_code)]
    // SAFETY: `backing` stays pinned for the lifetime of `ctx` and matches 2x2 RGBA8 (8 bytes/row).
    let ctx = unsafe {
        CGBitmapContextCreate(
            backing.as_mut_ptr().cast(),
            2,
            2,
            8,
            8,
            Some(&space),
            CGImageAlphaInfo::NoneSkipLast.0,
        )
    }
    .expect("create bitmap context");
    let cg_image = CGBitmapContextCreateImage(Some(&ctx)).expect("create CGImage");
    drop(ctx);

    let frame = cg_image_to_video_frame(&cg_image, Some(Duration::from_millis(500)))
        .expect("convert CGImage to VideoFrame");
    assert_eq!((frame.width, frame.height), (2, 2));
    assert_eq!(frame.timestamp, Some(Duration::from_millis(500)));
    assert_eq!(frame.rgba.as_ref(), &backing);
}

#[test]
fn build_url_asset_validates_paths_and_accepts_http_headers() {
    let empty_path = MediaSource::File(PathBuf::new());
    assert!(build_url_asset(&empty_path).is_err());

    let abs = MediaSource::File(PathBuf::from("/tmp/nonexistent-solor-asset.mov"));
    assert!(build_url_asset(&abs).is_ok());

    let url = Url::parse("https://example.com/stream.m3u8").expect("valid URL");
    let req = MediaRequest::new(url)
        .header("X-Solor-Test", "1")
        .expect("valid header");
    assert!(build_url_asset(&MediaSource::Url(req)).is_ok());
}
