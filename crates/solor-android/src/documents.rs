use super::{bridge::scoped_jni, services};
mod directory;
mod storage;
use anyhow::{Context, Result, anyhow, ensure};
pub use directory::pick_directory;
use futures::{channel::oneshot, future::LocalBoxFuture};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue},
};
use solor::platform::FilePickerOptions;
use solor_io::{
    BlockingWrite, FileHandle, FileMetadata, FileReader, FileWriter, IoExecutor, PlatformFile,
    WriteMode, WriteOptions,
};
use std::{
    cell::RefCell,
    ffi::{OsStr, OsString},
    fmt,
    io::{self, Read, Write},
    sync::Arc,
    time::{Duration, SystemTime},
};
pub(super) use storage::install_filesystem;

type Selection = Result<Vec<JavaResource>>;

struct Pending {
    token: i64,
    multiple: bool,
    result: oneshot::Sender<Selection>,
}

struct Picker {
    next: i64,
    pending: Option<Pending>,
}

thread_local! {
    #[allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")]
    static PICKER: RefCell<Picker> = const { RefCell::new(Picker { next: 0, pending: None }) };
}

fn take_pending(token: i64) -> Option<Pending> {
    PICKER.with_borrow_mut(|picker| {
        if picker
            .pending
            .as_ref()
            .is_some_and(|pending| pending.token == token)
        {
            picker.pending.take()
        } else {
            None
        }
    })
}

/// Selects readable Android documents using the foreground Activity.
pub async fn pick_files(options: FilePickerOptions, multiple: bool) -> Result<Vec<FileHandle>> {
    pick_open_files(options, multiple, false).await
}

/// Selects an existing Android document with read and write access.
pub async fn pick_file_for_edit(options: FilePickerOptions) -> Result<Option<FileHandle>> {
    pick_open_files(options, false, true)
        .await?
        .pop()
        .map(require_writable)
        .transpose()
}

async fn pick_open_files(
    options: FilePickerOptions,
    multiple: bool,
    writable: bool,
) -> Result<Vec<FileHandle>> {
    options.validate()?;
    ensure!(
        !options.directories,
        "Android document selection requires a file picker"
    );
    let extensions: Vec<_> = options
        .filters
        .into_iter()
        .flat_map(|filter| filter.extensions)
        .collect();
    select(multiple, Document::handle, |env, view, token| {
        let array = env.new_object_array(
            i32::try_from(extensions.len())?,
            "java/lang/String",
            JObject::null(),
        )?;
        for (index, extension) in extensions.iter().enumerate() {
            let value = env.new_string(extension)?;
            let value = env.auto_local(value);
            env.set_object_array_element(&array, index as i32, &*value)?;
        }
        env.call_method(
            view,
            "requestFiles",
            "(JZZ[Ljava/lang/String;)V",
            &[
                JValue::Long(token),
                JValue::Bool(multiple.into()),
                JValue::Bool(writable.into()),
                JValue::Object(&array),
            ],
        )?;
        Ok(())
    })
    .await
}

/// Creates a document through the system picker using the foreground Activity.
pub async fn pick_save_file(name: &str) -> Result<Option<FileHandle>> {
    select(false, Document::handle, |env, view, token| {
        let name = env.new_string(name)?;
        env.call_method(
            view,
            "requestSaveFile",
            "(JLjava/lang/String;)V",
            &[JValue::Long(token), JValue::Object(&name)],
        )?;
        Ok(())
    })
    .await?
    .pop()
    .map(require_writable)
    .transpose()
}

fn require_writable(file: FileHandle) -> Result<FileHandle> {
    if !file.can_write() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the selected Android document is not writable",
        )
        .into());
    }
    Ok(file)
}

