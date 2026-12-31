use super::*;
use anyhow::anyhow;
use solor::Ui;

#[test]
fn restores_once_preserves_unclaimed_and_collects_live_providers() {
    let mut store = SavedStateStore::default();
    let mut initial = HashMap::new();
    initial.insert("route".to_owned(), b"settings".to_vec());
    initial.insert("scroll".to_owned(), b"420".to_vec());
    store.load_restored(initial);

    // One-shot consumption for claimed key.
    assert_eq!(store.take("route"), Some(b"settings".to_vec()));
    assert_eq!(store.take("route"), None);

    // Duplicate registration is rejected.
    store
        .register(Rc::from("route"), Rc::new(|_| Ok(b"detail/7".to_vec())))
        .expect("register route");
    assert!(
        store
            .register(Rc::from("route"), Rc::new(|_| Ok(Vec::new())))
            .is_err()
    );

    // Failing provider does not abort other entries.
    store
        .register(Rc::from("broken"), Rc::new(|_| Err(anyhow!("boom"))))
        .expect("register broken");

    let mut ui = Ui::new();
    let cx = ui.context();
    let snapshot = store.collect(&cx);
    assert_eq!(
        snapshot.get("route").map(Vec::as_slice),
        Some(&b"detail/7"[..])
    );
    // Unclaimed key survives into the next restoration snapshot.
    assert_eq!(snapshot.get("scroll").map(Vec::as_slice), Some(&b"420"[..]));
    assert!(!snapshot.contains_key("broken"));

    store.unregister("route");
    let snapshot_after = store.collect(&cx);
    assert!(!snapshot_after.contains_key("route"));
    assert_eq!(
        snapshot_after.get("scroll").map(Vec::as_slice),
        Some(&b"420"[..])
    );
}

#[test]
fn thread_local_take_and_subscription_drop_work() {
    STORE.with(|s| {
        let mut init = HashMap::new();
        init.insert("tab".to_owned(), b"home".to_vec());
        s.borrow_mut().load_restored(init);
    });
    assert_eq!(take_saved_state("tab").unwrap(), Some(b"home".to_vec()));
    assert_eq!(take_saved_state("tab").unwrap(), None);

    let sub = on_save_state("tab", |_| Ok(b"profile".to_vec())).expect("register");
    assert!(on_save_state("tab", |_| Ok(Vec::new())).is_err());
    drop(sub);

    // Re-registering after subscription drop succeeds.
    let sub2 = on_save_state("tab", |_| Ok(b"search".to_vec())).expect("re-register");
    drop(sub2);
}
