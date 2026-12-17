use crate::Camera2D;
use solor::{
    Div, Instant, Pixels, ScrollAxis,
    keyboard::{Key, KeyEvent, PhysicalKey},
    layout::{Origin, Size},
    platform::WindowSubscription,
    pointer::{
        HoverPosition, PointerButton, PointerEvent, PointerId, PointerKind, PointerVelocityTracker,
        ScrollDelta, ScrollEvent,
    },
    px,
    style::Property,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[cfg(feature = "gamepad")]
pub(crate) mod gamepad;
mod gesture;
use gesture::Tracking;
pub use gesture::{DragStick, GameGesture};

pub(crate) type RelativePointerSource = Box<dyn Fn(Box<dyn FnMut([f64; 2])>) -> WindowSubscription>;

/// Device responsible for a bound game input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputSource {
    /// A logical or physical keyboard key.
    Keyboard,
    /// A mapped gamepad button or analog stick.
    Gamepad,
    /// A mouse, touch contact or pen.
    Pointer(PointerKind),
}

/// A physical or logical button that can drive a game action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    /// A key in the active keyboard layout.
    Key(Key),
    /// A layout-independent position reported by the keyboard host.
    PhysicalKey(PhysicalKey),
    /// A mouse or pen button, or a primary touch contact.
    Pointer(PointerButton),
    /// A mapped button on any connected controller.
    #[cfg(feature = "gamepad")]
    Gamepad(gamepad::GamepadButton),
}

impl From<Key> for Button {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}

impl From<PhysicalKey> for Button {
    fn from(key: PhysicalKey) -> Self {
        Self::PhysicalKey(key)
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

// A layout can report the other symbol on release if Shift changed mid-press.
fn shift_pair(key: &Key, shifted: bool) -> Option<Key> {
    let &Key::Character(ch) = key else {
        return None;
    };
    const PLAIN: &[u8; 21] = b"`1234567890-=[]\\;',./";
    const SHIFT: &[u8; 21] = b"~!@#$%^&*()_+{}|:\"<>?";
    let (from, to) = if shifted {
        (SHIFT, PLAIN)
    } else {
        (PLAIN, SHIFT)
    };
    from.iter()
        .position(|&symbol| symbol as char == ch)
        .map(|i| Key::Character(to[i] as char))
}

enum Press {
    Button,
    Pointer { position: Origin, size: Size },
}

struct ButtonState<P = Press> {
    held: usize,
    press: Option<P>,
    released: bool,
}

impl<P> ButtonState<P> {
    fn new() -> Self {
        Self {
            held: 0,
            press: None,
            released: false,
        }
    }

    fn finish_step(&mut self) {
        self.press = None;
        self.released = false;
    }

    fn down(&mut self, press: P) {
        if self.held == 0 && self.press.is_none() {
            self.press = Some(press);
        }
        self.held += 1;
    }

    fn up(&mut self, cancelled: bool) {
        self.held -= 1;
        if self.held == 0 {
            self.released = !cancelled;
            if cancelled {
                self.press = None;
            }
        }
    }
}

/// One captured button or touch contact in content-local logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GamePointer {
    /// Identifies the pointer for the duration of the contact.
    pub id: PointerId,
    /// Mouse, pen or touch.
    pub kind: PointerKind,
    /// Button that started this contact.
    pub button: PointerButton,
    /// Position at button down.
    pub start: Origin,
    /// Position at the previous simulation step, or the initial press for a new contact.
    pub previous: Origin,
    /// Latest position, including the final position on release.
    pub position: Origin,
    /// Whether the contact began during this step.
    pub pressed: bool,
    /// Whether the contact ended during this step.
    pub released: bool,
    /// Estimated `[x, y]` velocity in local logical pixels per second on release.
    /// Zero while held or when there was no recent motion.
    pub release_velocity: [f32; 2],
    size: Size,
    max_distance_sq: f32,
}

impl GamePointer {
    /// Furthest distance from the press, including movement between simulation steps.
    pub fn max_distance(&self) -> Pixels {
        px(self.max_distance_sq.sqrt())
    }

    /// Projects the latest sample through the camera, excluding letterbox bars.
    pub fn world_position(&self, camera: Camera2D) -> Option<Origin> {
        camera.view(self.size)?.screen_to_world(self.position)
    }

