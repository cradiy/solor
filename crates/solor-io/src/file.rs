use crate::{FileReader, FileWriter, IoExecutor, unsupported};
use anyhow::Result;
use futures::{Stream, StreamExt, future::LocalBoxFuture, stream::BoxStream};
use std::{
    any::Any,
    ffi::OsStr,
    fmt::Debug,
    hash::{Hash, Hasher},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

/// Serializable, provider-specific file reference. It is not a portable access token.
#[derive(Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileBookmark {
    provider: String,
    data: Vec<u8>,
}

impl FileBookmark {
    /// Constructs the handle or bookmark from its provider.
    pub fn new(provider: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            provider: provider.into(),
            data,
        }
    }
    /// Returns the identifier of the bookmark provider.
    pub fn provider(&self) -> &str {
        &self.provider
    }
    /// Returns the opaque bookmark payload.
    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

impl Debug for FileBookmark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileBookmark")
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

/// Ordered byte chunks; an error stops the write.
pub type FileWriteStream = BoxStream<'static, Result<Vec<u8>>>;

/// Metadata can be incomplete for remote providers.
#[derive(Clone, Debug, Default)]
pub struct FileMetadata {
    /// Length in bytes, when reported by the provider.
    pub byte_len: Option<u64>,
    /// Last modification time, when reported by the provider.
    pub modified: Option<SystemTime>,
    /// MIME type, when reported by the provider.
    pub mime_type: Option<String>,
}

/// How a writer opens or replaces existing contents.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WriteMode {
    /// Replace all contents, including when no bytes are written.
    #[default]
    Truncate,
    /// Append without replacing existing contents. Unsupported providers return an error.
    Append,
    /// Stage contents separately and publish them atomically on close. Never falls back to truncation.
    AtomicReplace,
}

/// Options for opening a file writer.
#[derive(Clone, Copy, Debug, Default)]
pub struct WriteOptions {
    /// The desired write mode.
    pub mode: WriteMode,
}
impl WriteOptions {
    /// Opens a writer that replaces the contents immediately.
    pub fn truncate() -> Self {
        Self {
            mode: WriteMode::Truncate,
        }
    }
    /// Opens a writer that appends to native file contents.
    pub fn append() -> Self {
        Self {
            mode: WriteMode::Append,
        }
    }
    /// Stages a complete replacement and publishes it on close.
    pub fn atomic_replace() -> Self {
        Self {
            mode: WriteMode::AtomicReplace,
        }
    }
}

/// Platform resource behind a file handle. Sessions own their resources independently.
pub trait PlatformFile: Any + Debug + Send + Sync {
    /// Queries whether the provider can move this file to trash.
    fn can_trash(&self) -> LocalBoxFuture<'static, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
    /// Moves the file to system or provider trash.
    fn trash(&self) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Err(unsupported("file provider does not support trash")) })
    }
    /// Queries whether the provider can rename this file.
    fn can_rename(&self) -> LocalBoxFuture<'static, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
    /// Renames this file in its existing directory and returns its new handle.
    fn rename(&self, _new_name: String) -> LocalBoxFuture<'static, Result<FileHandle>> {
        Box::pin(async { Err(unsupported("file provider does not support renaming")) })
    }
    /// Query current support for permanent deletion, independently of content writing.
    fn can_delete(&self) -> LocalBoxFuture<'static, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
    /// Removes the file permanently.
    fn delete(&self) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Err(unsupported("file provider does not support deletion")) })
    }
    /// Retains provider access and returns an opaque bookmark.
    fn persist(&self) -> LocalBoxFuture<'static, Result<FileBookmark>> {
        Box::pin(async {
            Err(unsupported(
                "file provider does not support persistent access",
            ))
        })
    }
    /// Returns the file name in its native encoding.
    fn name(&self) -> &OsStr;
    /// Returns the stable native path when the provider exposes one.
    fn path(&self) -> Option<&Path> {
        None
    }
    /// A provider URL, such as a browser object URL.
    /// Keep the handle alive while using it; the URL does not grant access to other apps.
    fn url(&self) -> Option<&str> {
        None
    }
    /// Reports whether the handle grants write access.
    fn can_write(&self) -> bool {
        false
    }
    /// Whether atomic replacement is supported. Access or filesystem operations can still fail.
    fn can_write_atomically(&self) -> bool {
        false
    }
    /// Queries the current file metadata.
    fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>>;
    /// Opens an independent read session.
    fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>>;
    /// Collect the complete file within the specified byte limit.
    fn read_limited(&self, max_bytes: usize) -> LocalBoxFuture<'static, Result<Vec<u8>>> {
        let open = self.open_read();
        Box::pin(async move { open.await?.read_to_end_limited(max_bytes).await })
    }
    /// Reject unsupported modes before modifying the file. Atomic replacement publishes only on close.
    fn open_write(&self, _options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        Box::pin(async { Err(unsupported("file handle does not support writing")) })
    }
}

/// A file reference and its access rights; cloning does not share a stream position.
#[derive(Clone, Debug)]
pub struct FileHandle(Arc<dyn PlatformFile>);

impl PartialEq for FileHandle {
    fn eq(&self, other: &Self) -> bool {
        match (self.path(), other.path()) {
            (Some(a), Some(b)) => a == b,
            (None, None) => Arc::ptr_eq(&self.0, &other.0),
            _ => false,
        }
    }
}

impl Eq for FileHandle {}

