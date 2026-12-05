use super::{
    Document, JavaResource,
    directory::{BOOKMARK_PROVIDER, Directory, WRITABLE_BOOKMARK_PROVIDER},
    get_string, require_writable, scoped_jni,
};
use anyhow::{Context, Result};
use futures::future::LocalBoxFuture;
use jni::JNIEnv;
use jni::objects::{JObject, JValue};
use solor_io::{
    FileBookmark, FileHandle, FileSystem, IoExecutor, LocationBookmark, LocationHandle,
    PlatformLocations, SystemLocation,
};
use std::{fs, io, path::PathBuf, sync::Arc};

const PROVIDER: &str = "android-document";
const WRITABLE_PROVIDER: &str = "android-document-writable";

pub(super) fn bookmark(uri: &str, writable: bool) -> FileBookmark {
    let provider = if writable {
        WRITABLE_PROVIDER
    } else {
        PROVIDER
    };
    FileBookmark::new(provider, uri.as_bytes().to_vec())
}

fn document_bookmark(bookmark: &FileBookmark) -> Result<(&str, bool)> {
    let writable = match bookmark.provider() {
        PROVIDER => false,
        WRITABLE_PROVIDER => true,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported Android bookmark provider",
            )
            .into());
        }
    };
    let uri = std::str::from_utf8(bookmark.data())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok((uri, writable))
}

fn directory_bookmark(bookmark: &LocationBookmark) -> Result<(&str, bool)> {
    let reference = bookmark
        .provider()
        .filter(|reference| {
            matches!(
                reference.provider(),
                BOOKMARK_PROVIDER | WRITABLE_BOOKMARK_PROVIDER
            )
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported Android directory bookmark",
            )
        })?;
    let writable = reference.provider() == WRITABLE_BOOKMARK_PROVIDER;
    let uri = std::str::from_utf8(reference.data())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok((uri, writable))
}

pub(crate) fn install_filesystem(env: &mut JNIEnv<'_>, view: &JObject<'_>) -> Result<()> {
    let store = scoped_jni(env, "initializing Android application storage", |env| {
        let object = env
            .call_method(
                view,
                "documentStore",
                "()Ldev/solor/android/AndroidDocumentStore;",
                &[],
            )?
            .l()?;
        Ok(JavaResource {
            vm: Arc::new(env.get_java_vm()?),
            object: env.new_global_ref(object)?,
        })
    })?;
    FileSystem::install_android_locations(move |app_id| {
        FileSystem::new(AndroidLocations {
            store: store.clone(),
            app_id: app_id.into(),
        })
    });
    Ok(())
}

struct AndroidLocations {
    store: JavaResource,
    app_id: String,
}

impl PlatformLocations for AndroidLocations {
    fn restore_file(&self, bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let store = self.store.clone();
        IoExecutor::default().run(move || {
            let (uri, writable) = document_bookmark(&bookmark)?;
            let object = store.call("restoring Android document bookmark", |env, store| {
                let uri = env.new_string(uri)?;
                let object = env
                    .call_method(
                        store,
                        "restoreFile",
                        "(Ljava/lang/String;Z)Ldev/solor/android/AndroidDocument;",
                        &[JValue::Object(&uri), JValue::Bool(writable.into())],
                    )?
                    .l()?;
                Ok(env.new_global_ref(object)?)
            })?;
            let file = Document::handle(JavaResource {
                vm: store.vm,
                object,
            })?;
            if writable {
                require_writable(file)
            } else {
                Ok(file)
            }
        })
    }

    fn release_file(&self, bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<()>> {
        let store = self.store.clone();
        IoExecutor::default().run(move || {
            let (uri, writable) = document_bookmark(&bookmark)?;
            store.call("releasing Android document bookmark", |env, store| {
                let uri = env.new_string(uri)?;
                env.call_method(
                    store,
                    "releaseFile",
                    "(Ljava/lang/String;Z)V",
                    &[JValue::Object(&uri), JValue::Bool(writable.into())],
                )?;
                Ok(())
            })
        })
    }

    fn restore_location(
        &self,
        bookmark: LocationBookmark,
    ) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        let store = self.store.clone();
        IoExecutor::default().run(move || {
            let (uri, writable) = directory_bookmark(&bookmark)?;
            let object = store.call("restoring Android directory bookmark", |env, store| {
                let uri = env.new_string(uri)?;
                let object = env
                    .call_method(
                        store,
                        "restoreDirectory",
                        "(Ljava/lang/String;Z)Ldev/solor/android/AndroidDirectory;",
                        &[JValue::Object(&uri), JValue::Bool(writable.into())],
                    )?
                    .l()?;
                Ok(env.new_global_ref(object)?)
            })?;
            Directory::handle(
                JavaResource {
                    vm: store.vm,
                    object,
                },
                writable,
            )
        })
    }

    fn release_location(&self, bookmark: LocationBookmark) -> LocalBoxFuture<'static, Result<()>> {
        let store = self.store.clone();
        IoExecutor::default().run(move || {
            let (uri, writable) = directory_bookmark(&bookmark)?;
            store.call("releasing Android directory bookmark", |env, store| {
                let uri = env.new_string(uri)?;
                env.call_method(
                    store,
                    "releaseDirectory",
                    "(Ljava/lang/String;Z)V",
                    &[JValue::Object(&uri), JValue::Bool(writable.into())],
                )?;
                Ok(())
            })
        })
    }

    fn location(&self, kind: SystemLocation) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        let store = self.store.clone();
        let app_id = self.app_id.clone();
        let executor = IoExecutor::default();
        executor.clone().run(move || {
            let (method, subdir) = match kind {
                SystemLocation::AppData => ("filesDirectory", Some("data")),
                SystemLocation::AppConfig => ("filesDirectory", Some("config")),
                SystemLocation::Cache => ("cacheDirectory", None),
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "Android shared storage requires a system picker",
                    )
                    .into());
                }
            };
            let base = store.call("locating Android application storage", |env, store| {
                get_string(env, store, method)?
                    .context("Android application directory is unavailable")
            })?;
            let mut path = PathBuf::from(base).join(app_id);
            if let Some(subdir) = subdir {
                path.push(subdir);
            }
            fs::create_dir_all(&path)?;
            Ok(LocationHandle::from_path(path, executor))
        })
    }
}