    /// Follows a captured drag beyond the camera edges. Returns `None` only
    /// when the camera cannot project the sampled content size.
    pub fn world_position_unclipped(&self, camera: Camera2D) -> Option<Origin> {
        Some(
            camera
                .view(self.size)?
                .screen_to_world_unclipped(self.position),
        )
    }

    fn update(&mut self, event: &PointerEvent) {
        self.position = event.content_position();
        self.size = event.content_size();
        let x = (self.position.x - self.start.x).get();
        let y = (self.position.y - self.start.y).get();
        self.max_distance_sq = self.max_distance_sq.max(x * x + y * y);
    }
}

struct Contact {
    action: usize,
    touch_slot: Option<usize>,
    pointer: GamePointer,
    tracking: Tracking,
    motion: PointerVelocityTracker,
}

type PointerFilter = Box<dyn Fn(&GamePointer) -> bool>;

struct PointerBinding {
    button: PointerButton,
    action: usize,
    accepts: Option<PointerFilter>,
}

struct ScrollBinding<A> {
    action: A,
    horizontal: bool,
    vertical: bool,
    pending: Option<ScrollEvent>,
}

#[derive(Clone, Copy, Default)]
struct InputSources {
    press: Option<InputSource>,
    activity: Option<InputSource>,
    #[cfg(feature = "gamepad")]
    fallback: Option<InputSource>,
    #[cfg(feature = "gamepad")]
    gamepad: Option<gamepad::GamepadId>,
}

impl InputSources {
    fn activate(&mut self, source: InputSource) {
        self.activity = Some(source);
        #[cfg(feature = "gamepad")]
        if source != InputSource::Gamepad {
            self.fallback = Some(source);
        }
    }

    fn press(&mut self, source: InputSource) {
        self.press = Some(source);
        self.activate(source);
    }
}

/// Actions sampled for one simulation step. A tap between steps can set both edges.
pub struct GameInput<A> {
    buttons: Vec<ButtonState>,
    actions: Vec<(A, usize)>,
    vectors: Vec<(A, [usize; 4])>,
    drag_sticks: Vec<gesture::DragBinding>,
    sampled: InputSources,
    sources: InputSources,
    was_reset: bool,
    key_bindings: Vec<(Button, usize)>,
    pointer_bindings: Vec<PointerBinding>,
    touch_bindings: Vec<usize>,
    keys: Vec<(Button, usize)>,
    #[cfg(feature = "gamepad")]
    gamepads: Option<Box<gamepad::Gamepads<A>>>,
    pointers: Vec<Contact>,
    scrolls: Vec<ScrollBinding<A>>,
    pub(crate) track_cursor: bool,
    cursor: Option<HoverPosition>,
    pointer_delta: [f64; 2],
}

impl<A: Eq> GameInput<A> {
    pub(crate) fn new() -> Self {
        Self {
            buttons: Vec::new(),
            actions: Vec::new(),
            vectors: Vec::new(),
            drag_sticks: Vec::new(),
            sampled: InputSources::default(),
            sources: InputSources::default(),
            was_reset: false,
            key_bindings: Vec::new(),
            pointer_bindings: Vec::new(),
            touch_bindings: Vec::new(),
            keys: Vec::new(),
            #[cfg(feature = "gamepad")]
            gamepads: None,
            pointers: Vec::new(),
            scrolls: Vec::new(),
            track_cursor: false,
            cursor: None,
            pointer_delta: [0.; 2],
        }
    }

    /// True for the first step after focus loss, hiding or pausing. Discard
    /// buffered commands before handling fresh input from this step.
    pub fn was_reset(&self) -> bool {
        self.was_reset
    }

    /// Source of the most recent bound press sampled by the simulation,
    /// retained across releases and focus changes.
    pub fn last_press_source(&self) -> Option<InputSource> {
        self.sources.press
    }

    /// The device used for control hints, including scroll, stick and trigger gestures.
    /// When the last gamepad disconnects this returns the previous keyboard
    /// or pointer source, or `None` if neither has been used.
    pub fn active_source(&self) -> Option<InputSource> {
        self.sources.activity
    }

    /// Whether at least one button bound directly to this action is down.
    pub fn held(&self, action: A) -> bool {
        self.button_index(&action)
            .is_some_and(|i| self.buttons[i].held != 0)
    }

