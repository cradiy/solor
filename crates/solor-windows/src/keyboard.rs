use std::collections::HashMap;

use solor::{
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, PhysicalKey},
    platform::evdev,
};
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

#[derive(Default)]
pub(super) struct Keyboard {
    high: Option<u16>,
    pressed: HashMap<u32, Key>,
}

impl Keyboard {
    pub(super) fn event(
        &mut self,
        msg: u32,
        code: u16,
        bits: u32,
        mut modifiers: Modifiers,
        shortcut: impl FnOnce(u16) -> Option<char>,
    ) -> Option<KeyEvent> {
        let released = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
        let named = if msg == WM_CHAR {
            None
        } else {
            named_key(code)
        };
        // Pause's E1 sequence can surface as 0x1d (left Ctrl) or 0x45.
        let scan = match (named, (bits >> 16) & 0x1ff) {
            (Some(NamedKey::Pause), 0x1d) => 0x45,
            (Some(NamedKey::NumLock), 0x45) => 0x145,
            (_, scan) => scan,
        };
        // Virtual keyboards can omit the scan code. Keep those named keys
        // distinct without confusing a WM_CHAR code unit with a virtual key.
        let slot = if scan & 0xff == 0 && named.is_some() {
            0x200 | u32::from(code)
        } else {
            scan
        };
        let key = if released {
            self.pressed.remove(&slot)?
        } else if msg == WM_CHAR {
            if (0xd800..=0xdbff).contains(&code) {
                self.high = Some(code);
                return None;
            }
            let ch = char::decode_utf16(self.high.take().into_iter().chain([code]))
                .last()?
                .ok()?;
            if ch.is_control() {
                return None;
            }
            if modifiers.control && modifiers.alt {
                modifiers.control = false;
                modifiers.alt = false;
            }
            Key::Character(ch)
        } else if let Some(named) = named {
            Key::Named(named)
        } else if modifiers.meta || (modifiers.control != modifiers.alt) {
            Key::Character(shortcut(code)?.to_ascii_lowercase())
        } else {
            // TranslateMessage supplies printable layout text through WM_CHAR.
            return None;
        };
        if !released {
            self.pressed.entry(slot).or_insert_with(|| key.clone());
        }
        Some(KeyEvent {
            key,
            physical_key: physical_key(scan),
            state: if released {
                KeyState::Up
            } else {
                KeyState::Down
            },
            repeat: !released && bits & (1 << 30) != 0,
            modifiers,
        })
    }
}

fn named_key(code: u16) -> Option<NamedKey> {
    use NamedKey::*;
    Some(match code {
        VK_RETURN => Enter,
        VK_BACK => Backspace,
        VK_TAB => Tab,
        VK_ESCAPE => Escape,
        VK_DELETE => Delete,
        VK_INSERT => Insert,
        VK_HOME => Home,
        VK_END => End,
        VK_PRIOR => PageUp,
        VK_NEXT => PageDown,
        VK_LEFT => ArrowLeft,
        VK_UP => ArrowUp,
        VK_RIGHT => ArrowRight,
        VK_DOWN => ArrowDown,
        VK_SHIFT => Shift,
        VK_CONTROL => Control,
        VK_MENU => Alt,
        VK_LWIN | VK_RWIN => Meta,
        VK_APPS => ContextMenu,
        VK_CAPITAL => CapsLock,
        VK_NUMLOCK => NumLock,
        VK_SCROLL => ScrollLock,
        VK_PAUSE => Pause,
        VK_CANCEL => Cancel,
        VK_SNAPSHOT => PrintScreen,
        VK_CLEAR => Clear,
        VK_BROWSER_BACK => BrowserBack,
        VK_BROWSER_FORWARD => BrowserForward,
        VK_BROWSER_REFRESH => BrowserRefresh,
        VK_BROWSER_STOP => BrowserStop,
        VK_BROWSER_SEARCH => BrowserSearch,
        VK_BROWSER_FAVORITES => BrowserFavorites,
        VK_BROWSER_HOME => BrowserHome,
        VK_F1..=VK_F24 => [
            F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19,
            F20, F21, F22, F23, F24,
        ][usize::from(code - VK_F1)],
        _ => return None,
    })
}

fn physical_key(scan: u32) -> PhysicalKey {
    use PhysicalKey::*;
    match scan {
        // The base PC/AT scan codes share their numbering with evdev.
        1..=68 | 70..=83 | 86..=88 => evdev::physical_key(scan),
        0x45 | 0x146 => Pause,
        0x64..=0x6e => {
            [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23][(scan - 0x64) as usize]
        }
        0x76 => F24,
        0x11c => NumpadEnter,
        0x11d => ControlRight,
        0x132 => BrowserHome,
        0x135 => NumpadDivide,
        0x137 => PrintScreen,
        0x138 => AltRight,
        0x145 => NumLock,
        0x147 => Home,
        0x148 => ArrowUp,
        0x149 => PageUp,
        0x14b => ArrowLeft,
        0x14d => ArrowRight,
        0x14f => End,
        0x150 => ArrowDown,
        0x151 => PageDown,
        0x152 => Insert,
        0x153 => Delete,
        0x15b => MetaLeft,
        0x15c => MetaRight,
        0x15d => ContextMenu,
        0x165 => BrowserSearch,
        0x166 => BrowserFavorites,
        0x167 => BrowserRefresh,
        0x168 => BrowserStop,
        0x169 => BrowserForward,
        0x16a => BrowserBack,
        _ => Unidentified,
    }
}

#[cfg(test)]
#[path = "../tests/unit/keyboard.rs"]
mod tests;
