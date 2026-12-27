use super::*;
use solor::platform::TaskbarProgress;
use windows::Win32::{
    Foundation::HWND as ShellWindow,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Shell::{
        ITaskbarList3, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
        TaskbarList,
    },
};

pub(super) struct Taskbar {
    pub(super) created_message: u32,
    skip: Cell<bool>,
    ready: Cell<bool>,
    progress: Cell<TaskbarProgress>,
    applied: Cell<Option<TaskbarProgress>>,
    list: OnceCell<ITaskbarList3>,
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
            ready: Cell::default(),
            progress: Cell::default(),
            applied: Cell::default(),
            list: OnceCell::new(),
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

    pub(super) fn hidden(&self) {
        self.ready.set(false);
    }

    pub(super) fn created(&self, hwnd: HWND) -> io::Result<()> {
        // SAFETY: The window procedure supplies a live HWND. A late shell
        // message must not mark a hidden window ready for updates.
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return Ok(());
        }
        self.ready.set(true);
        self.applied.set(Some(TaskbarProgress::None));
        if self.skip.get() {
            return self.update_button(hwnd);
        }
        self.sync_progress(hwnd)
    }

    fn update_button(&self, hwnd: HWND) -> io::Result<()> {
        let list = self.list()?;
        // SAFETY: The shell has created a button for this live UI-thread HWND.
        unsafe {
            if self.skip.get() {
                list.DeleteTab(ShellWindow(hwnd))?;
            } else {
                list.AddTab(ShellWindow(hwnd))?;
            }
        }
        self.applied.set(Some(TaskbarProgress::None));
        Ok(())
    }

    fn sync_progress(&self, hwnd: HWND) -> io::Result<()> {
        let progress = self.progress.get();
        if !self.ready.get() || self.skip.get() || self.applied.get() == Some(progress) {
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
        if old != skip
            && bar.ready.get()
            && let Err(error) = bar.update_button(self.hwnd)
        {
            bar.skip.set(old);
            return Err(error);
        }
        bar.sync_progress(self.hwnd)
    }

    pub(crate) fn set_taskbar_progress(&self, progress: TaskbarProgress) -> io::Result<()> {
        let bar = &self.messages.taskbar;
        bar.progress.set(progress);
        bar.sync_progress(self.hwnd)
    }
}
