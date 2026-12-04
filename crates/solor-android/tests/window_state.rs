//! Android window presentation transitions and observer lifetime.

#[path = "../src/window_state.rs"]
mod window_state;

use std::{cell::RefCell, rc::Rc};
use window_state::PresentationState;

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
