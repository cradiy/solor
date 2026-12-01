use super::{BrowserResource, picker::pick_input, selected_file};
use crate::{
    CreateOptions, DirectoryEntry, DirectoryEntryKind, FileHandle, LocationHandle,
    PlatformLocation, unsupported,
};
use anyhow::{Context as _, Result, ensure};
use futures::future::LocalBoxFuture;
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    DomException, File, FileList, FileSystemDirectoryHandle, FileSystemFileHandle,
    FileSystemHandle, FileSystemHandleKind,
};

/// Opens a read-only directory picker. First poll during user activation.
/// Cancelling returns `None`. The returned directory belongs to this browser thread.
pub async fn pick_directory() -> Result<Option<LocationHandle>> {
    let window = web_sys::window().context("no browser window")?;
    let picker = js_sys::Reflect::get(&window, &"showDirectoryPicker".into())
        .map_err(|error| storage_error(error, ErrorKind::Other))?;
    if let Ok(picker) = picker.dyn_into::<js_sys::Function>() {
        // The browser's default picker mode grants read access.
        let result = match picker.call0(&window) {
            Ok(pending) => {
                let pending = pending
                    .dyn_into::<js_sys::Promise>()
                    .map_err(|_| invalid_data("expected a browser directory picker promise"))?;
                JsFuture::from(pending).await
            }
            Err(error) => Err(error),
        };
        return match result {
            Ok(handle) => Ok(Some(location(Directory::Handle(
                handle
                    .dyn_into()
                    .map_err(|_| invalid_data("expected a browser directory handle"))?,
            )))),
            Err(error) if exception_named(&error, "AbortError") => Ok(None),
            Err(error) => Err(storage_error(error, ErrorKind::Other).into()),
        };
    }

    let Some(files) = pick_input(false, "", true).await? else {
        return Ok(None);
    };
    let snapshot = Snapshot::from_files(files)?;
    Ok(Some(location(Directory::Snapshot(Rc::new(snapshot)))))
}

fn location(directory: Directory) -> LocationHandle {
    LocationHandle::new(BrowserDirectory(BrowserResource::new(directory)))
}

#[derive(Clone)]
enum Directory {
    Handle(FileSystemDirectoryHandle),
    Snapshot(Rc<Snapshot>),
}

struct BrowserDirectory(BrowserResource<Directory>);

impl PlatformLocation for BrowserDirectory {
    fn open_file(&self, relative_path: PathBuf) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let resource = self.0.clone();
        Box::pin(async move {
            let directory = resource
                .with(Clone::clone)
                .context("browser directory must be accessed on its owning thread")?;
            let file = match directory {
                Directory::Handle(root) => file_at(root, &relative_path).await?,
                Directory::Snapshot(snapshot) => snapshot.file_at(&relative_path)?,
            };
            selected_file(file)
        })
    }

    fn read_dir(
        &self,
        relative_path: PathBuf,
    ) -> LocalBoxFuture<'static, Result<Vec<DirectoryEntry>>> {
        let resource = self.0.clone();
        Box::pin(async move {
            let directory = resource
                .with(Clone::clone)
                .context("browser directory must be accessed on its owning thread")?;
            match directory {
                Directory::Handle(root) => {
                    list_directory(directory_at(root, &relative_path, false).await?).await
                }
                Directory::Snapshot(snapshot) => snapshot.list(&relative_path),
            }
        })
    }

    fn create_file(
        &self,
        _relative_path: String,
        _options: CreateOptions,
    ) -> LocalBoxFuture<'static, Result<FileHandle>> {
        Box::pin(async { Err(unsupported("the browser directory is read-only")) })
    }
}

pub(super) async fn directory_at(
    mut directory: FileSystemDirectoryHandle,
    path: &Path,
    create: bool,
) -> Result<FileSystemDirectoryHandle> {
    let options = web_sys::FileSystemGetDirectoryOptions::new();
    options.set_create(create);
    for name in path {
        let name = name
            .to_str()
            .context("browser directory names require Unicode")?;
        directory = JsFuture::from(directory.get_directory_handle_with_options(name, &options))
            .await
            .map_err(|error| storage_error(error, ErrorKind::NotADirectory))?
            .dyn_into()
            .map_err(|_| invalid_data("expected a browser directory handle"))?;
    }
    Ok(directory)
}

async fn file_at(directory: FileSystemDirectoryHandle, path: &Path) -> Result<File> {
    let parent = path.parent().context("expected a file path")?;
    let directory = directory_at(directory, parent, false).await?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("browser file names require Unicode")?;
    let handle: FileSystemFileHandle = JsFuture::from(directory.get_file_handle(name))
        .await
        .map_err(|error| storage_error(error, ErrorKind::IsADirectory))?
        .dyn_into()
        .map_err(|_| invalid_data("expected a browser file handle"))?;
    snapshot(&handle).await
}

pub(super) async fn snapshot(handle: &FileSystemFileHandle) -> Result<File> {
    JsFuture::from(handle.get_file())
        .await
        .map_err(|error| storage_error(error, ErrorKind::Other))?
        .dyn_into()
        .map_err(|_| invalid_data("expected a browser file").into())
}

