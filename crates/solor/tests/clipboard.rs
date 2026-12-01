//! Clipboard requests preserve the user event and enforce the configured size limit.
use anyhow::Result;
use solor::{
    Ui,
    clipboard::{ClipboardRead, PlatformClipboard},
};
use std::{
    cell::RefCell,
    future::Future,
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

#[derive(Default)]
struct ClipboardBackend(RefCell<String>);

impl PlatformClipboard for ClipboardBackend {
    fn write_text(&self, text: String) -> Result<()> {
        self.0.replace(text);
        Ok(())
    }

    fn read_text(&self, _: Option<usize>) -> Result<ClipboardRead> {
        Ok(Box::pin(std::future::ready(Ok(Some(
            self.0.borrow().clone(),
        )))))
    }
}

#[test]
fn asynchronous_writes_start_immediately_after_validating_utf8_length() {
    let mut ui = Ui::new();
    let clipboard = ui.clipboard();
    let backend = Rc::new(ClipboardBackend::default());
    ui.set_clipboard(backend.clone());
    clipboard.set_text_limit(Some(3));
    let mut context = Context::from_waker(Waker::noop());

    let mut accepted = {
        let text = String::from("中");
        clipboard.write_text_async(text.as_str())
    };
    assert_eq!(*backend.0.borrow(), "中");
    assert!(matches!(
        accepted.as_mut().poll(&mut context),
        Poll::Ready(Ok(()))
    ));

    let mut rejected = pin!(clipboard.write_text_async("中字"));
    assert_eq!(*backend.0.borrow(), "中");
    let Poll::Ready(Err(error)) = rejected.as_mut().poll(&mut context) else {
        panic!("expected a clipboard size error");
    };
    assert!(error.to_string().contains("exceeds 3 bytes"));
}
