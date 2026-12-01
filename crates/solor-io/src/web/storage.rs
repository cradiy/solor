use super::{
    BrowserResource,
    directory::{directory_at, invalid_data, list_directory, snapshot, storage_error},
    file::{metadata, snapshot_reader},
    writer::open_writer,
};
use crate::{
    CreateOptions, DirectoryEntry, FileHandle, FileMetadata, FileReader, FileSystem, FileWriter,
    LocationHandle, PlatformFile, PlatformLocation, PlatformLocations, SystemLocation, WriteMode,
    WriteOptions, unsupported,
};
use anyhow::{Context as _, Result};
use futures::future::LocalBoxFuture;
use std::{
    ffi::{OsStr, OsString},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortSignal, FileSystemDirectoryHandle, FileSystemFileHandle};

#[wasm_bindgen(module = "/src/web/storage.js")]
extern "C" {
    #[wasm_bindgen(js_name = storageRoot)]
    fn storage_root() -> js_sys::Promise;
    #[wasm_bindgen(js_name = storageCanMutate)]
    fn storage_can_mutate() -> bool;
    #[wasm_bindgen(js_name = storageCanWrite)]
    fn storage_can_write() -> bool;
    #[wasm_bindgen(js_name = createStorageFile)]
    fn create_storage_file(
        directory: &FileSystemDirectoryHandle,
        name: &str,
        key: &str,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name = deleteStorageFile)]
    fn delete_storage_file(
        directory: &FileSystemDirectoryHandle,
        name: &str,
        key: &str,
    ) -> js_sys::Promise;
    #[wasm_bindgen(js_name = openStorageWriter)]
    fn open_storage_writer(
        directory: &FileSystemDirectoryHandle,
        name: &str,
        key: &str,
        append: bool,
        existing_only: bool,
        signal: &AbortSignal,
    ) -> js_sys::Promise;
}

const STORAGE_ROOT: &str = "solor";

pub(crate) fn app_storage(app_id: &str) -> FileSystem {
    FileSystem::new(AppStorage(app_id.into()))
}

struct AppStorage(String);

impl PlatformLocations for AppStorage {
    fn location(&self, kind: SystemLocation) -> LocalBoxFuture<'static, Result<LocationHandle>> {
        let app_id = self.0.clone();
        Box::pin(async move {
            let name = match kind {
                SystemLocation::AppData => "data",
                SystemLocation::AppConfig => "config",
                SystemLocation::Cache => "cache",
                _ => return Err(unsupported("Web cannot discover public system directories")),
            };
            let prefix = format!("{STORAGE_ROOT}/{app_id}/{name}");
            let root = browser_result(storage_root())
                .await?
                .dyn_into::<FileSystemDirectoryHandle>()
                .map_err(|_| invalid_data("expected an origin-private filesystem root"))?;
            let directory = directory_at(root, Path::new(&prefix), true).await?;
            Ok(LocationHandle::new(StorageDirectory {
                root: BrowserResource::new(directory),
                prefix: prefix.into(),
                can_mutate: storage_can_mutate(),
                can_write: storage_can_write(),
            }))
        })
    }
}

#[derive(Clone, Debug)]
struct StorageDirectory {
    root: BrowserResource<FileSystemDirectoryHandle>,
    prefix: Arc<str>,
    can_mutate: bool,
    can_write: bool,
}

impl StorageDirectory {
    async fn directory(
        &self,
        relative_path: &Path,
        create: bool,
    ) -> Result<FileSystemDirectoryHandle> {
        let root = self
            .root
            .with(Clone::clone)
            .context("browser storage must be accessed on its owning thread")?;
        directory_at(root, relative_path, create).await
    }

    fn file(&self, path: PathBuf) -> Result<StorageFile> {
        let name = path.file_name().context("expected a file path")?.to_owned();
        let key = format!(
            "{}/{}",
            self.prefix,
            path.to_str()
                .context("browser file paths require Unicode")?
        );
        Ok(StorageFile {
            directory: self.clone(),
            name,
            path,
            key,
        })
    }
}

