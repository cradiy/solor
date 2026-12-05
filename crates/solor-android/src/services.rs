use super::WindowLife;
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv,
    objects::{JObject, JString, JValue},
};
use solor::{
    clipboard::{ClipboardRead, PlatformClipboard},
    platform::{AppLifecycle, MemoryTrimLevel, ThermalState, WindowSubscription},
};
use std::{
    cell::RefCell,
    future::ready,
    io::{Error, ErrorKind},
    rc::{Rc, Weak},
};

thread_local! {
    // Host calls can run while the Android event loop has borrowed the mounted UI.
    #[allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")]
    static WINDOW: RefCell<Weak<WindowLife>> = const { RefCell::new(Weak::new()) };
}

pub(super) fn bind(window: &Rc<WindowLife>) {
    WINDOW.with_borrow_mut(|current| *current = Rc::downgrade(window));
}

pub(super) fn unbind() {
    WINDOW.with_borrow_mut(|current| *current = Weak::new());
}

fn find_window(window: Weak<WindowLife>) -> Result<Rc<WindowLife>> {
    window
        .upgrade()
        .filter(|window| window.open.get())
        .context("Android system services require an open Solor window on the UI thread")
}

pub(super) fn current_window() -> Result<Rc<WindowLife>> {
    find_window(WINDOW.with_borrow(Weak::clone))
}

/// Reads whether the current Solor Activity is in the foreground.
pub fn app_lifecycle() -> Result<AppLifecycle> {
    Ok(current_window()?.lifecycle.get())
}

/// Receives subsequent foreground and background transitions on the UI thread.
pub fn observe_app_lifecycle(
    listener: impl FnMut(AppLifecycle) + 'static,
) -> Result<WindowSubscription> {
    Ok(current_window()?.lifecycle.observe(Box::new(listener)))
}

/// Receives Android's requests to free rebuildable memory on the UI thread.
pub fn observe_memory_trim(
    listener: impl FnMut(MemoryTrimLevel) + 'static,
) -> Result<WindowSubscription> {
    Ok(current_window()?
        .resources
        .observe_memory_trim(Box::new(listener)))
}

/// Reads the latest system thermal state reported to this Android Activity.
pub fn thermal_state() -> Result<ThermalState> {
    let window = current_window()?;
    read_thermal_state(&window)
}

/// Receives subsequent changes in thermal state on the UI thread.
pub fn observe_thermal_state(
    listener: impl FnMut(ThermalState) + 'static,
) -> Result<WindowSubscription> {
    let window = current_window()?;
    read_thermal_state(&window)?;
    Ok(window.resources.observe_thermal(Box::new(listener)))
}

fn read_thermal_state(window: &WindowLife) -> Result<ThermalState> {
    window.resources.thermal().ok_or_else(|| {
        Error::new(
            ErrorKind::Unsupported,
            "Android thermal status requires an available thermal service on API 29 or newer",
        )
        .into()
    })
}

/// Calls an Android API with the current Activity on the Solor UI thread.
///
/// The object is the application's actual Activity instance, including a configured
/// subclass. JNI local references are valid during the callback.
pub fn with_activity<T>(
    action: impl for<'local> FnOnce(&mut JNIEnv<'local>, &JObject<'local>) -> Result<T>,
) -> Result<T> {
    let window = current_window()?;
    window
        .wake
        .with_view("calling Android Activity", |env, view| {
            let activity = env
                .call_method(
                    view,
                    "hostActivity",
                    "()Ldev/solor/android/SolorActivity;",
                    &[],
                )?
                .l()?;
            action(env, &activity)
        })
}

/// Asks Android to open a URL with an installed handler.
pub fn open_url(url: &str) -> Result<()> {
    let window = current_window()?;
    let opened = window.wake.with_view("opening Android URL", |env, view| {
        let url = env.new_string(url)?;
        Ok(env
            .call_method(
                view,
                "openUrl",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&url)],
            )?
            .z()?)
    })?;
    if !opened {
        return Err(Error::new(
            ErrorKind::NotFound,
            "no installed Android app can open the URL",
        )
        .into());
    }
    Ok(())
}

pub(super) struct ActivityClipboard(pub(super) Weak<WindowLife>);

impl PlatformClipboard for ActivityClipboard {
    fn write_text(&self, text: String) -> Result<()> {
        let window = find_window(self.0.clone())?;
        window
            .wake
            .with_view("writing Android clipboard", |env, view| {
                let text = env.new_string(text)?;
                env.call_method(
                    view,
                    "writeClipboard",
                    "(Ljava/lang/String;)V",
                    &[JValue::Object(&text)],
                )?;
                Ok(())
            })
    }

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let window = find_window(self.0.clone())?;
        let text = window
            .wake
            .with_view("reading Android clipboard", |env, view| {
                let value = env
                    .call_method(view, "readClipboard", "()Ljava/lang/String;", &[])?
                    .l()?;
                if value.is_null() {
                    return Ok(None);
                }
                if let Some(limit) = max_bytes {
                    // The UTF-16 length is a lower bound on the UTF-8 byte count.
                    let length = env.call_method(&value, "length", "()I", &[])?.i()?;
                    ensure!(
                        (length as usize) <= limit,
                        "clipboard text exceeds {limit} bytes"
                    );
                }
                let value = JString::from(value);
                let text = String::from(env.get_string(&value)?);
                if let Some(limit) = max_bytes {
                    ensure!(text.len() <= limit, "clipboard text exceeds {limit} bytes");
                }
                Ok((!text.is_empty()).then_some(text))
            })?;
        Ok(Box::pin(ready(Ok(text))))
    }
}
