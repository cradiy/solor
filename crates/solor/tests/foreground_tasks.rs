//! Foreground task wake, cancellation, and dispatch fairness.
use solor::{
    Styled, Ui, component, div,
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
};
use std::{
    cell::Cell,
    future::poll_fn,
    rc::Rc,
    sync::{Arc, mpsc},
    task::{Poll, Wake, Waker},
    thread,
    time::Duration,
};

struct Host(mpsc::Sender<()>);

impl Wake for Host {
    fn wake(self: Arc<Self>) {
        self.0.send(()).unwrap();
    }
}

#[test]
fn foreign_wake_resumes_local_state_on_the_owner_thread() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(0);
    let owner = thread::current().id();
    let local = Rc::new(41);
    let (send, receive) = mpsc::channel::<Waker>();
    let mut first = true;
    ui.context().spawn(async move |cx| {
        poll_fn(|poll| {
            if std::mem::take(&mut first) {
                send.send(poll.waker().clone()).unwrap();
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
        assert_eq!(thread::current().id(), owner);
        let sum = cx.read(value, |current| *local + *current)?;
        cx.set(value, sum)
    });
    let (host, wakes) = mpsc::channel();
    let waker = Waker::from(Arc::new(Host(host)));
    ui.poll_tasks(&waker)?;
    assert_eq!(*ui.context().read(value)?, 0);
    ui.context().set(value, 1)?;
    wakes.try_iter().for_each(drop);
    thread::spawn(move || receive.recv().unwrap().wake())
        .join()
        .unwrap();
    wakes.recv_timeout(Duration::from_secs(2))?;
    ui.poll_tasks(&waker)?;
    assert_eq!(*ui.context().read(value)?, 42);
    Ok(())
}

#[test]
fn unmount_cancels_even_a_task_already_in_the_ready_queue() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let (send, receive) = mpsc::channel::<Waker>();
    let held = Rc::new(());
    let weak = Rc::downgrade(&held);
    let polls = Rc::new(Cell::new(0));
    let seen = polls.clone();
    let view = ui.mount(component(move |cx| {
        cx.spawn(async move |_| {
            poll_fn(|poll| {
                seen.set(seen.get() + 1);
                send.send(poll.waker().clone()).unwrap();
                Poll::<()>::Pending
            })
            .await;
            drop(held);
            Ok(())
        });
        div()
    }))?;
    ui.poll_tasks(Waker::noop())?;
    let late = receive.recv()?;
    late.wake_by_ref();
    ui.unmount(view)?;
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(polls.get(), 1);
    assert!(weak.upgrade().is_none());
    drop(ui);
    thread::spawn(move || late.wake()).join().unwrap();
    Ok(())
}

#[test]
fn a_self_waking_task_yields_to_the_host() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let polls = Rc::new(Cell::new(0));
    let done = Rc::new(Cell::new(false));
    let (seen, stop) = (polls.clone(), done.clone());
    ui.context().spawn(async move |_| {
        poll_fn(|cx| {
            seen.set(seen.get() + 1);
            if stop.get() {
                Poll::Ready(())
            } else {
                assert!(seen.get() < 1000, "foreground dispatch did not yield");
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        })
        .await;
        Ok(())
    });
    let (host, wakes) = mpsc::channel();
    let host = Waker::from(Arc::new(Host(host)));
    ui.poll_tasks(&host)?;
    let first = polls.get();
    assert_eq!(first, 1);
    wakes.recv_timeout(Duration::from_secs(2))?;
    done.set(true);
    ui.poll_tasks(&host)?;
    assert_eq!(polls.get(), first + 1);
    Ok(())
}

#[test]
fn closing_the_ui_drops_local_futures_while_another_thread_can_wake_them() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let (send, receive) = mpsc::channel();
    let held = Rc::new(());
    let weak = Rc::downgrade(&held);
    ui.mount(component(move |cx| {
        cx.spawn(async move |_| {
            poll_fn(|cx| {
                send.send(cx.waker().clone()).unwrap();
                Poll::<()>::Pending
            })
            .await;
            drop(held);
            Ok(())
        });
        div()
    }))?;
    ui.poll_tasks(Waker::noop())?;
    let wake = receive.recv()?;
    let racing = wake.clone();
    thread::scope(|scope| {
        scope.spawn(move || {
            for _ in 0..128 {
                racing.wake_by_ref();
            }
        });
        drop(ui);
    });
    assert!(weak.upgrade().is_none());
    thread::spawn(move || wake.wake()).join().unwrap();
    Ok(())
}

#[test]
fn spawning_after_idle_wakes_the_host_until_the_backlog_is_drained() -> anyhow::Result<()> {
    let (notify, wakes) = mpsc::channel();
    let waker = Waker::from(Arc::new(Host(notify)));
    let mut ui = Ui::new();
    ui.poll_tasks(&waker)?;
    let finished = Rc::new(Cell::new(0));
    for _ in 0..97 {
        let finished = finished.clone();
        ui.context().spawn(async move |_| {
            finished.set(finished.get() + 1);
            Ok(())
        });
    }

    wakes.recv_timeout(Duration::from_secs(2))?;
    ui.poll_tasks(&waker)?;
    assert!((1..97).contains(&finished.get()));
    while finished.get() < 97 {
        wakes.recv_timeout(Duration::from_secs(2))?;
        ui.poll_tasks(&waker)?;
    }
    Ok(())
}