async fn select<T: Send + 'static>(
    multiple: bool,
    convert: impl Fn(JavaResource) -> Result<T> + Send + 'static,
    launch: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>, i64) -> Result<()>,
) -> Result<Vec<T>> {
    let window = services::current_window()?;
    let (result, selection) = oneshot::channel();
    let token = PICKER.with_borrow_mut(|picker| {
        ensure!(
            picker.pending.is_none(),
            "another Android file selection is pending"
        );
        let token = picker
            .next
            .checked_add(1)
            .context("Android file request identifiers exhausted")?;
        picker.next = token;
        picker.pending = Some(Pending {
            token,
            multiple,
            result,
        });
        Ok::<_, anyhow::Error>(token)
    })?;
    let launched = window
        .wake
        .with_view("launching Android file picker", |env, view| {
            launch(env, view, token)
        });
    drop(window);
    if let Err(error) = launched {
        take_pending(token);
        return Err(error);
    }
    let documents = selection.await.context("Android file picker closed")??;
    if documents.is_empty() {
        return Ok(Vec::new());
    }
    IoExecutor::default()
        .run(move || documents.into_iter().map(convert).collect())
        .await
}

pub(super) extern "system" fn complete(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    token: i64,
    documents: JObjectArray<'_>,
    error: JString<'_>,
) {
    let Some(pending) = take_pending(token) else {
        return;
    };
    if pending.result.is_canceled() {
        return;
    }
    let result = scoped_jni(&mut env, "receiving Android file selection", |env| {
        if !error.is_null() {
            return Err(anyhow!("{}", String::from(env.get_string(&error)?)));
        }
        if documents.is_null() {
            return Ok(Vec::new());
        }
        let count = env.get_array_length(&documents)?;
        ensure!(
            count > 0 && (pending.multiple || count == 1),
            "unexpected Android document count"
        );
        retain_documents(env, &documents, count)
    });
    let _ = pending.result.send(result);
}

pub(super) fn close() {
    PICKER.with_borrow_mut(|picker| picker.pending.take());
}

#[derive(Clone)]
struct JavaResource {
    vm: Arc<JavaVM>,
    object: GlobalRef,
}

impl JavaResource {
    fn call<T>(
        &self,
        operation: &'static str,
        action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut env = self.vm.attach_current_thread().context(operation)?;
        scoped_jni(&mut env, operation, |env| action(env, self.object.as_obj()))
    }
}

struct Document {
    resource: JavaResource,
    name: OsString,
    url: String,
    writable: bool,
}

impl fmt::Debug for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AndroidDocument").finish_non_exhaustive()
    }
}

impl Document {
    fn handle(resource: JavaResource) -> Result<FileHandle> {
        Self::from_resource(resource, false)
    }

    fn from_resource(resource: JavaResource, reject_directories: bool) -> Result<FileHandle> {
        let (name, url, writable) =
            resource.call("reading Android document details", |env, document| {
                let url = get_string(env, document, "providerUrl")?
                    .context("missing Android document URI")?;
                let snapshot = document_metadata(env, document)?;
                if reject_directories {
                    ensure!(
                        get_string(env, &snapshot, "getMimeType")?.as_deref()
                            != Some("vnd.android.document/directory"),
                        "the Android document is a directory"
                    );
                }
                let name = get_string(env, &snapshot, "getName")?
                    .context("missing Android document name")?;
                let writable = env.call_method(&snapshot, "getWritable", "()Z", &[])?.z()?;
                Ok((OsString::from(name), url, writable))
            })?;
        Ok(FileHandle::new(Arc::new(Self {
            resource,
            name,
            url,
            writable,
        })))
    }

    fn mutation_capability(&self, query: &'static str) -> LocalBoxFuture<'static, Result<bool>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("checking Android document capabilities", |env, document| {
                Ok(env.call_method(document, query, "()Z", &[])?.z()?)
            })
        })
    }
}

impl PlatformFile for Document {
    fn name(&self) -> &OsStr {
        &self.name
    }

    fn url(&self) -> Option<&str> {
        Some(&self.url)
    }

    fn can_write(&self) -> bool {
        self.writable
    }

    fn can_trash(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.mutation_capability("canTrash")
    }

