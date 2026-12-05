# File I/O

`solor-io` provides file and directory handles, independent read and write
sessions, transfers, and system storage locations. It can run without a window
or renderer. In a Solor view, await operations in a `cx.spawn` task and handle
I/O errors before updating signals.

## Handles and reading

```rust,ignore
use solor_io::FileHandle;

let file = FileHandle::from_path(path);
let metadata = file.metadata().await?;
let bytes = file.read_limited(4 * 1024 * 1024).await?;
```

Constructing or cloning a native handle performs no I/O. Relative paths resolve
against the working directory at access time. Reads follow symbolic links and
require a regular file. `name()` preserves the native name, `path()` is optional,
and metadata fields describe what the provider can report. Paths and metadata
can become stale as other actors modify the filesystem.

`read_limited` returns the complete file or `ErrorKind::FileTooLarge`. It reads
up to one byte beyond the requested limit to detect overflow. A zero limit
accepts an empty file. The check uses the bytes read from the file. To stream a
larger file, use `open_read()` and await `read_chunk()` until it returns `None`.
The default chunk size is 64 KiB. `read_exact`, `read_to_end_limited`, and `seek`
operate on the reader's own cursor. Seeking support depends on the provider.

## Writing and transfers

`open_write` selects a truncating, appending, or atomic replacement session.
`write` is a convenience method for a truncating write followed by close.
`write_stream` accepts a stream of byte chunks and requests each chunk after
the previous write completes. Native and blocking adapters split writes into
bounded chunks. `flush()` flushes the current output. `close()` finishes the
session and reports writer completion errors. `abort()` releases an unfinished
session. Ordinary writes can leave partial contents after errors or cancellation.

```rust,ignore
use solor_io::WriteOptions;

let mut writer = file.open_write(WriteOptions::atomic_replace()).await?;
writer.write_all(&contents).await?;
writer.close().await?;
```

Native atomic replacement stages a temporary file in the destination directory,
synchronizes the staged file and publishes it on successful close. The parent
must exist and be writable. Existing symlinks, directories, and read-only files
are rejected. Basic permissions are preserved. File identity, hard links,
ACLs, extended attributes, and ownership may change. The parent directory is
not synchronized as part of the operation. Concurrent saves publish in
completion order. An unsupported atomic mode returns `ErrorKind::Unsupported`.

`copy_to` creates a destination without replacing an existing file and streams
the contents into it. `move_to` copies and commits the destination, closes the
source reader, and then deletes the source. `TransferError` records which stage
failed and whether a destination may remain. A failed source deletion leaves the
completed destination available. Use `rename` for a same-directory native rename
that refuses existing targets. It returns the new handle. `delete` removes a
file permanently. `trash` uses the system trash on Linux, macOS and Windows,
and the document provider's trash on supported Android devices.
Use the corresponding capability queries and handle errors from the operation.

## Directories and bookmarks

```rust,ignore
use solor_io::{FileSystem, SystemLocation};

let filesystem = FileSystem::current("dev.example.editor")?;
let data = filesystem.location(SystemLocation::AppData).await?;
data.create_dir("Projects").await?;
let entries = data.read_dir("Projects").await?;
```

A `LocationHandle` can wrap a native or browser directory. `file` resolves a relative name
without accessing it, `open_file` checks for an existing file, and `create_file`
creates a file and missing parents without overwriting. `create_dir` creates
missing directories and accepts an existing directory. `read_dir` lists immediate
children in provider order and preserves native names. Pass an empty path to
`read_dir` to list the current location. Creation rejects empty, absolute, dot,
and parent components and uses `/` separators. Native symlinks are followed
during lookup.

Desktop locations include app data, config, cache, and the configured public
folders for downloads, documents, pictures, music, and videos. Discovery uses
XDG settings on Linux and the system's known folders on macOS and Windows.
Application data, config, and cache paths are scoped by the stable application
identifier. Folder discovery can fail when a location is unavailable.

