use super::{DEFAULT_CPU_PIXEL_BUDGET, Surface};
use solor::raster::{DeviceSize, RasterScale};

#[test]
fn surface_byte_len_accepts_retina_5k_and_rejects_out_of_range_extents() {
    let four_k = DeviceSize {
        width: 3840,
        height: 2160,
    };
    assert_eq!(
        Surface::byte_len(four_k, RasterScale(2.0), Some(DEFAULT_CPU_PIXEL_BUDGET)).unwrap(),
        3840 * 2160 * 4
    );

    let five_k = DeviceSize {
        width: 5120,
        height: 2880,
    };
    assert_eq!(
        Surface::byte_len(five_k, RasterScale(2.0), Some(DEFAULT_CPU_PIXEL_BUDGET)).unwrap(),
        5120 * 2880 * 4
    );

    assert!(
        Surface::byte_len(
            DeviceSize {
                width: 0,
                height: 100
            },
            RasterScale::ONE,
            Some(DEFAULT_CPU_PIXEL_BUDGET),
        )
        .is_err()
    );
    assert!(
        Surface::byte_len(
            DeviceSize {
                width: (DEFAULT_CPU_PIXEL_BUDGET as u32) + 1,
                height: 1,
            },
            RasterScale::ONE,
            Some(DEFAULT_CPU_PIXEL_BUDGET),
        )
        .is_err()
    );
    let large = DeviceSize {
        width: 7680,
        height: 4320,
    };
    assert_eq!(
        Surface::byte_len(large, RasterScale::ONE, None).unwrap(),
        7680 * 4320 * 4
    );
    let overflow = DeviceSize {
        width: u32::MAX,
        height: u32::MAX,
    };
    assert!(Surface::byte_len(overflow, RasterScale::ONE, None).is_err());
}
