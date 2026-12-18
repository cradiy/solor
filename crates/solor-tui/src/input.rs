use super::Recorder;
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

fn keyboard_event(k: crossterm::event::KeyEvent) -> Option<KeyEvent> {
    let state = if k.kind == KeyEventKind::Release {
        KeyState::Up
    } else {
        KeyState::Down
    };
    let mut event = KeyEvent::new(key(k.code)?, state);
    event.modifiers = modifiers(k.modifiers);
    event.modifiers.shift |= k.code == KeyCode::BackTab;
    event.repeat = k.kind == KeyEventKind::Repeat;
    Some(event)
}

pub(super) fn dispatch(
    window: &mut UiWindow<Recorder>,
    event: Event,
    [col, row]: [f32; 2],
) -> Result<()> {
    let event = match event {
        Event::Key(k) => {
            let Some(event) = keyboard_event(k) else {
                return Ok(());
            };
            WindowEvent::Key(event)
        }
        Event::Mouse(m) => {
            let sample = PointerSample {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px((f32::from(m.column) + 0.5) * col),
                    y: px((f32::from(m.row) + 0.5) * row),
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

#[cfg(unix)]
fn printable(key: crossterm::event::KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(ch)
            if key.kind == KeyEventKind::Press && key.modifiers.is_empty() && !ch.is_control() =>
        {
            Some(ch)
        }
        _ => None,
    }
}

#[cfg(unix)]
type Next = std::task::Poll<Option<std::io::Result<Event>>>;

// Unix terminals report presses without releases. A PTY does not preserve IME
// transaction boundaries, so join only printable keys already ready for this editor.
#[cfg(unix)]
pub(super) fn press(
    window: &mut UiWindow<Recorder>,
    key: crossterm::event::KeyEvent,
    mut poll: impl FnMut() -> Next,
) -> Result<Option<Next>> {
    use std::task::Poll;
    let Some(mut down) = keyboard_event(key) else {
        return Ok(None);
    };
    let mut queued = None;
    if let Some(first) = printable(key)
        && window.text_input_session().is_some()
    {
        let mut text = String::new();
        // A full crossterm TTY read holds up to 1024 keys. Yield between
        // batches so a continuous writer cannot starve rendering or timers.
        for _ in 1..1024 {
            let next = poll();
            if let Poll::Ready(Some(Ok(Event::Key(k)))) = &next
                && let Some(ch) = printable(*k)
            {
                if text.is_empty() {
                    text.push(first);
                }
                text.push(ch);
            } else {
                if next.is_ready() {
                    queued = Some(next);
                }
                break;
            }
        }
        if !text.is_empty() {
            down.key = Key::Text(text.into());
        }
    }
    let mut up = down.clone();
    up.state = KeyState::Up;
    window.event(WindowEvent::Key(down))?;
    window.event(WindowEvent::Key(up))?;
    Ok(queued)
}