    /// Strongest current button value in `0.0..=1.0`. Keys and digital buttons
    /// contribute one while held. Analog triggers report partial travel even
    /// below the threshold for [`held`](Self::held).
    pub fn strength(&self, action: A) -> f32 {
        let Some(index) = self.button_index(&action) else {
            return 0.;
        };
        let held = self.buttons[index].held;
        #[cfg(feature = "gamepad")]
        if let Some(pads) = &self.gamepads {
            return pads.strength(index, held);
        }
        f32::from(held != 0)
    }

    /// Reads a digital axis as -1, 0, or 1. Opposing actions cancel each other.
    pub fn axis(&self, negative: A, positive: A) -> f32 {
        f32::from(self.held(positive)) - f32::from(self.held(negative))
    }

    /// Unit movement direction in screen coordinates, or zero when idle.
    /// Diagonals have the same speed as single-axis movement.
    pub fn direction(&self, left: A, right: A, up: A, down: A) -> [f32; 2] {
        unit_direction(self.axis(left, right), self.axis(up, down))
    }

    /// Reads a two-dimensional action in screen coordinates, positive down.
    /// A nonzero [button direction](crate::GameView::bind_vector) takes priority
    /// over the stronger of the drag stick and gamepad sticks. Stick magnitude
    /// controls speed, up to one.
    pub fn vector(&self, action: A) -> [f32; 2] {
        if let Some(vector) = self.button_vector(&action, |i| self.buttons[i].held != 0) {
            return vector;
        }
        let drag = self
            .sample_drag_stick(&action)
            .map_or([0.; 2], |stick| stick.vector);
        #[cfg(feature = "gamepad")]
        {
            let pad = self.stick(action);
            if pad[0] * pad[0] + pad[1] * pad[1] > drag[0] * drag[0] + drag[1] * drag[1] {
                return pad;
            }
        }
        drag
    }

    fn button_vector(&self, action: &A, held: impl Fn(usize) -> bool) -> Option<[f32; 2]> {
        let (_, indices) = self.vectors.iter().find(|(id, _)| id == action)?;
        let [left, right, up, down] = indices.map(|i| f32::from(held(i)));
        (left != right || up != down).then(|| unit_direction(right - left, down - up))
    }

    /// Whether the first input for this action went down since the previous step.
    pub fn pressed(&self, action: A) -> bool {
        self.button_index(&action)
            .is_some_and(|i| self.buttons[i].press.is_some())
    }

    /// World position of the pointer that pressed this action, using the content
    /// size at press time. Non-pointer presses and points outside the camera return None.
    pub fn pressed_at(&self, action: A, camera: Camera2D) -> Option<Origin> {
        let press = self.buttons[self.button_index(&action)?].press.as_ref()?;
        match press {
            Press::Button => None,
            Press::Pointer { position, size } => camera.view(*size)?.screen_to_world(*position),
        }
    }

    /// Projects the hovering mouse through the current camera. Requires
    /// [`GameView::track_cursor`](crate::GameView::track_cursor). Returns `None`
    /// outside the visible viewport, even during pointer capture.
    pub fn cursor_at(&self, camera: Camera2D) -> Option<Origin> {
        let cursor = self.cursor?;
        camera.view(cursor.size)?.screen_to_world(cursor.position)
    }

    /// Sum of relative `[x, y]` motion since the last simulation step, in source units.
    /// Returns zero without a [relative pointer source](crate::GameView::track_relative_pointer).
    pub fn pointer_delta(&self) -> [f64; 2] {
        self.pointer_delta
    }

    /// Contacts bound to this action in press order. Releases last one step.
    /// Cancelled contacts disappear immediately.
    pub fn pointers(&self, action: A) -> impl DoubleEndedIterator<Item = &GamePointer> {
        let index = self.button_index(&action);
        self.pointers
            .iter()
            .filter_map(move |contact| (Some(contact.action) == index).then_some(&contact.pointer))
    }

    /// Scroll distance accumulated since the last step, at the latest contributing
    /// pointer position. Opposite deltas that cancel out produce no input.
    pub fn scroll(&self, action: A) -> Option<&ScrollEvent> {
        self.scrolls
            .iter()
            .find(|b| b.action == action)?
            .pending
            .as_ref()
    }

    pub(crate) fn bind_scroll(&mut self, axis: ScrollAxis, action: A) {
        let horizontal = axis == ScrollAxis::Horizontal;
        if let Some(binding) = self.scrolls.iter_mut().find(|b| b.action == action) {
            binding.horizontal |= horizontal;
            binding.vertical |= !horizontal;
        } else {
            self.scrolls.push(ScrollBinding {
                action,
                horizontal,
                vertical: !horizontal,
                pending: None,
            });
        }
    }

