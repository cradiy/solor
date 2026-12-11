use super::*;
use std::collections::VecDeque;

#[test]
fn srgb_accent_color_validates_portal_bounds_and_rounds() {
    assert_eq!(
        srgb_accent_color((0.0, 0.5, 1.0)),
        Some(Rgba::new(0, 128, 255, 255))
    );
    assert_eq!(
        srgb_accent_color((0.4, 0.3137255, 0.6431373)),
        Some(Rgba::new(102, 80, 164, 255))
    );
    // XDG Desktop Portal spec: values outside [0.0, 1.0] mean unset.
    assert_eq!(srgb_accent_color((-0.01, 0.5, 0.5)), None);
    assert_eq!(srgb_accent_color((0.5, 1.01, 0.5)), None);
    assert_eq!(srgb_accent_color((f64::NAN, 0.5, 0.5)), None);
    assert_eq!(srgb_accent_color((0.5, f64::INFINITY, 0.5)), None);
}

#[test]
fn read_all_decodes_struct_variants_and_rejects_malformed_values() {
    let mut values = PropMap::new();
    values.insert(REDUCED_MOTION.into(), Variant(Box::new(1_u32)));
    values.insert(COLOR_SCHEME.into(), Variant(Box::new(1_u32)));
    let mut wire_struct: VecDeque<Box<dyn RefArg>> = VecDeque::new();
    wire_struct.push_back(Box::new(0.2_f64));
    wire_struct.push_back(Box::new(0.4_f64));
    wire_struct.push_back(Box::new(0.8_f64));
    values.insert(ACCENT_COLOR.into(), Variant(Box::new(wire_struct)));

    let mut prefs = Preferences::default();
    apply_read_all(&mut prefs, &values);
    assert!(prefs.reduced_motion);
    assert_eq!(prefs.color_scheme, Some(ColorScheme::Dark));
    assert_eq!(prefs.accent_color, Some(Rgba::new(51, 102, 204, 255)));

    // Tuple RefArg variant also decodes identically.
    values.insert(
        ACCENT_COLOR.into(),
        Variant(Box::new((1.0_f64, 0.0_f64, 0.5_f64))),
    );
    apply_read_all(&mut prefs, &values);
    assert_eq!(prefs.accent_color, Some(Rgba::new(255, 0, 128, 255)));

    // Non-double structs or wrong arity are ignored as None.
    values.insert(
        ACCENT_COLOR.into(),
        Variant(Box::new((1_u32, 0_u32, 1_u32))),
    );
    apply_read_all(&mut prefs, &values);
    assert_eq!(prefs.accent_color, None);

    values.insert(ACCENT_COLOR.into(), Variant(Box::new((0.5_f64, 0.5_f64))));
    apply_read_all(&mut prefs, &values);
    assert_eq!(prefs.accent_color, None);
}

#[test]
fn setting_changed_signal_decodes_mixed_u32_and_accent_color_payloads() {
    let mut prefs = Preferences::default();

    let accent_msg = Message::new_signal(OBJECT, INTERFACE, "SettingChanged")
        .expect("signal")
        .append3(
            APPEARANCE,
            ACCENT_COLOR,
            Variant((0.1_f64, 0.6_f64, 0.9_f64)),
        );
    apply_setting_changed(&mut prefs, &accent_msg);
    assert_eq!(prefs.accent_color, Some(Rgba::new(26, 153, 230, 255)));

    let scheme_msg = Message::new_signal(OBJECT, INTERFACE, "SettingChanged")
        .expect("signal")
        .append3(APPEARANCE, COLOR_SCHEME, Variant(2_u32));
    apply_setting_changed(&mut prefs, &scheme_msg);
    assert_eq!(prefs.color_scheme, Some(ColorScheme::Light));

    let motion_msg = Message::new_signal(OBJECT, INTERFACE, "SettingChanged")
        .expect("signal")
        .append3(APPEARANCE, REDUCED_MOTION, Variant(1_u32));
    apply_setting_changed(&mut prefs, &motion_msg);
    assert!(prefs.reduced_motion);

    // Out-of-range accent clears back to None without touching other fields.
    let clear_msg = Message::new_signal(OBJECT, INTERFACE, "SettingChanged")
        .expect("signal")
        .append3(
            APPEARANCE,
            ACCENT_COLOR,
            Variant((2.0_f64, 0.0_f64, 0.0_f64)),
        );
    apply_setting_changed(&mut prefs, &clear_msg);
    assert_eq!(prefs.accent_color, None);
    assert_eq!(prefs.color_scheme, Some(ColorScheme::Light));
    assert!(prefs.reduced_motion);
}
