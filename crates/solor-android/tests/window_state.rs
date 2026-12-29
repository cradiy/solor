//! Android window presentation transitions and observer lifetime.

#[path = "../src/window_state.rs"]
mod window_state;

use solor::{
    Rgba,
    layout::{Edges, Size},
    platform::{AppLifecycle, ColorScheme},
    px,
};
use std::{cell::RefCell, rc::Rc};
use window_state::{LifecycleState, PresentationState, from_android_argb, from_android_insets};

#[test]
fn color_scheme_is_readable_at_mount_and_updates_without_a_frame() {
    let state = PresentationState::default();
    state.update_color_scheme(Some(ColorScheme::Dark));
    assert_eq!(state.color_scheme(), Some(ColorScheme::Dark));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorded = seen.clone();
    let _subscription =
        state.observe_color_scheme(Box::new(move |scheme| recorded.borrow_mut().push(scheme)));
    state.update_color_scheme(Some(ColorScheme::Dark));
    assert!(seen.borrow().is_empty());
    state.update_color_scheme(Some(ColorScheme::Light));
    state.update_color_scheme(None);
    state.clear();
    state.update_color_scheme(Some(ColorScheme::Dark));
    assert_eq!(*seen.borrow(), [Some(ColorScheme::Light), None]);
}

#[test]
fn application_lifecycle_tracks_visibility_independently_of_window_activation() {
    let lifecycle = Rc::new(LifecycleState::new(AppLifecycle::Foreground));
    let presentation = PresentationState::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let values = seen.clone();
    let current = Rc::downgrade(&lifecycle);
    let subscription = lifecycle.observe(Box::new(move |phase| {
        assert_eq!(current.upgrade().unwrap().get(), phase);
        values.borrow_mut().push(phase);
    }));

    assert_eq!(lifecycle.get(), AppLifecycle::Foreground);
    presentation.set_active(true);
    presentation.publish();
    presentation.set_active(false);
    presentation.publish();
    assert_eq!(lifecycle.get(), AppLifecycle::Foreground);
    assert!(seen.borrow().is_empty());

    lifecycle.update(AppLifecycle::Background);
    lifecycle.update(AppLifecycle::Background);
    lifecycle.update(AppLifecycle::Foreground);
    assert_eq!(
        *seen.borrow(),
        [AppLifecycle::Background, AppLifecycle::Foreground]
    );

    drop(subscription);
    lifecycle.update(AppLifecycle::Background);
    assert_eq!(seen.borrow().len(), 2);
}

#[test]
fn retirement_releases_application_lifecycle_callbacks() {
    let lifecycle = LifecycleState::new(AppLifecycle::Foreground);
    let captured = Rc::new(());
    let lifetime = Rc::downgrade(&captured);
    let _subscription = lifecycle.observe(Box::new(move |_| {
        let _ = &captured;
        panic!("a retired listener must not receive another event");
    }));

    lifecycle.clear();
    assert!(lifetime.upgrade().is_none());
    lifecycle.update(AppLifecycle::Background);
}

#[test]
fn observes_confirmed_activation_once_per_event_loop_turn() {
    let state = PresentationState::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let observer = seen.clone();
    let subscription = state.observe(Box::new(move |state| observer.borrow_mut().push(state)));

    assert!(state.set_active(true));
    assert!(state.get().active);
    assert!(state.set_active(false));
    state.publish();
    assert!(seen.borrow().is_empty());

    assert!(state.set_active(true));
    state.publish();
    assert!(!state.set_active(true));
    state.publish();
    assert!(state.set_active(false));
    state.publish();
    assert_eq!(
        seen.borrow()
            .iter()
            .map(|state| state.active)
            .collect::<Vec<_>>(),
        [true, false],
    );

    drop(subscription);
    state.set_active(true);
    state.publish();
    assert_eq!(seen.borrow().len(), 2);
}

#[test]
fn clearing_observers_removes_callbacks_waiting_for_delivery() {
    let state = Rc::new(PresentationState::default());
    let owner = Rc::downgrade(&state);
    let _closing = state.observe(Box::new(move |_| owner.upgrade().unwrap().clear()));
    let captured = Rc::new(());
    let weak = Rc::downgrade(&captured);
    let _later = state.observe(Box::new(move |_| {
        let _ = &captured;
        panic!("an observer removed during delivery must be skipped");
    }));

    state.set_active(true);
    state.publish();
    assert!(weak.upgrade().is_none());
}

#[test]
fn fullscreen_confirmation_and_focus_share_one_state_without_repeated_notifications() {
    let state = PresentationState::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let observer = seen.clone();
    let _subscription = state.observe(Box::new(move |state| {
        observer.borrow_mut().push((state.active, state.fullscreen));
    }));

    state.set_active(true);
    assert!(state.set_fullscreen(true));
    state.publish();

    assert!(!state.set_fullscreen(true));
    state.publish();

    state.set_active(false);
    state.publish();
    assert!(state.get().fullscreen);

    assert!(state.set_fullscreen(false));
    state.publish();

    assert_eq!(
        *seen.borrow(),
        [(true, true), (false, true), (false, false)]
    );
}

