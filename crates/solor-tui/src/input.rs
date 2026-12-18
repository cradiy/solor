use super::{COL, ROW, Recorder};
use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use solor::{
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Origin,
    platform::{UiWindow, WindowEvent, WindowHandler},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px,
    text::TextInputEvent,
};

fn modifiers(m: KeyModifiers) -> Modifiers {
    Modifiers {
        control: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
        meta: m.intersects(KeyModifiers::META | KeyModifiers::SUPER),
    }
}

fn key(code: KeyCode) -> Option<Key> {
    use KeyCode::*;
    Some(Key::Named(match code {
        Char(c) => return Some(Key::Character(c)),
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
        F(n) => *[
            NamedKey::F1,
            NamedKey::F2,
            NamedKey::F3,
            NamedKey::F4,
            NamedKey::F5,
            NamedKey::F6,
            NamedKey::F7,
            NamedKey::F8,
            NamedKey::F9,
            NamedKey::F10,
            NamedKey::F11,
            NamedKey::F12,
        ]
        .get(usize::from(n.checked_sub(1)?))?,
        _ => return None,
    }))
}

fn button(b: MouseButton) -> PointerButton {
    match b {
        MouseButton::Left => PointerButton::Primary,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Right => PointerButton::Secondary,
    }
}

pub(super) fn dispatch(window: &mut UiWindow<Recorder>, event: Event) -> Result<()> {
    let event = match event {
        Event::Key(k) => {
            let Some(key) = key(k.code) else {
                return Ok(());
            };
            let mut e = KeyEvent::new(
                key,
                if k.kind == KeyEventKind::Release {
                    KeyState::Up
                } else {
                    KeyState::Down
                },
            );
            e.modifiers = modifiers(k.modifiers);
            e.modifiers.shift |= k.code == KeyCode::BackTab;
            e.repeat = k.kind == KeyEventKind::Repeat;
            WindowEvent::Key(e)
        }
        Event::Mouse(m) => {
            let sample = PointerSample {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px((f32::from(m.column) + 0.5) * COL),
                    y: px((f32::from(m.row) + 0.5) * ROW),
                },
                modifiers: modifiers(m.modifiers),
            };
            let scroll = |x, y| PointerInput::Scroll(sample, ScrollDelta { x: px(x), y: px(y) });
            use MouseEventKind::*;
            WindowEvent::Pointer(match m.kind {
                Down(b) => PointerInput::Down(sample, button(b)),
                Up(b) => PointerInput::Up(sample, button(b)),
                Drag(_) | Moved => PointerInput::Move(sample),
                ScrollDown => scroll(0., ROW * 3.),
                ScrollUp => scroll(0., -ROW * 3.),
                ScrollLeft => scroll(-COL * 3., 0.),
                ScrollRight => scroll(COL * 3., 0.),
            })
        }
        Event::FocusGained => WindowEvent::KeyboardFocus(true),
        Event::FocusLost => {
            window.event(WindowEvent::Pointer(PointerInput::Cancel(PointerId(1))))?;
            WindowEvent::KeyboardFocus(false)
        }
        Event::Paste(s) if window.text_input_session().is_some() => {
            WindowEvent::TextInput(TextInputEvent::Commit(s))
        }
        _ => return Ok(()),
    };
    window.event(event)?;
    Ok(())
}
