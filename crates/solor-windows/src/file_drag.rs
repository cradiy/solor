#![allow(unsafe_code)]

use std::{future::ready, io, path::PathBuf, ptr::null_mut};

use futures_channel::oneshot;
use solor::platform::{FileDrag, PlatformWindow};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{CoTaskMemFree, IDataObject},
            Ole::DROPEFFECT_COPY,
        },
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
            SHParseDisplayName,
        },
    },
    core::HSTRING,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, ReleaseCapture, VK_LBUTTON,
};

use super::Window;

pub(super) struct Request {
    paths: Vec<PathBuf>,
    result: oneshot::Sender<io::Result<bool>>,
}

pub(super) fn request(window: &Window, paths: Vec<PathBuf>) -> FileDrag {
    if window.file_drag.borrow().is_some() {
        return Box::pin(ready(Err(io::ErrorKind::WouldBlock.into())));
    }
    if !can_drag(window) {
        return Box::pin(ready(Ok(false)));
    }
    let (result, receive) = oneshot::channel();
    window.file_drag.replace(Some(Request { paths, result }));
    window.waker.wake_by_ref();
    Box::pin(async move { receive.await.unwrap_or(Ok(false)) })
}

pub(super) fn can_drag(window: &Window) -> bool {
    // SAFETY: Both queries read input state on the window thread.
    window.is_open()
        && !window.blocked()
        && unsafe { GetCapture() == window.native.hwnd && GetKeyState(VK_LBUTTON.into()) < 0 }
}

impl Request {
    pub(super) fn run(self, window: &Window) {
        if !self.result.is_canceled() && can_drag(window) {
            let _ = self.result.send(offer(window, &self.paths));
        }
    }
}

struct Items(Vec<*const ITEMIDLIST>);

impl Drop for Items {
    fn drop(&mut self) {
        for item in &self.0 {
            // SAFETY: Each successful SHParseDisplayName returned one task allocation.
            unsafe { CoTaskMemFree(Some(item.cast())) };
        }
    }
}

fn offer(window: &Window, paths: &[PathBuf]) -> io::Result<bool> {
    let mut items = Items(Vec::with_capacity(paths.len()));
    // SAFETY: The absolute PIDLs outlive array creation. All shell objects and
    // the source HWND stay on the window's OLE apartment throughout the drag.
    unsafe {
        for path in paths {
            let mut id = null_mut();
            SHParseDisplayName(&HSTRING::from(path.as_path()), None, &mut id, 0, None)?;
            items.0.push(id);
        }
        let array = SHCreateShellItemArrayFromIDLists(&items.0)?;
        let data: IDataObject = array.BindToHandler(None, &BHID_DataObject)?;
        if !can_drag(window) {
            return Ok(false);
        }
        // WM_CAPTURECHANGED cancels the original Solor press before OLE takes over.
        if ReleaseCapture() == 0 {
            return Err(io::Error::last_os_error());
        }
        let effect = SHDoDragDrop(Some(HWND(window.native.hwnd)), &data, None, DROPEFFECT_COPY)?;
        Ok(effect.contains(DROPEFFECT_COPY))
    }
}
