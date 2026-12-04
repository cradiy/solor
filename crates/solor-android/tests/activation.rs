//! Android window activation transitions and observer lifetime.

#[path = "../src/activation.rs"]
mod activation;

use activation::Activation;
use std::{cell::RefCell, rc::Rc};

#[test]
fn observes_confirmed_activation_once_per_event_loop_turn() {
    let activation = Activation::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let observer = seen.clone();
    let subscription = activation.observe(Box::new(move |state| observer.borrow_mut().push(state)));

    assert!(activation.set(true));
    assert!(activation.state().active);
    assert!(activation.set(false));
    activation.publish();
    assert!(seen.borrow().is_empty());

    assert!(activation.set(true));
    activation.publish();
    assert!(!activation.set(true));
    activation.publish();
    assert!(activation.set(false));
    activation.publish();
    assert_eq!(
        seen.borrow()
            .iter()
            .map(|state| state.active)
            .collect::<Vec<_>>(),
        [true, false],
    );

    drop(subscription);
    activation.set(true);
    activation.publish();
    assert_eq!(seen.borrow().len(), 2);
}

#[test]
fn clearing_observers_removes_callbacks_waiting_for_delivery() {
    let activation = Rc::new(Activation::default());
    let owner = Rc::downgrade(&activation);
    let _closing = activation.observe(Box::new(move |_| owner.upgrade().unwrap().clear()));
    let captured = Rc::new(());
    let weak = Rc::downgrade(&captured);
    let _later = activation.observe(Box::new(move |_| {
        let _ = &captured;
        panic!("an observer removed during delivery must be skipped");
    }));

    activation.set(true);
    activation.publish();
    assert!(weak.upgrade().is_none());
}