    fn accumulate_scroll(&mut self, event: &ScrollEvent) -> ScrollDelta {
        let mut remaining = event.delta;
        for binding in &mut self.scrolls {
            let mut delta = ScrollDelta::default();
            if binding.horizontal {
                delta.x = event.delta.x;
                remaining.x = px(0.);
            }
            if binding.vertical {
                delta.y = event.delta.y;
                remaining.y = px(0.);
            }
            if delta == ScrollDelta::default() {
                continue;
            }
            self.sources
                .activate(InputSource::Pointer(event.pointer.sample.kind));
            if let Some(last) = &binding.pending {
                delta.x += last.delta.x;
                delta.y += last.delta.y;
            }
            binding.pending = (delta != ScrollDelta::default()).then_some(ScrollEvent {
                pointer: event.pointer,
                delta,
            });
        }
        remaining
    }

    /// Whether the last input for this action went up since the previous step.
    pub fn released(&self, action: A) -> bool {
        self.button_index(&action)
            .is_some_and(|i| self.buttons[i].released)
    }

    pub(crate) fn bind(&mut self, button: Button, action: A) {
        let index = self.action_index(action);
        self.bind_button(button, index);
    }

    pub(crate) fn bind_vector(&mut self, buttons: [Button; 4], action: A) {
        let indices = match self.vectors.iter().find(|(id, _)| *id == action) {
            Some((_, indices)) => *indices,
            None => {
                let indices = std::array::from_fn(|_| self.new_button());
                self.vectors.push((action, indices));
                indices
            }
        };
        for (button, index) in buttons.into_iter().zip(indices) {
            self.bind_button(button, index);
        }
    }

    fn bind_button(&mut self, button: Button, index: usize) {
        match button {
            Button::Key(key) => self.bind_key(Button::Key(normalized(&key)), index),
            Button::PhysicalKey(_) => self.bind_key(button, index),
            Button::Pointer(button) => self.bind_pointer(button, index, None),
            #[cfg(feature = "gamepad")]
            Button::Gamepad(button) => self.gamepads.get_or_insert_default().bind(button, index),
        }
    }

    pub(crate) fn bind_touches(&mut self, actions: impl IntoIterator<Item = A>) {
        for action in actions {
            let index = self.action_index(action);
            self.touch_bindings.push(index);
        }
    }

    pub(crate) fn bind_pointer_when(
        &mut self,
        button: PointerButton,
        action: A,
        accepts: PointerFilter,
    ) {
        let index = self.action_index(action);
        self.bind_pointer(button, index, Some(accepts));
    }

    fn bind_pointer(
        &mut self,
        button: PointerButton,
        action: usize,
        accepts: Option<PointerFilter>,
    ) {
        if accepts.is_none()
            && self
                .pointer_bindings
                .iter()
                .any(|b| b.button == button && b.action == action && b.accepts.is_none())
        {
            return;
        }
        self.pointer_bindings.push(PointerBinding {
            button,
            action,
            accepts,
        });
    }

    fn button_index(&self, action: &A) -> Option<usize> {
        self.actions
            .iter()
            .find(|(id, _)| id == action)
            .map(|(_, i)| *i)
    }

    fn new_button(&mut self) -> usize {
        let index = self.buttons.len();
        self.buttons.push(ButtonState::new());
        index
    }

    fn action_index(&mut self, action: A) -> usize {
        self.button_index(&action).unwrap_or_else(|| {
            let index = self.new_button();
            self.actions.push((action, index));
            index
        })
    }

    fn bind_key(&mut self, button: Button, index: usize) {
        let binding = (button, index);
        if !self.key_bindings.contains(&binding) {
            self.key_bindings.push(binding);
        }
    }

