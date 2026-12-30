//! macOS platform implementation for Solor using AppKit, Core Graphics, and optional Metal.
#![cfg(target_os = "macos")]

mod accessibility;
mod app;
mod audio_outputs;
pub use audio_outputs::{
    AudioOutputUpdates, authorize_audio_outputs, observe_audio_outputs, request_audio_output,
};
mod buffer;
mod clipboard;
mod cursor;
mod display_link;
mod drag;
mod events;
mod file_picker;
mod font;
pub use file_picker::{select_directories, select_files, select_save_path};
#[cfg(feature = "gpu")]
mod gpu;
mod ime;
mod life;
mod menu;
mod motion;
#[cfg(feature = "notifications")]
mod notifications;
mod placement;
mod pointer;
mod popup;
mod resources;
mod sharing;
#[cfg(feature = "tray")]
mod tray;
mod url_requests;
mod wake;
mod window;

pub use app::{MacApplication, MacOs};
pub use clipboard::MacClipboard;
pub use font::system_ui_font;
#[cfg(feature = "notifications")]
pub use notifications::NotificationCenter;
pub use pointer::MacWindowExt;
pub use resources::{
    app_lifecycle, observe_app_lifecycle, observe_memory_trim, observe_thermal_state, thermal_state,
};
pub use sharing::share;
pub use solor::platform::ApplicationSender;
#[cfg(feature = "tray")]
pub use tray::StatusNotifier;
pub use url_requests::{UrlRequests, open_url_requests};

/// Opens a URL with the default application through AppKit.
pub fn open_url(url: &str) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    let url = NSURL::URLWithString(&NSString::from_str(url)).context("invalid URL")?;
    anyhow::ensure!(
        NSWorkspace::sharedWorkspace().openURL(&url),
        "could not open URL"
    );
    Ok(())
}

/// Selects a local file or directory in Finder.
pub fn reveal_path(path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSURL};

    let directory = path.symlink_metadata()?.is_dir();
    objc2::rc::autoreleasepool(|_| {
        let url = if directory {
            NSURL::from_directory_path(path)
        } else {
            NSURL::from_file_path(path)
        }
        .context("invalid local file path")?;
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
        Ok(())
    })
}

/// Opens a local file with its default application through AppKit.
pub fn open_file_with_system(path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSURL;

    let url = NSURL::from_file_path(path).context("invalid local file path")?;
    anyhow::ensure!(
        NSWorkspace::sharedWorkspace().openURL(&url),
        "could not open the file"
    );
    Ok(())
}

/// Reports an opened local file to macOS Recent Documents (`NSDocumentController`).
pub fn add_recent_document(path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::{Context as _, ensure};
    use dispatch2::DispatchQueue;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSDocumentController;
    use objc2_foundation::NSURL;

    let path = std::path::absolute(path)?;
    ensure!(path.metadata()?.is_file(), "expected a file");
    let _ = NSURL::from_file_path(&path).context("invalid local file path")?;

    let record = move |mtm: MainThreadMarker| {
        if let Some(url) = NSURL::from_file_path(&path) {
            NSDocumentController::sharedDocumentController(mtm).noteNewRecentDocumentURL(&url);
        }
    };

    if let Some(mtm) = MainThreadMarker::new() {
        record(mtm);
    } else {
        DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                record(mtm);
            }
        });
    }
    Ok(())
}
