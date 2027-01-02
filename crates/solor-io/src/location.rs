use crate::{FileBookmark, FileHandle, IoExecutor, unsupported};
use anyhow::{Result, ensure};
use futures::future::LocalBoxFuture;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Serializable directory reference. Native paths retain no additional OS permissions.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct LocationBookmark(LocationReference);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum LocationReference {
    Path(std::path::PathBuf),
    Provider(FileBookmark),
}

impl LocationBookmark {
    /// Constructs a location or bookmark referencing a native directory.
    pub fn from_path(path: impl Into<std::path::PathBuf>) -> Self {
        Self(LocationReference::Path(path.into()))
    }
    /// Constructs a location, bookmark, or filesystem from its provider.
    pub fn new(provider: impl Into<String>, data: Vec<u8>) -> Self {
        Self(LocationReference::Provider(FileBookmark::new(
            provider, data,
        )))
    }
    /// Returns the native directory path when available.
    pub fn path(&self) -> Option<&Path> {
        match &self.0 {
            LocationReference::Path(path) => Some(path),
            _ => None,
        }
    }
    /// Returns the provider bookmark for a non-native location.
    pub fn provider(&self) -> Option<&FileBookmark> {
        match &self.0 {
            LocationReference::Provider(bookmark) => Some(bookmark),
            _ => None,
        }
    }
}

/// Storage purpose. Availability and authorization are platform-dependent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemLocation {
    /// Application data directory.
    AppData,
    /// Application configuration directory.
    AppConfig,
    /// Application cache directory.
    Cache,
    /// User home directory.
    Home,
    /// User desktop directory.
    Desktop,
    /// User downloads directory or collection.
    Downloads,
    /// User documents directory or collection.
    Documents,
    /// User pictures directory or collection.
    Pictures,
    /// User music directory or collection.
    Music,
    /// User videos directory or collection.
    Videos,
}

/// Returns the current user's home directory on desktop platforms (`Linux`, `macOS`, `Windows`).
///
/// Returns `None` when the home directory cannot be determined or on mobile/web platforms
/// without a user home directory.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        std::env::home_dir()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Returns the current user's desktop directory on desktop platforms (`Linux`, `macOS`, `Windows`).
///
/// Returns `None` when the desktop directory cannot be determined or on mobile/web platforms.
pub fn desktop_dir() -> Option<PathBuf> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        dirs::desktop_dir()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

/// Metadata used when creating a file. Providers may require a concrete MIME type.
#[derive(Clone, Debug, Default)]
pub struct CreateOptions {
    /// Requested MIME type for the new file.
    pub mime_type: Option<String>,
}

/// The filesystem or provider kind of a directory entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectoryEntryKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
    /// A symbolic link.
    Symlink,
    /// A filesystem entry of another kind.
    Other,
}

/// One immediate child. Native names retain their original OS encoding.
#[derive(Clone, Debug)]
pub struct DirectoryEntry {
    /// The immediate child name in its native encoding.
    pub name: OsString,
    /// The kind reported for this child.
    pub kind: DirectoryEntryKind,
}

/// A location can be a filesystem directory or a platform collection.
pub trait PlatformLocation: Send + Sync {
    /// Create a directory and missing parents at a validated slash-separated relative path.
    /// Existing directories succeed; a file at any component must produce an error.
    fn create_dir(&self, _relative_path: String) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Err(unsupported("location cannot create directories")) })
    }
    /// Resolves an existing file by relative path.
    fn open_file(&self, _relative_path: PathBuf) -> LocalBoxFuture<'static, Result<FileHandle>> {
        Box::pin(async { Err(unsupported("location cannot look up existing files")) })
    }
    /// Lists immediate children at the supplied relative path.
    fn read_dir(
        &self,
        _relative_path: PathBuf,
    ) -> LocalBoxFuture<'static, Result<Vec<DirectoryEntry>>> {
        Box::pin(async { Err(unsupported("location cannot list directories")) })
    }
    /// Creates a bookmark and retains the provider grant when applicable.
    fn persist(&self) -> LocalBoxFuture<'static, Result<LocationBookmark>> {
        Box::pin(async { Err(unsupported("location does not support persistent access")) })
    }
    /// Returns the native directory path when available.
    fn path(&self) -> Option<&Path> {
        None
    }
    /// Resolve a validated relative file path without creating it; not all providers support lookup.
    fn file(&self, _relative_path: &str) -> Result<FileHandle> {
        Err(unsupported("location cannot resolve files by name"))
    }
    /// Create at a validated slash-separated relative path, including parent directories.
    /// Do not overwrite existing files. Providers may choose a different display name.
    fn create_file(
        &self,
        relative_path: String,
        options: CreateOptions,
    ) -> LocalBoxFuture<'static, Result<FileHandle>>;
}

