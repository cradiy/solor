use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path as FsPath, PathBuf},
    process::{Command, Stdio},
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
use solor::{
    Instant,
    platform::{FileFilter, FilePickerOptions, PickerOptions},
};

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

/// Opens a URL with the default application, preferring native XDG launchers outside sandboxes
/// and falling back to the desktop portal.
///
/// Outside sandboxes, `Ok(())` means launching was initiated without an immediate launcher error;
/// once a launcher outlives its startup probe window it is detached without retrying so the target
/// application is never opened twice. Late non-zero exits from detached launchers are logged.
pub async fn open_url(url: &str) -> Result<()> {
    let url = url.to_owned();
    on_open_thread(move |cancelled| {
        if is_sandboxed() {
            return open_url_via_portal(&url, cancelled);
        }
        let launcher_err = match open_target_with_desktop_launchers(OsStr::new(&url)) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        open_url_via_portal(&url, cancelled).with_context(|| {
            format!("desktop launchers failed ({launcher_err}); portal fallback also failed")
        })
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

/// Opens a local file or directory with the default system handler.
///
/// Outside Flatpak/Snap sandboxes this prefers `gio open` and `xdg-open` so sessions without an
/// `org.freedesktop.portal.AppChooser` backend (such as Afar) still open files reliably, falling
/// back to `org.freedesktop.portal.OpenURI` when desktop launchers are unavailable or fail during
/// startup.
///
/// Because `xdg-open` on minimal desktops can run the launched handler synchronously, `Ok(())`
/// after the startup probe window indicates that the launch was initiated rather than confirming
/// final handler success. Detached launchers are never retried (avoiding duplicate opens), and any
/// late non-zero exit is logged as a warning while reaping the child.
pub async fn open_file_with_system(path: &FsPath) -> Result<()> {
    let path = std::path::absolute(path)?;
    on_open_thread(move |cancelled| {
        let metadata = std::fs::metadata(&path)
            .with_context(|| format!("inspect path to open: {}", path.display()))?;
        let is_dir = metadata.is_dir();
        if is_sandboxed() {
            return open_path_via_portal(&path, is_dir, cancelled);
        }
        let launcher_err = match open_target_with_desktop_launchers(path.as_os_str()) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        open_path_via_portal(&path, is_dir, cancelled).with_context(|| {
            format!("desktop launchers failed ({launcher_err}); portal fallback also failed")
        })
    })
    .await
}

fn is_sandboxed() -> bool {
    FsPath::new("/.flatpak-info").exists() || std::env::var_os("SNAP").is_some()
}

struct LauncherSpec<'a> {
    program: &'a str,
    args: &'a [&'a str],
    max_wait: Duration,
}

fn open_target_with_desktop_launchers(target: &OsStr) -> Result<()> {
    const LAUNCHERS: [LauncherSpec<'static>; 2] = [
        LauncherSpec {
            program: "gio",
            args: &["open"],
            max_wait: Duration::from_secs(2),
        },
        LauncherSpec {
            program: "xdg-open",
            args: &[],
            // Minimal Wayland desktops can run xdg-open's open_generic synchronously until the
            // launched app closes; only wait long enough to catch immediate launch failures.
            max_wait: Duration::from_millis(300),
        },
    ];
    run_launchers(&LAUNCHERS, target)
}

fn run_launchers(launchers: &[LauncherSpec<'_>], target: &OsStr) -> Result<()> {
    let mut errors = Vec::new();
    for spec in launchers {
        match run_single_launcher(spec, target) {
            Ok(()) => return Ok(()),
            Err(err) => errors.push(format!("{}: {err}", spec.program)),
        }
    }
    bail!("{}", errors.join("; "))
}

fn run_single_launcher(spec: &LauncherSpec<'_>, target: &OsStr) -> Result<()> {
    let mut child = Command::new(spec.program)
        .args(spec.args)
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("spawn `{}`", spec.program))?;

    let deadline = Instant::now() + spec.max_wait;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "`{}` exited with {status}", spec.program);
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            // Reap the detached launcher in the background so it never becomes a zombie, and log
            // late non-zero exits instead of retrying (which could open the target twice).
            let program = spec.program.to_owned();
            let _ = thread::Builder::new()
                .name("solor-open-reaper".into())
                .spawn(move || match child.wait() {
                    Ok(status) if !status.success() => {
                        log::warn!("detached launcher `{program}` exited late with {status}");
                    }
                    Err(err) => {
                        log::warn!("failed to reap detached launcher `{program}`: {err}");
                    }
                    _ => {}
                });
            return Ok(());
        }
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn open_url_via_portal(url: &str, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let conn = Connection::new_session().context("connect to the desktop session bus")?;
    let call = Message::new_method_call(PORTAL, DESKTOP_PATH, OPEN_URI, "OpenURI")
        .map_err(anyhow::Error::msg)?
        .append3("", url, PropMap::new());
    request(&conn, call, cancelled)?.context("opening the URL was cancelled")?;
    Ok(())
}

fn open_path_via_portal(path: &FsPath, is_dir: bool, cancelled: &dyn Fn() -> bool) -> Result<()> {
    use rustix::fs::{Mode, OFlags, open};

    let conn = Connection::new_session().context("connect to the desktop session bus")?;
    if is_dir {
        let dir = open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(std::io::Error::from)
        .context("open the directory for the desktop portal")?;
        let call = Message::new_method_call(PORTAL, DESKTOP_PATH, OPEN_URI, "OpenDirectory")
            .map_err(anyhow::Error::msg)?
            .append3("", dir, PropMap::new());
        request(&conn, call, cancelled)?.context("opening the directory was cancelled")?;
        return Ok(());
    }

    let (file, writable) = match open(
        path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    ) {
        Ok(file) => (file, true),
        Err(_) => (
            open(
                path,
                OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .map_err(std::io::Error::from)
            .context("open the file for the desktop portal")?,
            false,
        ),
    };
    let mut options = PropMap::new();
    options.insert("writable".into(), Variant(Box::new(writable)));
    let call = Message::new_method_call(PORTAL, DESKTOP_PATH, OPEN_URI, "OpenFile")
        .map_err(anyhow::Error::msg)?
        .append3("", file, options);
    request(&conn, call, cancelled)?.context("opening the file was cancelled")?;
    Ok(())
}

async fn on_open_thread<T: Send + 'static>(
    work: impl FnOnce(&dyn Fn() -> bool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = oneshot::channel();
    thread::Builder::new()
        .name("solor-desktop-open".into())
        .spawn(move || {
            let result = work(&|| tx.is_canceled());
            let _ = tx.send(result);
        })?;
    rx.await?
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

#[cfg(test)]
#[path = "../tests/unit/portal.rs"]
mod tests;
