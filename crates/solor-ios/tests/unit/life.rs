use super::*;
use crate::insets::window_insets_from_safe_area;
use std::cell::Cell;

#[test]
fn deduplicates_insets_scheme_motion_and_tracks_frame_stats() {
    let wakes = Rc::new(Cell::new(0u32));
    let wakes_cb = wakes.clone();
    let life = WindowLife::new(Rc::new(move || wakes_cb.set(wakes_cb.get() + 1)));

    assert!(life.is_open());
    assert_eq!(life.title_bar_controls(), TitleBarControls::None);

    let inset_updates = Rc::new(Cell::new(0u32));
    let inset_cb = inset_updates.clone();
    let _sub_insets = life.observe_insets(Box::new(move |_| inset_cb.set(inset_cb.get() + 1)));

    let insets = window_insets_from_safe_area(59.0, 0.0, 34.0, 0.0);
    assert!(life.set_insets(insets));
    assert!(!life.set_insets(insets));
    assert_eq!(inset_updates.get(), 1);
    assert_eq!(life.insets(), Some(insets));

    let scheme_updates = Rc::new(Cell::new(0u32));
    let scheme_cb = scheme_updates.clone();
    let _sub_scheme =
        life.observe_color_scheme(Box::new(move |_| scheme_cb.set(scheme_cb.get() + 1)));
    assert!(life.set_color_scheme(Some(ColorScheme::Dark)));
    assert!(!life.set_color_scheme(Some(ColorScheme::Dark)));
    assert_eq!(scheme_updates.get(), 1);
    assert_eq!(life.color_scheme(), Some(ColorScheme::Dark));

    let motion_updates = Rc::new(Cell::new(0u32));
    let motion_cb = motion_updates.clone();
    let _sub_motion =
        life.observe_reduced_motion(Box::new(move |_| motion_cb.set(motion_cb.get() + 1)));
    assert!(life.set_reduced_motion(true));
    assert!(!life.set_reduced_motion(true));
    assert_eq!(motion_updates.get(), 1);
    assert!(life.prefers_reduced_motion());

    life.request_redraw();
    assert_eq!(wakes.get(), 1);
    life.set_drawing(true);
    life.request_redraw();
    assert_eq!(wakes.get(), 1);
    life.set_drawing(false);
    assert!(life.take_redraw_requested());
    assert!(!life.take_redraw_requested());

    life.record_rendered();
    life.record_rendered();
    life.record_submitted();
    let stats = life.frame_stats().expect("frame stats");
    assert_eq!(stats.rendered, 2);
    assert_eq!(stats.submitted, 1);

    // IME insets persist across safe-area refreshes.
    assert!(life.set_ime_bottom(300.0));
    assert_eq!(life.insets().unwrap().ime.bottom, solor::px(300.0));
    assert!(life.set_insets(window_insets_from_safe_area(47.0, 0.0, 34.0, 0.0)));
    assert_eq!(life.insets().unwrap().safe_area.top, solor::px(47.0));
    assert_eq!(life.insets().unwrap().ime.bottom, solor::px(300.0));

    // System bar, screen orientation, and soft keyboard requests set dirty flags and wake.
    let bar = SystemBarAppearance {
        status: solor::platform::SystemBarStyle::Light,
        navigation: solor::platform::SystemBarStyle::Automatic,
    };
    life.set_system_bar_appearance(bar).expect("set bar");
    assert_eq!(life.system_bar_appearance(), bar);
    assert!(life.take_system_bar_dirty());
    assert!(!life.take_system_bar_dirty());

    life.set_screen_orientation(ScreenOrientation::Landscape)
        .expect("set orientation");
    assert_eq!(life.screen_orientation(), ScreenOrientation::Landscape);
    assert!(life.take_orientation_dirty());

    life.set_soft_keyboard_visible(true).expect("show keyboard");
    assert_eq!(life.take_soft_keyboard_request(), Some(true));
    assert_eq!(life.take_soft_keyboard_request(), None);

    life.close();
    assert!(!life.is_open());
    assert_eq!(life.insets(), None);
}
