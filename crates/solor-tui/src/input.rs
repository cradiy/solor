use super::{Output, Recorder, TuiView};
use anyhow::Result;
use crossterm::event::{
    Event, KeyCode, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags as Flags, ModifierKeyCode,
    MouseButton, MouseEventKind,
};
use solor::{
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey, PhysicalKey},
    layout::Origin,
    platform::{UiWindow, WindowEvent, WindowHandler},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px,
    text::TextInputEvent,
};

pub(super) struct Modes {
    pub mouse_capture: std::cell::Cell<bool>,
    pub focus_reporting: bool,
    pub bracketed_paste: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            mouse_capture: std::cell::Cell::new(true),
            focus_reporting: true,
            bracketed_paste: true,
        }
    }
}

pub(super) fn cancel_mouse(view: &mut TuiView) -> Result<()> {
    view.window_event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(1))))?;
    Ok(())
}

/// Terminal keyboard reporting and Escape handling, independent of graphics support.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardMode {
    /// Keep the host's keyboard settings and Alt combinations.
    #[default]
    Standard,
    /// Request Kitty keyboard disambiguation from the first draw until [`crate::TuiView::finish`].
    /// Terminals that ignore the request still deliver ambiguous Alt combinations.
    Enhanced,
    /// Request Kitty press, repeat and release events, including printable and modifier keys.
    /// The Unix event loop relies on the terminal to report releases in this mode.
    ReportEvents,
    /// Interpret Alt plus a printable character as Escape followed by that character.
    /// Use this on traditional terminals when mode switches take priority over Alt shortcuts.
    EscapePrefix,
}

impl KeyboardMode {
    /// Infers keyboard support from the interactive terminal environment without
    /// reading input. Unknown terminals and multiplexers keep the standard mode.
    pub fn detect() -> Self {
        use std::{
            env,
            io::{self, IsTerminal},
        };
        if !cfg!(unix)
            || !io::stdin().is_terminal()
            || !io::stdout().is_terminal()
            || env::var_os("TMUX").is_some()
            || env::var_os("STY").is_some()
        {
            return Self::Standard;
        }
        let term = env::var("TERM");
        let program = env::var("TERM_PROGRAM");
        match (term.as_deref(), program.as_deref()) {
            (Ok("xterm-kitty" | "xterm-ghostty"), _)
            | (Ok("xterm-256color"), Ok("Lune" | "ghostty" | "kitty")) => Self::ReportEvents,
            _ => Self::Standard,
        }
    }

    /// For hosts that read raw terminal bytes. Keep the current mode until
    /// a keyboard flags reply arrives.
    pub const QUERY: &'static [u8] = b"\x1b[?u";

    /// Recognizes a complete keyboard flags reply. Zero means the protocol is
    /// supported with all enhancements currently disabled.
    pub fn from_reply(bytes: &[u8]) -> Option<Self> {
        let flags = bytes.strip_prefix(b"\x1b[?")?.strip_suffix(b"u")?;
        (!flags.is_empty() && flags.iter().all(u8::is_ascii_digit)).then_some(Self::ReportEvents)
    }

    pub(super) fn enhancements(self) -> Option<Flags> {
        match self {
            Self::Standard | Self::EscapePrefix => None,
            Self::Enhanced => Some(Flags::DISAMBIGUATE_ESCAPE_CODES),
            Self::ReportEvents => Some(
                Flags::DISAMBIGUATE_ESCAPE_CODES
                    | Flags::REPORT_EVENT_TYPES
                    | Flags::REPORT_ALTERNATE_KEYS
                    | Flags::REPORT_ALL_KEYS_AS_ESCAPE_CODES,
            ),
        }
    }

    /// Splits ambiguous key events for caller-owned shortcut handlers.
    /// [`crate::TuiView::event`] applies this policy automatically.
    pub fn decode(self, mut event: Event) -> impl Iterator<Item = Event> {
        let mut prefix = None;
        if self == Self::EscapePrefix
            && let Event::Key(key) = &mut event
            && key.modifiers - KeyModifiers::SHIFT == KeyModifiers::ALT
            && matches!(key.code, KeyCode::Char(ch) if !ch.is_control())
        {
            if key.kind == KeyEventKind::Press {
                prefix = Some(Event::Key(KeyCode::Esc.into()));
            }
            key.modifiers.remove(KeyModifiers::ALT);
        }
        prefix.into_iter().chain(std::iter::once(event))
    }
}

