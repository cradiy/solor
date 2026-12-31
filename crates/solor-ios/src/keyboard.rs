//! Hardware keyboard (`UIPress` / `UIKey`) translation for iPad and iOS Simulator keyboards.
use solor::keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, PhysicalKey};

// USB HID Keyboard/Keypad usage page constants matching `UIKeyboardHIDUsage`.
const HID_A: isize = 0x04;
const HID_Z: isize = 0x1D;
const HID_1: isize = 0x1E;
const HID_9: isize = 0x26;
const HID_0: isize = 0x27;
const HID_RETURN: isize = 0x28;
const HID_ESCAPE: isize = 0x29;
const HID_BACKSPACE: isize = 0x2A;
const HID_TAB: isize = 0x2B;
const HID_SPACE: isize = 0x2C;
const HID_MINUS: isize = 0x2D;
const HID_EQUAL: isize = 0x2E;
const HID_LEFT_BRACKET: isize = 0x2F;
const HID_RIGHT_BRACKET: isize = 0x30;
const HID_BACKSLASH: isize = 0x31;
const HID_SEMICOLON: isize = 0x33;
const HID_QUOTE: isize = 0x34;
const HID_GRAVE: isize = 0x35;
const HID_COMMA: isize = 0x36;
const HID_PERIOD: isize = 0x37;
const HID_SLASH: isize = 0x38;
const HID_CAPS_LOCK: isize = 0x39;
const HID_F1: isize = 0x3A;
const HID_F12: isize = 0x45;
const HID_HOME: isize = 0x4A;
const HID_PAGE_UP: isize = 0x4B;
const HID_DELETE_FORWARD: isize = 0x4C;
const HID_END: isize = 0x4D;
const HID_PAGE_DOWN: isize = 0x4E;
const HID_RIGHT_ARROW: isize = 0x4F;
const HID_LEFT_ARROW: isize = 0x50;
const HID_DOWN_ARROW: isize = 0x51;
const HID_UP_ARROW: isize = 0x52;
const HID_KEYPAD_ENTER: isize = 0x58;
const HID_LEFT_CTRL: isize = 0xE0;
const HID_LEFT_SHIFT: isize = 0xE1;
const HID_LEFT_ALT: isize = 0xE2;
const HID_LEFT_GUI: isize = 0xE3;
const HID_RIGHT_CTRL: isize = 0xE4;
const HID_RIGHT_SHIFT: isize = 0xE5;
const HID_RIGHT_ALT: isize = 0xE6;
const HID_RIGHT_GUI: isize = 0xE7;

// `UIKeyModifierFlags` bitmasks.
const MOD_SHIFT: isize = 1 << 17;
const MOD_CONTROL: isize = 1 << 18;
const MOD_ALTERNATE: isize = 1 << 19;
const MOD_COMMAND: isize = 1 << 20;

/// Converts `UIKeyModifierFlags` raw bits into Solor [`Modifiers`].
pub(crate) fn modifiers_from_flags(raw: isize) -> Modifiers {
    Modifiers {
        shift: (raw & MOD_SHIFT) != 0,
        control: (raw & MOD_CONTROL) != 0,
        alt: (raw & MOD_ALTERNATE) != 0,
        meta: (raw & MOD_COMMAND) != 0,
    }
}

