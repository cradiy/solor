//! Translation between AppKit `NSEvent` inputs and Solor pointer/keyboard types.
use objc2_app_kit::{
    NSDeleteFunctionKey, NSDownArrowFunctionKey, NSEndFunctionKey, NSEvent, NSEventModifierFlags,
    NSEventPhase, NSF1FunctionKey, NSF2FunctionKey, NSF3FunctionKey, NSF4FunctionKey,
    NSF5FunctionKey, NSF6FunctionKey, NSF7FunctionKey, NSF8FunctionKey, NSF9FunctionKey,
    NSF10FunctionKey, NSF11FunctionKey, NSF12FunctionKey, NSF13FunctionKey, NSF14FunctionKey,
    NSF15FunctionKey, NSF16FunctionKey, NSF17FunctionKey, NSF18FunctionKey, NSF19FunctionKey,
    NSF20FunctionKey, NSF21FunctionKey, NSF22FunctionKey, NSF23FunctionKey, NSF24FunctionKey,
    NSHelpFunctionKey, NSHomeFunctionKey, NSLeftArrowFunctionKey, NSPageDownFunctionKey,
    NSPageUpFunctionKey, NSRightArrowFunctionKey, NSUpArrowFunctionKey,
};
use objc2_foundation::NSPoint;
use solor::{
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, PhysicalKey},
    layout::Origin,
    pointer::{PinchPhase, PointerButton, PointerId, PointerKind, PointerSample, ScrollDelta},
    px,
};

const BACKSPACE_KEY: u32 = 0x7f;
const SPACE_KEY: u32 = b' ' as u32;
const ENTER_KEY: u32 = 0x0d;
const NUMPAD_ENTER_KEY: u32 = 0x03;
const ESCAPE_KEY: u32 = 0x1b;
const TAB_KEY: u32 = 0x09;
const SHIFT_TAB_KEY: u32 = 0x19;
const LINE_SCROLL_PIXELS: f64 = 20.0;

/// Primary mouse pointer identifier used for AppKit mouse/trackpad events.
pub const MOUSE_POINTER_ID: PointerId = PointerId(0);

/// Converts a bottom-left AppKit view point to Solor top-left logical coordinates.
pub fn view_point_to_solor(point: NSPoint, view_height: f64) -> Origin {
    Origin {
        x: px(point.x as f32),
        y: px((view_height - point.y) as f32),
    }
}

/// Extracts Solor modifier flags from `NSEventModifierFlags`.
pub fn modifiers_from_flags(flags: NSEventModifierFlags) -> Modifiers {
    Modifiers {
        shift: flags.contains(NSEventModifierFlags::Shift),
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        meta: flags.contains(NSEventModifierFlags::Command),
    }
}

/// Converts raw AppKit scroll wheel deltas to Solor's positive-right/positive-down convention.
pub fn scroll_delta_from_raw(raw_x: f64, raw_y: f64, precise: bool) -> ScrollDelta {
    let scale = if precise { 1.0 } else { LINE_SCROLL_PIXELS };
    ScrollDelta {
        x: px((-raw_x * scale) as f32),
        y: px((-raw_y * scale) as f32),
    }
}

/// Converts an AppKit magnification delta and gesture phase to a Solor relative pinch scale and phase.
pub fn pinch_from_magnification(
    magnification: f64,
    phase: NSEventPhase,
) -> Option<(f32, PinchPhase)> {
    if !magnification.is_finite() {
        return None;
    }
    let scale = (1.0 + magnification).max(0.01) as f32;
    let pinch_phase = if phase.contains(NSEventPhase::Began) {
        PinchPhase::Start
    } else if phase.contains(NSEventPhase::Ended) {
        PinchPhase::End
    } else if phase.contains(NSEventPhase::Cancelled) {
        PinchPhase::Cancel
    } else {
        PinchPhase::Update
    };
    Some((scale, pinch_phase))
}

/// Maps an AppKit mouse button number to `PointerButton`.
pub fn pointer_button_from_number(button_number: isize) -> Option<PointerButton> {
    match button_number {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Secondary),
        2 => Some(PointerButton::Middle),
        n if n > 2 => u16::try_from(n).ok().map(PointerButton::Other),
        _ => None,
    }
}

/// Builds a `PointerSample` from an `NSEvent` and a view-local `NSPoint`.
pub fn pointer_sample_from_event_in_view(
    event: &NSEvent,
    local_point: NSPoint,
    view_height: f64,
) -> PointerSample {
    PointerSample {
        id: MOUSE_POINTER_ID,
        kind: PointerKind::Mouse,
        position: view_point_to_solor(local_point, view_height),
        modifiers: modifiers_from_flags(event.modifierFlags()),
    }
}