    fn key_down(&mut self, event: &KeyEvent) -> bool {
        let mut logical = Button::Key(normalized(&event.key));
        if event.modifiers.shift
            && let Some(plain) = shift_pair(&event.key, true)
            && !self
                .key_bindings
                .iter()
                .any(|(button, _)| *button == logical)
        {
            logical = Button::Key(plain);
        }
        // Both bindings can match one press. Count each key only once per action.
        let source = if event.physical_key == PhysicalKey::Unidentified {
            &logical
        } else {
            &Button::PhysicalKey(event.physical_key)
        };
        if event.repeat && self.keys.iter().any(|(held, _)| held == source) {
            return true;
        }
        let mut matched = false;
        for (button, index) in &self.key_bindings {
            if *button != logical && button != source {
                continue;
            }
            matched = true;
            if !event.repeat
                && !self
                    .keys
                    .iter()
                    .any(|(held, action)| held == source && action == index)
            {
                self.sources.press(InputSource::Keyboard);
                self.keys.push((source.clone(), *index));
                self.buttons[*index].down(Press::Button);
            }
        }
        matched
    }

    fn key_up(&mut self, event: &KeyEvent) {
        let mut source = Button::PhysicalKey(event.physical_key);
        if event.physical_key == PhysicalKey::Unidentified {
            source = Button::Key(normalized(&event.key));
            if !self.keys.iter().any(|(held, _)| *held == source)
                && let Some(other) =
                    shift_pair(&event.key, true).or_else(|| shift_pair(&event.key, false))
            {
                source = Button::Key(other);
            }
        }
        self.keys.retain(|(held, index)| {
            if *held != source {
                return true;
            }
            self.buttons[*index].up(false);
            false
        });
    }

    fn pointer_down(&mut self, event: &PointerEvent, button: PointerButton) -> bool {
        let id = event.pointer_id();
        let position = event.content_position();
        let size = event.content_size();
        let pointer = GamePointer {
            id,
            kind: event.sample.kind,
            button,
            start: position,
            previous: position,
            position,
            pressed: true,
            released: false,
            release_velocity: [0.; 2],
            size,
            max_distance_sq: 0.,
        };
        let touch = if pointer.kind == PointerKind::Touch && button == PointerButton::Primary {
            self.touch_bindings
                .iter()
                .enumerate()
                .find(|(slot, _)| {
                    !self
                        .pointers
                        .iter()
                        .any(|c| c.touch_slot == Some(*slot) && !c.pointer.released)
                })
                .map(|(slot, &index)| (index, Some(slot)))
        } else {
            None
        };
        let bindings = self.pointer_bindings.iter().filter_map(|binding| {
            (binding.button == button
                && binding
                    .accepts
                    .as_ref()
                    .is_none_or(|accept| accept(&pointer)))
            .then_some((binding.action, None))
        });
        let now = Instant::now();
        let mut matched = false;
        for (index, touch_slot) in touch.into_iter().chain(bindings) {
            matched = true;
            if self.pointers.iter().any(|c| {
                c.action == index
                    && c.pointer.id == id
                    && c.pointer.button == button
                    && !c.pointer.released
            }) {
                continue;
            }
            self.sources.press(InputSource::Pointer(pointer.kind));
            let tracking = Tracking::begin(&mut self.pointers, index, position);
            self.pointers.push(Contact {
                action: index,
                touch_slot,
                pointer,
                tracking,
                motion: PointerVelocityTracker::new(position, now),
            });
            self.buttons[index].down(Press::Pointer { position, size });
        }
        matched
    }

    fn pointer_update(&mut self, event: &PointerEvent) {
        if self.pointers.is_empty() {
            return;
        }
        let now = Instant::now();
        for i in 0..self.pointers.len() {
            let contact = &mut self.pointers[i];
            let p = &mut contact.pointer;
            if p.id != event.pointer_id() || p.released {
                continue;
            }
            let previous = p.position;
            p.update(event);
            if p.position != previous {
                contact.motion.record(p.position, now);
            }
            if event.button == Some(p.button) {
                p.released = true;
                p.release_velocity = contact.motion.velocity(now);
                let action = contact.action;
                self.buttons[action].up(false);
                Tracking::lift(&mut self.pointers, action);
            }
        }
    }

    fn cancel(&mut self, id: PointerId) {
        self.pointers.retain(|contact| {
            if contact.pointer.id != id || contact.pointer.released {
                return true;
            }
            self.buttons[contact.action].up(true);
            false
        });
    }

    pub(crate) fn finish_step(&mut self) {
        self.was_reset = false;
        self.sampled = self.sources;
        #[cfg(feature = "gamepad")]
        if let Some(pads) = &mut self.gamepads {
            pads.finish_step();
        }
        self.pointers.retain_mut(|contact| {
            let p = &mut contact.pointer;
            contact.tracking.finish_step(p);
            p.pressed = false;
            p.previous = p.position;
            !p.released
        });
        self.clear_pending();
    }

