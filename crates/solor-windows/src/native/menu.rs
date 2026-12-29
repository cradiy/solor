use super::*;
use solor::platform::{AppMenu, AppMenuItem, AppMenuToggle};

pub(super) struct Menu {
    root: Handle,
    actions: Vec<String>,
}

struct Handle(HMENU);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: DestroyMenu also destroys every successfully attached submenu.
        unsafe { DestroyMenu(self.0) };
    }
}

impl Menu {
    fn new(menu: AppMenu, bar: bool) -> io::Result<Self> {
        let mut actions = Vec::new();
        let root = Handle::new(menu.items, &mut actions, bar)?;
        Ok(Self { root, actions })
    }

    #[cfg(feature = "tray")]
    pub(super) fn popup(menu: AppMenu) -> io::Result<Self> {
        Self::new(menu, false)
    }

    #[cfg(feature = "tray")]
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

impl Handle {
    fn new(items: Vec<AppMenuItem>, actions: &mut Vec<String>, bar: bool) -> io::Result<Self> {
        // SAFETY: The result is initially unowned by any other menu.
        let handle = unsafe { if bar { CreateMenu() } else { CreatePopupMenu() } };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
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
                    info.wID =
                        u32::try_from(actions.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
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
                    let popup = Self::new(sub.items, actions, false)?;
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
                return Err(io::Error::last_os_error());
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

impl Menu {
    fn bar(menu: AppMenu) -> io::Result<Option<Self>> {
        let menu = Self::new(menu, true)?;
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_STYLE | MIM_APPLYTOSUBMENUS,
            dwStyle: MNS_NOTIFYBYPOS,
            ..Default::default()
        };
        // SAFETY: This tree is still private. Notify by position keeps full-width
        // action IDs separate from WM_COMMAND notifications such as THBN_CLICKED.
        unsafe {
            if GetMenuItemCount(menu.root.0) == 0 {
                return Ok(None);
            }
            if SetMenuInfo(menu.root.0, &info) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Some(menu))
    }

    pub(super) fn action(&self, menu: HMENU, position: usize) -> Option<String> {
        // SAFETY: WM_MENUCOMMAND identifies the submenu and position. Resolve
        // the ID now, before the application can replace the menu tree.
        let id = unsafe { GetMenuItemID(menu, position.try_into().ok()?) };
        self.actions.get(id.checked_sub(1)? as usize).cloned()
    }
}

impl NativeWindow {
    pub(crate) fn has_menu_bar(&self) -> bool {
        self.messages.menu_attached.get()
    }

    pub(crate) fn set_app_menu(&self, menu: Option<AppMenu>) -> io::Result<()> {
        let next = menu.map(Menu::bar).transpose()?.flatten();
        self.install_menu(next.as_ref(), true)?;
        self.messages.menu.replace(next);
        Ok(())
    }

    pub(super) fn sync_menu_bar(&self) -> io::Result<()> {
        self.install_menu(self.messages.menu.borrow().as_ref(), false)
    }

    fn install_menu(&self, menu: Option<&Menu>, preserve_size: bool) -> io::Result<()> {
        let handle = if self.fullscreen() || self.client_decorations() {
            null_mut()
        } else {
            menu.map_or(null_mut(), |m| m.root.0)
        };
        let hwnd = self.hwnd;
        // SAFETY: The old and new menus outlive SetMenu, which detaches the
        // previous tree without destroying it. No queue borrow spans the resize.
        unsafe {
            if GetMenu(hwnd) == handle {
                return Ok(());
            }
            let mut client = RECT::default();
            let mut outer = RECT::default();
            let resize = preserve_size
                && self.content.is_none()
                && !self.messages.moving.get()
                && IsZoomed(hwnd) == 0
                && IsIconic(hwnd) == 0
                && GetClientRect(hwnd, &mut client) != 0
                && GetWindowRect(hwnd, &mut outer) != 0;
            if SetMenu(hwnd, handle) == 0 {
                return Err(io::Error::last_os_error());
            }
            self.messages.menu_attached.set(!handle.is_null());
            let mut after = RECT::default();
            if resize
                && GetClientRect(hwnd, &mut after) != 0
                && client.bottom != after.bottom
                && SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    outer.right - outer.left,
                    outer.bottom - outer.top + client.bottom - after.bottom,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                ) == 0
            {
                log::error!(
                    "Failed to resize window for menu: {}",
                    io::Error::last_os_error()
                );
            }
        }
        self.messages.refit.set(true);
        self.messages.repaint.set(Some(Repaint::Full));
        Ok(())
    }

    pub(super) fn release_menu(&self) {
        if self.has_menu_bar()
            && let Some(menu) = self.messages.menu.take()
        {
            // DestroyWindow owns the attached tree. Drop the Rust action IDs normally.
            std::mem::forget(menu.root);
        }
    }
}
