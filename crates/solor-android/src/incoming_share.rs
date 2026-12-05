use super::{WindowLife, bridge, documents, services};
use anyhow::{Result, ensure};
use futures::{StreamExt, future::LocalBoxFuture, stream::FuturesOrdered, task::AtomicWaker};
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JObjectArray, JString},
};
use solor_io::FileHandle;
use std::{
    cell::{Cell, RefCell},
    future::poll_fn,
    rc::{Rc, Weak},
    task::Poll,
};

/// Content received from another Android application.
pub struct ReceivedShare {
    /// Plain text supplied by the sender, if any.
    pub text: Option<String>,
    /// The sender's MIME type for the share.
    pub mime_type: Option<String>,
    /// Files granted to the Activity with temporary read access.
    pub files: Vec<FileHandle>,
}

#[derive(Default)]
pub(super) struct ShareQueue {
    pending: RefCell<FuturesOrdered<LocalBoxFuture<'static, Result<ReceivedShare>>>>,
    ready: AtomicWaker,
    listening: Cell<bool>,
}

impl ShareQueue {
    pub(super) fn close(&self) {
        self.pending.borrow_mut().clear();
        self.ready.wake();
    }
}

/// The incoming share reader for an open Solor Activity.
pub struct IncomingShares(Weak<WindowLife>);

impl IncomingShares {
    /// Waits for the next share. Returns `None` when the Activity closes.
    pub async fn next(&mut self) -> Option<Result<ReceivedShare>> {
        poll_fn(|cx| {
            let Some(window) = self.0.upgrade().filter(|window| window.open.get()) else {
                return Poll::Ready(None);
            };
            window.shares.ready.register(cx.waker());
            let mut pending = window.shares.pending.borrow_mut();
            if pending.is_empty() {
                Poll::Pending
            } else {
                pending.poll_next_unpin(cx)
            }
        })
        .await
    }
}

impl Drop for IncomingShares {
    fn drop(&mut self) {
        if let Some(window) = self.0.upgrade() {
            window.shares.listening.set(false);
            window.shares.ready.take();
        }
    }
}

/// Opens the Activity's share reader on the UI thread. Only one reader may be active.
pub fn incoming_shares() -> Result<IncomingShares> {
    let window = services::current_window()?;
    ensure!(
        !window.shares.listening.replace(true),
        "an Android share reader is already active"
    );
    Ok(IncomingShares(Rc::downgrade(&window)))
}

pub(super) fn receive_method() -> NativeMethod {
    bridge::method(
        "receiveShare",
        "(Ljava/lang/String;Ljava/lang/String;[Ldev/solor/android/AndroidDocument;)V",
        receive_share as *mut _,
    )
}

extern "system" fn receive_share(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    text: JString<'_>,
    mime_type: JString<'_>,
    files: JObjectArray<'_>,
) {
    bridge::call(&mut env, |env| {
        let Ok(window) = services::current_window() else {
            return Ok(());
        };
        let content = bridge::scoped_jni(env, "receiving Android share", |env| {
            let mut read = |value: &JString<'_>| -> Result<_> {
                Ok(if value.is_null() {
                    None
                } else {
                    Some(env.get_string(value)?.into())
                })
            };
            let text: Option<String> = read(&text)?;
            let mime_type = read(&mime_type)?;
            let files =
                documents::transferred_files(env, &files, "receiving Android shared files")?;
            Ok((text, mime_type, files))
        });
        window
            .shares
            .pending
            .borrow_mut()
            .push_back(Box::pin(async move {
                let (text, mime_type, files) = content?;
                let files = files.await?;
                ensure!(
                    text.is_some() || !files.is_empty(),
                    "no readable content in Android share"
                );
                Ok(ReceivedShare {
                    text,
                    mime_type,
                    files,
                })
            }));
        window.shares.ready.wake();
        Ok(())
    });
}
