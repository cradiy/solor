#![allow(unsafe_code)]

use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    rc::{Rc, Weak},
};

use solor::{
    NodeId,
    layout::Origin,
    platform::{PlatformWindow, WindowEvent},
    px,
};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, POINTL, S_OK},
        Graphics::Gdi::ScreenToClient,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject,
                STGMEDIUM, TYMED_HGLOBAL,
            },
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, HDROP, IDropTargetHelper},
    },
    core::{Ref, Result, implement},
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

use super::{Event, Mounted, Window};

pub(super) struct Ole;

impl Ole {
    pub(super) fn initialize() -> Result<Self> {
        // SAFETY: The UI thread pumps messages and drops all registrations before uninitializing.
        unsafe { OleInitialize(None)? };
        Ok(Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: Balances the successful initialization on this thread.
        unsafe { OleUninitialize() };
    }
}

pub(super) struct RegisteredWindow {
    registered: bool,
    pub(super) mounted: Rc<RefCell<dyn Mounted>>,
}

impl RegisteredWindow {
    pub(super) fn new(view: impl Mounted + 'static, registered: bool) -> Result<Self> {
        let hwnd = HWND(view.window().native.hwnd);
        let window = Rc::downgrade(view.window());
        let mounted: Rc<RefCell<dyn Mounted>> = Rc::new(RefCell::new(view));
        if !registered {
            return Ok(Self {
                mounted,
                registered,
            });
        }
        // SAFETY: The optional shell preview lives in the same apartment as the target.
        let preview =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        let target: IDropTarget = Target {
            window,
            preview,
            mounted: Rc::downgrade(&mounted),
            supported: Cell::new(false),
            hovered: Cell::new(None),
        }
        .into();
        // SAFETY: OLE retains the target and delivers callbacks in the window's STA.
        unsafe { RegisterDragDrop(hwnd, &target)? };
        Ok(Self {
            mounted,
            registered,
        })
    }
}

impl Drop for RegisteredWindow {
    fn drop(&mut self) {
        if !self.registered {
            return;
        }
        let hwnd = self.mounted.borrow().window().native.hwnd;
        // SAFETY: Registration ends before the mounted view releases its live HWND.
        unsafe {
            let _ = RevokeDragDrop(HWND(hwnd));
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    window: Weak<Window>,
    preview: Option<IDropTargetHelper>,
    mounted: Weak<RefCell<dyn Mounted>>,
    supported: Cell<bool>,
    hovered: Cell<Option<NodeId>>,
}

impl Target {
    fn hit(&self, mut client: POINT, allowed: DROPEFFECT) -> Option<NodeId> {
        if !self.supported.get() || !allowed.contains(DROPEFFECT_COPY) {
            return None;
        }
        let window = self
            .window
            .upgrade()
            .filter(|w| w.is_open() && !w.blocked())?;
        let hwnd = window.native.hwnd;
        // SAFETY: The HWND is live and client is writable for this call.
        let dpi = unsafe {
            if !ScreenToClient(HWND(hwnd), &mut client).as_bool() {
                return None;
            }
            GetDpiForWindow(hwnd)
        };
        if dpi == 0 {
            return None;
        }
        let scale = dpi as f32 / 96.;
        let mounted = self.mounted.upgrade()?;
        let view = mounted.try_borrow().ok()?;
        view.file_drop_target(Origin {
            x: px(client.x as f32 / scale),
            y: px(client.y as f32 / scale),
        })
    }

    fn update(&self, point: POINT, effect: &mut DROPEFFECT) {
        let target = self.hit(point, *effect);
        self.hover(target);
        *effect = if target.is_some() {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        };
    }

    fn hover(&self, next: Option<NodeId>) {
        let previous = self.hovered.replace(next);
        if previous == next {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            for (target, hovered) in [(previous, false), (next, true)] {
                if let Some(target) = target {
                    window
                        .native
                        .enqueue(Event::Input(WindowEvent::FileDropHover { target, hovered }));
                }
            }
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.ok()?;
        let point = POINT { x: pt.x, y: pt.y };
        // SAFETY: OLE lends the data object and writable effect for this call.
        unsafe {
            self.supported.set(data.QueryGetData(&FILES) == S_OK);
            self.update(point, &mut *effect);
            if let Some(preview) = &self.preview
                && let Some(window) = self.window.upgrade()
            {
                let _ = preview.DragEnter(HWND(window.native.hwnd), data, &point, *effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let point = POINT { x: pt.x, y: pt.y };
        // SAFETY: OLE supplies a writable in/out effect for this callback.
        unsafe {
            self.update(point, &mut *effect);
            if let Some(preview) = &self.preview {
                let _ = preview.DragOver(&point, *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.supported.set(false);
        self.hover(None);
        if let Some(preview) = &self.preview {
            // SAFETY: Ends the shell preview in its originating apartment.
            unsafe {
                let _ = preview.DragLeave();
            }
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let point = POINT { x: pt.x, y: pt.y };
        // SAFETY: OLE supplies a writable in/out effect for this callback.
        let effect = unsafe { &mut *effect };
        let target = self.hit(point, std::mem::replace(effect, DROPEFFECT_NONE));
        self.supported.set(false);
        self.hover(None);
        let data = data.ok()?;
        if let Some(target) = target
            && let Some(paths) = paths(data)
            && let Some(window) = self.window.upgrade().filter(|w| w.is_open())
        {
            window.native.enqueue(Event::Files(target, paths));
            *effect = DROPEFFECT_COPY;
        }
        if let Some(preview) = &self.preview {
            // SAFETY: The shell borrows the drop object and screen point for this call.
            unsafe {
                let _ = preview.Drop(data, &point, *effect);
            }
        }
        Ok(())
    }
}

const FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

struct Medium(STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: GetData transferred one medium, including any custom release owner.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn paths(data: &IDataObject) -> Option<Vec<PathBuf>> {
    // SAFETY: Query only a CF_HDROP HGLOBAL and keep its medium alive for every
    // DragQueryFileW call. The buffer includes room for the trailing NUL.
    unsafe {
        let medium = Medium(data.GetData(&FILES).ok()?);
        if medium.0.tymed != FILES.tymed || medium.0.u.hGlobal.is_invalid() {
            return None;
        }
        let files = HDROP(medium.0.u.hGlobal.0);
        let mut paths = Vec::new();
        visit_files(files, usize::MAX, |path| {
            paths.push(path);
            Ok(())
        })
        .ok()?;
        Some(paths)
    }
}

/// # Safety
/// The caller must keep the CF_HDROP medium alive for the entire visit.
pub(super) unsafe fn visit_files(
    files: HDROP,
    max_units: usize,
    mut visit: impl FnMut(PathBuf) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    // SAFETY: The caller retains the medium. The buffer includes the terminating NUL.
    unsafe {
        let count = DragQueryFileW(files, u32::MAX, None);
        anyhow::ensure!(count != 0, "empty file list");
        let mut buf = Vec::new();
        for index in 0..count {
            let len = DragQueryFileW(files, index, None);
            anyhow::ensure!(
                len > 0 && len < u32::MAX && len as usize <= max_units,
                "invalid file name length"
            );
            buf.resize(len as usize + 1, 0);
            anyhow::ensure!(
                DragQueryFileW(files, index, Some(&mut buf)) == len,
                "unable to read file name"
            );
            visit(PathBuf::from(OsString::from_wide(&buf[..len as usize])))?;
        }
        Ok(())
    }
}
