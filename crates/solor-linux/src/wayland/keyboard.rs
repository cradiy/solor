use std::{
    fs::File,
    os::{fd::OwnedFd, unix::fs::FileExt},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use smallvec::SmallVec;
use solor::{
    Instant,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, PhysicalKey},
    platform::{PlatformWindow, WindowEvent},
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, protocol::wl_keyboard};
use xkbcommon::xkb::{self, Keysym};

use super::Desktop;
use wayland_client::backend::ObjectId;

pub(super) struct Keyboard {
    device: wl_keyboard::WlKeyboard,
    layout: Option<xkb::State>,
    pub(super) focus: Option<ObjectId>,
    pressed: SmallVec<[(u32, Keysym); 4]>,
    repeat: Repeat,
    pub(super) modifiers: Modifiers,
}

impl Keyboard {
    pub(super) fn new(device: wl_keyboard::WlKeyboard) -> Self {
        Self {
            device,
            layout: None,
            focus: None,
            pressed: SmallVec::new(),
            repeat: Repeat::default(),
            modifiers: Modifiers::default(),
        }
    }

    fn press(&mut self, code: u32) -> Option<Key> {
        let layout = self.layout.as_ref()?;
        let xkb_code = xkb_keycode(code)?;
        let symbol = layout.key_get_one_sym(xkb_code);
        if layout.get_keymap().key_repeats(xkb_code) {
            self.repeat.press(code, Instant::now());
        }
        if let Some((_, held)) = self.pressed.iter_mut().find(|(key, _)| *key == code) {
            *held = symbol;
        } else {
            self.pressed.push((code, symbol));
        }
        Some(logical_key(symbol))
    }

    fn release(&mut self, code: u32) -> Option<Key> {
        self.repeat.release(code);
        // Modifiers and the keymap can change while a physical key is held.
        if let Some(i) = self.pressed.iter().position(|(key, _)| *key == code) {
            return Some(logical_key(self.pressed.swap_remove(i).1));
        }
        key_for_code(self.layout.as_ref()?, code)
    }

    pub(super) fn leave(&mut self, id: &ObjectId) {
        if self.focus.as_ref() == Some(id) {
            self.focus = None;
            self.pressed.clear();
            self.repeat.held = None;
            self.modifiers = Modifiers::default();
            if let Some(layout) = &mut self.layout {
                layout.update_mask(0, 0, 0, 0, 0, 0);
            }
        }
    }
}

struct Repeat {
    delay: Duration,
    interval: Option<Duration>,
    held: Option<(u32, Instant)>,
}

impl Default for Repeat {
    fn default() -> Self {
        // Seats older than version 4 do not advertise repeat settings.
        Self {
            delay: Duration::from_millis(500),
            interval: Some(Duration::from_millis(40)),
            held: None,
        }
    }
}

impl Repeat {
    fn configure(&mut self, rate: i32, delay: i32, now: Instant) {
        self.interval =
            (rate > 0).then(|| Duration::from_nanos((1_000_000_000 / rate as u64).max(1)));
        self.delay = Duration::from_millis(delay.max(0) as u64);
        if let Some((code, _)) = self.held {
            self.press(code, now);
        }
    }

    fn press(&mut self, code: u32, now: Instant) {
        self.held = self.interval.map(|_| (code, now + self.delay));
    }

    fn release(&mut self, code: u32) {
        if self.held.is_some_and(|(held, _)| held == code) {
            self.held = None;
        }
    }

    fn due(&mut self, now: Instant) -> Option<u32> {
        let (code, deadline) = self.held.as_mut()?;
        if now < *deadline {
            return None;
        }
        let interval = self.interval?;
        let next = *deadline + interval;
        *deadline = if next > now { next } else { now + interval };
        Some(*code)
    }
}

pub(super) fn repeat_keys(
    seats: &mut [super::pointer::Seat],
    surface: &ObjectId,
    window: &mut super::Window,
    now: Instant,
) -> Option<Instant> {
    let mut next = None;
    for keyboard in seats.iter_mut().filter_map(|s| s.keyboard.as_mut()) {
        if keyboard.repeat.held.is_none() || keyboard.focus.as_ref() != Some(surface) {
            continue;
        }
        if window.mapping != super::Mapping::Mapped
            || window.life.blocked()
            || !window.life.is_open()
        {
            keyboard.repeat.held = None;
            continue;
        }
        if let Some(code) = keyboard.repeat.due(now)
            && let Some(key) = keyboard
                .layout
                .as_ref()
                .and_then(|layout| key_for_code(layout, code))
        {
            window.event(WindowEvent::Key(KeyEvent {
                key,
                physical_key: physical_key(code),
                state: KeyState::Down,
                repeat: true,
                modifiers: keyboard.modifiers,
            }));
        }
        if let Some((_, deadline)) = keyboard.repeat.held {
            next = Some(next.map_or(deadline, |old: Instant| old.min(deadline)));
        }
    }
    next
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        if self.device.version() >= 3 {
            self.device.release();
        }
    }
}

