use super::{bridge, documents, inbox::Reader, services};
use anyhow::{Result, ensure};
use jni::{
    JNIEnv, NativeMethod,
    objects::{JClass, JObjectArray, JString},
};
use solor_io::FileHandle;

/// Content received from another Android application.
pub struct ReceivedShare {
    /// Plain text supplied by the sender, if any.
    pub text: Option<String>,
    /// The sender's MIME type for the share.
    pub mime_type: Option<String>,
    /// Files granted to the Activity with temporary read access.
    pub files: Vec<FileHandle>,
}

/// The incoming share reader for an open Solor Activity.
pub struct IncomingShares(Reader<Result<ReceivedShare>>);

impl IncomingShares {
    /// Waits for the next share. Returns `None` when the Activity closes.
    pub async fn next(&mut self) -> Option<Result<ReceivedShare>> {
        self.0.next().await
    }
}

/// Opens the Activity's share reader on the UI thread. Only one reader may be active.
pub fn incoming_shares() -> Result<IncomingShares> {
    let window = services::current_window()?;
    Reader::open(
        &window,
        |window| &window.shares,
        "an Android share reader is already active",
    )
    .map(IncomingShares)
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
        window.shares.push(async move {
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
        });
        Ok(())
    });
}
