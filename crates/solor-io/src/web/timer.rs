use futures::channel::oneshot;
use solor_base::Instant;
use std::{cell::Cell, io, rc::Rc, time::Duration};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::Window;

pub(super) async fn sleep(duration: Duration) -> io::Result<()> {
    if duration.is_zero() {
        return Ok(());
    }
    let window = web_sys::window().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "timers require a browser window",
        )
    })?;
    let deadline = Instant::now().checked_add(duration).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "timer deadline is out of range",
        )
    })?;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        // The browser accepts an integer millisecond delay. Recheck the
        // deadline on wake so rounding and long delays cannot finish early.
        let delay = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32;
        let (ready, wait) = oneshot::channel();
        let id = Rc::new(Cell::new(None));
        let active = id.clone();
        let callback = Closure::once(move || {
            active.take();
            let _ = ready.send(());
        });
        let handle = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                delay,
            )
            .map_err(|error| io::Error::other(format!("scheduling browser timer: {error:?}")))?;
        id.set(Some(handle));
        let _timeout = Timeout {
            window: &window,
            id,
            _callback: callback,
        };
        wait.await
            .map_err(|_| io::Error::other("browser timer callback was dropped"))?;
    }
}

struct Timeout<'a> {
    window: &'a Window,
    id: Rc<Cell<Option<i32>>>,
    _callback: Closure<dyn FnMut()>,
}

impl Drop for Timeout<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.window.clear_timeout_with_handle(id);
        }
    }
}
