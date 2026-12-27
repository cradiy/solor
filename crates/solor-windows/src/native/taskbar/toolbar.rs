use super::*;
use solor::platform::ThumbnailButton;
use windows::Win32::UI::Shell::{
    THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_DISABLED, THBF_DISMISSONCLICK, THBF_ENABLED,
    THBF_HIDDEN, THUMBBUTTON,
};

// Windows fixes the number and order of slots when the toolbar is created.
const SLOTS: usize = 7;

struct Action {
    id: String,
    icon: icon::Icon,
    tooltip: Vec<u16>,
    enabled: bool,
    dismiss: bool,
}

#[derive(Default)]
pub(super) struct Toolbar {
    installed: Cell<bool>,
    actions: RefCell<Option<Rc<[Action]>>>,
}

impl Toolbar {
    pub(super) fn reset(&self) {
        self.installed.set(false);
    }
}

impl Taskbar {
    pub(in crate::native) fn action(&self, slot: u16) -> Option<String> {
        if self.button.get() != Button::Present || !self.toolbar.installed.get() {
            return None;
        }
        let actions = self.toolbar.actions.borrow();
        let action = actions.as_ref()?.get(usize::from(slot))?;
        action.enabled.then(|| action.id.clone())
    }

    pub(super) fn restore_toolbar(&self, hwnd: HWND) -> io::Result<()> {
        let actions = self.toolbar.actions.borrow().clone();
        self.apply_toolbar(hwnd, actions.as_deref().unwrap_or_default())
    }

    fn apply_toolbar(&self, hwnd: HWND, actions: &[Action]) -> io::Result<()> {
        if actions.is_empty() && !self.toolbar.installed.get() {
            return Ok(());
        }
        let mut slots = [THUMBBUTTON::default(); SLOTS];
        for (index, slot) in slots.iter_mut().enumerate() {
            slot.iId = index as u32;
            slot.dwMask = THB_FLAGS;
            let Some(action) = actions.get(index) else {
                slot.dwFlags = THBF_HIDDEN;
                continue;
            };
            slot.dwMask |= THB_ICON | THB_TOOLTIP;
            slot.hIcon = ShellIcon(action.icon.0);
            slot.szTip[..action.tooltip.len()].copy_from_slice(&action.tooltip);
            slot.dwFlags = if action.enabled {
                THBF_ENABLED
            } else {
                THBF_DISABLED
            };
            if action.dismiss {
                slot.dwFlags |= THBF_DISMISSONCLICK;
            }
        }
        let list = self.list()?;
        // SAFETY: TaskbarButtonCreated identified this live HWND. The fixed slot
        // array and its owned icon handles outlive the synchronous shell copy.
        unsafe {
            if self.toolbar.installed.get() {
                list.ThumbBarUpdateButtons(ShellWindow(hwnd), &slots)?;
            } else {
                list.ThumbBarAddButtons(ShellWindow(hwnd), &slots)?;
                self.toolbar.installed.set(true);
            }
        }
        Ok(())
    }
}

impl NativeWindow {
    pub(crate) fn set_thumbnail_buttons(&self, buttons: Vec<ThumbnailButton>) -> io::Result<()> {
        use io::ErrorKind::InvalidInput;
        if buttons.len() > SLOTS {
            return Err(io::Error::new(
                InvalidInput,
                "Windows supports up to seven thumbnail buttons",
            ));
        }
        let mut actions = Vec::<Action>::with_capacity(buttons.len());
        for button in buttons {
            if button.id.is_empty() || actions.iter().any(|a| a.id == button.id) {
                return Err(io::Error::new(
                    InvalidInput,
                    "thumbnail button IDs must be unique and nonempty",
                ));
            }
            let tooltip = wide_string(&button.tooltip)?;
            if tooltip.len() > THUMBBUTTON::default().szTip.len() {
                return Err(io::Error::new(
                    InvalidInput,
                    "thumbnail tooltip exceeds 259 UTF-16 code units",
                ));
            }
            actions.push(Action {
                id: button.id,
                icon: icon::Icon::new(&button.icon)?,
                tooltip,
                enabled: button.enabled,
                dismiss: button.dismiss_on_click,
            });
        }
        let bar = &self.messages.taskbar;
        if self.mapped() && bar.button.get() == Button::Present {
            bar.apply_toolbar(self.hwnd, &actions)?;
        }
        bar.toolbar
            .actions
            .replace((!actions.is_empty()).then(|| actions.into()));
        Ok(())
    }
}
