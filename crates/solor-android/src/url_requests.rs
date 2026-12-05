use super::{bridge, inbox::Reader, services};
use anyhow::Result;
use jni::{
    JNIEnv,
    objects::{JClass, JString},
};
use std::future::ready;

/// Reads URL open requests delivered to the current Activity.
pub struct UrlRequests(Reader<String>);

impl UrlRequests {
    /// Waits for the next request, or returns `None` when the window closes.
    pub async fn next(&mut self) -> Option<String> {
        self.0.next().await
    }
}

/// Opens the Activity's URL request reader on the UI thread.
pub fn open_url_requests() -> Result<UrlRequests> {
    let window = services::current_window()?;
    Reader::open(
        &window,
        |window| &window.urls,
        "an Android URL request reader is already active",
    )
    .map(UrlRequests)
}

pub(super) extern "system" fn receive_url(mut env: JNIEnv<'_>, _: JClass<'_>, url: JString<'_>) {
    bridge::call(&mut env, |env| {
        if let Ok(window) = services::current_window() {
            let url = env.get_string(&url)?.into();
            window.urls.push(ready(url));
        }
        Ok(())
    });
}