#[test]
fn insets_are_logical_and_only_unconsumed_occlusion_needs_padding() -> anyhow::Result<()> {
    let mut insets = from_android_insets([10, 20, 30, 40, 0, 0, 0, 500, 10, 20, 30, 500], 2.5)?;
    assert_eq!(
        insets.safe_area,
        Edges {
            left: px(4.0),
            top: px(8.0),
            right: px(12.0),
            bottom: px(16.0)
        }
    );
    assert_eq!(insets.ime.bottom, px(200.0));
    assert_eq!(insets.effective(), Edges::default());

    let state = PresentationState::default();
    let surface = Size {
        width: px(360.0),
        height: px(720.0),
    };
    state.set_insets(insets);
    assert_eq!(state.viewport(surface).height, px(536.0));
    state.set_insets(solor::platform::WindowInsets {
        consumed: Edges::default(),
        ..insets
    });
    assert_eq!(state.viewport(surface), surface);

    insets.consumed = Edges {
        left: px(2.0),
        top: px(9.0),
        right: px(4.0),
        bottom: px(160.0),
    };
    assert_eq!(
        insets.effective(),
        Edges {
            left: px(2.0),
            top: px(0.0),
            right: px(8.0),
            bottom: px(40.0)
        }
    );
    assert!(from_android_insets([0; 12], 0.0).is_err());
    Ok(())
}

#[test]
fn inset_observers_receive_latest_host_geometry_and_skip_unchanged_reports() -> anyhow::Result<()> {
    let state = PresentationState::default();
    let closed = from_android_insets([0, 48, 0, 32, 0, 0, 0, 0, 0, 48, 0, 32], 2.0)?;
    let open = from_android_insets([0, 48, 0, 32, 0, 0, 0, 600, 0, 48, 0, 600], 2.0)?;
    assert_eq!(state.insets(), None);
    state.set_insets(closed);
    state.publish();
    assert_eq!(state.insets(), Some(closed));

    let seen = Rc::new(RefCell::new(Vec::new()));
    let observer = seen.clone();
    let subscription =
        state.observe_insets(Box::new(move |insets| observer.borrow_mut().push(insets)));
    state.set_insets(open);
    state.set_insets(closed);
    state.publish();
    assert!(seen.borrow().is_empty());

    state.set_insets(open);
    state.publish();
    state.set_active(true);
    state.publish();
    assert_eq!(*seen.borrow(), [open]);

    drop(subscription);
    state.set_insets(closed);
    state.publish();
    assert_eq!(*seen.borrow(), [open]);
    Ok(())
}

#[test]
fn reduced_motion_is_readable_at_mount_and_observers_receive_only_new_values() {
    let state = PresentationState::default();
    state.set_animation_scale(0.0);
    state.publish();
    assert!(state.prefers_reduced_motion());

    let seen = Rc::new(RefCell::new(Vec::new()));
    let observer = seen.clone();
    let _subscription = state.observe_reduced_motion(Box::new(move |reduced| {
        observer.borrow_mut().push(reduced);
    }));

    let scales = Rc::new(RefCell::new(Vec::new()));
    let recorded = scales.clone();
    let _scales =
        state.observe_animation_scale(Box::new(move |scale| recorded.borrow_mut().push(scale)));
    state.set_animation_scale(1.0);
    state.set_animation_scale(0.0);
    state.set_active(true);
    state.publish();
    assert!(seen.borrow().is_empty());

    state.set_animation_scale(1.0);
    assert!(!state.prefers_reduced_motion());
    state.publish();
    state.publish();
    state.set_animation_scale(0.5);
    state.publish();
    assert_eq!(*scales.borrow(), [1.0, 0.5]);
    assert_eq!(*seen.borrow(), [false]);

    state.set_animation_scale(0.0);
    state.clear();
    state.publish();
    assert_eq!(*seen.borrow(), [false]);
}

#[test]
fn accent_color_decodes_android_argb_and_notifies_observers() {
    assert_eq!(from_android_argb(0), None);
    let purple = from_android_argb(0xff6750a4_u32 as i32);
    assert_eq!(purple, Some(Rgba::new(0x67, 0x50, 0xa4, 0xff)));

    let state = PresentationState::default();
    state.update_accent_color(purple);
    assert_eq!(state.accent_color(), purple);

    let seen = Rc::new(RefCell::new(Vec::new()));
    let recorded = seen.clone();
    let _sub = state.observe_accent_color(Box::new(move |color| recorded.borrow_mut().push(color)));

    // Identical updates are deduplicated.
    state.update_accent_color(purple);
    assert!(seen.borrow().is_empty());

    let teal = Some(Rgba::new(0x00, 0x6a, 0x6a, 0xff));
    state.update_accent_color(teal);
    state.update_accent_color(None);
    state.clear();
    state.update_accent_color(purple);
    assert_eq!(*seen.borrow(), [teal, None]);
}