    pub(crate) fn reset(&mut self) {
        self.was_reset = true;
        self.sources = self.sampled;
        self.keys.clear();
        #[cfg(feature = "gamepad")]
        if let Some(pads) = &mut self.gamepads {
            pads.reset();
        }
        self.pointers.clear();
        for action in &mut self.buttons {
            action.held = 0;
        }
        self.clear_pending();
    }

    fn clear_pending(&mut self) {
        self.pointer_delta = [0.; 2];
        for binding in &mut self.scrolls {
            binding.pending = None;
        }
        for action in &mut self.buttons {
            action.finish_step();
        }
    }
}

fn unit_direction(x: f32, y: f32) -> [f32; 2] {
    if x != 0. && y != 0. {
        let scale = std::f32::consts::FRAC_1_SQRT_2;
        [x * scale, y * scale]
    } else {
        [x, y]
    }
}

pub(crate) fn attach<A: Eq + 'static>(
    mut node: Div,
    input: &Rc<RefCell<GameInput<A>>>,
    running: &Property<bool>,
    relative_pointer: Option<RelativePointerSource>,
) -> Div {
    if input.borrow().track_cursor {
        let input = input.clone();
        node = node.on_hover_position(move |position, _| {
            input.borrow_mut().cursor = position;
            Ok(())
        });
    }
    if !input.borrow().scrolls.is_empty() {
        let scroll = input.clone();
        let running = running.clone();
        node = node.on_scroll(move |event, cx| {
            if !running.read_in(cx)? {
                cx.propagate();
                return Ok(());
            }
            cx.propagate_remaining(scroll.borrow_mut().accumulate_scroll(event))
        });
    }
    let keyboard = !input.borrow().key_bindings.is_empty();
    let pointer = {
        let input = input.borrow();
        !input.pointer_bindings.is_empty() || !input.touch_bindings.is_empty()
    };
    #[cfg(feature = "gamepad")]
    let gamepad = input.borrow().gamepads.is_some();
    #[cfg(not(feature = "gamepad"))]
    let gamepad = false;
    if !keyboard && !pointer && !gamepad && relative_pointer.is_none() {
        return node;
    }
    #[cfg(feature = "gamepad")]
    if gamepad {
        node = gamepad::attach(node, input);
    }
    if let Some(subscribe) = relative_pointer {
        let motion = input.clone();
        let subscription = Cell::new(None);
        node = node.on_focus_within(move |focused, _| {
            subscription.set(focused.then(|| {
                let motion = motion.clone();
                subscribe(Box::new(move |[dx, dy]| {
                    if dx == 0. && dy == 0. {
                        return;
                    }
                    let mut input = motion.borrow_mut();
                    input
                        .sources
                        .activate(InputSource::Pointer(PointerKind::Mouse));
                    input.pointer_delta[0] += dx;
                    input.pointer_delta[1] += dy;
                }))
            }));
            Ok(())
        });
    }
    let blur = input.clone();
    node = node
        .focusable()
        .disabled(running.clone().map(|enabled| !enabled))
        .on_blur(move |_| {
            blur.borrow_mut().reset();
            Ok(())
        });
    if keyboard {
        let down = input.clone();
        let up = input.clone();
        node = node
            .on_key_down(move |event, cx| {
                if !event.modifiers.meta && down.borrow_mut().key_down(event) {
                    cx.prevent_default();
                }
                Ok(())
            })
            .on_key_up(move |event, _| {
                up.borrow_mut().key_up(event);
                Ok(())
            });
    }
    if pointer {
        let down = input.clone();
        let up = input.clone();
        let moved = input.clone();
        let cancel = input.clone();
        node = node
            .on_pointer_down(move |event, cx| {
                if let Some(button) = event.button
                    && down.borrow_mut().pointer_down(event, button)
                {
                    cx.capture_pointer();
                }
                Ok(())
            })
            .on_pointer_move(move |event, _| {
                moved.borrow_mut().pointer_update(event);
                Ok(())
            })
            .on_pointer_up(move |event, _| {
                up.borrow_mut().pointer_update(event);
                Ok(())
            })
            .on_pointer_cancel(move |id, _| {
                cancel.borrow_mut().cancel(id);
                Ok(())
            });
    }
    node
}
