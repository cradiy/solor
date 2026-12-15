use crate::Camera2D;
use solor::{
    Div,
    keyboard::Key,
    layout::{Origin, Size},
    pointer::{PointerButton, PointerEvent, PointerId},
    style::Property,
};
use std::{cell::RefCell, rc::Rc};

/// A logical key or pointer button that can drive a game action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    /// A key in the active keyboard layout.
    Key(Key),
    /// A mouse or pen button, or a primary touch contact.
    Pointer(PointerButton),
}

impl From<Key> for Button {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}

impl From<PointerButton> for Button {
    fn from(button: PointerButton) -> Self {
        Self::Pointer(button)
    }
}

fn normalized(key: &Key) -> Key {
    match key {
        Key::Character(ch) => Key::Character(ch.to_ascii_lowercase()),
        _ => key.clone(),
    }
}

enum Press {
    Key,
    Pointer { position: Origin, size: Size },
}

struct Action<A> {
    id: A,
    held: usize,
    press: Option<Press>,
    released: bool,
}

/// Actions sampled for one simulation step. A tap between steps can set both edges.
pub struct GameInput<A> {
    actions: Vec<Action<A>>,
    bindings: Vec<(Button, usize)>,
    // A button can have several simultaneous touch contacts.
    active: Vec<(usize, Option<PointerId>)>,
}

impl<A: Eq> GameInput<A> {
    pub(crate) fn new() -> Self {
        Self {
            actions: Vec::new(),
            bindings: Vec::new(),
            active: Vec::new(),
        }
    }

    /// Whether at least one bound input is down.
    pub fn held(&self, action: A) -> bool {
        self.actions.iter().any(|a| a.id == action && a.held != 0)
    }

    /// Whether the first input for this action went down since the previous step.
    pub fn pressed(&self, action: A) -> bool {
        self.actions
            .iter()
            .any(|a| a.id == action && a.press.is_some())
    }

    /// World position of the pointer that pressed this action, using the content
    /// size at press time. Keyboard presses and points outside the camera return None.
    pub fn pressed_at(&self, action: A, camera: Camera2D) -> Option<Origin> {
        let press = self
            .actions
            .iter()
            .find(|a| a.id == action)?
            .press
            .as_ref()?;
        match press {
            Press::Key => None,
            Press::Pointer { position, size } => camera.view(*size)?.screen_to_world(*position),
        }
    }

    /// Whether the last input for this action went up since the previous step.
    pub fn released(&self, action: A) -> bool {
        self.actions.iter().any(|a| a.id == action && a.released)
    }

    pub(crate) fn bind(&mut self, button: Button, action: A) {
        let button = match button {
            Button::Key(key) => Button::Key(normalized(&key)),
            button => button,
        };
        let index = self
            .actions
            .iter()
            .position(|a| a.id == action)
            .unwrap_or_else(|| {
                self.actions.push(Action {
                    id: action,
                    held: 0,
                    press: None,
                    released: false,
                });
                self.actions.len() - 1
            });
        if !self.bindings.contains(&(button.clone(), index)) {
            self.bindings.push((button, index));
        }
    }

    fn down(&mut self, source: Button, event: Option<&PointerEvent>, repeat: bool) -> bool {
        let pointer = event.map(PointerEvent::pointer_id);
        let mut matched = false;
        for (binding, (button, index)) in self.bindings.iter().enumerate() {
            if *button != source {
                continue;
            }
            matched = true;
            if repeat || self.active.contains(&(binding, pointer)) {
                continue;
            }
            self.active.push((binding, pointer));
            let action = &mut self.actions[*index];
            if action.held == 0 && action.press.is_none() {
                action.press = Some(match event {
                    Some(event) => Press::Pointer {
                        position: event.content_position(),
                        size: event.content_size(),
                    },
                    None => Press::Key,
                });
            }
            action.held += 1;
        }
        matched
    }

    fn up(&mut self, source: Option<Button>, pointer: Option<PointerId>) {
        self.active.retain(|&(binding, id)| {
            let (button, index) = &self.bindings[binding];
            if id != pointer || source.as_ref().is_some_and(|s| s != button) {
                return true;
            }
            let action = &mut self.actions[*index];
            action.held -= 1;
            if action.held == 0 {
                action.released = source.is_some();
                if source.is_none() {
                    action.press = None;
                }
            }
            false
        });
    }

    pub(crate) fn finish_step(&mut self) {
        for action in &mut self.actions {
            action.press = None;
            action.released = false;
        }
    }

    fn clear(&mut self) {
        self.active.clear();
        for action in &mut self.actions {
            action.held = 0;
        }
        self.finish_step();
    }
}

pub(crate) fn attach<A: Eq + 'static>(
    mut node: Div,
    input: &Rc<RefCell<GameInput<A>>>,
    running: &Property<bool>,
) -> Div {
    if input.borrow().bindings.is_empty() {
        return node;
    }
    let blur = input.clone();
    node = node
        .focusable()
        .disabled(running.clone().map(|enabled| !enabled))
        .on_blur(move |_| {
            blur.borrow_mut().clear();
            Ok(())
        });
    if input
        .borrow()
        .bindings
        .iter()
        .any(|(b, _)| matches!(b, Button::Key(_)))
    {
        let down = input.clone();
        let up = input.clone();
        node = node
            .on_key_down(move |event, cx| {
                let m = event.modifiers;
                if !m.control
                    && !m.meta
                    && !m.alt
                    && down.borrow_mut().down(
                        Button::Key(normalized(&event.key)),
                        None,
                        event.repeat,
                    )
                {
                    cx.prevent_default();
                }
                Ok(())
            })
            .on_key_up(move |event, _| {
                up.borrow_mut()
                    .up(Some(Button::Key(normalized(&event.key))), None);
                Ok(())
            });
    }
    if input
        .borrow()
        .bindings
        .iter()
        .any(|(b, _)| matches!(b, Button::Pointer(_)))
    {
        let down = input.clone();
        let up = input.clone();
        let cancel = input.clone();
        node = node
            .on_pointer_down(move |event, cx| {
                if let Some(button) = event.button
                    && down.borrow_mut().down(button.into(), Some(event), false)
                {
                    cx.capture_pointer();
                }
                Ok(())
            })
            .on_pointer_up(move |event, _| {
                if let Some(button) = event.button {
                    up.borrow_mut()
                        .up(Some(button.into()), Some(event.pointer_id()));
                }
                Ok(())
            })
            .on_pointer_cancel(move |id, _| {
                cancel.borrow_mut().up(None, Some(id));
                Ok(())
            });
    }
    node
}
