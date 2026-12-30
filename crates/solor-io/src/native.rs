use crate::{
    BlockingWrite, CreateOptions, DirectoryEntry, DirectoryEntryKind, FileHandle, FileMetadata,
    FileReader, FileWriter, IoExecutor, LocationHandle, PlatformFile, PlatformLocation, WriteMode,
    WriteOptions,
};
use anyhow::Result;
use futures::future::LocalBoxFuture;
use std::{
    ffi::OsStr,
    fs::{File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "windows"
))]
#[path = "native_atomic.rs"]
mod atomic;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[path = "native_bookmark.rs"]
pub(crate) mod bookmark;

pub(crate) fn file(path: PathBuf, executor: IoExecutor, writable: bool) -> FileHandle {
    FileHandle::new(Arc::new(NativeFile {
        path,
        executor,
        writable,
    }))
}
struct NativeFile {
    path: PathBuf,
    executor: IoExecutor,
    writable: bool,
}
impl std::fmt::Debug for NativeFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("NativeFile").field(&self.path).finish()
    }
}
impl PlatformFile for NativeFile {
    fn can_trash(&self) -> LocalBoxFuture<'static, Result<bool>> {
        if !cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            return Box::pin(async { Ok(false) });
        }
        self.can_delete()
    }
    fn trash(&self) -> LocalBoxFuture<'static, Result<()>> {
        let path = self.path.clone();
        let writable = self.writable;
        self.executor.run(move || {
            anyhow::ensure!(writable, "file handle is read-only");
            anyhow::ensure!(
                std::fs::symlink_metadata(&path)?.is_file(),
                "only regular files can be trashed"
            );
            crate::native_trash::trash(&path)
        })
    }
    fn can_rename(&self) -> LocalBoxFuture<'static, Result<bool>> {
        if cfg!(any(
            target_os = "linux",
            target_os = "macos",
            target_os = "windows"
        )) {
            self.can_delete()
        } else {
            Box::pin(async { Ok(false) })
        }
    }
    fn rename(&self, new_name: String) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let path = self.path.clone();
        let writable = self.writable;
        let executor = self.executor.clone();
        self.executor.run(move || {
            anyhow::ensure!(writable, "file handle is read-only");
            anyhow::ensure!(
                std::fs::symlink_metadata(&path)?.file_type().is_file(),
                "only regular files can be renamed"
            );
            let target = path.with_file_name(new_name);
            if target != path {
                rename_without_replacement(&path, &target)?;
            }
            Ok(file(target, executor, writable))
        })
    }
    fn can_delete(&self) -> LocalBoxFuture<'static, Result<bool>> {
        let path = self.path.clone();
        let writable = self.writable;
        self.executor
            .run(move || Ok(writable && std::fs::symlink_metadata(path)?.file_type().is_file()))
    }
    fn delete(&self) -> LocalBoxFuture<'static, Result<()>> {
        let path = self.path.clone();
        let writable = self.writable;
        self.executor.run(move || {
            anyhow::ensure!(writable, "file handle is read-only");
            anyhow::ensure!(
                std::fs::symlink_metadata(&path)?.file_type().is_file(),
                "only regular files can be deleted"
            );
            Ok(std::fs::remove_file(path)?)
        })
    }
    fn name(&self) -> &OsStr {
        self.path.file_name().unwrap_or(self.path.as_os_str())
    }
    fn path(&self) -> Option<&Path> {
        Some(&self.path)
    }
    fn can_write(&self) -> bool {
        self.writable
    }
    fn can_write_atomically(&self) -> bool {
        self.writable
            && cfg!(any(
                target_os = "linux",
                target_os = "android",
                target_os = "macos",
                target_os = "windows"
            ))
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    fn persist(&self) -> LocalBoxFuture<'static, Result<crate::FileBookmark>> {
        let path = self.path.clone();
        let writable = self.writable;
        self.executor
            .run(move || bookmark::persist(&path, writable))
    }

    fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>> {
        let path = self.path.clone();
        self.executor.run(move || {
            let metadata = require_regular_file(std::fs::metadata(path)?)?;
            Ok(FileMetadata {
                byte_len: Some(metadata.len()),
                modified: metadata.modified().ok(),
                mime_type: None,
            })
        })
    }
    fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>> {
        let path = self.path.clone();
        let executor = self.executor.clone();
        self.executor.run(move || {
            let (file, _) = open_regular_file(&path)?;
            Ok(FileReader::from_seekable(file, executor))
        })
    }
    fn read_limited(&self, max_bytes: usize) -> LocalBoxFuture<'static, Result<Vec<u8>>> {
        let path = self.path.clone();
        self.executor.run(move || {
            let (mut file, _) = open_regular_file(&path)?;
            let mut contents = Vec::new();
            (&mut file)
                .take(max_bytes as u64)
                .read_to_end(&mut contents)?;
            if contents.len() == max_bytes {
                match file.read_exact(&mut [0]) {
                    Ok(()) => {
                        return Err(io::Error::new(
                            ErrorKind::FileTooLarge,
                            format!("file exceeds the read limit of {max_bytes} bytes"),
                        )
                        .into());
                    }
                    Err(error) if error.kind() == ErrorKind::UnexpectedEof => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Ok(contents)
        })
    }
    fn open_write(&self, options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        if !self.writable {
            return Box::pin(async {
                Err(
                    io::Error::new(io::ErrorKind::PermissionDenied, "file handle is read-only")
                        .into(),
                )
            });
        }
        let path = self.path.clone();
        let executor = self.executor.clone();
        self.executor.run(move || {
            if options.mode == WriteMode::AtomicReplace {
                #[cfg(any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    target_os = "windows"
                ))]
                return Ok(FileWriter::from_blocking(
                    atomic::AtomicWriter::open(&path)?,
                    executor,
                ));
                #[cfg(not(any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos",
                    target_os = "windows"
                )))]
                return Err(crate::unsupported(
                    "native atomic replacement is unavailable",
                ));
            }
            let file = open_regular_writer(&path, options.mode)?;
            Ok(FileWriter::from_blocking(NativeWriter(file), executor))
        })
    }
}

