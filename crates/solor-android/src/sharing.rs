use crate::{WindowLife, bridge::scoped_jni, services};
use anyhow::{Result, ensure};
use jni::objects::{GlobalRef, JObject, JValue};
use solor_io::{FileHandle, IoExecutor};
use std::{
    io::{Error, ErrorKind},
    rc::Rc,
};

/// Opens Android's share sheet for the supplied text and files.
pub async fn share(
    title: Option<String>,
    text: Option<String>,
    files: Vec<FileHandle>,
) -> Result<()> {
    let text = text.filter(|text| !text.is_empty());
    if text.is_none() && files.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "a share requires text or files").into());
    }
    let (window, files) = prepare(&files).await?;
    let opened = window
        .wake
        .with_view("opening the Android share sheet", |env, view| {
            let title = match title {
                Some(title) => JObject::from(env.new_string(title)?),
                None => JObject::null(),
            };
            let text = match text {
                Some(text) => JObject::from(env.new_string(text)?),
                None => JObject::null(),
            };
            Ok(env
                .call_method(
                    view,
                    "shareFiles",
                    "(Ljava/lang/String;Ljava/lang/String;[Ldev/solor/android/OutgoingFile;)Z",
                    &[
                        JValue::Object(&title),
                        JValue::Object(&text),
                        JValue::Object(files.as_obj()),
                    ],
                )?
                .z()?)
        })?;
    if !opened {
        return Err(Error::new(ErrorKind::NotFound, "Android share sheet is unavailable").into());
    }
    Ok(())
}

/// Opens a file in an installed Android application with temporary read access.
pub async fn open_file_with_system(file: &FileHandle) -> Result<()> {
    let (window, files) = prepare(std::slice::from_ref(file)).await?;
    let opened = window
        .wake
        .with_view("opening a file with Android", |env, view| {
            Ok(env
                .call_method(
                    view,
                    "openSharedFile",
                    "([Ldev/solor/android/OutgoingFile;)Z",
                    &[JValue::Object(files.as_obj())],
                )?
                .z()?)
        })?;
    if !opened {
        return Err(Error::new(ErrorKind::NotFound, "no installed app can open the file").into());
    }
    Ok(())
}

async fn prepare(files: &[FileHandle]) -> Result<(Rc<WindowLife>, GlobalRef)> {
    let window = services::current_window()?;
    let sources = files
        .iter()
        .map(|file| {
            if let Some(path) = file.path() {
                return path
                    .to_str()
                    .filter(|_| path.is_absolute())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        Error::new(
                            ErrorKind::InvalidInput,
                            "expected an absolute UTF-8 file path",
                        )
                    });
            }
            file.url()
                .filter(|url| url.starts_with("content://"))
                .map(str::to_owned)
                .ok_or_else(|| {
                    Error::new(
                        ErrorKind::Unsupported,
                        "expected an Android document or an app file",
                    )
                })
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    let (vm, view) = window
        .wake
        .with_view("retaining the Android sharing host", |env, view| {
            Ok((env.get_java_vm()?, env.new_global_ref(view)?))
        })?;
    let prepared = IoExecutor::default()
        .run(move || {
            let mut env = vm.attach_current_thread()?;
            scoped_jni(&mut env, "preparing Android files for sharing", |env| {
                let count = i32::try_from(sources.len())?;
                let inputs = env.new_object_array(count, "java/lang/String", JObject::null())?;
                for (index, source) in (0..count).zip(sources) {
                    let source = env.new_string(source)?;
                    env.set_object_array_element(&inputs, index, &source)?;
                    env.delete_local_ref(source)?;
                }
                let prepared = env
                    .call_method(
                        view.as_obj(),
                        "prepareOutgoingFiles",
                        "([Ljava/lang/String;)[Ldev/solor/android/OutgoingFile;",
                        &[JValue::Object(&inputs)],
                    )?
                    .l()?;
                Ok(env.new_global_ref(prepared)?)
            })
        })
        .await?;
    ensure!(
        window.open.get() && window.is_active(),
        "Android sharing requires an active Solor window"
    );
    Ok((window, prepared))
}