/// Maps a USB HID keyboard usage code to a layout-independent [`PhysicalKey`].
pub(crate) fn physical_key_from_hid(hid: isize) -> PhysicalKey {
    match hid {
        0x04 => PhysicalKey::KeyA,
        0x05 => PhysicalKey::KeyB,
        0x06 => PhysicalKey::KeyC,
        0x07 => PhysicalKey::KeyD,
        0x08 => PhysicalKey::KeyE,
        0x09 => PhysicalKey::KeyF,
        0x0A => PhysicalKey::KeyG,
        0x0B => PhysicalKey::KeyH,
        0x0C => PhysicalKey::KeyI,
        0x0D => PhysicalKey::KeyJ,
        0x0E => PhysicalKey::KeyK,
        0x0F => PhysicalKey::KeyL,
        0x10 => PhysicalKey::KeyM,
        0x11 => PhysicalKey::KeyN,
        0x12 => PhysicalKey::KeyO,
        0x13 => PhysicalKey::KeyP,
        0x14 => PhysicalKey::KeyQ,
        0x15 => PhysicalKey::KeyR,
        0x16 => PhysicalKey::KeyS,
        0x17 => PhysicalKey::KeyT,
        0x18 => PhysicalKey::KeyU,
        0x19 => PhysicalKey::KeyV,
        0x1A => PhysicalKey::KeyW,
        0x1B => PhysicalKey::KeyX,
        0x1C => PhysicalKey::KeyY,
        0x1D => PhysicalKey::KeyZ,
        0x1E => PhysicalKey::Digit1,
        0x1F => PhysicalKey::Digit2,
        0x20 => PhysicalKey::Digit3,
        0x21 => PhysicalKey::Digit4,
        0x22 => PhysicalKey::Digit5,
        0x23 => PhysicalKey::Digit6,
        0x24 => PhysicalKey::Digit7,
        0x25 => PhysicalKey::Digit8,
        0x26 => PhysicalKey::Digit9,
        0x27 => PhysicalKey::Digit0,
        HID_RETURN => PhysicalKey::Enter,
        HID_ESCAPE => PhysicalKey::Escape,
        HID_BACKSPACE => PhysicalKey::Backspace,
        HID_TAB => PhysicalKey::Tab,
        HID_SPACE => PhysicalKey::Space,
        HID_MINUS => PhysicalKey::Minus,
        HID_EQUAL => PhysicalKey::Equal,
        HID_LEFT_BRACKET => PhysicalKey::BracketLeft,
        HID_RIGHT_BRACKET => PhysicalKey::BracketRight,
        HID_BACKSLASH => PhysicalKey::Backslash,
        HID_SEMICOLON => PhysicalKey::Semicolon,
        HID_QUOTE => PhysicalKey::Quote,
        HID_GRAVE => PhysicalKey::Backquote,
        HID_COMMA => PhysicalKey::Comma,
        HID_PERIOD => PhysicalKey::Period,
        HID_SLASH => PhysicalKey::Slash,
        HID_CAPS_LOCK => PhysicalKey::CapsLock,
        0x3A => PhysicalKey::F1,
        0x3B => PhysicalKey::F2,
        0x3C => PhysicalKey::F3,
        0x3D => PhysicalKey::F4,
        0x3E => PhysicalKey::F5,
        0x3F => PhysicalKey::F6,
        0x40 => PhysicalKey::F7,
        0x41 => PhysicalKey::F8,
        0x42 => PhysicalKey::F9,
        0x43 => PhysicalKey::F10,
        0x44 => PhysicalKey::F11,
        0x45 => PhysicalKey::F12,
        HID_HOME => PhysicalKey::Home,
        HID_PAGE_UP => PhysicalKey::PageUp,
        HID_DELETE_FORWARD => PhysicalKey::Delete,
        HID_END => PhysicalKey::End,
        HID_PAGE_DOWN => PhysicalKey::PageDown,
        HID_RIGHT_ARROW => PhysicalKey::ArrowRight,
        HID_LEFT_ARROW => PhysicalKey::ArrowLeft,
        HID_DOWN_ARROW => PhysicalKey::ArrowDown,
        HID_UP_ARROW => PhysicalKey::ArrowUp,
        HID_KEYPAD_ENTER => PhysicalKey::NumpadEnter,
        HID_LEFT_CTRL => PhysicalKey::ControlLeft,
        HID_LEFT_SHIFT => PhysicalKey::ShiftLeft,
        HID_LEFT_ALT => PhysicalKey::AltLeft,
        HID_LEFT_GUI => PhysicalKey::MetaLeft,
        HID_RIGHT_CTRL => PhysicalKey::ControlRight,
        HID_RIGHT_SHIFT => PhysicalKey::ShiftRight,
        HID_RIGHT_ALT => PhysicalKey::AltRight,
        HID_RIGHT_GUI => PhysicalKey::MetaRight,
        _ => PhysicalKey::Unidentified,
    }
}