/// A shared directory or provider collection reference.
#[derive(Clone)]
pub struct LocationHandle(Arc<dyn PlatformLocation>);
impl LocationHandle {
    /// Create a directory and missing parents. An existing directory succeeds without changes.
    /// Uses the same relative-path rules as `create_file`; failures may leave created parents.
    pub async fn create_dir(&self, relative_path: impl Into<String>) -> Result<()> {
        let relative_path = relative_path.into();
        validate_relative_path(&relative_path)?;
        self.0.create_dir(relative_path).await
    }
    /// Look up an existing file without creating it. Access is checked again when reading/writing.
    pub async fn open_file(&self, relative_path: impl Into<PathBuf>) -> Result<FileHandle> {
        let relative_path = relative_path.into();
        validate_lookup_path(&relative_path, false)?;
        self.0.open_file(relative_path).await
    }
    /// List immediate children, without sorting or recursion. An empty path selects this location.
    /// Returns an in-memory listing, not an atomic snapshot or a directory watcher.
    pub async fn read_dir(&self, relative_path: impl Into<PathBuf>) -> Result<Vec<DirectoryEntry>> {
        let relative_path = relative_path.into();
        validate_lookup_path(&relative_path, true)?;
        self.0.read_dir(relative_path).await
    }
    /// Retain access explicitly; store the returned bookmark in application settings.
    pub fn persist(&self) -> LocalBoxFuture<'static, Result<LocationBookmark>> {
        self.0.persist()
    }
    /// Constructs a location, bookmark, or filesystem from its provider.
    pub fn new(location: impl PlatformLocation + 'static) -> Self {
        Self(Arc::new(location))
    }
    /// Returns the native directory path when available.
    pub fn path(&self) -> Option<&Path> {
        self.0.path()
    }
    /// Resolve a slash-separated relative file path without accessing storage.
    pub fn file(&self, relative_path: &str) -> Result<FileHandle> {
        validate_relative_path(relative_path)?;
        self.0.file(relative_path)
    }
    /// Create a file and missing parent directories relative to this location.
    /// Use `/` separators on every platform; absolute paths, empty components,
    /// `.` and `..` are rejected. Native filesystem symlinks are followed normally.
    pub async fn create_file(
        &self,
        relative_path: impl Into<String>,
        options: CreateOptions,
    ) -> Result<FileHandle> {
        let relative_path = relative_path.into();
        validate_relative_path(&relative_path)?;
        self.0.create_file(relative_path, options).await
    }
    /// Constructs a location or bookmark referencing a native directory.
    pub fn from_path(path: impl Into<std::path::PathBuf>, executor: impl Into<IoExecutor>) -> Self {
        crate::native::location(path.into(), executor.into())
    }
}

