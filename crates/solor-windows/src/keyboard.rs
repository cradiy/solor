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
        let scan = (bits >> 16) & 0x1ff;
        let released = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
        let key = if released {
            self.pressed.remove(&scan)?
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
        } else {
            match code {
                VK_RETURN => Key::Enter,
                VK_BACK => Key::Backspace,
                VK_TAB => Key::Tab,
                VK_ESCAPE => Key::Escape,
                VK_DELETE => Key::Delete,
                VK_INSERT => Key::Insert,
                VK_HOME => Key::Home,
                VK_END => Key::End,
                VK_PRIOR => Key::PageUp,
                VK_NEXT => Key::PageDown,
                VK_LEFT => Key::ArrowLeft,
                VK_UP => Key::ArrowUp,
                VK_RIGHT => Key::ArrowRight,
                VK_DOWN => Key::ArrowDown,
                VK_SHIFT => NamedKey::Shift.into(),
                VK_CONTROL => NamedKey::Control.into(),
                VK_MENU => NamedKey::Alt.into(),
                VK_LWIN | VK_RWIN => NamedKey::Meta.into(),
                VK_F1..=VK_F12 => [
                    Key::F1,
                    Key::F2,
                    Key::F3,
                    Key::F4,
                    Key::F5,
                    Key::F6,
                    Key::F7,
                    Key::F8,
                    Key::F9,
                    Key::F10,
                    Key::F11,
                    Key::F12,
                ][(code - VK_F1) as usize]
                    .clone(),
                _ if modifiers.meta || (modifiers.control != modifiers.alt) => {
                    Key::Character(shortcut(code)?.to_ascii_lowercase())
                }
                // TranslateMessage supplies printable layout text through WM_CHAR.
                _ => return None,
            }
        };
        if !released {
            self.pressed.entry(scan).or_insert_with(|| key.clone());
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
fn physical_key(scan: u32) -> PhysicalKey {
    use PhysicalKey::*;
    match scan {
        // The base PC/AT scan codes share their numbering with evdev.
        1..=83 | 86..=88 => evdev::physical_key(scan),
        0x11c => NumpadEnter,
        0x11d => ControlRight,
        0x135 => NumpadDivide,
        0x138 => AltRight,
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
        _ => Unidentified,
    }
}

#[cfg(test)]
#[path = "../tests/unit/keyboard.rs"]
mod tests;