pub(super) async fn list_directory(
    directory: FileSystemDirectoryHandle,
) -> Result<Vec<DirectoryEntry>> {
    let iterator = directory.values();
    let mut entries = Vec::new();
    loop {
        let next = iterator
            .next()
            .map_err(|error| storage_error(error, ErrorKind::Other))?;
        let next: js_sys::IteratorNext = JsFuture::from(next)
            .await
            .map_err(|error| storage_error(error, ErrorKind::Other))?
            .unchecked_into();
        if next.done() {
            return Ok(entries);
        }
        let child: FileSystemHandle = next
            .value()
            .dyn_into()
            .map_err(|_| invalid_data("expected a browser filesystem handle"))?;
        let kind = match child.kind() {
            FileSystemHandleKind::File => DirectoryEntryKind::File,
            FileSystemHandleKind::Directory => DirectoryEntryKind::Directory,
            _ => DirectoryEntryKind::Other,
        };
        entries.push(DirectoryEntry {
            name: child.name().into(),
            kind,
        });
    }
}

struct Snapshot {
    files: HashMap<PathBuf, File>,
    children: HashMap<PathBuf, HashMap<OsString, DirectoryEntryKind>>,
}

impl Snapshot {
    fn from_files(files: FileList) -> Result<Self> {
        let mut snapshot = Self {
            files: HashMap::new(),
            children: HashMap::from([(PathBuf::new(), HashMap::new())]),
        };
        let mut root = None;
        for index in 0..files.length() {
            let file = files
                .get(index)
                .context("file missing from browser directory selection")?;
            let selected_path = js_sys::Reflect::get(&file, &"webkitRelativePath".into())
                .map_err(|error| storage_error(error, ErrorKind::Other))?
                .as_string()
                .context("browser did not expose selected file paths")?;
            let (selected_root, relative) = selected_path
                .split_once('/')
                .context("browser did not expose a relative directory path")?;
            ensure!(
                *root.get_or_insert_with(|| selected_root.to_owned()) == selected_root,
                "browser directory selection contains multiple roots"
            );
            ensure!(
                !relative
                    .split('/')
                    .any(|part| matches!(part, "" | "." | "..") || part.contains('\0')),
                "invalid relative path in browser directory selection"
            );
            let path = PathBuf::from(relative);
            let mut entry = path.as_path();
            let mut kind = DirectoryEntryKind::File;
            while let Some(parent) = entry.parent() {
                let name = entry
                    .file_name()
                    .context("invalid browser directory entry")?;
                let previous = snapshot
                    .children
                    .entry(parent.to_owned())
                    .or_default()
                    .insert(name.to_owned(), kind);
                ensure!(
                    previous.is_none_or(|old| old == kind),
                    "conflicting browser directory entries"
                );
                entry = parent;
                kind = DirectoryEntryKind::Directory;
            }
            ensure!(
                snapshot.files.insert(path, file).is_none(),
                "duplicate browser file path"
            );
        }
        Ok(snapshot)
    }

    fn file_at(&self, path: &Path) -> Result<File> {
        self.files.get(path).cloned().ok_or_else(|| {
            let kind = if self.children.contains_key(path) {
                ErrorKind::IsADirectory
            } else {
                ErrorKind::NotFound
            };
            io::Error::new(kind, "file is unavailable in the selected directory").into()
        })
    }

    fn list(&self, path: &Path) -> Result<Vec<DirectoryEntry>> {
        let children = self.children.get(path).ok_or_else(|| {
            let kind = if self.files.contains_key(path) {
                ErrorKind::NotADirectory
            } else {
                ErrorKind::NotFound
            };
            io::Error::new(kind, "directory is unavailable in the selection")
        })?;
        Ok(children
            .iter()
            .map(|(name, kind)| DirectoryEntry {
                name: name.clone(),
                kind: *kind,
            })
            .collect())
    }
}

fn exception_named(error: &JsValue, name: &str) -> bool {
    error
        .dyn_ref::<DomException>()
        .is_some_and(|error| error.name() == name)
}

pub(super) fn storage_error(error: JsValue, mismatch: ErrorKind) -> io::Error {
    let name = error.dyn_ref::<DomException>().map(DomException::name);
    let kind = match name.as_deref() {
        Some("NotFoundError") => ErrorKind::NotFound,
        Some("NotAllowedError" | "SecurityError") => ErrorKind::PermissionDenied,
        Some("TypeMismatchError") => mismatch,
        Some("AlreadyExistsError") => ErrorKind::AlreadyExists,
        Some("NotSupportedError") => ErrorKind::Unsupported,
        Some("QuotaExceededError") => ErrorKind::StorageFull,
        Some("NoModificationAllowedError") => ErrorKind::WouldBlock,
        _ => ErrorKind::Other,
    };
    io::Error::new(kind, format!("browser filesystem: {error:?}"))
}

pub(super) fn invalid_data(message: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}
