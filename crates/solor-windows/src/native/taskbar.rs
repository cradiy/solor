use super::*;
use solor::platform::{TaskbarOverlay, TaskbarProgress};
use windows::Win32::{
    Foundation::HWND as ShellWindow,
    Storage::EnhancedStorage::PKEY_AppUserModel_ID,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::PROPVARIANT},
    UI::Shell::{
        ITaskbarList3,
        PropertiesSystem::{IPropertyStore, PSCoerceToCanonicalValue, SHGetPropertyStoreForWindow},
        TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TaskbarList,
    },
    UI::WindowsAndMessaging::HICON as ShellIcon,
};
use windows::core::PCWSTR;

mod toolbar;

pub(super) fn set_app_id(hwnd: HWND, id: Option<&str>) -> io::Result<()> {
    if id.is_some_and(|id| {
        id.is_empty() || id.contains(['\0', ' ']) || id.encode_utf16().count() > 128
    }) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut value = id.map(PROPVARIANT::from).unwrap_or_default();
    // SAFETY: The UI apartment owns the HWND. The store copies the canonical
    // string, or VT_EMPTY to release the property before DestroyWindow.
    unsafe {
        if id.is_some() {
            PSCoerceToCanonicalValue(&PKEY_AppUserModel_ID, &mut value)?;
        }
        let store: IPropertyStore = SHGetPropertyStoreForWindow(ShellWindow(hwnd))?;
        store.SetValue(&PKEY_AppUserModel_ID, &value)?;
    }
    Ok(())
}

struct Overlay {
    icon: icon::Icon,
    description: Vec<u16>,
}

