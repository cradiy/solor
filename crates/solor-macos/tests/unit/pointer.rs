use super::*;
use std::{cell::RefCell, rc::Rc, rc::Weak};

#[test]
fn pointer_lock_state_and_observers_track_lifecycle() {
    let revisit = Rc::new(Cell::new(false));
    let life = WindowLife::new(revisit.clone(), Weak::new(), false, Rc::new(|| {}));
    let handle = life.handle();

    assert!(!handle.is_pointer_locked());
    assert!(!life.wants_pointer_lock());

    let lock_events = Rc::new(RefCell::new(Vec::new()));
    let lock_clone = lock_events.clone();
    let _lock_sub = handle.observe_pointer_lock(move |active| {
        lock_clone.borrow_mut().push(active);
    });

    let deltas = Rc::new(RefCell::new(Vec::new()));
    let delta_clone = deltas.clone();
    let _delta_sub = handle.observe_relative_pointer(move |delta| {
        delta_clone.borrow_mut().push(delta);
    });

    handle.set_pointer_lock(true).unwrap();
    assert!(life.wants_pointer_lock());
    assert!(revisit.replace(false));

    life.confirm_pointer_locked(true);
    assert!(handle.is_pointer_locked());
    assert_eq!(*lock_events.borrow(), vec![true]);

    life.notify_relative_pointer([3.5, -2.0]);
    assert_eq!(*deltas.borrow(), vec![[3.5, -2.0]]);

    // Closing clears active lock state and notifies observers once.
    handle.close();
    assert!(!handle.is_pointer_locked());
    assert_eq!(*lock_events.borrow(), vec![true, false]);
    assert!(handle.set_pointer_lock(true).is_err());
    assert!(handle.with_window_handle(|_| ()).is_none());
}

#[test]
fn popup_window_rejects_pointer_lock() {
    let revisit = Rc::new(Cell::new(false));
    let popup = WindowLife::new_popup(revisit, Rc::new(|| {}));
    let handle = popup.handle();
    assert!(handle.set_pointer_lock(true).is_err());
    assert!(!handle.is_pointer_locked());
}