/// Converts a key-down or key-up `NSEvent` into a `KeyEvent`.
pub fn key_event_from_ns_event(event: &NSEvent, state: KeyState) -> Option<KeyEvent> {
    let modifiers = modifiers_from_flags(event.modifierFlags());
    let chars = event
        .characters()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let chars_unmodified = event
        .charactersIgnoringModifiers()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let physical_key = physical_key(event.keyCode());
    let key = match resolve_key(&chars, &chars_unmodified, modifiers) {
        Some(key) => key,
        // A layout change can leave a held key without a printable character.
        None if state == KeyState::Up && physical_key != PhysicalKey::Unidentified => {
            Key::Named(NamedKey::Unidentified)
        }
        None => return None,
    };
    let repeat = state == KeyState::Down && event.isARepeat();
    Some(KeyEvent {
        key,
        physical_key,
        state,
        repeat,
        modifiers,
    })
}

/// Resolves a Solor `Key` from AppKit `characters` and `charactersIgnoringModifiers`.
pub fn resolve_key(chars: &str, chars_unmodified: &str, modifiers: Modifiers) -> Option<Key> {
    let unmodified_first = chars_unmodified.chars().next().map(|ch| ch as u32);
    if let Some(named) = unmodified_first.and_then(named_key_from_code) {
        return Some(Key::Named(named));
    }
    let char_first = chars.chars().next().map(|ch| ch as u32);
    if let Some(named) = char_first.and_then(named_key_from_code) {
        return Some(Key::Named(named));
    }

    let source = if modifiers.control || modifiers.meta {
        chars_unmodified
    } else {
        let has_printable = !chars.is_empty() && !chars.chars().any(char::is_control);
        if has_printable {
            chars
        } else {
            chars_unmodified
        }
    };

    let mut iter = source.chars().filter(|ch| !ch.is_control());
    let first = iter.next()?;
    if iter.next().is_none() {
        Some(Key::Character(first))
    } else {
        Some(Key::Text(source.into()))
    }
}

// AppKit virtual key codes identify positions independently of the input source.
fn physical_key(code: u16) -> PhysicalKey {
    use PhysicalKey::*;
    match code {
        0x00 => KeyA,
        0x01 => KeyS,
        0x02 => KeyD,
        0x03 => KeyF,
        0x04 => KeyH,
        0x05 => KeyG,
        0x06 => KeyZ,
        0x07 => KeyX,
        0x08 => KeyC,
        0x09 => KeyV,
        0x0a => IntlBackslash,
        0x0b => KeyB,
        0x0c => KeyQ,
        0x0d => KeyW,
        0x0e => KeyE,
        0x0f => KeyR,
        0x10 => KeyY,
        0x11 => KeyT,
        0x12 => Digit1,
        0x13 => Digit2,
        0x14 => Digit3,
        0x15 => Digit4,
        0x16 => Digit6,
        0x17 => Digit5,
        0x18 => Equal,
        0x19 => Digit9,
        0x1a => Digit7,
        0x1b => Minus,
        0x1c => Digit8,
        0x1d => Digit0,
        0x1e => BracketRight,
        0x1f => KeyO,
        0x20 => KeyU,
        0x21 => BracketLeft,
        0x22 => KeyI,
        0x23 => KeyP,
        0x24 => Enter,
        0x25 => KeyL,
        0x26 => KeyJ,
        0x27 => Quote,
        0x28 => KeyK,
        0x29 => Semicolon,
        0x2a => Backslash,
        0x2b => Comma,
        0x2c => Slash,
        0x2d => KeyN,
        0x2e => KeyM,
        0x2f => Period,
        0x30 => Tab,
        0x31 => Space,
        0x32 => Backquote,
        0x33 => Backspace,
        0x35 => Escape,
        0x36 => MetaRight,
        0x37 => MetaLeft,
        0x38 => ShiftLeft,
        0x39 => CapsLock,
        0x3a => AltLeft,
        0x3b => ControlLeft,
        0x3c => ShiftRight,
        0x3d => AltRight,
        0x3e => ControlRight,
        0x3f => Fn,
        0x40 => F17,
        0x41 => NumpadDecimal,
        0x43 => NumpadMultiply,
        0x45 => NumpadAdd,
        0x47 => NumLock,
        0x48 => AudioVolumeUp,
        0x49 => AudioVolumeDown,
        0x4a => AudioVolumeMute,
        0x4b => NumpadDivide,
        0x4c => NumpadEnter,
        0x4e => NumpadSubtract,
        0x4f => F18,
        0x50 => F19,
        0x51 => NumpadEqual,
        0x52..=0x59 => [
            Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7,
        ][(code - 0x52) as usize],
        0x5a => F20,
        0x5b => Numpad8,
        0x5c => Numpad9,
        0x5d => IntlYen,
        0x5e => IntlRo,
        0x5f => NumpadComma,
        0x60 => F5,
        0x61 => F6,
        0x62 => F7,
        0x63 => F3,
        0x64 => F8,
        0x65 => F9,
        0x66 => Lang2,
        0x67 => F11,
        0x68 => Lang1,
        0x69 => F13,
        0x6a => F16,
        0x6b => F14,
        0x6c => Unidentified,
        0x6d => F10,
        0x6e => ContextMenu,
        0x6f => F12,
        0x71 => F15,
        0x72 => Insert,
        0x73 => Home,
        0x74 => PageUp,
        0x75 => Delete,
        0x76 => F4,
        0x77 => End,
        0x78 => F2,
        0x79 => PageDown,
        0x7a => F1,
        0x7b => ArrowLeft,
        0x7c => ArrowRight,
        0x7d => ArrowDown,
        0x7e => ArrowUp,
        _ => Unidentified,
    }
}