    fn trash(&self) -> LocalBoxFuture<'static, Result<()>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("moving Android document to trash", |env, document| {
                env.call_method(document, "trash", "()V", &[])?;
                Ok(())
            })
        })
    }

    fn can_rename(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.mutation_capability("canRename")
    }

    fn rename(&self, new_name: String) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            let object = resource.call("renaming Android document", |env, document| {
                let name = env.new_string(new_name)?;
                let object = env
                    .call_method(
                        document,
                        "rename",
                        "(Ljava/lang/String;)Ldev/solor/android/AndroidDocument;",
                        &[JValue::Object(&name)],
                    )?
                    .l()?;
                ensure!(!object.is_null(), "missing renamed Android document");
                Ok(env.new_global_ref(object)?)
            })?;
            Document::handle(JavaResource {
                vm: resource.vm,
                object,
            })
        })
    }

    fn can_delete(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.mutation_capability("canDelete")
    }

    fn delete(&self) -> LocalBoxFuture<'static, Result<()>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("deleting Android document", |env, document| {
                env.call_method(document, "delete", "()V", &[])?;
                Ok(())
            })
        })
    }

    fn persist(&self) -> LocalBoxFuture<'static, Result<solor_io::FileBookmark>> {
        let document = self.resource.clone();
        let writable = self.writable;
        let bookmark = storage::bookmark(&self.url, writable);
        IoExecutor::default().run(move || {
            document.call("retaining Android document access", |env, object| {
                env.call_method(object, "persist", "(Z)V", &[JValue::Bool(writable.into())])?;
                Ok(())
            })?;
            Ok(bookmark)
        })
    }

    fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>> {
        let resource = self.resource.clone();
        IoExecutor::default().run(move || {
            resource.call("reading Android document metadata", |env, document| {
                let snapshot = document_metadata(env, document)?;
                let size = env.call_method(&snapshot, "getSize", "()J", &[])?.j()?;
                let modified = env.call_method(&snapshot, "getModified", "()J", &[])?.j()?;
                Ok(FileMetadata {
                    byte_len: u64::try_from(size).ok(),
                    modified: u64::try_from(modified).ok().and_then(|millis| {
                        SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(millis))
                    }),
                    mime_type: get_string(env, &snapshot, "getMimeType")?,
                })
            })
        })
    }

    fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>> {
        let resource = self.resource.clone();
        let executor = IoExecutor::default();
        executor.clone().run(move || {
            let stream = resource.call("opening Android document", |env, document| {
                let stream = env
                    .call_method(document, "openRead", "()Ljava/io/InputStream;", &[])?
                    .l()?;
                ensure!(
                    !stream.is_null(),
                    "Android document provider did not return a stream"
                );
                Ok(env.new_global_ref(stream)?)
            })?;
            let input = DocumentInput(JavaResource {
                vm: resource.vm,
                object: stream,
            });
            Ok(FileReader::from_blocking(input, executor))
        })
    }

    fn open_write(&self, options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        if !self.writable {
            return Box::pin(async {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Android document is read-only",
                )
                .into())
            });
        }
        if options.mode != WriteMode::Truncate {
            return Box::pin(async {
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "Android document writes require truncate mode",
                )
                .into())
            });
        }
        let resource = self.resource.clone();
        let executor = IoExecutor::default();
        executor.clone().run(move || {
            let stream =
                resource.call("opening Android document for writing", |env, document| {
                    let stream = env
                        .call_method(document, "openWrite", "()Ljava/io/OutputStream;", &[])?
                        .l()?;
                    ensure!(
                        !stream.is_null(),
                        "Android document provider did not return an output stream"
                    );
                    Ok(env.new_global_ref(stream)?)
                })?;
            let output = DocumentOutput(Some(JavaResource {
                vm: resource.vm,
                object: stream,
            }));
            Ok(FileWriter::from_blocking(output, executor))
        })
    }
}

fn document_metadata<'local>(
    env: &mut JNIEnv<'local>,
    document: &JObject<'_>,
) -> Result<JObject<'local>> {
    Ok(env
        .call_method(
            document,
            "metadata",
            "()Ldev/solor/android/AndroidDocumentMetadata;",
            &[],
        )?
        .l()?)
}