fn modifiers(m: KeyModifiers) -> Modifiers {
    Modifiers {
        control: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
        meta: m.intersects(KeyModifiers::META | KeyModifiers::SUPER | KeyModifiers::HYPER),
    }
}

fn key(code: KeyCode) -> Option<(Key, PhysicalKey)> {
    use KeyCode::*;
    let named = match code {
        Char(c) => return Some((Key::Character(c), PhysicalKey::Unidentified)),
        Modifier(m) => {
            use ModifierKeyCode::*;
            let (name, position) = match m {
                LeftShift => (NamedKey::Shift, PhysicalKey::ShiftLeft),
                RightShift => (NamedKey::Shift, PhysicalKey::ShiftRight),
                LeftControl => (NamedKey::Control, PhysicalKey::ControlLeft),
                RightControl => (NamedKey::Control, PhysicalKey::ControlRight),
                LeftAlt => (NamedKey::Alt, PhysicalKey::AltLeft),
                RightAlt => (NamedKey::Alt, PhysicalKey::AltRight),
                LeftSuper | LeftMeta | LeftHyper => (NamedKey::Meta, PhysicalKey::MetaLeft),
                RightSuper | RightMeta | RightHyper => (NamedKey::Meta, PhysicalKey::MetaRight),
                IsoLevel3Shift => (NamedKey::AltGraph, PhysicalKey::Unidentified),
                IsoLevel5Shift => return None,
            };
            return Some((Key::Named(name), position));
        }
        Enter => NamedKey::Enter,
        Tab | BackTab => NamedKey::Tab,
        Esc => NamedKey::Escape,
        Left => NamedKey::ArrowLeft,
        Right => NamedKey::ArrowRight,
        Up => NamedKey::ArrowUp,
        Down => NamedKey::ArrowDown,
        Home => NamedKey::Home,
        End => NamedKey::End,
        PageUp => NamedKey::PageUp,
        PageDown => NamedKey::PageDown,
        Backspace => NamedKey::Backspace,
        Delete => NamedKey::Delete,
        Insert => NamedKey::Insert,
        CapsLock => NamedKey::CapsLock,
        ScrollLock => NamedKey::ScrollLock,
        NumLock => NamedKey::NumLock,
        PrintScreen => NamedKey::PrintScreen,
        Pause => NamedKey::Pause,
        Menu => NamedKey::ContextMenu,
        F(n) => {
            use NamedKey::*;
            const KEYS: [NamedKey; 35] = [
                F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18,
                F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34,
                F35,
            ];
            *KEYS.get(usize::from(n.checked_sub(1)?))?
        }
        _ => return None,
    };
    Some((Key::Named(named), PhysicalKey::Unidentified))
}

fn button(b: MouseButton) -> PointerButton {
    match b {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Right => PointerButton::Secondary,
    }
}

fn keyboard_event(k: crossterm::event::KeyEvent) -> Option<KeyEvent> {
    let state = if k.kind == KeyEventKind::Release {
        KeyState::Up
    } else {
        KeyState::Down
    };
    let (key, physical_key) = key(k.code)?;
    let mut event = KeyEvent::new(key, state);
    event.physical_key = physical_key;
    event.modifiers = modifiers(k.modifiers);
    event.modifiers.shift |= k.code == KeyCode::BackTab;
    event.repeat = k.kind == KeyEventKind::Repeat;
    Some(event)
}

pub(super) fn has_selection(window: &mut UiWindow<Recorder>) -> Result<bool> {
    if let Some(session) = window.text_input_session() {
        return Ok(window
            .text_input_state(session)?
            .is_some_and(|state| !state.selection().range().is_empty()));
    }
    Ok(window
        .readonly_text_selection_session()
        .and_then(|id| window.readonly_text_selection_state(id))
        .is_some_and(|state| state.direction != 0))
}

