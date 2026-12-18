use super::super::super::MediaSession;
use super::*;
use mpris_server::LocalRootInterface;
use std::{
    future::Future,
    pin::pin,
    rc::Rc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    task::{Context, Poll, Waker},
};

fn poll_ready<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(val) => val,
        Poll::Pending => panic!("MPRIS root interface future unexpectedly pended"),
    }
}

#[test]
fn desktop_entry_and_raise_default_to_empty_and_disabled() {
    let session = MediaSession::new("solor.test", "Solor Test");
    assert_eq!(session.desktop_entry, None);
    assert!(session.on_raise.is_none());

    let desktop = Desktop::new(
        session.name,
        session.desktop_entry.unwrap_or_default(),
        session.on_raise,
        session.clock,
        |_| Ok(()),
        |_| true,
    );
    assert_eq!(poll_ready(desktop.identity()).unwrap(), "Solor Test");
    assert_eq!(poll_ready(desktop.desktop_entry()).unwrap(), "");
    assert!(!poll_ready(desktop.can_raise()).unwrap());
    poll_ready(desktop.raise()).unwrap();
}

#[test]
fn desktop_entry_normalizes_suffix_and_raise_invokes_handler() {
    let count = Rc::new(AtomicUsize::new(0));
    let fail = Rc::new(AtomicBool::new(false));
    let session = MediaSession::new("solor.player", "Solor Player")
        .with_desktop_entry("dev.example.player.desktop")
        .with_raise({
            let count = count.clone();
            let fail = fail.clone();
            move || {
                count.fetch_add(1, Ordering::Relaxed);
                if fail.load(Ordering::Relaxed) {
                    anyhow::bail!("cannot raise window");
                }
                Ok(())
            }
        });

    assert_eq!(session.desktop_entry.as_deref(), Some("dev.example.player"));

    let desktop = Desktop::new(
        session.name,
        session.desktop_entry.unwrap_or_default(),
        session.on_raise,
        session.clock,
        |_| Ok(()),
        |_| true,
    );
    assert_eq!(
        poll_ready(desktop.desktop_entry()).unwrap(),
        "dev.example.player"
    );
    assert!(poll_ready(desktop.can_raise()).unwrap());

    poll_ready(desktop.raise()).unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 1);

    fail.store(true, Ordering::Relaxed);
    let err = poll_ready(desktop.raise()).unwrap_err();
    assert!(matches!(err, fdo::Error::Failed(msg) if msg.contains("cannot raise window")));
    assert_eq!(count.load(Ordering::Relaxed), 2);
}

#[test]
fn empty_or_extension_only_desktop_entry_normalizes_to_none() {
    assert_eq!(
        MediaSession::new("a", "A")
            .with_desktop_entry("")
            .desktop_entry,
        None
    );
    assert_eq!(
        MediaSession::new("a", "A")
            .with_desktop_entry("   .desktop")
            .desktop_entry,
        None
    );
    assert_eq!(
        MediaSession::new("a", "A")
            .with_desktop_entry("org.solor.App")
            .desktop_entry
            .as_deref(),
        Some("org.solor.App")
    );
}