fn read_layout(fd: OwnedFd, size: u32) -> Result<xkb::State> {
    // The advertised range starts at offset zero and may include a trailing NUL.
    // Bound the allocation even for a malformed size.
    ensure!(
        (1..=16 * 1024 * 1024).contains(&size),
        "invalid keymap size ({size} bytes)"
    );
    let mut bytes = vec![0; size as usize];
    File::from(fd).read_exact_at(&mut bytes, 0)?;
    if bytes.last() == Some(&0) {
        bytes.pop();
    }
    let keymap = xkb::Keymap::new_from_string(
        &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
        String::from_utf8(bytes)?,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .context("XKB could not compile the keymap")?;
    Ok(xkb::State::new(&keymap))
}

// wl_keyboard sends evdev positions before the XKB offset is added.
fn physical_key(code: u32) -> PhysicalKey {
    use PhysicalKey::*;
    match code {
        1 => Escape,
        2..=11 => [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0,
        ][(code - 2) as usize],
        12 => Minus,
        13 => Equal,
        14 => Backspace,
        15 => Tab,
        16..=25 => {
            [KeyQ, KeyW, KeyE, KeyR, KeyT, KeyY, KeyU, KeyI, KeyO, KeyP][(code - 16) as usize]
        }
        26 => BracketLeft,
        27 => BracketRight,
        28 => Enter,
        29 => ControlLeft,
        30..=38 => [KeyA, KeyS, KeyD, KeyF, KeyG, KeyH, KeyJ, KeyK, KeyL][(code - 30) as usize],
        39 => Semicolon,
        40 => Quote,
        41 => Backquote,
        42 => ShiftLeft,
        43 => Backslash,
        44..=50 => [KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM][(code - 44) as usize],
        51 => Comma,
        52 => Period,
        53 => Slash,
        54 => ShiftRight,
        55 => NumpadMultiply,
        56 => AltLeft,
        57 => Space,
        58 => CapsLock,
        59..=68 => [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10][(code - 59) as usize],
        69 => NumLock,
        70 => ScrollLock,
        71..=83 => [
            Numpad7,
            Numpad8,
            Numpad9,
            NumpadSubtract,
            Numpad4,
            Numpad5,
            Numpad6,
            NumpadAdd,
            Numpad1,
            Numpad2,
            Numpad3,
            Numpad0,
            NumpadDecimal,
        ][(code - 71) as usize],
        85 => Lang5,
        86 => IntlBackslash,
        87 => F11,
        88 => F12,
        89 => IntlRo,
        90 => Lang3,
        91 => Lang4,
        92 => Convert,
        93 => KanaMode,
        94 => NonConvert,
        95 | 121 => NumpadComma,
        96 => NumpadEnter,
        97 => ControlRight,
        98 => NumpadDivide,
        99 => PrintScreen,
        100 => AltRight,
        102 => Home,
        103 => ArrowUp,
        104 => PageUp,
        105 => ArrowLeft,
        106 => ArrowRight,
        107 => End,
        108 => ArrowDown,
        109 => PageDown,
        110 => Insert,
        111 => Delete,
        113 => AudioVolumeMute,
        114 => AudioVolumeDown,
        115 => AudioVolumeUp,
        116 => Power,
        117 => NumpadEqual,
        119 => Pause,
        122 => Lang1,
        123 => Lang2,
        124 => IntlYen,
        125 => MetaLeft,
        126 => MetaRight,
        127 => ContextMenu,
        179 => NumpadParenLeft,
        180 => NumpadParenRight,
        183..=194 => {
            [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24][(code - 183) as usize]
        }
        _ => Unidentified,
    }
}

fn xkb_keycode(evdev_code: u32) -> Option<xkb::Keycode> {
    // The Wayland XKB v1 keymap numbers keys eight above their evdev codes.
    evdev_code.checked_add(8).map(xkb::Keycode::new)
}

fn key_for_code(layout: &xkb::State, evdev_code: u32) -> Option<Key> {
    Some(logical_key(
        layout.key_get_one_sym(xkb_keycode(evdev_code)?),
    ))
}

fn logical_key(sym: Keysym) -> Key {
    if let Some(ch) = char::from_u32(xkb::keysym_to_utf32(sym)).filter(|ch| !ch.is_control()) {
        return Key::from(ch);
    }
    let named = match sym {
        Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter => NamedKey::Enter,
        Keysym::Tab | Keysym::KP_Tab | Keysym::ISO_Left_Tab => NamedKey::Tab,
        Keysym::BackSpace => NamedKey::Backspace,
        Keysym::Left | Keysym::KP_Left => NamedKey::ArrowLeft,
        Keysym::Right | Keysym::KP_Right => NamedKey::ArrowRight,
        Keysym::Up | Keysym::KP_Up => NamedKey::ArrowUp,
        Keysym::Down | Keysym::KP_Down => NamedKey::ArrowDown,
        Keysym::Prior | Keysym::KP_Prior => NamedKey::PageUp,
        Keysym::Next | Keysym::KP_Next => NamedKey::PageDown,
        Keysym::KP_Home => NamedKey::Home,
        Keysym::KP_End => NamedKey::End,
        Keysym::KP_Insert => NamedKey::Insert,
        Keysym::KP_Delete => NamedKey::Delete,
        Keysym::Shift_L | Keysym::Shift_R => NamedKey::Shift,
        Keysym::Control_L | Keysym::Control_R => NamedKey::Control,
        Keysym::Alt_L | Keysym::Alt_R => NamedKey::Alt,
        Keysym::Super_L | Keysym::Super_R | Keysym::Meta_L | Keysym::Meta_R => NamedKey::Meta,
        Keysym::ISO_Level3_Shift => NamedKey::AltGraph,
        Keysym::Caps_Lock => NamedKey::CapsLock,
        Keysym::Num_Lock => NamedKey::NumLock,
        _ => {
            let name = xkb::keysym_get_name(sym);
            if name.starts_with("dead_") {
                NamedKey::Dead
            } else {
                name.parse().unwrap_or(NamedKey::Unidentified)
            }
        }
    };
    Key::Named(named)
}

impl Desktop {
    pub(super) fn keyboard_focus_changed(&mut self, id: &ObjectId, entered: bool) {
        let seats = self
            .seats
            .iter()
            .filter_map(|s| s.keyboard.as_ref())
            .filter(|k| k.focus.as_ref() == Some(id))
            .count();
        if seats == usize::from(entered)
            && let Some(window) = self.windows.get_mut(id)
        {
            window.event(WindowEvent::KeyboardFocus(entered));
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, u32> for Desktop {
    fn event(
        desktop: &mut Self,
        device: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((seat, keyboard)) = desktop
            .seats
            .iter_mut()
            .filter_map(|seat| Some((&seat.seat, seat.keyboard.as_mut()?)))
            .find(|(_, keyboard)| &keyboard.device == device)
        else {
            return;
        };
        match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                keyboard.repeat.held = None;
                keyboard.layout = match format {
                    WEnum::Value(wl_keyboard::KeymapFormat::XkbV1) => read_layout(fd, size)
                        .inspect_err(|err| {
                            log::warn!("failed to load Wayland keyboard keymap: {err:#}")
                        })
                        .ok(),
                    _ => None,
                };
                keyboard.modifiers = Modifiers::default();
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                keyboard.repeat.held = None;
                let id = surface.id();
                let previous = keyboard.focus.replace(id.clone());
                if previous.as_ref() == Some(&id) {
                    return;
                }
                keyboard.pressed.clear();
                if let Some(c) = &desktop.clipboard {
                    c.focus(*name, Some(id.clone()));
                }
                if let Some(previous) = previous {
                    desktop.keyboard_focus_changed(&previous, false);
                }
                desktop.keyboard_focus_changed(&id, true);
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                keyboard.repeat.configure(rate, delay, Instant::now());
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                let id = surface.id();
                if keyboard.focus.as_ref() != Some(&id) {
                    return;
                }
                keyboard.leave(&id);
                if let Some(c) = &desktop.clipboard {
                    c.focus(*name, None);
                }
                desktop.keyboard_focus_changed(&id, false);
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                let Some(layout) = &mut keyboard.layout else {
                    return;
                };
                layout.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                let active = |name| layout.mod_name_is_active(name, xkb::STATE_MODS_EFFECTIVE);
                keyboard.modifiers = Modifiers {
                    shift: active(xkb::MOD_NAME_SHIFT),
                    control: active(xkb::MOD_NAME_CTRL),
                    alt: active(xkb::MOD_NAME_ALT),
                    meta: active(xkb::MOD_NAME_LOGO),
                };
            }
            wl_keyboard::Event::Key {
                serial,
                key: code,
                state: WEnum::Value(state),
                ..
            } => {
                let window = keyboard
                    .focus
                    .as_ref()
                    .and_then(|id| desktop.windows.get_mut(id))
                    .filter(|window| {
                        window.mapping == super::Mapping::Mapped && !window.life.blocked()
                    });
                let (state, key) = match state {
                    wl_keyboard::KeyState::Pressed if window.is_some() => {
                        (KeyState::Down, keyboard.press(code))
                    }
                    wl_keyboard::KeyState::Released => (KeyState::Up, keyboard.release(code)),
                    _ => return,
                };
                let (Some(window), Some(key)) = (window, key) else {
                    return;
                };
                let event = KeyEvent {
                    state,
                    key,
                    physical_key: physical_key(code),
                    repeat: false,
                    modifiers: keyboard.modifiers,
                };
                if let Some(c) = &desktop.clipboard {
                    c.input(*name, &window.surface.id(), serial);
                }
                let _input = desktop
                    .activation
                    .as_ref()
                    .map(|activation| activation.input(&window.surface, seat, serial));
                let _menu_input =
                    (state == KeyState::Down).then(|| desktop.menus.input(window, seat, serial));
                window.event(WindowEvent::Key(event));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/keyboard.rs"]
mod tests;