/// Location discovery performs no permission prompts or fallback to a different destination.
pub trait PlatformLocations: Send + Sync {
    /// Restores a directory from its bookmark.
    fn restore_location(
        &self,
        _bookmark: LocationBookmark,
    ) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        Box::pin(async { Err(unsupported("location bookmark provider is unavailable")) })
    }
    /// Releases access retained by a directory bookmark.
    fn release_location(&self, _bookmark: LocationBookmark) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Err(unsupported("location bookmark provider is unavailable")) })
    }
    /// Restores a file from its bookmark.
    fn restore_file(&self, _bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<FileHandle>> {
        Box::pin(async { Err(unsupported("file bookmark provider is unavailable")) })
    }
    /// Releases access retained by a file bookmark.
    fn release_file(&self, _bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Err(unsupported("file bookmark provider is unavailable")) })
    }
    /// Resolves the requested system storage location.
    fn location(&self, kind: SystemLocation) -> LocalBoxFuture<'static, Result<LocationHandle>>;
}

#[cfg(target_os = "android")]
type AndroidLocations = dyn Fn(&str) -> FileSystem + Send + Sync;

#[cfg(target_os = "android")]
static ANDROID_LOCATIONS: std::sync::OnceLock<Box<AndroidLocations>> = std::sync::OnceLock::new();

/// Access to system storage locations and provider bookmarks.
#[derive(Clone)]
pub struct FileSystem(Arc<dyn PlatformLocations>);
impl FileSystem {
    /// Restore a chosen directory. Revoked grants and missing directories return errors.
    pub fn restore_location(
        &self,
        bookmark: &LocationBookmark,
    ) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        self.0.restore_location(bookmark.clone())
    }
    /// Release persistent access without deleting any contents. Other handles may share the grant.
    pub fn release_location(
        &self,
        bookmark: &LocationBookmark,
    ) -> LocalBoxFuture<'static, Result<()>> {
        self.0.release_location(bookmark.clone())
    }
    /// Restore a file without opening a picker. The provider may request renewed permission.
    pub fn restore_file(
        &self,
        bookmark: &FileBookmark,
    ) -> LocalBoxFuture<'static, Result<FileHandle>> {
        self.0.restore_file(bookmark.clone())
    }
    /// Release the provider's bookmark without deleting the file.
    /// Open handles and grants shared by other bookmarks may remain valid.
    pub fn release_file(&self, bookmark: &FileBookmark) -> LocalBoxFuture<'static, Result<()>> {
        self.0.release_file(bookmark.clone())
    }
    /// Constructs a location, bookmark, or filesystem from its provider.
    pub fn new(locations: impl PlatformLocations + 'static) -> Self {
        Self(Arc::new(locations))
    }
    /// Resolves the requested system storage location.
    pub async fn location(&self, kind: SystemLocation) -> Result<LocationHandle> {
        self.0.location(kind).await
    }

    /// Uses the current platform's storage with a stable application identifier.
    ///
    /// On Web, app data, config, and cache live in the browser's origin-private
    /// filesystem. Access requires a secure context and may fail when storage is blocked.
    pub fn current(app_id: &str) -> Result<Self> {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            validate_app_id(app_id)?;
            Ok(crate::web::app_storage(app_id))
        }
        #[cfg(target_os = "android")]
        {
            validate_app_id(app_id)?;
            let factory = ANDROID_LOCATIONS
                .get()
                .ok_or_else(|| unsupported("Android application storage host unavailable"))?;
            Ok(factory(app_id))
        }
        #[cfg(not(any(
            target_os = "android",
            all(target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            Self::desktop(app_id, IoExecutor::default())
        }
    }

    /// Connects the native Android host before the application entry runs.
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn install_android_locations(factory: impl Fn(&str) -> Self + Send + Sync + 'static) {
        let _ = ANDROID_LOCATIONS.set(Box::new(factory));
    }

    /// Desktop directory discovery through `dirs`; `app_id` is a stable directory component.
    pub fn desktop(app_id: &str, executor: impl Into<IoExecutor>) -> Result<Self> {
        validate_app_id(app_id)?;
        #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
        {
            Ok(Self::new(DesktopLocations {
                app_id: app_id.into(),
                executor: executor.into(),
            }))
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = executor;
            Err(unsupported(
                "desktop locations unavailable on this platform",
            ))
        }
    }
}

