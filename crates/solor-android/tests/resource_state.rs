//! Delivery and lifetime of Android memory and thermal events.

#[path = "../src/resource_state.rs"]
mod resource_state;

use resource_state::ResourceState;
use solor::platform::{MemoryTrimLevel, ThermalState};
use std::{cell::RefCell, rc::Rc};

#[test]
fn memory_requests_keep_their_meaning_and_repeat_when_the_system_reissues_them() {
    let resources = ResourceState::default();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let values = seen.clone();
    let subscription = resources.observe_memory_trim(Box::new(move |level| {
        values.borrow_mut().push(level);
    }));

    for level in [0, 20, 40, 40, 60, 10, 15, 80] {
        resources.trim_memory(level);
    }

    assert_eq!(
        *seen.borrow(),
        [
            MemoryTrimLevel::UiHidden,
            MemoryTrimLevel::Background,
            MemoryTrimLevel::Background,
            MemoryTrimLevel::Moderate,
            MemoryTrimLevel::Moderate,
            MemoryTrimLevel::Critical,
            MemoryTrimLevel::Critical,
        ]
    );
    drop(subscription);
    resources.trim_memory(40);
    assert_eq!(seen.borrow().len(), 7);
}

#[test]
fn thermal_status_reports_available_state_and_notifies_only_severity_changes() {
    let resources = ResourceState::default();
    resources.update_thermal(-1);
    assert_eq!(resources.thermal(), None);

    resources.update_thermal(0);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let values = seen.clone();
    let _subscription = resources.observe_thermal(Box::new(move |state| {
        values.borrow_mut().push(state);
    }));
    assert_eq!(resources.thermal(), Some(ThermalState::Nominal));
    assert!(seen.borrow().is_empty());

    for status in [0, 1, 2, 3, 4, 5, 6, 0] {
        resources.update_thermal(status);
    }

    assert_eq!(
        *seen.borrow(),
        [
            ThermalState::Fair,
            ThermalState::Serious,
            ThermalState::Critical,
            ThermalState::Nominal
        ]
    );
}

#[test]
fn closing_clears_both_resource_subscriptions() {
    let resources = ResourceState::default();
    let captured = Rc::new(());
    let weak = Rc::downgrade(&captured);
    let target = captured.clone();
    let _trim = resources.observe_memory_trim(Box::new(move |_| {
        let _ = &target;
        panic!("a closed memory subscription must not run");
    }));
    let _thermal = resources.observe_thermal(Box::new(move |_| {
        let _ = &captured;
        panic!("a closed thermal subscription must not run");
    }));

    resources.clear();
    assert!(weak.upgrade().is_none());
    resources.trim_memory(20);
    resources.update_thermal(3);
}
