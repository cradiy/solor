#![allow(unsafe_code)]

use anyhow::{Context, Result, ensure};
use futures_channel::oneshot;
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
    },
    core::{HSTRING, PCWSTR, w},
};
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::GetActiveWindow,
        WindowsAndMessaging::{GetWindowThreadProcessId, SW_SHOWNORMAL},
    },
};

/// Opens a serialized HTTP or HTTPS URL with the registered Windows handler.
pub async fn open_url(url: &str) -> Result<()> {
    ensure!(
        (url.starts_with("http://") || url.starts_with("https://")) && !url.contains('\0'),
        "expected an HTTP or HTTPS URL"
    );
    let url = HSTRING::from(url);
    run(move |owner| {
        let mut request = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: owner.unwrap_or_default(),
            lpVerb: w!("open"),
            lpFile: PCWSTR(url.as_ptr()),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: The STA and UTF-16 target stay alive until the Shell finishes
        // dispatching the request. This thread has no message pump after return.
        unsafe { ShellExecuteExW(&mut request) }.context("Windows could not open the URL")
    })
    .await
}

// Shell handlers and modal dialogs can block. Keep them off the UI thread and shared I/O pool.
pub(super) async fn run<T: Send + 'static>(
    run: impl FnOnce(Option<HWND>) -> Result<T> + Send + 'static,
) -> Result<T> {
    // SAFETY: Both calls query the invoking thread. HWND is an opaque OS identifier.
    let (owner, thread) = unsafe { (GetActiveWindow() as usize, GetCurrentThreadId()) };
    let work = move || {
        // SAFETY: This fresh thread owns the apartment until all shell interfaces drop.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _apartment = Apartment;
        let owner = if owner == 0 {
            None
        } else {
            let hwnd = HWND(owner as _);
            // SAFETY: The OS checks the handle without borrowing window state.
            ensure!(
                unsafe { GetWindowThreadProcessId(hwnd.0, std::ptr::null_mut()) } == thread,
                "owner window closed"
            );
            Some(hwnd)
        };
        run(owner)
    };
    let (tx, rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("solor-shell".into())
        .spawn(move || {
            let _ = tx.send(work());
        })?;
    rx.await.context("Windows shell worker stopped")?
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Paired with one successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() }
    }
}