impl Hash for FileHandle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.path().hash(state);
        if self.path().is_none() {
            Arc::as_ptr(&self.0).cast::<()>().hash(state);
        }
    }
}

impl FileHandle {
    /// Query trash support, independently of permanent deletion. Later access can still fail.
    pub fn can_trash(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.0.can_trash()
    }
    /// Move to the system/provider trash. Never falls back to permanent deletion.
    /// Retention and restoration belong to the system/provider. Close active I/O first.
    pub fn trash(&self) -> LocalBoxFuture<'static, Result<()>> {
        self.0.trash()
    }
    /// Queries whether the provider can rename this file.
    pub fn can_rename(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.0.can_rename()
    }
    /// Rename within the same directory. Use the returned handle, whose name or URI may differ.
    /// Native paths reject an existing target; document providers determine name conflicts.
    pub async fn rename(&self, new_name: impl Into<String>) -> Result<FileHandle> {
        let new_name = new_name.into();
        crate::location::validate_name(&new_name)?;
        self.0.rename(new_name).await
    }
    /// Query deletion support. A later delete can still fail if access changes.
    pub fn can_delete(&self) -> LocalBoxFuture<'static, Result<bool>> {
        self.0.can_delete()
    }
    /// Permanently delete this file. Does not recursively delete directories or use trash.
    pub fn delete(&self) -> LocalBoxFuture<'static, Result<()>> {
        self.0.delete()
    }
    /// Retain access explicitly. The application must store the returned bookmark.
    /// Dropping a handle or bookmark does not release persistent permissions.
    pub fn persist(&self) -> LocalBoxFuture<'static, Result<FileBookmark>> {
        self.0.persist()
    }
    /// Constructs the handle or bookmark from its provider.
    pub fn new(file: Arc<dyn PlatformFile>) -> Self {
        Self(file)
    }
    /// Access the provider for platform integration without exposing its resource identifier.
    pub fn downcast_ref<T: PlatformFile>(&self) -> Option<&T> {
        (self.0.as_ref() as &dyn Any).downcast_ref()
    }
    /// Returns the file name in its native encoding.
    pub fn name(&self) -> &OsStr {
        self.0.name()
    }
    /// Returns the native path when the provider exposes one.
    pub fn path(&self) -> Option<&Path> {
        self.0.path()
    }
    /// Returns the provider URL when available.
    pub fn url(&self) -> Option<&str> {
        self.0.url()
    }
    /// Reports whether the handle grants write access.
    pub fn can_write(&self) -> bool {
        self.0.can_write()
    }
    /// Reports whether the provider offers atomic replacement.
    pub fn can_write_atomically(&self) -> bool {
        self.0.can_write_atomically()
    }
    /// Queries the current file metadata.
    pub fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>> {
        self.0.metadata()
    }
    /// Opens an independent read session.
    pub fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>> {
        self.0.open_read()
    }
    /// Opens a write session using the selected mode.
    pub fn open_write(&self, options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        if options.mode == WriteMode::AtomicReplace && !self.can_write_atomically() {
            return Box::pin(async {
                Err(unsupported(
                    "file provider does not support atomic replacement",
                ))
            });
        }
        self.0.open_write(options)
    }

    /// Read the complete file. Use a reader session for bounded-memory access.
    pub fn read(&self) -> LocalBoxFuture<'static, Result<Vec<u8>>> {
        let open = self.open_read();
        Box::pin(async move {
            let mut reader = open.await?;
            let mut contents = Vec::new();
            while let Some(chunk) = reader.read_chunk().await? {
                contents.extend(chunk);
            }
            Ok(contents)
        })
    }
    /// Read the complete file, failing if its contents exceed `max_bytes`.
    /// Reads at most one extra byte to detect overflow; does not trust provider metadata.
    pub fn read_limited(&self, max_bytes: usize) -> LocalBoxFuture<'static, Result<Vec<u8>>> {
        self.0.read_limited(max_bytes)
    }
    /// Replaces the file contents and awaits completion.
    pub fn write(&self, contents: Vec<u8>) -> LocalBoxFuture<'static, Result<()>> {
        self.write_stream(futures::stream::once(async { Ok(contents) }))
    }
    /// Replace contents incrementally; errors or cancellation may leave partial contents.
    /// Await completion before starting another save to the same file.
    pub fn write_stream(
        &self,
        contents: impl Stream<Item = Result<Vec<u8>>> + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<()>> {
        let open = self.open_write(WriteOptions::truncate());
        Box::pin(async move {
            let mut writer = open.await?;
            let mut contents = Box::pin(contents);
            let result: Result<()> = async {
                while let Some(chunk) = contents.next().await {
                    writer.write_all(&chunk?).await?;
                }
                Ok(())
            }
            .await;
            match result {
                Ok(()) => writer.close().await,
                Err(error) => {
                    if let Err(cleanup) = writer.abort().await {
                        return Err(error.context(format!("output cleanup failed: {cleanup:#}")));
                    }
                    Err(error)
                }
            }
        })
    }

    /// Reference a native path without opening it. Writes may create the file, but not its parent.
    pub fn from_path(path: impl Into<std::path::PathBuf>) -> Self {
        Self::from_path_with_executor(path, IoExecutor::default(), true)
    }

    /// References a local path using the supplied executor and write access.
    pub fn from_path_with_executor(
        path: impl Into<std::path::PathBuf>,
        executor: impl Into<IoExecutor>,
        writable: bool,
    ) -> Self {
        crate::native::file(path.into(), executor.into(), writable)
    }
}
