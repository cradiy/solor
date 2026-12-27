//! A hidden top-level HWND receives shell broadcasts independently of application windows.
use super::*;
use anyhow::Context;
use solor::platform::{ApplicationSender, TrayEvent, TrayOptions};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};

mod menu;

const CALLBACK: u32 = WM_APP + 1;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

thread_local! {
    static ITEMS: RefCell<HashMap<HWND, Weak<Item>>> = RefCell::default();
}

/// A notification area item owned by the Win32 event thread.
pub struct StatusNotifier(Rc<Item>);

struct Item {
    hwnd: HWND,
    taskbar_created: u32,
    events: ApplicationSender<TrayEvent>,
    content: RefCell<Rc<Content>>,
}

struct Content {
    icon: icon::Icon,
    tooltip: [u16; 128],
    menu: menu::Menu,
}

impl Content {
    fn new(options: TrayOptions) -> Result<Self> {
        options.menu.validate()?;
        ensure!(
            !options.tooltip.contains('\0'),
            "tray tooltip contains a null byte"
        );
        let mut tooltip = [0; 128];
        let mut len = 0;
        for ch in options.tooltip.chars() {
            if len + ch.len_utf16() >= tooltip.len() {
                break;
            }
            len += ch.encode_utf16(&mut tooltip[len..]).len();
        }
        // SAFETY: Reads the thread's small icon metric without accessing application memory.
        let target = unsafe { GetSystemMetrics(SM_CXSMICON) } as u32;
        let image = options
            .icons()
            .iter()
            .min_by_key(|image| {
                let size = image.dimensions();
                let side = size.width.min(size.height);
                (side < target, side.abs_diff(target))
            })
            .context("missing tray icon")?;
        Ok(Self {
            icon: icon::Icon::new(image)?,
            tooltip,
            menu: menu::Menu::new(options.menu)?,
        })
    }

    fn publish(&self, hwnd: HWND, command: u32) -> Result<()> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_SHOWTIP | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: self.icon.0,
            szTip: self.tooltip,
            ..Default::default()
        };
        // SAFETY: The HWND and HICON stay live for these synchronous shell calls.
        unsafe {
            ensure!(
                Shell_NotifyIconW(command, &data) != 0,
                "could not publish tray icon"
            );
            if command == NIM_ADD {
                data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                if Shell_NotifyIconW(NIM_SETVERSION, &data) == 0 {
                    Shell_NotifyIconW(NIM_DELETE, &data);
                    anyhow::bail!("could not set tray callback version");
                }
            }
        }
        Ok(())
    }
}

impl StatusNotifier {
    /// Publishes an item on the running Windows application thread.
    pub fn new(options: TrayOptions, events: ApplicationSender<TrayEvent>) -> Result<Self> {
        let content = Content::new(options)?;
        // SAFETY: The pump registered CLASS on this thread. No borrowed Rust
        // pointers escape into the window, which is destroyed by Item::drop.
        let (hwnd, taskbar_created) = unsafe {
            let message = RegisterWindowMessageW(w!("TaskbarCreated"));
            if message == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            (hwnd, message)
        };
        let item = Rc::new(Item {
            hwnd,
            taskbar_created,
            events,
            content: RefCell::new(Rc::new(content)),
        });
        item.content.borrow().publish(hwnd, NIM_ADD)?;
        ITEMS.with_borrow_mut(|items| items.insert(hwnd, Rc::downgrade(&item)));
        Ok(Self(item))
    }

    /// Keeps the previous menu and icon if the replacement fails.
    pub fn update(&self, options: TrayOptions) -> Result<()> {
        let content = Content::new(options)?;
        content.publish(self.0.hwnd, NIM_MODIFY)?;
        self.0.content.replace(Rc::new(content));
        Ok(())
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        let registered = ITEMS.with_borrow_mut(|items| items.remove(&self.hwnd).is_some());
        // SAFETY: Only this UI-thread owner unregisters the item and destroys its HWND.
        unsafe {
            if registered {
                let data = NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: 1,
                    ..Default::default()
                };
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
            DestroyWindow(self.hwnd);
        }
    }
}

pub(super) fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let Some(item) = ITEMS.with_borrow(|items| items.get(&hwnd).and_then(Weak::upgrade)) else {
        return false;
    };
    if msg == item.taskbar_created {
        if let Err(error) = item.content.borrow().publish(hwnd, NIM_ADD) {
            log::error!("Failed to restore tray icon: {error:#}");
        }
        return true;
    }
    if msg != CALLBACK {
        return msg == WM_CLOSE;
    }
    let event = match lp as u16 as u32 {
        NIN_SELECT | NIN_KEYSELECT => TrayEvent::Activate,
        WM_MBUTTONUP => TrayEvent::SecondaryActivate,
        WM_CONTEXTMENU => {
            // The menu runs a nested message loop. Keep its snapshot alive without a borrow.
            let content = item.content.borrow().clone();
            let Some(action) = content
                .menu
                .show(hwnd, wp as i16 as i32, (wp >> 16) as i16 as i32)
            else {
                return true;
            };
            TrayEvent::MenuAction(action)
        }
        _ => return true,
    };
    if let Err(std::sync::mpsc::TrySendError::Full(_)) = item.events.try_send(event) {
        log::warn!("Tray event queue full");
    }
    true
}