#[test]
fn detached_task_survives_element_and_view_unmount_and_cancels_on_ui_drop() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let show_modal = ui.context().signal(true);
    let detached_completed = ui.context().signal(false);
    let scoped_ran = Rc::new(Cell::new(false));
    let scoped_seen = scoped_ran.clone();

    let view = ui.mount(component(move |_| {
        let scoped_seen = scoped_seen.clone();
        div()
            .w(px(100.0))
            .h(px(100.0))
            .child_when(show_modal, move || {
                let scoped_seen = scoped_seen.clone();
                div().w(px(80.0)).h(px(40.0)).on_click(move |cx| {
                    cx.set(show_modal, false)?;
                    let scoped_flag = scoped_seen.clone();
                    cx.spawn(async move |_| {
                        scoped_flag.set(true);
                        Ok(())
                    });
                    cx.spawn(async move |cx| cx.set(detached_completed, true))
                        .detach();
                    Ok(())
                })
            })
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)?;

    let sample = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin {
            x: px(10.0),
            y: px(10.0),
        },
        modifiers: Default::default(),
    };
    ui.dispatch_pointer(view, Down(sample, Primary))?;
    ui.dispatch_pointer(view, Up(sample, Primary))?;

    // Unmount the modal button before polling ready tasks.
    ui.flush()?;
    ui.poll_tasks(Waker::noop())?;
    assert!(!scoped_ran.get());
    assert!(*ui.context().read(detached_completed)?);

    // A detached task started from a mounted component also survives unmounting
    // the entire view, and still drops cleanly when the Ui is dropped.
    let (send, receive) = mpsc::channel::<Waker>();
    let held = Rc::new(());
    let weak = Rc::downgrade(&held);
    let after_unmount = ui.context().signal(false);
    let second = ui.mount(component(move |cx| {
        cx.spawn(async move |cx| {
            let mut first = true;
            poll_fn(|poll| {
                if std::mem::take(&mut first) {
                    send.send(poll.waker().clone()).unwrap();
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
            .await;
            cx.set(after_unmount, true)?;
            poll_fn(|_| Poll::<()>::Pending).await;
            drop(held);
            Ok(())
        })
        .detach();
        div()
    }))?;
    ui.poll_tasks(Waker::noop())?;
    let waker = receive.recv()?;
    ui.unmount(second)?;
    waker.wake();
    ui.poll_tasks(Waker::noop())?;
    assert!(*ui.context().read(after_unmount)?);
    assert!(weak.upgrade().is_some());

    drop(ui);
    assert!(weak.upgrade().is_none());
    Ok(())
}

#[test]
fn task_handle_cancel_stops_unpolled_and_pending_tasks() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let polled_unpolled = Rc::new(Cell::new(false));
    let unpolled_seen = polled_unpolled.clone();
    let held_unpolled = Rc::new(());
    let weak_unpolled = Rc::downgrade(&held_unpolled);

    let pending_held = Rc::new(());
    let weak_pending = Rc::downgrade(&pending_held);
    let (send, receive) = mpsc::channel::<Waker>();
    let pending_handle = Rc::new(std::cell::RefCell::new(None));
    let pending_slot = pending_handle.clone();

    let _view = ui.mount(component(move |cx| {
        let unpolled_seen = unpolled_seen.clone();
        let held_unpolled = held_unpolled.clone();
        cx.spawn(async move |_| {
            unpolled_seen.set(true);
            drop(held_unpolled);
            Ok(())
        })
        .cancel();

        let pending_held = pending_held.clone();
        let send = send.clone();
        let handle = cx.spawn(async move |_| {
            poll_fn(|poll| {
                send.send(poll.waker().clone()).unwrap();
                Poll::<()>::Pending
            })
            .await;
            drop(pending_held);
            Ok(())
        });
        *pending_slot.borrow_mut() = Some(handle);
        div()
    }))?;

    ui.poll_tasks(Waker::noop())?;
    assert!(!polled_unpolled.get());
    assert!(weak_unpolled.upgrade().is_none());
    let _late = receive.recv()?;
    assert!(weak_pending.upgrade().is_some());

    let handle = pending_handle.borrow_mut().take().unwrap();
    handle.cancel();
    ui.poll_tasks(Waker::noop())?;
    assert!(weak_pending.upgrade().is_none());
    Ok(())
}

#[test]
fn detaching_an_application_task_is_a_noop() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let value = ui.context().signal(0);
    ui.context()
        .spawn(async move |cx| cx.set(value, 7))
        .detach();
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(*ui.context().read(value)?, 7);
    Ok(())
}