On Web, `FileSystem::current` uses the origin-private filesystem (OPFS) in a
secure context such as HTTPS or localhost. App data, config, and cache are
separate directories scoped by origin and application identifier. Their
contents survive page reloads and remain subject to browser quotas and site
data clearing. A different scheme, host, or port uses a different origin and
storage. The Web provider does not resolve public system directories.

Origin-private files support streaming reads and writes, append, permanent
deletion, and atomic replacement of existing files. Use `create_file` to
create an empty file without overwriting, or `file` followed by `write` to
create or replace a file in an existing directory. Web writers stage changes
until `close`. Aborting or dropping a writer before closing discards its staged
contents. The provider uses Web Locks to serialize mutations to each path
across cooperating Solor contexts on the same origin. Gallery's Files page
can save, read on load, and delete a sample in app data using this API.

`persist` and `restore_location` can save and validate a native directory
bookmark. The bookmark retains an absolute path, and each access still requires
filesystem permissions. File bookmarks carry opaque, serializable references.
Use `file.persist().await` to obtain a bookmark and store it in application
settings. Use `FileSystem::current(app_id)?.restore_file(&bookmark).await` to
reopen it. Native bookmarks retain the absolute path and the handle's access
mode. On Web, writable selections store the browser file handle in IndexedDB.
Restore from a user action so the browser can request permission when needed.
Clearing site data discards stored handles. `release_file` removes the browser
bookmark record without deleting the file or closing open handles.

On Android, `persist` retains the selected document's access mode when the
picker offers a persistent grant. Save the bookmark in app data or config
and restore it with `FileSystem::current(app_id)?.restore_file(&bookmark)`.
Restoring requires the corresponding grants and a document that the provider
can still open. Existing read-only bookmarks still restore as read-only.
Releasing a bookmark releases its persistent permission modes for that URI
without deleting the file. Bookmarks for the same URI share those grants.

## Workers and cancellation

