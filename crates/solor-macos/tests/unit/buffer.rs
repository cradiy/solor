use super::*;
use objc2_core_graphics::{CGImage, CGImageAlphaInfo};
use solor::{platform::WindowBackground, raster::DeviceSize};

#[test]
fn creates_opaque_and_transparent_cg_images() {
    let size = DeviceSize {
        width: 2,
        height: 2,
    };
    let rgba = [255_u8; 2 * 2 * 4];

    let opaque = create_cg_image(&rgba, size, WindowBackground::Opaque).expect("opaque CGImage");
    assert_eq!(CGImage::width(Some(&opaque)), 2);
    assert_eq!(CGImage::height(Some(&opaque)), 2);
    assert_eq!(
        CGImage::alpha_info(Some(&opaque)),
        CGImageAlphaInfo::NoneSkipLast
    );

    let transparent =
        create_cg_image(&rgba, size, WindowBackground::Transparent).expect("transparent CGImage");
    assert_eq!(
        CGImage::alpha_info(Some(&transparent)),
        CGImageAlphaInfo::PremultipliedLast
    );
}

#[test]
fn rejects_mismatched_pixel_buffers() {
    let size = DeviceSize {
        width: 2,
        height: 2,
    };
    assert!(create_cg_image(&[0_u8; 12], size, WindowBackground::Opaque).is_err());
    assert!(
        create_cg_image(
            &[],
            DeviceSize {
                width: 0,
                height: 2,
            },
            WindowBackground::Opaque
        )
        .is_err()
    );
}

#[test]
fn rgba_to_bgra_strided_permutes_with_padding() {
    let src = [
        10, 20, 30, 255, 40, 50, 60, 128, // row 0
        70, 80, 90, 200, 100, 110, 120, 64, // row 1
    ];
    let stride = 12;
    let mut dst = vec![0xAA_u8; stride * 2];
    #[allow(unsafe_code)]
    let used_vimage = unsafe { rgba_to_bgra_strided(&src, dst.as_mut_ptr(), 2, 2, stride) };
    assert!(used_vimage);
    assert_eq!(
        &dst[0..8],
        &[30, 20, 10, 255, 60, 50, 40, 128],
        "row 0 BGRA"
    );
    assert_eq!(&dst[8..12], &[0xAA; 4], "row 0 padding preserved");
    assert_eq!(
        &dst[12..20],
        &[90, 80, 70, 200, 120, 110, 100, 64],
        "row 1 BGRA"
    );
    assert_eq!(&dst[20..24], &[0xAA; 4], "row 1 padding preserved");
}