impl PlatformLocation for StorageDirectory {
    fn create_dir(&self, relative_path: String) -> LocalBoxFuture<'static, Result<()>> {
        let directory = self.clone();
        Box::pin(async move {
            directory
                .directory(Path::new(&relative_path), true)
                .await
                .map(drop)
        })
    }

    fn open_file(&self, relative_path: PathBuf) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let file = self.file(relative_path);
        Box::pin(async move {
            let file = file?;
            file.handle().await?;
            Ok(file.into_handle())
        })
    }

    fn read_dir(
        &self,
        relative_path: PathBuf,
    ) -> LocalBoxFuture<'static, Result<Vec<DirectoryEntry>>> {
        let directory = self.clone();
        Box::pin(
            async move { list_directory(directory.directory(&relative_path, false).await?).await },
        )
    }

    fn file(&self, relative_path: &str) -> Result<FileHandle> {
        Ok(self.file(PathBuf::from(relative_path))?.into_handle())
    }

    fn create_file(
        &self,
        relative_path: String,
        _options: CreateOptions,
    ) -> LocalBoxFuture<'static, Result<FileHandle>> {
        let file = self.file(PathBuf::from(relative_path));
        Box::pin(async move {
            let file = file?;
            let parent = file.parent(true).await?;
            browser_result(create_storage_file(&parent, file.name_str()?, &file.key)).await?;
            Ok(file.into_handle())
        })
    }
}

#[derive(Clone, Debug)]
struct StorageFile {
    directory: StorageDirectory,
    name: OsString,
    path: PathBuf,
    key: String,
}

impl StorageFile {
    fn into_handle(self) -> FileHandle {
        FileHandle::new(Arc::new(self))
    }

    fn name_str(&self) -> Result<&str> {
        self.name
            .to_str()
            .context("browser file names require Unicode")
    }

    async fn parent(&self, create: bool) -> Result<FileSystemDirectoryHandle> {
        let path = self.path.parent().context("expected a file path")?;
        self.directory.directory(path, create).await
    }

    async fn handle(&self) -> Result<FileSystemFileHandle> {
        let parent = self.parent(false).await?;
        JsFuture::from(parent.get_file_handle(self.name_str()?))
            .await
            .map_err(|err| storage_error(err, ErrorKind::IsADirectory))?
            .dyn_into()
            .map_err(|_| invalid_data("expected a browser storage file handle").into())
    }
}

impl PlatformFile for StorageFile {
    fn name(&self) -> &OsStr {
        &self.name
    }

    fn can_write(&self) -> bool {
        self.directory.can_write
    }

    fn can_write_atomically(&self) -> bool {
        self.can_write()
    }

    fn can_delete(&self) -> LocalBoxFuture<'static, Result<bool>> {
        let supported = self.directory.can_mutate;
        Box::pin(async move { Ok(supported) })
    }

    fn metadata(&self) -> LocalBoxFuture<'static, Result<FileMetadata>> {
        let file = self.clone();
        Box::pin(async move { Ok(metadata(&snapshot(&file.handle().await?).await?)) })
    }

    fn open_read(&self) -> LocalBoxFuture<'static, Result<FileReader>> {
        let file = self.clone();
        Box::pin(async move { snapshot_reader(snapshot(&file.handle().await?).await?) })
    }

    fn delete(&self) -> LocalBoxFuture<'static, Result<()>> {
        let file = self.clone();
        Box::pin(async move {
            let parent = file.parent(false).await?;
            browser_result(delete_storage_file(&parent, file.name_str()?, &file.key)).await?;
            Ok(())
        })
    }

    fn open_write(&self, options: WriteOptions) -> LocalBoxFuture<'static, Result<FileWriter>> {
        let file = self.clone();
        Box::pin(async move {
            if !file.can_write() {
                return Err(unsupported(
                    "browser writable storage or Web Locks are unavailable",
                ));
            }
            let parent = file.parent(false).await?;
            let name = file.name_str()?;
            open_writer(|signal| {
                open_storage_writer(
                    &parent,
                    name,
                    &file.key,
                    options.mode == WriteMode::Append,
                    options.mode == WriteMode::AtomicReplace,
                    signal,
                )
            })
            .await
        })
    }
}

async fn browser_result(pending: js_sys::Promise) -> Result<JsValue> {
    JsFuture::from(pending)
        .await
        .map_err(|err| storage_error(err, ErrorKind::IsADirectory).into())
}