pub(super) fn dispatch(
    view: &mut TuiView,
    event: Event,
    managed: bool,
    mut next_text: impl FnMut(&TuiView) -> Option<char>,
) -> Result<bool> {
    if !view.is_open() {
        return Ok(false);
    }
    let mut release = None;
    let mut quit = false;
    let event = match event {
        Event::Resize(..) => {
            view.request_redraw();
            return Ok(false);
        }
        Event::Key(k) => {
            quit = managed && view.should_quit(k)?;
            let Some(mut key) = keyboard_event(k) else {
                if quit {
                    view.request_close();
                }
                return Ok(quit);
            };
            if cfg!(unix)
                && k.kind == KeyEventKind::Press
                && view.keyboard != KeyboardMode::ReportEvents
            {
                if !quit
                    && let Some(first) = view.batch_char(k)
                    && view.window.text_input_session().is_some()
                    && let Some(text) = batch_text(first, || next_text(view))
                {
                    key.key = Key::Text(text.into());
                }
                let mut up = key.clone();
                up.state = KeyState::Up;
                release = Some(up);
            }
            WindowEvent::Key(key)
        }
        Event::Mouse(m) => {
            let (column, line) = if let Some(area) = view.area {
                let Some(local) = area.local(m.column, m.row) else {
                    let exit = match m.kind {
                        MouseEventKind::Up(_) => PointerInput::Cancel(PointerId(1)),
                        _ => PointerInput::Leave(PointerId(1)),
                    };
                    return Ok(view.window_event(WindowEvent::Pointer(exit))?.consumed);
                };
                local
            } else {
                (m.column, m.row)
            };
            let [col, row] = view.cell;
            let cells = matches!(view.output, Output::Cells(..));
            let center = |index: u16, unit: f32| {
                let mid = (f32::from(index) + 0.5) * unit;
                // Grid edges round half cells up, so an edge at the center
                // belongs to the next cell.
                px(if cells { mid.next_down() } else { mid })
            };
            let sample = PointerSample {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                position: Origin {
                    x: center(column, col),
                    y: center(line, row),
                },
                modifiers: modifiers(m.modifiers),
            };
            let scroll = |x, y| PointerInput::Scroll(sample, ScrollDelta { x: px(x), y: px(y) });
            use MouseEventKind::*;
            WindowEvent::Pointer(match m.kind {
                Down(b) => PointerInput::Down(sample, button(b)),
                Up(b) => PointerInput::Up(sample, button(b)),
                Drag(_) | Moved => PointerInput::Move(sample),
                ScrollDown => scroll(0., row * 3.),
                ScrollUp => scroll(0., -row * 3.),
                ScrollLeft => scroll(-col * 3., 0.),
                ScrollRight => scroll(col * 3., 0.),
            })
        }
        Event::FocusGained | Event::FocusLost => {
            let active = event == Event::FocusGained;
            if !active {
                cancel_mouse(view)?;
            }
            view.window_event(WindowEvent::KeyboardFocus(active))?;
            return Ok(false);
        }
        Event::Paste(s) => WindowEvent::TextInput(TextInputEvent::Commit(s)),
    };
    if let Some(handler) = &mut view.on_input
        && handler(&event, &mut view.window.context())?
    {
        if let WindowEvent::Pointer(PointerInput::Up(sample, _)) = event {
            view.window_event(WindowEvent::Pointer(PointerInput::Cancel(sample.id)))?;
        }
        return Ok(true);
    }
    if quit {
        view.request_close();
        return Ok(true);
    }
    let mut consumed = view.window_event(event)?.consumed;
    if let Some(up) = release {
        consumed |= view.window_event(WindowEvent::Key(up))?.consumed;
    }
    Ok(consumed)
}

impl TuiView {
    pub(super) fn batch_char(&self, key: crossterm::event::KeyEvent) -> Option<char> {
        let KeyCode::Char(ch) = key.code else {
            return None;
        };
        if key.kind != KeyEventKind::Press || !key.modifiers.is_empty() || ch.is_control() {
            return None;
        }
        if let Some(separate) = &self.separate_keys
            && separate(ch)
        {
            return None;
        }
        Some(ch)
    }
}

// Legacy terminals report presses without releases. A PTY does not preserve IME
// transaction boundaries, so join only printable keys already ready for this editor.
fn batch_text(first: char, mut next_text: impl FnMut() -> Option<char>) -> Option<String> {
    let second = next_text()?;
    let mut text = String::from(first);
    text.push(second);
    // Bound one batch to a crossterm TTY read so input cannot starve frame ticks.
    for _ in 2..1024 {
        let Some(ch) = next_text() else { break };
        text.push(ch);
    }
    Some(text)
}