/// Validate an app-specific directory component, independently of a display name.
pub fn validate_app_id(app_id: &str) -> Result<()> {
    validate_name(app_id)?;
    ensure!(
        app_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')),
        "invalid application identifier"
    );
    Ok(())
}

pub(crate) fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.ends_with(['.', ' '])
            && !name.contains(['/', '\\', '\0', ':']),
        "expected a filename, not a path"
    );
    Ok(())
}

pub(crate) fn validate_relative_path(path: &str) -> Result<()> {
    for component in path.split('/') {
        validate_name(component)?;
    }
    Ok(())
}

fn validate_lookup_path(path: &Path, allow_empty: bool) -> Result<()> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if allow_empty && bytes.is_empty() {
        return Ok(());
    }
    for part in bytes.split(|byte| *byte == b'/' || (cfg!(windows) && *byte == b'\\')) {
        let invalid_windows_name =
            cfg!(windows) && (part.ends_with(b".") || part.ends_with(b" ") || part.contains(&b':'));
        ensure!(
            !part.is_empty()
                && part != b"."
                && part != b".."
                && !part.contains(&0)
                && !invalid_windows_name,
            "expected a relative path without empty, dot or parent components"
        );
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
struct DesktopLocations {
    app_id: String,
    executor: IoExecutor,
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
impl PlatformLocations for DesktopLocations {
    fn restore_file(&self, bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let executor = self.executor.clone();
        self.executor.run(move || {
            let (path, writable) = crate::native::bookmark::path(&bookmark)?;
            crate::native::require_regular_file(std::fs::metadata(&path)?)?;
            Ok(FileHandle::from_path_with_executor(
                path, executor, writable,
            ))
        })
    }

    fn release_file(&self, bookmark: FileBookmark) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async move { crate::native::bookmark::path(&bookmark).map(drop) })
    }

    fn restore_location(
        &self,
        bookmark: LocationBookmark,
    ) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        let executor = self.executor.clone();
        self.executor.run(move || {
            let path = bookmark
                .path()
                .ok_or_else(|| unsupported("unsupported location bookmark provider"))?;
            ensure!(
                path.is_absolute() && path.is_dir(),
                "directory is missing or invalid"
            );
            Ok(LocationHandle::from_path(path, executor))
        })
    }
    fn release_location(&self, bookmark: LocationBookmark) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async move {
            ensure!(
                bookmark.path().is_some(),
                "unsupported location bookmark provider"
            );
            Ok(())
        })
    }
    fn location(&self, kind: SystemLocation) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        let app_id = self.app_id.clone();
        let executor = self.executor.clone();
        self.executor.run(move || {
            let root = match kind {
                SystemLocation::AppData => dirs::data_local_dir(),
                SystemLocation::AppConfig => dirs::config_local_dir(),
                SystemLocation::Cache => dirs::cache_dir(),
                SystemLocation::Home => home_dir(),
                SystemLocation::Desktop => desktop_dir(),
                SystemLocation::Downloads => dirs::download_dir(),
                SystemLocation::Documents => dirs::document_dir(),
                SystemLocation::Pictures => dirs::picture_dir(),
                SystemLocation::Music => dirs::audio_dir(),
                SystemLocation::Videos => dirs::video_dir(),
            }
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::NotFound, "system location unavailable")
            })?;
            let path = match kind {
                SystemLocation::AppData | SystemLocation::AppConfig | SystemLocation::Cache => {
                    let path = root.join(&app_id);
                    // These platforms share one root for multiple storage purposes.
                    #[cfg(target_os = "windows")]
                    let path = path.join(match kind {
                        SystemLocation::AppData => "Data",
                        SystemLocation::AppConfig => "Config",
                        _ => "Cache",
                    });
                    #[cfg(target_os = "macos")]
                    let path = match kind {
                        SystemLocation::AppData => path.join("Data"),
                        SystemLocation::AppConfig => path.join("Config"),
                        _ => path,
                    };
                    path
                }
                _ => root,
            };
            Ok(LocationHandle::from_path(path, executor))
        })
    }
}
