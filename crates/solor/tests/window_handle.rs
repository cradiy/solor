//! Verifies window operations and the lifetime of mounted route listeners.

use solor::{
    Ui, component, div,
    platform::{HapticFeedback, PlatformWindow, WindowHandle, WindowSubscription},
};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    task::Waker,
};

#[test]
fn display_ticks_preserve_fractional_rates_and_drop_missed_intervals() {
    use solor::platform::{FramePacing, FrameSchedule};
    use std::time::Duration;
    let schedule = FrameSchedule::default();
    schedule.set(FramePacing::Limit(24));
    let start = solor::Instant::now();
    let frames = (0..120)
        .filter(|i| schedule.accept_tick(start + Duration::from_secs_f64(f64::from(*i) / 60.)))
        .count();
    assert_eq!(frames, 48);
    let resumed = start + Duration::from_secs(5);
    assert!(schedule.accept_tick(resumed));
    assert!(!schedule.accept_tick(resumed + Duration::from_millis(16)));
    let old_deadline = schedule.next_tick().unwrap();
    let replacement = resumed + Duration::from_millis(20);
    schedule.reset_deadline();
    assert!(schedule.accept_tick(replacement));
    assert!(!schedule.accept_tick(old_deadline));
    schedule.set(FramePacing::Vsync);
    assert!(schedule.accept_tick(old_deadline));
}

type RouteListener = Box<dyn FnMut()>;

#[derive(Default)]
struct TestWindow {
    open: Cell<bool>,
    title: RefCell<String>,
    text_shaper: std::cell::OnceCell<solor::TextShaper>,
    haptics_enabled: Cell<bool>,
    haptic_request: Cell<Option<HapticFeedback>>,
    route: RefCell<Option<String>>,
    route_listener: Rc<RefCell<Option<RouteListener>>>,
}

impl TestWindow {
    fn opened() -> (Rc<Self>, WindowHandle) {
        let window = Rc::new(Self {
            open: Cell::new(true),
            ..Default::default()
        });
        let target = Rc::downgrade(&window);
        (window, WindowHandle::new(target))
    }

    fn traverse(&self, route: &str) {
        self.route.replace(Some(route.to_owned()));
        if let Some(listener) = self.route_listener.borrow_mut().as_mut() {
            listener();
        }
    }
}

impl PlatformWindow for TestWindow {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_title(&self, title: &str) -> io::Result<()> {
        title.clone_into(&mut self.title.borrow_mut());
        Ok(())
    }

    fn perform_haptic_feedback(&self, feedback: HapticFeedback) -> bool {
        self.haptic_request.set(Some(feedback));
        self.haptics_enabled.get()
    }

    fn current_route(&self) -> io::Result<Option<String>> {
        Ok(self.route.borrow().clone())
    }

    fn push_route(&self, route: &str) -> io::Result<()> {
        self.route.replace(Some(route.to_owned()));
        Ok(())
    }

    fn observe_route(&self, changed: RouteListener) -> io::Result<Option<WindowSubscription>> {
        self.route_listener.replace(Some(changed));
        let registration = self.route_listener.clone();
        Ok(Some(WindowSubscription::new(move || {
            registration.take();
        })))
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn text_shaper(&self) -> Option<solor::TextShaper> {
        self.text_shaper.get().cloned()
    }

    fn attach_text_shaper(&self, shaper: solor::TextShaper) {
        let _ = self.text_shaper.set(shaper);
    }

    fn close(&self) {
        self.open.set(false);
    }
}

#[test]
fn haptics_preserve_host_rejection_and_stop_when_the_window_closes() {
    let (window, handle) = TestWindow::opened();

    assert!(!handle.perform_haptic_feedback(HapticFeedback::Confirm));
    assert_eq!(window.haptic_request.get(), Some(HapticFeedback::Confirm));

    window.haptics_enabled.set(true);
    assert!(handle.perform_haptic_feedback(HapticFeedback::Selection));
    assert_eq!(window.haptic_request.get(), Some(HapticFeedback::Selection));

    handle.close();
    assert!(!handle.perform_haptic_feedback(HapticFeedback::Reject));
    assert_eq!(window.haptic_request.get(), Some(HapticFeedback::Selection));
}

#[test]
fn titles_are_validated_and_closed_handles_cannot_change_them() -> io::Result<()> {
    let (window, handle) = TestWindow::opened();
    let copy = handle.clone();

    copy.set_title("Gallery — Typography")?;
    assert_eq!(*window.title.borrow(), "Gallery — Typography");
    assert_eq!(
        copy.set_title("invalid\0title").unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );

    handle.close();
    assert_eq!(
        copy.set_title("Closed").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(*window.title.borrow(), "Gallery — Typography");

    drop(window);
    assert_eq!(
        copy.set_title("Gone").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
    Ok(())
}

#[test]
fn route_changes_coalesce_and_stop_when_the_component_unmounts() -> anyhow::Result<()> {
    let (window, handle) = TestWindow::opened();
    let mut ui = Ui::new();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let observed = seen.clone();
    let mounted = ui.mount(component(move |cx| {
        handle
            .on_route_changed(cx, move |_, route| {
                observed.borrow_mut().push(route);
                Ok(())
            })
            .unwrap();
        div()
    }))?;

    window.traverse("lists");
    window.traverse("markets");
    ui.poll_tasks(Waker::noop())?;
    assert_eq!(&*seen.borrow(), &[Some("markets".into())]);

    window.traverse("paint");
    ui.unmount(mounted)?;
    ui.poll_tasks(Waker::noop())?;
    assert!(window.route_listener.borrow().is_none());
    assert_eq!(seen.borrow().len(), 1);
    Ok(())
}

#[test]
fn window_handle_exposes_attached_text_shaper_until_close() -> anyhow::Result<()> {
    use solor::{layout::Query, style::Typography};

    let (_window, handle) = TestWindow::opened();
    assert!(handle.text_shaper().is_none());

    let ui = Ui::with_font(
        include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf").to_vec(),
    )?;
    let ui_shaper = ui.text_shaper();
    handle.attach_text_shaper(ui_shaper.clone());

    let from_window = handle.text_shaper().expect("attached text shaper");
    assert!(from_window.shares_fonts_with(&ui_shaper));

    let p1 = from_window.shape_text("Canvas Node", &Typography::default(), Query::Natural)?;
    let p2 = ui_shaper.shape_text("Canvas Node", &Typography::default(), Query::Natural)?;
    assert!(Rc::ptr_eq(&p1, &p2));

    // Once closed, the handle stops returning a shaper, while already-cloned shapers stay valid.
    handle.close();
    assert!(handle.text_shaper().is_none());
    let p3 = from_window.shape_text("Canvas Node", &Typography::default(), Query::Natural)?;
    assert!(Rc::ptr_eq(&p1, &p3));
    Ok(())
}