/// Opens a regular local file and verifies the opened handle's metadata.
#[doc(hidden)]
pub fn open_regular_file(path: &Path) -> io::Result<(File, Metadata)> {
    require_regular_file(std::fs::metadata(path)?)?;
    let file = open_options().read(true).open(path)?;
    let metadata = require_regular_file(file.metadata()?)?;
    Ok((file, metadata))
}

fn open_regular_writer(path: &Path, mode: WriteMode) -> io::Result<File> {
    match std::fs::metadata(path) {
        Ok(metadata) => {
            require_regular_file(metadata)?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let file = open_options()
        .write(true)
        .create(true)
        .append(mode == WriteMode::Append)
        .open(path)?;
    require_regular_file(file.metadata()?)?;
    if mode == WriteMode::Truncate {
        file.set_len(0)?;
    }
    Ok(file)
}

fn open_options() -> OpenOptions {
    let options = OpenOptions::new();
    // NONBLOCK also handles a FIFO substituted between lookup and open.
    #[cfg(unix)]
    let options = {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = options;
        options.custom_flags((OFlags::NONBLOCK | OFlags::NOCTTY).bits() as i32);
        options
    };
    options
}

pub(crate) fn require_regular_file(metadata: Metadata) -> io::Result<Metadata> {
    if metadata.is_file() {
        Ok(metadata)
    } else {
        Err(io::Error::new(
            ErrorKind::InvalidInput,
            "expected a regular file",
        ))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_without_replacement(from: &Path, to: &Path) -> io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    Ok(())
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn rename_without_replacement(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    // Canonical native prefixes keep long paths usable without process-wide manifest settings.
    let from = std::fs::canonicalize(from)?;
    let parent = to
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let to = std::fs::canonicalize(parent)?.join(to.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "missing destination filename")
    })?);
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: both strings are NUL-terminated and live through the call. Flags omit replacement.
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0)
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn rename_without_replacement(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "native rename is unavailable",
    ))
}

struct NativeWriter(File);
impl Write for NativeWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl BlockingWrite for NativeWriter {
    fn close(&mut self) -> Result<()> {
        Ok(self.0.flush()?)
    }
}

pub(crate) fn location(path: PathBuf, executor: IoExecutor) -> LocationHandle {
    LocationHandle::new(NativeLocation { path, executor })
}
struct NativeLocation {
    path: PathBuf,
    executor: IoExecutor,
}
impl PlatformLocation for NativeLocation {
    fn create_dir(&self, relative_path: String) -> LocalBoxFuture<'static, Result<()>> {
        let path = self.path.join(relative_path);
        self.executor
            .run(move || Ok(std::fs::create_dir_all(path)?))
    }
    fn open_file(&self, relative_path: PathBuf) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let path = self.path.join(relative_path);
        let executor = self.executor.clone();
        self.executor.run(move || {
            anyhow::ensure!(
                std::fs::metadata(&path)?.is_file(),
                "path is not a regular file"
            );
            Ok(file(path, executor, true))
        })
    }
    fn read_dir(
        &self,
        relative_path: PathBuf,
    ) -> LocalBoxFuture<'static, Result<Vec<DirectoryEntry>>> {
        let path = self.path.join(relative_path);
        self.executor.run(move || {
            std::fs::read_dir(path)?
                .map(|entry| {
                    let entry = entry?;
                    let ty = entry.file_type()?;
                    let kind = if ty.is_symlink() {
                        DirectoryEntryKind::Symlink
                    } else if ty.is_dir() {
                        DirectoryEntryKind::Directory
                    } else if ty.is_file() {
                        DirectoryEntryKind::File
                    } else {
                        DirectoryEntryKind::Other
                    };
                    Ok(DirectoryEntry {
                        name: entry.file_name(),
                        kind,
                    })
                })
                .collect()
        })
    }
    fn persist(&self) -> LocalBoxFuture<'static, Result<crate::LocationBookmark>> {
        let path = self.path.clone();
        self.executor.run(move || {
            anyhow::ensure!(path.is_dir(), "directory is missing");
            Ok(crate::LocationBookmark::from_path(std::path::absolute(
                path,
            )?))
        })
    }
    fn path(&self) -> Option<&Path> {
        Some(&self.path)
    }
    fn file(&self, relative_path: &str) -> Result<FileHandle> {
        Ok(file(
            self.path.join(relative_path),
            self.executor.clone(),
            true,
        ))
    }
    fn create_file(
        &self,
        relative_path: String,
        _options: CreateOptions,
    ) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let root = self.path.clone();
        let executor = self.executor.clone();
        self.executor.run(move || {
            let (parent, name) = relative_path
                .rsplit_once('/')
                .unwrap_or(("", &relative_path));
            let root = root.join(parent);
            std::fs::create_dir_all(&root)?;
            let path = root.join(name);
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            Ok(file(path, executor, true))
        })
    }
}
