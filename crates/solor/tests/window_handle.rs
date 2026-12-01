//! Verifies title requests through open and closed window handles.

use solor::platform::{PlatformWindow, WindowHandle};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};

struct TestWindow {
    open: Cell<bool>,
    title: RefCell<String>,
}

impl PlatformWindow for TestWindow {
    fn is_open(&self) -> bool {
        self.open.get()
    }

    fn set_title(&self, title: &str) -> io::Result<()> {
        title.clone_into(&mut self.title.borrow_mut());
        Ok(())
    }

    fn set_close_guard(&self, _handler: Rc<dyn Fn() -> bool>) {}

    fn close(&self) {
        self.open.set(false);
    }
}

#[test]
fn titles_are_validated_and_closed_handles_cannot_change_them() -> io::Result<()> {
    let window = Rc::new(TestWindow {
        open: Cell::new(true),
        title: RefCell::new(String::new()),
    });
    let target = Rc::downgrade(&window);
    let handle = WindowHandle::new(target);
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
