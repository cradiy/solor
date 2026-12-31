use super::{KeyEvent, Modifiers, NamedKey};
use crate::SharedString;
use std::{
    cell::Cell,
    fmt,
    sync::atomic::{AtomicU8, Ordering},
};

const MODE_UNSET: u8 = 0;
const MODE_CONTROL: u8 = 1;
const MODE_COMMAND: u8 = 2;

static COMMAND_MODIFIER_OVERRIDE: AtomicU8 = AtomicU8::new(MODE_UNSET);

thread_local! {
    #[cfg_attr(
        target_os = "android",
        allow(clippy::missing_const_for_thread_local, reason = "Android TLS expansion creates additional non-const initializers")
    )]
    static THREAD_COMMAND_OVERRIDE: Cell<u8> = const { Cell::new(MODE_UNSET) };
}

/// Returns whether the host platform uses Command (`meta`) rather than Control for primary editing shortcuts.
///
/// Defaults to `true` on native `macos` and `ios` targets and `false` elsewhere unless overridden
/// at runtime by a platform adapter (such as `solor-web` inspecting the browser host OS).
pub fn uses_command_modifier() -> bool {
    let thread = THREAD_COMMAND_OVERRIDE.with(Cell::get);
    let mode = if thread != MODE_UNSET {
        thread
    } else {
        COMMAND_MODIFIER_OVERRIDE.load(Ordering::Relaxed)
    };
    match mode {
        MODE_COMMAND => true,
        MODE_CONTROL => false,
        _ => cfg!(any(target_os = "macos", target_os = "ios")),
    }
}

/// Configures the process-wide host editing modifier policy (`true` = Command/Meta, `false` = Control).
pub fn set_uses_command_modifier(enabled: bool) {
    COMMAND_MODIFIER_OVERRIDE.store(
        if enabled { MODE_COMMAND } else { MODE_CONTROL },
        Ordering::Relaxed,
    );
}

/// Runs `f` with the current thread's editing modifier policy temporarily set to `enabled`.
pub fn with_command_modifier<R>(enabled: bool, f: impl FnOnce() -> R) -> R {
    struct Guard(u8);
    impl Drop for Guard {
        fn drop(&mut self) {
            THREAD_COMMAND_OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let next = if enabled { MODE_COMMAND } else { MODE_CONTROL };
    let previous = THREAD_COMMAND_OVERRIDE.with(|cell| cell.replace(next));
    let _guard = Guard(previous);
    f()
}

/// A logical key resolved by the active keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A key identified by function.
    Named(NamedKey),
    /// A single character produced by the layout.
    Character(char),
    /// A logical key whose layout value consists of multiple Unicode scalars.
    Text(SharedString),
}

macro_rules! keys {
    ($($name:ident => $value:literal),*; $($named:ident),*) => {
        #[allow(non_upper_case_globals)]
        impl Key {
            $(#[doc = concat!("The ", stringify!($name), " key.")]
            pub const $name: Self = Self::Character($value);)*
            $(#[doc = concat!("The ", stringify!($named), " key.")]
            pub const $named: Self = Self::Named(NamedKey::$named);)*
        }
    }
}

keys! {
    A => 'a', B => 'b', C => 'c', D => 'd', E => 'e', F => 'f', G => 'g', H => 'h',
    I => 'i', J => 'j', K => 'k', L => 'l', M => 'm', N => 'n', O => 'o', P => 'p',
    Q => 'q', R => 'r', S => 's', T => 't', U => 'u', V => 'v', W => 'w', X => 'x',
    Y => 'y', Z => 'z', Digit0 => '0', Digit1 => '1', Digit2 => '2', Digit3 => '3',
    Digit4 => '4', Digit5 => '5', Digit6 => '6', Digit7 => '7', Digit8 => '8', Digit9 => '9',
    Space => ' ', Minus => '-', Equal => '=', Comma => ',', Period => '.', Slash => '/',
    Backslash => '\\', Semicolon => ';', Quote => '\'', Backtick => '`', BracketLeft => '[',
    BracketRight => ']';
    Enter, Escape, Tab, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, Backspace, Delete, Insert,
    Home, End, PageUp, PageDown, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24
}

impl From<NamedKey> for Key {
    fn from(key: NamedKey) -> Self {
        Self::Named(key)
    }
}

impl From<char> for Key {
    fn from(ch: char) -> Self {
        Self::Character(ch)
    }
}

impl From<&str> for Key {
    fn from(value: &str) -> Self {
        let mut chars = value.chars();
        match (chars.next(), chars.next()) {
            (Some(ch), None) => Self::Character(ch),
            (None, _) => Self::Named(NamedKey::Unidentified),
            _ => Self::Text(value.into()),
        }
    }
}

impl Key {
    /// Combines this key with a required modifier.
    pub fn with(self, modifier: Modifier) -> Shortcut {
        Shortcut::from(self).with(modifier)
    }

    fn shortcut_key(&self) -> Self {
        match self {
            Self::Character(ch) => Self::Character(ch.to_ascii_lowercase()),
            other => other.clone(),
        }
    }
}

/// A modifier required by a shortcut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Modifier {
    /// Control.
    Ctrl,
    /// Alt or Option.
    Alt,
    /// Shift.
    Shift,
    /// Command, Super or the Windows key.
    Meta,
    /// Host primary editing shortcut modifier (`Cmd`/`Meta` on Apple hosts, `Ctrl` elsewhere).
    Secondary,
}

