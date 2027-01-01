use super::HostSlot;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FakeHost {
    view_controller_id: usize,
    view_id: usize,
}

struct FakeRuntime {
    ticks: usize,
}

#[test]
fn host_lookup_succeeds_reentrantly_while_runtime_is_mutably_borrowed() {
    let slot: HostSlot<FakeRuntime, Rc<FakeHost>> = HostSlot::new();
    assert!(slot.host().is_none());
    assert!(!slot.is_runtime_borrowed());

    let host = Rc::new(FakeHost {
        view_controller_id: 101,
        view_id: 202,
    });
    slot.install(FakeRuntime { ticks: 0 }, Rc::clone(&host));
    assert_eq!(slot.host(), Some(Rc::clone(&host)));
    assert!(!slot.is_runtime_borrowed());

    // Simulate `tick_runtime` holding `&mut IosRuntime` during `window.poll_tasks(&waker)` while
    // a spawned foreground task calls `active_view_controller_and_view()`.
    let reentrant_host = slot
        .with_runtime(|rt| {
            rt.ticks += 1;
            assert!(slot.is_runtime_borrowed());
            // Nested `with_runtime` fails gracefully with `None` instead of panicking,
            // while `slot.host()` succeeds without borrow conflict!
            assert!(slot.with_runtime(|_| ()).is_none());
            slot.host()
        })
        .expect("outer with_runtime succeeded");

    assert_eq!(reentrant_host, Some(host));
    assert!(!slot.is_runtime_borrowed());
    assert_eq!(slot.with_runtime(|rt| rt.ticks), Some(1));

    slot.clear();
    assert!(slot.host().is_none());
    assert!(slot.with_runtime(|_| ()).is_none());
}
