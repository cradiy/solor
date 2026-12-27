use super::*;
use solor::platform::{AppMenu, AppMenuItem, AppMenuToggle};

pub(super) struct Menu {
    root: Popup,
    actions: Vec<String>,
}

struct Popup(HMENU);

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: DestroyMenu also destroys every successfully attached submenu.
        unsafe { DestroyMenu(self.0) };
    }
}

impl Menu {
    pub(super) fn new(menu: AppMenu) -> Result<Self> {
        let mut actions = Vec::new();
        let root = Popup::new(menu.items, &mut actions)?;
        Ok(Self { root, actions })
    }

    pub(super) fn show(&self, hwnd: HWND, x: i32, y: i32) -> Option<String> {
        // SAFETY: The caller retains the window and menu through the modal loop.
        let command = unsafe {
            if GetMenuItemCount(self.root.0) <= 0 {
                return None;
            }
            SetForegroundWindow(hwnd);
            let id = TrackPopupMenu(
                self.root.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                x,
                y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            id
        };
        self.actions
            .get((command as usize).checked_sub(1)?)
            .cloned()
    }
}

impl Popup {
    fn new(items: Vec<AppMenuItem>, actions: &mut Vec<String>) -> Result<Self> {
        // SAFETY: The result is initially unowned by any other menu.
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let menu = Self(handle);
        for item in items {
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE,
                ..Default::default()
            };
            let mut child = None;
            let label = match item {
                AppMenuItem::Separator => {
                    info.fType = MFT_SEPARATOR;
                    None
                }
                AppMenuItem::Action(action) if action.visible => {
                    actions.push(action.id);
                    info.fMask |= MIIM_ID;
                    info.wID = u32::try_from(actions.len())?;
                    if !action.enabled {
                        info.fState |= MFS_DISABLED;
                    }
                    if matches!(action.toggle, Some(AppMenuToggle::Radio(_))) {
                        info.fType |= MFT_RADIOCHECK;
                    }
                    if matches!(
                        action.toggle,
                        Some(AppMenuToggle::Checkbox(true) | AppMenuToggle::Radio(true))
                    ) {
                        info.fState |= MFS_CHECKED;
                    }
                    let mut label = mnemonic(&action.label);
                    if let Some(shortcut) = action.shortcut {
                        label.push('\t');
                        label.push_str(&shortcut.to_string().replace('&', "&&"));
                    }
                    Some(label)
                }
                AppMenuItem::Submenu(sub) if sub.visible => {
                    let popup = Self::new(sub.items, actions)?;
                    info.fMask |= MIIM_SUBMENU;
                    info.hSubMenu = popup.0;
                    if !sub.enabled {
                        info.fState |= MFS_DISABLED;
                    }
                    child = Some(popup);
                    Some(mnemonic(&sub.label))
                }
                _ => continue,
            };
            let mut wide;
            if let Some(label) = label {
                wide = label.encode_utf16().chain([0]).collect::<Vec<_>>();
                info.fMask |= MIIM_STRING;
                info.dwTypeData = wide.as_mut_ptr();
            }
            // SAFETY: Win32 copies the label during insertion. Only a successful
            // insertion transfers ownership of the child to the parent menu.
            if unsafe { InsertMenuItemW(menu.0, u32::MAX, 1, &info) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            std::mem::forget(child);
        }
        Ok(menu)
    }
}

fn mnemonic(label: &str) -> String {
    let mut chars = label.chars().peekable();
    let mut output = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '&' => output.push_str("&&"),
            '_' if chars.next_if_eq(&'_').is_some() => output.push('_'),
            '_' if chars.peek().is_some() => output.push('&'),
            _ => output.push(ch),
        }
    }
    output
}