impl Overlay {
    fn new(overlay: TaskbarOverlay) -> io::Result<Self> {
        Ok(Self {
            description: wide_string(&overlay.description)?,
            icon: icon::Icon::new(&overlay.icon)?,
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Button {
    #[default]
    Pending,
    Present,
    Removed,
}

pub(super) struct Taskbar {
    pub(super) created_message: u32,
    skip: Cell<bool>,
    button: Cell<Button>,
    progress: Cell<TaskbarProgress>,
    applied: Cell<Option<TaskbarProgress>>,
    overlay: RefCell<Option<Rc<Overlay>>>,
    clear_pending: Cell<bool>,
    list: OnceCell<ITaskbarList3>,
    toolbar: toolbar::Toolbar,
}

impl Taskbar {
    pub(super) fn new(skip: bool) -> io::Result<Self> {
        // SAFETY: RegisterWindowMessageW reads a static, terminated name.
        let created_message = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        if created_message == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            created_message,
            skip: Cell::new(skip),
            button: Cell::default(),
            progress: Cell::default(),
            applied: Cell::default(),
            overlay: RefCell::default(),
            clear_pending: Cell::default(),
            list: OnceCell::new(),
            toolbar: toolbar::Toolbar::default(),
        })
    }

    fn list(&self) -> io::Result<&ITaskbarList3> {
        if let Some(list) = self.list.get() {
            return Ok(list);
        }
        // SAFETY: The window and its shell interface live on the UI thread
        // within the event loop's OLE apartment.
        let list = unsafe {
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            list.HrInit()?;
            list
        };
        Ok(self.list.get_or_init(|| list))
    }

    pub(super) fn created(&self, hwnd: HWND) -> io::Result<()> {
        self.button.set(Button::Present);
        self.toolbar.reset();
        self.applied.set(Some(TaskbarProgress::None));
        // SAFETY: A late shell message can arrive after this window was hidden.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return Ok(());
        }
        self.restore(hwnd)
    }

    pub(super) fn restore(&self, hwnd: HWND) -> io::Result<()> {
        match (self.button.get(), self.skip.get()) {
            (Button::Pending, _) | (Button::Removed, true) => return Ok(()),
            (Button::Present, true) => return self.update_button(hwnd),
            (Button::Removed, false) => self.update_button(hwnd)?,
            (Button::Present, false) => {}
        }
        let progress = self.sync_progress(hwnd);
        let overlay = self.overlay.borrow().clone();
        let icon = if overlay.is_some() || self.clear_pending.get() {
            self.apply_overlay(hwnd, overlay.as_deref())
        } else {
            Ok(())
        };
        progress.and(icon).and(self.restore_toolbar(hwnd))
    }

    fn apply_overlay(&self, hwnd: HWND, overlay: Option<&Overlay>) -> io::Result<()> {
        let (icon, description) = match overlay {
            Some(value) => (ShellIcon(value.icon.0), PCWSTR(value.description.as_ptr())),
            None => (ShellIcon::default(), PCWSTR::null()),
        };
        let list = self.list()?;
        // SAFETY: The button belongs to this live HWND. The icon and terminated
        // description outlive the synchronous shell call, which copies the icon.
        unsafe { list.SetOverlayIcon(ShellWindow(hwnd), icon, description)? };
        self.clear_pending.set(false);
        Ok(())
    }

    fn update_button(&self, hwnd: HWND) -> io::Result<()> {
        let list = self.list()?;
        // SAFETY: The shell has created a button for this live UI-thread HWND.
        unsafe {
            if self.skip.get() {
                list.DeleteTab(ShellWindow(hwnd))?;
                self.button.set(Button::Removed);
                self.toolbar.reset();
            } else {
                list.AddTab(ShellWindow(hwnd))?;
                self.button.set(Button::Present);
            }
        }
        self.applied.set(Some(TaskbarProgress::None));
        Ok(())
    }

    fn sync_progress(&self, hwnd: HWND) -> io::Result<()> {
        let progress = self.progress.get();
        if self.button.get() != Button::Present || self.applied.get() == Some(progress) {
            return Ok(());
        }
        let list = self.list()?;
        let hwnd = ShellWindow(hwnd);
        let (state, percent) = match progress {
            TaskbarProgress::None => (TBPF_NOPROGRESS, None),
            TaskbarProgress::Indeterminate => (TBPF_INDETERMINATE, None),
            TaskbarProgress::Normal(p) => (TBPF_NORMAL, Some(p)),
            TaskbarProgress::Paused(p) => (TBPF_PAUSED, Some(p)),
            TaskbarProgress::Error(p) => (TBPF_ERROR, Some(p)),
        };
        let previous = self.applied.take();
        // SAFETY: TaskbarButtonCreated has arrived for this UI-thread HWND.
        // SetProgressValue alone cannot leave the paused and error states.
        unsafe {
            if previous
                .is_none_or(|old| std::mem::discriminant(&old) != std::mem::discriminant(&progress))
            {
                list.SetProgressState(hwnd, state)?;
            }
            if let Some(percent) = percent {
                list.SetProgressValue(hwnd, u64::from(percent), 100)?;
            }
        }
        self.applied.set(Some(progress));
        Ok(())
    }
}

impl NativeWindow {
    pub(crate) fn skips_taskbar(&self) -> bool {
        self.messages.taskbar.skip.get()
    }

    pub(crate) fn set_skip_taskbar(&self, skip: bool) -> io::Result<()> {
        let bar = &self.messages.taskbar;
        let old = bar.skip.replace(skip);
        if old == skip || !self.mapped() || bar.button.get() == Button::Pending {
            return Ok(());
        }
        if let Err(error) = bar.update_button(self.hwnd) {
            bar.skip.set(old);
            return Err(error);
        }
        if !skip {
            bar.restore(self.hwnd)?;
        }
        Ok(())
    }

    pub(crate) fn set_taskbar_overlay(&self, overlay: Option<TaskbarOverlay>) -> io::Result<()> {
        let bar = &self.messages.taskbar;
        let overlay = overlay.map(Overlay::new).transpose()?;
        if self.mapped() && bar.button.get() == Button::Present {
            bar.apply_overlay(self.hwnd, overlay.as_ref())?;
        } else {
            bar.clear_pending.set(overlay.is_none());
        }
        bar.overlay.replace(overlay.map(Rc::new));
        Ok(())
    }

    pub(crate) fn set_taskbar_progress(&self, progress: TaskbarProgress) -> io::Result<()> {
        let bar = &self.messages.taskbar;
        bar.progress.set(progress);
        if self.mapped() {
            bar.sync_progress(self.hwnd)?;
        }
        Ok(())
    }
}
