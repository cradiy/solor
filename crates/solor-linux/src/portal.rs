use std::{
    os::unix::ffi::OsStrExt,
    path::{Path as FsPath, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use dbus::{
    Message, Path,
    arg::{PropMap, Variant, prop_cast},
    blocking::{Connection, stdintf::org_freedesktop_dbus::Properties},
    message::MatchRule,
};
use futures_channel::oneshot;
use solor::platform::{FileFilter, FilePickerOptions, PickerOptions};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
const FILE_CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const OPEN_URI: &str = "org.freedesktop.portal.OpenURI";
const PORTAL_REQUEST: &str = "org.freedesktop.portal.Request";
const CALL_TIMEOUT: Duration = Duration::from_secs(25);

/// Opens the desktop portal's file chooser. Cancelling returns an empty list.
pub async fn select_files(options: FilePickerOptions, multiple: bool) -> Result<Vec<PathBuf>> {
    options.validate()?;
    select_paths(options.dialog, options.filters, false, multiple).await
}

/// Opens the desktop portal's folder chooser. Cancelling returns an empty list.
pub async fn select_directories(options: PickerOptions, multiple: bool) -> Result<Vec<PathBuf>> {
    options.validate()?;
    select_paths(options, Vec::new(), true, multiple).await
}

async fn select_paths(
    picker: PickerOptions,
    filters: Vec<FileFilter>,
    directories: bool,
    multiple: bool,
) -> Result<Vec<PathBuf>> {
    on_portal_thread(move |conn, cancelled| {
        open_paths(conn, picker, filters, directories, multiple, cancelled)
    })
    .await
}

/// Opens the desktop portal's save dialog. Cancelling returns `None`.
pub async fn select_save_path(suggested_name: &str) -> Result<Option<PathBuf>> {
    ensure!(
        !suggested_name.contains('\0'),
        "the suggested name contains a NUL byte"
    );
    let name = suggested_name.to_owned();
    on_portal_thread(move |conn, cancelled| {
        let mut options = PropMap::new();
        options.insert("current_name".into(), Variant(Box::new(name)));
        let call = Message::new_method_call(PORTAL, DESKTOP_PATH, FILE_CHOOSER, "SaveFile")
            .map_err(anyhow::Error::msg)?
            .append3("", "Save File", options);
        let Some(values) = request(conn, call, cancelled).context("open the system save dialog")?
        else {
            return Ok(None);
        };
        Ok(selected_paths(values, false)?.pop())
    })
    .await
}

/// Opens a URL with the default application through the desktop portal.
pub async fn open_url(url: &str) -> Result<()> {
    let url = url.to_owned();
    on_portal_thread(move |conn, cancelled| {
        let call = Message::new_method_call(PORTAL, DESKTOP_PATH, OPEN_URI, "OpenURI")
            .map_err(anyhow::Error::msg)?
            .append3("", url, PropMap::new());
        request(conn, call, cancelled)?.context("opening the URL was cancelled")?;
        Ok(())
    })
    .await
}

/// Asks the session's FileManager1 service to select a file or directory.
pub async fn reveal_path(path: &FsPath) -> Result<()> {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};

    const PATH: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'/')
        .remove(b'-')
        .remove(b'.')
        .remove(b'_')
        .remove(b'~');

    let path = std::path::absolute(path)?;
    on_portal_thread(move |conn, _| {
        path.symlink_metadata()?;
        let uri = format!(
            "file://{}",
            percent_encode(path.as_os_str().as_bytes(), PATH)
        );
        let manager = conn.with_proxy(
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            CALL_TIMEOUT,
        );
        let _: () =
            manager.method_call("org.freedesktop.FileManager1", "ShowItems", (vec![uri], ""))?;
        Ok(())
    })
    .await
}

/// Opens a local file through the desktop portal without requesting write access.
pub async fn open_file_with_system(path: &FsPath) -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};

    let path = path.to_owned();
    on_portal_thread(move |conn, cancelled| {
        let file = open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(std::io::Error::from)
        .context("open the file for the desktop portal")?;
        let mut options = PropMap::new();
        options.insert("writable".into(), Variant(Box::new(false)));
        let call = Message::new_method_call(PORTAL, DESKTOP_PATH, OPEN_URI, "OpenFile")
            .map_err(anyhow::Error::msg)?
            .append3("", file, options);
        request(conn, call, cancelled)?.context("opening the file was cancelled")?;
        Ok(())
    })
    .await
}

async fn on_portal_thread<T: Send + 'static>(
    work: impl FnOnce(&Connection, &dyn Fn() -> bool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = oneshot::channel();
    thread::Builder::new()
        .name("solor-desktop-portal".into())
        .spawn(move || {
            let result = Connection::new_session()
                .context("connect to the desktop session bus")
                .and_then(|conn| work(&conn, &|| tx.is_canceled()));
            let _ = tx.send(result);
        })?;
    rx.await?
}