/// Maps a USB HID usage code and UIKit character strings into a Solor [`KeyEvent`].
pub(crate) fn translate_key(
    hid: isize,
    characters: &str,
    characters_ignoring_modifiers: &str,
    modifier_flags: isize,
    state: KeyState,
) -> Option<KeyEvent> {
    let modifiers = modifiers_from_flags(modifier_flags);
    let physical_key = physical_key_from_hid(hid);

    let key = match hid {
        HID_RETURN | HID_KEYPAD_ENTER => Key::Named(NamedKey::Enter),
        HID_ESCAPE => Key::Named(NamedKey::Escape),
        HID_BACKSPACE => Key::Named(NamedKey::Backspace),
        HID_TAB => Key::Named(NamedKey::Tab),
        HID_SPACE => Key::Character(' '),
        HID_DELETE_FORWARD => Key::Named(NamedKey::Delete),
        HID_HOME => Key::Named(NamedKey::Home),
        HID_END => Key::Named(NamedKey::End),
        HID_PAGE_UP => Key::Named(NamedKey::PageUp),
        HID_PAGE_DOWN => Key::Named(NamedKey::PageDown),
        HID_LEFT_ARROW => Key::Named(NamedKey::ArrowLeft),
        HID_RIGHT_ARROW => Key::Named(NamedKey::ArrowRight),
        HID_UP_ARROW => Key::Named(NamedKey::ArrowUp),
        HID_DOWN_ARROW => Key::Named(NamedKey::ArrowDown),
        HID_CAPS_LOCK => Key::Named(NamedKey::CapsLock),
        HID_LEFT_SHIFT | HID_RIGHT_SHIFT => Key::Named(NamedKey::Shift),
        HID_LEFT_CTRL | HID_RIGHT_CTRL => Key::Named(NamedKey::Control),
        HID_LEFT_ALT | HID_RIGHT_ALT => Key::Named(NamedKey::Alt),
        HID_LEFT_GUI | HID_RIGHT_GUI => Key::Named(NamedKey::Meta),
        HID_F1..=HID_F12 => {
            let named = match hid {
                0x3A => NamedKey::F1,
                0x3B => NamedKey::F2,
                0x3C => NamedKey::F3,
                0x3D => NamedKey::F4,
                0x3E => NamedKey::F5,
                0x3F => NamedKey::F6,
                0x40 => NamedKey::F7,
                0x41 => NamedKey::F8,
                0x42 => NamedKey::F9,
                0x43 => NamedKey::F10,
                0x44 => NamedKey::F11,
                _ => NamedKey::F12,
            };
            Key::Named(named)
        }
        _ => {
            let ch = if (modifiers.meta || modifiers.control)
                && !characters_ignoring_modifiers.is_empty()
                && !is_control_or_private_use(characters_ignoring_modifiers)
            {
                characters_ignoring_modifiers.chars().next()
            } else if !characters.is_empty() && !is_control_or_private_use(characters) {
                characters.chars().next()
            } else {
                ascii_fallback_from_hid(hid, modifiers.shift)
            }?;
            Key::Character(ch)
        }
    };

    Some(KeyEvent {
        key,
        physical_key,
        state,
        repeat: false,
        modifiers,
    })
}

fn is_control_or_private_use(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&c))
}

fn ascii_fallback_from_hid(hid: isize, shift: bool) -> Option<char> {
    if (HID_A..=HID_Z).contains(&hid) {
        let base = if shift { b'A' } else { b'a' };
        return Some((base + (hid - HID_A) as u8) as char);
    }
    if (HID_1..=HID_9).contains(&hid) {
        return Some((b'1' + (hid - HID_1) as u8) as char);
    }
    if hid == HID_0 {
        return Some('0');
    }
    None
}

/// Extracts a [`KeyEvent`] from a UIKit [`UIPress`] when backed by a hardware [`UIKey`].
#[cfg(target_os = "ios")]
pub(crate) fn key_event_from_press(
    press: &objc2_ui_kit::UIPress,
    state: KeyState,
    mtm: objc2::MainThreadMarker,
) -> Option<KeyEvent> {
    let key = press.key(mtm)?;
    let hid = key.keyCode().0;
    let chars = key.characters().to_string();
    let chars_unmodified = key.charactersIgnoringModifiers().to_string();
    let modifier_flags = key.modifierFlags().0;
    translate_key(hid, &chars, &chars_unmodified, modifier_flags, state)
}

#[cfg(test)]
#[path = "../tests/unit/keyboard.rs"]
mod tests;