fn get_string(env: &mut JNIEnv<'_>, object: &JObject<'_>, method: &str) -> Result<Option<String>> {
    let value = env
        .call_method(object, method, "()Ljava/lang/String;", &[])?
        .l()?;
    if value.is_null() {
        return Ok(None);
    }
    let value = env.auto_local(JString::from(value));
    Ok(Some(env.get_string(&value)?.into()))
}

struct DocumentInput(JavaResource);

impl Read for DocumentInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        // Match the default I/O chunk size while limiting the temporary JNI array.
        let limit = buffer.len().min(64 * 1024);
        self.0
            .call("reading Android document stream", |env, stream| {
                let array = env.new_byte_array(limit as i32)?;
                let count = env
                    .call_method(stream, "read", "([B)I", &[JValue::Object(&array)])?
                    .i()?;
                if count == -1 {
                    return Ok(0);
                }
                let count = usize::try_from(count)?;
                ensure!(
                    count > 0 && count <= limit,
                    "Android document returned an invalid chunk size"
                );
                let bytes = env.convert_byte_array(array)?;
                buffer[..count].copy_from_slice(&bytes[..count]);
                Ok(count)
            })
            .map_err(io::Error::other)
    }
}

impl Drop for DocumentInput {
    fn drop(&mut self) {
        let _ = self
            .0
            .call("closing Android document stream", |env, stream| {
                env.call_method(stream, "close", "()V", &[])?;
                Ok(())
            });
    }
}

fn retain_documents(
    env: &mut JNIEnv<'_>,
    documents: &JObjectArray<'_>,
    count: i32,
) -> Result<Vec<JavaResource>> {
    let vm = Arc::new(env.get_java_vm()?);
    (0..count)
        .map(|index| {
            let object = env.get_object_array_element(documents, index)?;
            let object = env.auto_local(object);
            ensure!(!object.is_null(), "missing Android document");
            Ok(JavaResource {
                vm: vm.clone(),
                object: env.new_global_ref(object.as_ref())?,
            })
        })
        .collect()
}

pub(super) fn transferred_files(
    env: &mut JNIEnv<'_>,
    documents: &JObjectArray<'_>,
    operation: &'static str,
) -> Result<LocalBoxFuture<'static, Result<Vec<FileHandle>>>> {
    let documents = scoped_jni(env, operation, |env| {
        let count = env.get_array_length(documents)?;
        retain_documents(env, documents, count)
    })?;
    Ok(IoExecutor::default().run(move || {
        Ok(documents
            .into_iter()
            .filter_map(|document| match Document::from_resource(document, true) {
                Ok(file) => Some(file),
                Err(error) => {
                    log::warn!("{operation}: {error:#}");
                    None
                }
            })
            .collect())
    }))
}

struct DocumentOutput(Option<JavaResource>);

impl DocumentOutput {
    fn stream(&self) -> io::Result<&JavaResource> {
        self.0
            .as_ref()
            .ok_or_else(|| io::Error::other("Android document output is closed"))
    }
}

impl Write for DocumentOutput {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream()?
            .call("writing Android document stream", |env, stream| {
                let bytes = env.byte_array_from_slice(buffer)?;
                env.call_method(stream, "write", "([B)V", &[JValue::Object(&bytes)])?;
                Ok(buffer.len())
            })
            .map_err(io::Error::other)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream()?
            .call("flushing Android document stream", |env, stream| {
                env.call_method(stream, "flush", "()V", &[])?;
                Ok(())
            })
            .map_err(io::Error::other)
    }
}

impl BlockingWrite for DocumentOutput {
    fn close(&mut self) -> Result<()> {
        if let Some(resource) = self.0.take() {
            resource.call("closing Android document stream", |env, stream| {
                env.call_method(stream, "close", "()V", &[])?;
                Ok(())
            })?;
        }
        Ok(())
    }
}