fn open_paths(
    conn: &Connection,
    picker: PickerOptions,
    filters: Vec<FileFilter>,
    directories: bool,
    multiple: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<PathBuf>> {
    let mut options = PropMap::new();
    options.insert("multiple".into(), Variant(Box::new(multiple)));
    if directories {
        let portal = conn.with_proxy(PORTAL, DESKTOP_PATH, CALL_TIMEOUT);
        let version: u32 = portal.get(FILE_CHOOSER, "version")?;
        ensure!(
            version >= 3,
            "the desktop portal does not support selecting folders"
        );
        options.insert("directory".into(), Variant(Box::new(true)));
    }
    if let Some(label) = picker.accept_label {
        options.insert("accept_label".into(), Variant(Box::new(label)));
    }
    if let Some(directory) = picker.initial_directory {
        let mut bytes = std::path::absolute(directory)?
            .as_os_str()
            .as_bytes()
            .to_vec();
        bytes.push(0);
        options.insert("current_folder".into(), Variant(Box::new(bytes)));
    }
    if !filters.is_empty() {
        let filters: Vec<_> = filters
            .into_iter()
            .map(|filter| {
                let patterns: Vec<_> = filter
                    .extensions
                    .iter()
                    .map(|ext| (0u32, extension_glob(ext)))
                    .collect();
                (filter.name, patterns)
            })
            .collect();
        options.insert("filters".into(), Variant(Box::new(filters)));
    }
    let title = picker
        .title
        .as_deref()
        .unwrap_or(match (directories, multiple) {
            (true, true) => "Open Folders",
            (true, false) => "Open Folder",
            (false, true) => "Open Files",
            (false, false) => "Open File",
        });
    let call = Message::new_method_call(PORTAL, DESKTOP_PATH, FILE_CHOOSER, "OpenFile")
        .map_err(anyhow::Error::msg)?
        .append3("", title, options);
    let Some(values) = request(conn, call, cancelled).context("open the system file chooser")?
    else {
        return Ok(Vec::new());
    };
    selected_paths(values, multiple)
}

fn selected_paths(values: PropMap, multiple: bool) -> Result<Vec<PathBuf>> {
    let uris =
        prop_cast::<Vec<String>>(&values, "uris").context("file chooser returned no URI list")?;
    ensure!(
        !uris.is_empty() && (multiple || uris.len() == 1),
        "unexpected file selection size"
    );
    uris.iter()
        .map(|uri| {
            crate::file_uri::local_path(uri)
                .context("file chooser returned a non-local or invalid URI")
        })
        .collect()
}

fn request(
    conn: &Connection,
    call: Message,
    cancelled: impl Fn() -> bool,
) -> Result<Option<PropMap>> {
    // Subscribe before sending the call. The portal may respond before the reply is dispatched.
    let response = MatchRule::new_signal(PORTAL_REQUEST, "Response").with_sender(PORTAL);
    conn.add_match_no_cb(&response.match_str())?;
    let owner_changed = MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged")
        .with_strict_sender("org.freedesktop.DBus");
    conn.add_match_no_cb(&format!("{},arg0='{PORTAL}'", owner_changed.match_str()))?;
    let channel = conn.channel();
    let reply = channel.send_with_reply_and_block(call, CALL_TIMEOUT)?;
    let path: Path = reply.read1()?;
    let owner = reply.sender().context("missing portal sender")?;
    let response = response
        .with_strict_sender(owner.clone())
        .with_path(path.clone());

    loop {
        if cancelled() {
            let proxy = conn.with_proxy(owner, path, CALL_TIMEOUT);
            let _: () = proxy.method_call(PORTAL_REQUEST, "Close", ())?;
            return Ok(None);
        }
        let Some(msg) = channel.blocking_pop_message(Duration::from_millis(500))? else {
            continue;
        };
        if response.matches(&msg) {
            let (status, values): (u32, PropMap) = msg.read2()?;
            if status == 1 {
                return Ok(None);
            }
            ensure!(status == 0, "desktop portal returned response {status}");
            return Ok(Some(values));
        }
        if owner_changed.matches(&msg) {
            let (name, previous, _): (&str, &str, &str) = msg.read3()?;
            if name == PORTAL && previous == &*owner {
                bail!("desktop portal disconnected before responding");
            }
        }
    }
}

fn extension_glob(extension: &str) -> String {
    let mut glob = String::from("*.");
    for c in extension.chars() {
        if c.is_ascii_alphabetic() {
            glob.extend(['[', c.to_ascii_lowercase(), c.to_ascii_uppercase(), ']']);
        } else {
            glob.push(c);
        }
    }
    glob
}
