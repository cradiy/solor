use super::{Document, JavaResource, get_string, select};
use anyhow::{Context, Result, ensure};
use futures::future::LocalBoxFuture;
use jni::objects::{JObjectArray, JValue};
use solor::platform::FilePickerOptions;
use solor_io::{
    CreateOptions, DirectoryEntry, DirectoryEntryKind, FileHandle, IoExecutor, LocationBookmark,
    LocationHandle, PlatformLocation,
};
use std::{io, path::PathBuf};

pub(super) const BOOKMARK_PROVIDER: &str = "android-directory";
pub(super) const WRITABLE_BOOKMARK_PROVIDER: &str = "android-directory-writable";

/// Selects a document tree using the foreground Activity.
pub async fn pick_directory(
    options: FilePickerOptions,
    writable: bool,
) -> Result<Option<LocationHandle>> {
    options.validate()?;
    ensure!(
        options.directories,
        "Android directory selection requires a directory picker"
    );
    let mut selected = select(
        false,
        move |resource| Directory::handle(resource, writable),
        |env, view, token| {
            env.call_method(
                view,
                "requestDirectory",
                "(JZ)V",
                &[JValue::Long(token), JValue::Bool(writable.into())],
            )?;
            Ok(())
        },
    )
    .await?;
    Ok(selected.pop())
}

pub(super) struct Directory {
    resource: JavaResource,
    writable: bool,
}

impl Directory {
    pub(super) fn handle(resource: JavaResource, writable: bool) -> Result<LocationHandle> {
        resource.call("validating Android directory", |env, directory| {
            env.call_method(
                directory,
                "validate",
                "(Z)V",
                &[JValue::Bool(writable.into())],
            )?;
            Ok(())
        })?;
        Ok(LocationHandle::new(Self { resource, writable }))
    }
}

impl PlatformLocation for Directory {
    fn read_dir(
        &self,
        relative_path: PathBuf,
    ) -> LocalBoxFuture<'static, Result<Vec<DirectoryEntry>>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("listing Android directory", |env, directory| {
                let path = env.new_string(
                    relative_path
                        .to_str()
                        .context("Android document paths must be UTF-8")?,
                )?;
                let entries = JObjectArray::from(
                    env.call_method(
                        directory,
                        "readDir",
                        "(Ljava/lang/String;)[Ldev/solor/android/AndroidDirectoryEntry;",
                        &[JValue::Object(&path)],
                    )?
                    .l()?,
                );
                (0..env.get_array_length(&entries)?)
                    .map(|index| {
                        let entry = env.get_object_array_element(&entries, index)?;
                        let entry = env.auto_local(entry);
                        let name = get_string(env, entry.as_ref(), "getName")?
                            .context("missing Android entry name")?;
                        let is_directory = env
                            .call_method(entry.as_ref(), "getDirectory", "()Z", &[])?
                            .z()?;
                        Ok(DirectoryEntry {
                            name: name.into(),
                            kind: if is_directory {
                                DirectoryEntryKind::Directory
                            } else {
                                DirectoryEntryKind::File
                            },
                        })
                    })
                    .collect()
            })
        })
    }

    fn open_file(&self, relative_path: PathBuf) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            let object = resource.call("opening file in Android directory", |env, directory| {
                let path = env.new_string(
                    relative_path
                        .to_str()
                        .context("Android document paths must be UTF-8")?,
                )?;
                let object = env
                    .call_method(
                        directory,
                        "openFile",
                        "(Ljava/lang/String;)Ldev/solor/android/AndroidDocument;",
                        &[JValue::Object(&path)],
                    )?
                    .l()?;
                Ok(env.new_global_ref(object)?)
            })?;
            Document::handle(JavaResource {
                vm: resource.vm,
                object,
            })
        })
    }

    fn persist(&self) -> LocalBoxFuture<'static, Result<LocationBookmark>> {
        let resource = self.resource.clone();
        let provider = if self.writable {
            WRITABLE_BOOKMARK_PROVIDER
        } else {
            BOOKMARK_PROVIDER
        };
        IoExecutor::default().run(move || {
            let uri = resource.call("retaining Android directory access", |env, directory| {
                get_string(env, directory, "persist")?.context("missing Android directory URI")
            })?;
            Ok(LocationBookmark::new(provider, uri.into_bytes()))
        })
    }

    fn create_dir(&self, relative_path: String) -> LocalBoxFuture<'static, Result<()>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("creating Android directory", |env, directory| {
                let path = env.new_string(relative_path)?;
                env.call_method(
                    directory,
                    "createDirectory",
                    "(Ljava/lang/String;)V",
                    &[JValue::Object(&path)],
                )?;
                Ok(())
            })
        })
    }

    fn create_file(
        &self,
        relative_path: String,
        options: CreateOptions,
    ) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            let object = resource.call("creating file in Android directory", |env, directory| {
                let path = env.new_string(&relative_path)?;
                let mime = env.new_string(options.mime_type.as_deref().unwrap_or("application/octet-stream"))?;
                let file = env.call_method(
                    directory, "createFile", "(Ljava/lang/String;Ljava/lang/String;)Ldev/solor/android/AndroidDocument;",
                    &[JValue::Object(&path), JValue::Object(&mime)],
                )?.l()?;
                if file.is_null() {
                    return Err(io::Error::new(io::ErrorKind::AlreadyExists, "an Android document already has the requested name").into());
                }
                Ok(env.new_global_ref(file)?)
            })?;
            Document::handle(JavaResource { vm: resource.vm, object })
        })
    }
}