Native calls use the same process-wide queue as
[`AsyncContext::spawn_blocking`](component-api.md#blocking-work). Queue saturation
returns `ErrorKind::WouldBlock`. Dropping a future releases a queued operation
that a worker has yet to claim. A claimed operation may finish after the caller
exits. Discard a session after cancelling one of its in-progress operations.
Dropping a session schedules cleanup independently of ordinary queue admission.
`IoExecutor::new` lets a provider use a host dispatcher that outlives its sessions.

## Platform integrations

| Target | Storage support |
| --- | --- |
| Linux, macOS, Windows | Native file and directory handles, all write modes, system locations, no-clobber rename and system trash |
| Browser | Origin-private app storage, read-only imports, writable file and directory selection, and file bookmarks where available |
| Android | App-private data, config, and cache, read-only imports, writable document, save and directory selection, and persistent bookmarks where offered |

On the browser, poll the picker during user activation. Handles and readers keep
the object URL for imported files alive. File operations use the creating
browser thread. Keep an origin-private file's relative path to reopen it.
Private storage handles expose no native paths, object URLs, or persistent grants.

`solor-platform` provides `pick_file`, `pick_files`, and `pick_directory`
for Linux, macOS, Android, and the browser. Use `read_dir` to list a selected directory
and `open_file` to read a file by its relative path. The browser supports
read-only directory handles, including empty subdirectories, through
`showDirectoryPicker`. When that API is unavailable, the browser file input
supplies a snapshot of files with relative paths. Empty subdirectories are
omitted from that snapshot. Browser handles have no native path.

On Android, call `pick_directory` on the UI thread to select a read-only
document tree. Use `LocationHandle::persist` to retain access to the tree
when the picker offers a persistent grant, and `FileSystem::restore_location`
or `release_location` to restore or release it. Child handles share access
through the tree. Paths are relative to the selected directory and use
the provider's display names. Lookup reports an error if siblings share
the requested name. Android controls which directories the picker can offer.

Use `pick_file_for_edit` when saving changes to the original file.

```rust,ignore
use solor_io::WriteOptions;
use solor_platform::{FilePickerOptions, pick_file_for_edit};

let options = FilePickerOptions::files().filter("Text files", ["txt", "md"]);
if let Some(file) = pick_file_for_edit(options).await? {
    let contents = file.read().await?;
    let edited = edit_document(contents)?;
    let mode = if file.can_write_atomically() {
        WriteOptions::atomic_replace()
    } else {
        WriteOptions::truncate()
    };
    let mut writer = file.open_write(mode).await?;
    writer.write_all(&edited).await?;
    writer.close().await?;
}
```

On Web, `pick_file_for_edit` uses `showOpenFilePicker` and requests read/write
permission for the selected file. Cancelling returns `None`. A denied grant
returns `ErrorKind::PermissionDenied`, and browsers without writable selection
return `ErrorKind::Unsupported`. Directory selection and file imports use their
own picker calls.

On Android, call `pick_file_for_edit` on the UI thread. The selected document
must grant write access and advertise content writing. Cancelling returns
`None`. A document without write access returns `ErrorKind::PermissionDenied`.
Writing replaces the contents in place with `WriteOptions::truncate()`.
An interrupted write can leave partial contents. Use `pick_save_file` to
write a separate copy if you need to preserve the original.

Each read of an editable browser file takes a fresh snapshot. Writes publish
on `close`. Browser support for exclusive writers enables append and rejects a
competing writer with `ErrorKind::WouldBlock`. Append returns
`ErrorKind::Unsupported` without changing the file where exclusive writers
are unavailable. The handle gives access to the file's contents.

Use `pick_directory_for_edit(FilePickerOptions::folders())` to select a
directory with read/write access. On Web the browser must support writable
directory selection and Web Locks. Files can be deleted through their handles.

Android requires a read/write tree grant. Use `create_dir` to create missing
directories, `create_file` to create a new document, and `open_file` to look
up an existing one. `create_file` refuses to replace an existing entry.
Providers can choose a different display name for a new file. A child file
must support content writes before `WriteOptions::truncate()` can be used.
Persist the directory handle to keep both grants when offered, then restore
the directory and reopen child files by relative path.

On Android, `FileHandle::can_rename` and `can_delete` check the document
provider's capabilities for a file with a write grant. These operations
are independent of content writing. Use the handle returned by `rename`,
since the provider can change both the name and the URI. If the URI changes,
replace any stored file bookmark by persisting the returned handle when the
new grant can be retained. `delete` permanently removes the document.

Android document trash requires Android 17 (API 37) on the device. `can_trash`
checks whether the provider advertises trash support for the selected writable
document. `trash` moves it to the provider's trash. When the system or provider
lacks support, `can_trash` returns `false` and `trash` returns `ErrorKind::Unsupported`.

Use `pick_save_file("report.txt")` to choose a destination for Save As.
It returns a reusable `FileHandle`, or `None` if the picker is cancelled.
Open a writer and close it to publish the contents. The browser picker can
create or truncate the destination during selection, so prepare the data
before invoking it. Browsers without a save picker return `ErrorKind::Unsupported`.

On Android, call `pick_save_file` on the UI thread to create a new document
with the system picker. Android may adjust the file name to avoid a duplicate.
Write with `FileHandle::write` or open a stream with `WriteOptions::truncate()`.
Interrupting a write may leave an empty or partial document. If persistent
read and write grants are offered, `persist` retains both for the bookmark.

Gallery lists files in a selected folder recursively and preserves their
relative paths in the exported list. The summary reads the first selected
file with a 4 MiB limit and follows the latest selection.

Use `solor_platform::export_file("report.txt", bytes).await` with an owned
`Vec<u8>` and a suggested file name. The desktop save dialog chooses the
destination. `true` means the file has been saved by atomic replacement and
`false` means the dialog was cancelled.

On Android, `export_file` writes to the newly created document and returns
`true` after closing the provider stream. Picker cancellation returns `false`.

On Web, poll the future with the bytes ready during user activation. `true`
means a browser download was requested. The browser controls the destination,
completion and cancellation. Gallery's Files specimen exports a UTF-8 text
file listing the selection.
