use super::*;
use solor::ImageAsset;

#[test]
fn select_tray_icon_prefers_retina_target_or_closest_variant() {
    let icon_16 = ImageAsset::from_rgba8(16, 16, vec![255; 16 * 16 * 4]).unwrap();
    let icon_32 = ImageAsset::from_rgba8(32, 32, vec![255; 32 * 32 * 4]).unwrap();
    let icon_64 = ImageAsset::from_rgba8(64, 64, vec![255; 64 * 64 * 4]).unwrap();

    let variants = [icon_16.clone(), icon_32, icon_64];
    let (chosen, size) = select_tray_icon(&variants).unwrap();
    assert_eq!(chosen.dimensions().width, 64);
    assert_eq!(size, NSSize::new(18.0, 18.0));

    let single = [icon_16];
    let (small, small_size) = select_tray_icon(&single).unwrap();
    assert_eq!(small.dimensions().width, 16);
    assert_eq!(small_size, NSSize::new(16.0, 16.0));
}

#[test]
fn select_tray_icon_rejects_empty_list() {
    assert!(select_tray_icon(&[]).is_err());
}