/// A logical key and the exact set of modifiers required to match it.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Shortcut {
    key: Key,
    modifiers: Modifiers,
    secondary: bool,
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let modifiers = self.resolved_modifiers();
        let meta_label = if uses_command_modifier() {
            "Cmd+"
        } else {
            "Meta+"
        };
        for (active, prefix) in [
            (modifiers.control, "Ctrl+"),
            (modifiers.alt, "Alt+"),
            (modifiers.shift, "Shift+"),
            (modifiers.meta, meta_label),
        ] {
            if active {
                f.write_str(prefix)?;
            }
        }
        match &self.key {
            Key::Named(key) => key.fmt(f),
            Key::Character(' ') => f.write_str("Space"),
            Key::Character(key) => key.to_ascii_uppercase().fmt(f),
            Key::Text(text) => f.write_str(text),
        }
    }
}

impl From<Key> for Shortcut {
    fn from(key: Key) -> Self {
        Self {
            key: key.shortcut_key(),
            modifiers: Modifiers::default(),
            secondary: false,
        }
    }
}

impl Shortcut {
    /// Returns the logical key required by this shortcut.
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Requires an additional modifier.
    pub fn with(mut self, modifier: Modifier) -> Self {
        match modifier {
            Modifier::Ctrl => self.modifiers.control = true,
            Modifier::Alt => self.modifiers.alt = true,
            Modifier::Shift => self.modifiers.shift = true,
            Modifier::Meta => self.modifiers.meta = true,
            Modifier::Secondary => self.secondary = true,
        }
        self
    }

    /// Returns physical modifiers with [`Modifier::Secondary`] resolved against [`uses_command_modifier`].
    pub fn resolved_modifiers(&self) -> Modifiers {
        let mut modifiers = self.modifiers;
        if self.secondary {
            if uses_command_modifier() {
                modifiers.meta = true;
            } else {
                modifiers.control = true;
            }
        }
        modifiers
    }

    /// Returns `true` when `event` matches this shortcut's logical key and resolved modifiers.
    pub fn matches(&self, event: &KeyEvent) -> bool {
        event.key.shortcut_key() == self.key && event.modifiers == self.resolved_modifiers()
    }

    pub(super) fn from_event(event: &KeyEvent) -> Self {
        Self {
            key: event.key.shortcut_key(),
            modifiers: event.modifiers,
            secondary: false,
        }
    }

    pub(super) fn from_event_secondary(event: &KeyEvent) -> Option<Self> {
        let mut modifiers = event.modifiers;
        if uses_command_modifier() {
            if !modifiers.meta {
                return None;
            }
            modifiers.meta = false;
        } else {
            if !modifiers.control {
                return None;
            }
            modifiers.control = false;
        }
        Some(Self {
            key: event.key.shortcut_key(),
            modifiers,
            secondary: true,
        })
    }
}
