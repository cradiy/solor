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

    life.close();
    assert!(!life.is_open());
    assert_eq!(life.insets(), None);
}