pub fn modifier_key_transition(code: u16, flags: NSEventModifierFlags) -> Option<KeyEvent> {
    use NSEventModifierFlags as Flags;
    use PhysicalKey::*;
    let physical_key = physical_key(code);
    // NX device flags distinguish a release while the opposite side stays down.
    // Some event sources supply only the aggregate AppKit flag.
    let (named, flag, side, opposite) = match physical_key {
        ShiftLeft => (NamedKey::Shift, Flags::Shift, 0x02, 0x04),
        ShiftRight => (NamedKey::Shift, Flags::Shift, 0x04, 0x02),
        ControlLeft => (NamedKey::Control, Flags::Control, 0x01, 0x2000),
        ControlRight => (NamedKey::Control, Flags::Control, 0x2000, 0x01),
        AltLeft => (NamedKey::Alt, Flags::Option, 0x20, 0x40),
        AltRight => (NamedKey::Alt, Flags::Option, 0x40, 0x20),
        MetaLeft => (NamedKey::Meta, Flags::Command, 0x08, 0x10),
        MetaRight => (NamedKey::Meta, Flags::Command, 0x10, 0x08),
        CapsLock => (NamedKey::CapsLock, Flags::CapsLock, 0, 0),
        Fn => (NamedKey::Fn, Flags::Function, 0, 0),
        _ => return None,
    };
    let down = flags.contains(flag) && (flags.0 & (side | opposite) == 0 || flags.0 & side != 0);
    Some(KeyEvent {
        key: Key::Named(named),
        physical_key,
        state: if down { KeyState::Down } else { KeyState::Up },
        repeat: false,
        modifiers: modifiers_from_flags(flags),
    })
}

fn named_key_from_code(code: u32) -> Option<NamedKey> {
    #[allow(non_upper_case_globals)]
    Some(match code {
        SPACE_KEY => return None,
        TAB_KEY | SHIFT_TAB_KEY => NamedKey::Tab,
        ENTER_KEY | NUMPAD_ENTER_KEY => NamedKey::Enter,
        BACKSPACE_KEY => NamedKey::Backspace,
        ESCAPE_KEY => NamedKey::Escape,
        NSUpArrowFunctionKey => NamedKey::ArrowUp,
        NSDownArrowFunctionKey => NamedKey::ArrowDown,
        NSLeftArrowFunctionKey => NamedKey::ArrowLeft,
        NSRightArrowFunctionKey => NamedKey::ArrowRight,
        NSPageUpFunctionKey => NamedKey::PageUp,
        NSPageDownFunctionKey => NamedKey::PageDown,
        NSHomeFunctionKey => NamedKey::Home,
        NSEndFunctionKey => NamedKey::End,
        NSDeleteFunctionKey => NamedKey::Delete,
        NSHelpFunctionKey => NamedKey::Insert,
        NSF1FunctionKey => NamedKey::F1,
        NSF2FunctionKey => NamedKey::F2,
        NSF3FunctionKey => NamedKey::F3,
        NSF4FunctionKey => NamedKey::F4,
        NSF5FunctionKey => NamedKey::F5,
        NSF6FunctionKey => NamedKey::F6,
        NSF7FunctionKey => NamedKey::F7,
        NSF8FunctionKey => NamedKey::F8,
        NSF9FunctionKey => NamedKey::F9,
        NSF10FunctionKey => NamedKey::F10,
        NSF11FunctionKey => NamedKey::F11,
        NSF12FunctionKey => NamedKey::F12,
        NSF13FunctionKey => NamedKey::F13,
        NSF14FunctionKey => NamedKey::F14,
        NSF15FunctionKey => NamedKey::F15,
        NSF16FunctionKey => NamedKey::F16,
        NSF17FunctionKey => NamedKey::F17,
        NSF18FunctionKey => NamedKey::F18,
        NSF19FunctionKey => NamedKey::F19,
        NSF20FunctionKey => NamedKey::F20,
        NSF21FunctionKey => NamedKey::F21,
        NSF22FunctionKey => NamedKey::F22,
        NSF23FunctionKey => NamedKey::F23,
        NSF24FunctionKey => NamedKey::F24,
        _ => return None,
    })
}

#[cfg(test)]
#[path = "../tests/unit/events.rs"]
mod tests;
