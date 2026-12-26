#![allow(unsafe_code)]

use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use futures_channel::oneshot;
use solor::platform::{FileFilter, FilePickerOptions, PickerOptions};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::*,
        UI::Shell::{Common::COMDLG_FILTERSPEC, *},
    },
    core::{HRESULT, HSTRING, PCWSTR, w},
};
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{Input::KeyboardAndMouse::GetActiveWindow, WindowsAndMessaging::GetWindowThreadProcessId},
};

const ALL_FILES: COMDLG_FILTERSPEC = COMDLG_FILTERSPEC {
    pszName: w!("All files"),
    pszSpec: w!("*.*"),
};

/// Opens the system file picker. Cancellation returns an empty list.
pub async fn select_files(options: FilePickerOptions, multiple: bool) -> Result<Vec<PathBuf>> {
    options.validate()?;
    select_paths(options.dialog, options.filters, false, multiple).await
}

/// Opens the system folder picker. Cancellation returns an empty list.
pub async fn select_directories(options: PickerOptions, multiple: bool) -> Result<Vec<PathBuf>> {
    options.validate()?;
    select_paths(options, Vec::new(), true, multiple).await
}

async fn select_paths(
    options: PickerOptions,
    filters: Vec<FileFilter>,
    directories: bool,
    multiple: bool,
) -> Result<Vec<PathBuf>> {
    run_dialog(move |owner| {
        let patterns: Vec<_> = filters
            .iter()
            .map(|filter| {
                let pattern = format!("*.{}", filter.extensions.join(";*."));
                (HSTRING::from(filter.name.as_str()), HSTRING::from(pattern))
            })
            .collect();
        let specs: Vec<_> = patterns
            .iter()
            .map(|(name, pattern)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            })
            .collect();

        // SAFETY: The dialog and its shell items stay in this STA. The strings
        // backing the filter specs outlive the dialog.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut flags =
                dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_FILEMUSTEXIST;
            if directories {
                flags |= FOS_PICKFOLDERS;
            }
            if multiple {
                flags |= FOS_ALLOWMULTISELECT;
            }
            dialog.SetOptions(flags)?;
            if !specs.is_empty() {
                dialog.SetFileTypes(&specs)?;
            } else if !directories {
                dialog.SetFileTypes(&[ALL_FILES])?;
            }
            if let Some(title) = options.title {
                dialog.SetTitle(&HSTRING::from(title))?;
            }
            if let Some(label) = options.accept_label {
                dialog.SetOkButtonLabel(&HSTRING::from(label))?;
            }
            if let Some(dir) = options.initial_directory
                && dir.is_dir()
            {
                let path = std::path::absolute(dir)?;
                let folder: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(path.as_path()), None)?;
                dialog.SetFolder(&folder)?;
            }
            if !show(&dialog, owner)? {
                return Ok(Vec::new());
            }
            let items = dialog.GetResults()?;
            (0..items.GetCount()?)
                .map(|i| item_path(&items.GetItemAt(i)?))
                .collect()
        }
    })
    .await
}

/// Chooses a destination without creating or truncating the file.
pub async fn select_save_path(suggested_name: &str) -> Result<Option<PathBuf>> {
    ensure!(!suggested_name.contains('\0'), "invalid file name");
    let name = suggested_name.to_owned();
    run_dialog(move |owner| {
        // SAFETY: All interfaces are created and released on the initialized STA.
        unsafe {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_OVERWRITEPROMPT,
            )?;
            dialog.SetFileTypes(&[ALL_FILES])?;
            dialog.SetFileName(&HSTRING::from(&name))?;
            if let Some(ext) = Path::new(&name).extension().filter(|ext| !ext.is_empty()) {
                dialog.SetDefaultExtension(&HSTRING::from(ext))?;
            }
            if !show(&dialog, owner)? {
                return Ok(None);
            }
            item_path(&dialog.GetResult()?).map(Some)
        }
    })
    .await
}

fn item_path(item: &IShellItem) -> Result<PathBuf> {
    // SAFETY: GetDisplayName returns a task-allocated, terminated UTF-16 string.
    // Copy the native units before releasing the shell's allocation.
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path.into())
    }
}

fn show(dialog: &IFileDialog, owner: Option<HWND>) -> Result<bool> {
    // SAFETY: The dialog is shown on its creating STA with the invoking window as owner.
    match unsafe { dialog.Show(owner) } {
        Ok(()) => Ok(true),
        Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

// Show runs a modal message loop. Keep it off both the UI thread and the shared I/O pool.
async fn run_dialog<T: Send + 'static>(
    run: impl FnOnce(Option<HWND>) -> Result<T> + Send + 'static,
) -> Result<T> {
    // SAFETY: Both calls query the invoking thread. HWND is an opaque OS identifier.
    let (owner, thread) = unsafe { (GetActiveWindow() as usize, GetCurrentThreadId()) };
    let work = move || {
        // SAFETY: This fresh thread owns the apartment until all dialog interfaces drop.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _apartment = Apartment;
        let owner = if owner == 0 {
            None
        } else {
            let hwnd = HWND(owner as _);
            // SAFETY: The OS checks the handle without borrowing window state.
            ensure!(
                unsafe { GetWindowThreadProcessId(hwnd.0, std::ptr::null_mut()) } == thread,
                "picker window closed"
            );
            Some(hwnd)
        };
        run(owner)
    };
    let (tx, rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("solor-file-picker".into())
        .spawn(move || {
            let _ = tx.send(work());
        })?;
    rx.await.context("Windows file picker stopped")?
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Paired with one successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() }
    }
}
