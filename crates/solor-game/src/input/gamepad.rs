mod info;

use super::{Button, ButtonState, GameInput, InputSource, Press};
use crate::{Game, GameView, bindings::DPAD};
use gilrs::{Axis, EventType, Gilrs, GilrsBuilder};
pub use info::{GamepadInfo, GamepadLayout};
use solor::Div;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Controller buttons named by physical position, independent of printed labels.
pub use gilrs::Button as GamepadButton;

/// One analog stick on a gamepad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamepadStick {
    /// Left thumbstick.
    Left,
    /// Right thumbstick.
    Right,
}

/// One controller connection. Its ID survives focus changes, but reconnecting
/// the same controller gives it a new ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GamepadId(usize);

/// One connected controller's bound actions for the current simulation step.
pub struct GamepadInput<'a, A> {
    input: &'a GameInput<A>,
    pads: &'a Gamepads<A>,
    info: &'a GamepadInfo,
    id: usize,
}

impl<'a, A: Eq> GamepadInput<'a, A> {
    /// Name, button legend and controls exposed by this connection.
    pub fn info(&self) -> &'a GamepadInfo {
        self.info
    }

    /// Identifies this controller independently of its position in the iterator.
    pub fn id(&self) -> GamepadId {
        GamepadId(self.id)
    }

    fn state(&self, index: usize) -> Option<&ButtonState<()>> {
        self.pads
            .actions
            .iter()
            .find(|a| a.id == self.id && a.index == index)
            .map(|a| &a.state)
    }

    fn button(&self, action: A) -> Option<&ButtonState<()>> {
        self.state(self.input.button_index(&action)?)
    }

    /// Whether this controller started holding the action since the previous step.
    pub fn pressed(&self, action: A) -> bool {
        self.button(action).is_some_and(|b| b.press.is_some())
    }

    /// Whether any button on this controller holds the action.
    pub fn held(&self, action: A) -> bool {
        self.button(action).is_some_and(|b| b.held != 0)
    }

    /// Whether the last button holding the action on this controller went up.
    pub fn released(&self, action: A) -> bool {
        self.button(action).is_some_and(|b| b.released)
    }

    /// Strongest button or trigger value on this controller in `0.0..=1.0`.
    pub fn strength(&self, action: A) -> f32 {
        let Some(index) = self.input.button_index(&action) else {
            return 0.;
        };
        self.pads
            .bound_buttons(index)
            .filter(|b| b.id == self.id)
            .map(|b| b.strength)
            .fold(0., f32::max)
    }

    /// Strongest bound thumbstick on this controller in screen coordinates.
    pub fn stick(&self, action: A) -> [f32; 2] {
        self.pads.stick(action, Some(self.id))
    }

    /// Reads this controller's button direction, falling back to its thumbstick.
    pub fn vector(&self, action: A) -> [f32; 2] {
        self.input
            .button_vector(&action, |i| self.state(i).is_some_and(|b| b.held != 0))
            .unwrap_or_else(|| self.stick(action))
    }
}

impl From<GamepadButton> for Button {
    fn from(value: GamepadButton) -> Self {
        Self::Gamepad(value)
    }
}

impl<G: Game> GameView<G> {
    /// Binds only the first mapped gamepad button in the list, independently
    /// for each controller. If none are mapped, the controller skips this binding.
    pub fn bind_first_available(
        mut self,
        buttons: impl AsRef<[GamepadButton]>,
        action: G::Action,
    ) -> Self {
        self.input.bind_first_available(buttons.as_ref(), action);
        self
    }

    /// Routes a thumbstick to an action while this viewport has keyboard focus.
    pub fn bind_stick(mut self, stick: GamepadStick, action: G::Action) -> Self {
        self.input.bind_stick(StickBinding::Fixed(stick), action);
        self
    }

    /// Uses the first fully mapped stick on each controller. A second stick
    /// remains free for other actions when the preferred stick is available.
    pub fn bind_first_stick(mut self, sticks: [GamepadStick; 2], action: G::Action) -> Self {
        self.input.bind_stick(StickBinding::First(sticks), action);
        self
    }

    /// Sets the radial dead zone for both sticks. Defaults to 0.15. A radius
    /// of zero preserves the full range, and one suppresses all stick motion.
    pub fn stick_dead_zone(mut self, radius: f32) -> Self {
        self.input.gamepads.get_or_insert_default().dead_zone = radius.clamp(0., 1.);
        self
    }

    /// Overrides automatic LT/RT detection for controllers with independent Z axes.
    /// Matching controllers use LeftZ and RightZ for missing LT and RT buttons.
    /// Use for independent axes that rest at -1 and reach +1 when fully pressed.
    /// The predicate sees the original mapping before preferred buttons are selected.
    pub fn z_axis_triggers_when(
        mut self,
        accepts: impl Fn(&GamepadInfo) -> bool + 'static,
    ) -> Self {
        self.input.gamepads.get_or_insert_default().z_triggers = Some(Box::new(accepts));
        self
    }

    /// Ignores initial travel on the left and right analog triggers (LT/RT)
    /// and rescales the remaining range to full strength. Defaults to zero.
    /// The digital press and release thresholds are independent.
    pub fn trigger_dead_zone(mut self, amount: f32) -> Self {
        self.input
            .gamepads
            .get_or_insert_default()
            .trigger_dead_zone = amount.clamp(0., 1.);
        self
    }
}

impl<A: Eq> GameInput<A> {
    fn bind_stick(&mut self, binding: StickBinding, action: A) {
        let pads = self.gamepads.get_or_insert_default();
        if !pads
            .sticks
            .iter()
            .any(|(s, a)| *s == binding && *a == action)
        {
            pads.sticks.push((binding, action));
        }
    }

    fn bind_first_available(&mut self, buttons: &[GamepadButton], action: A) {
        let index = self.action_index(action);
        self.gamepads
            .get_or_insert_default()
            .choices
            .push((buttons.into(), index));
    }

    /// Iterates controllers observed by this viewport using its gamepad bindings.
    /// The device list refreshes while the viewport has keyboard focus.
    /// Use each controller's ID to keep player assignments stable as others disconnect.
    pub fn gamepads(&self) -> impl Iterator<Item = GamepadInput<'_, A>> {
        self.gamepads.iter().flat_map(move |pads| {
            pads.connected.iter().map(move |pad| GamepadInput {
                input: self,
                pads,
                info: &pad.info,
                id: pad.id,
            })
        })
    }

    /// Looks up a player's controller by connection ID. Returns `None` once
    /// this viewport observes the disconnect, even if the slot is occupied again.
    pub fn gamepad(&self, id: GamepadId) -> Option<GamepadInput<'_, A>> {
        self.gamepads().find(|pad| pad.id() == id)
    }

    /// The controller responsible for the latest bound activity, if still connected.
    pub fn active_gamepad(&self) -> Option<GamepadInput<'_, A>> {
        if self.active_source() != Some(InputSource::Gamepad) {
            return None;
        }
        self.gamepad(self.sources.gamepad?)
    }

    /// Returns the strongest bound stick in screen coordinates, positive down.
    /// Distance from center controls speed, with a maximum magnitude of one.
    pub fn stick(&self, action: A) -> [f32; 2] {
        self.gamepads
            .as_ref()
            .map_or([0.; 2], |pads| pads.stick(action, None))
    }

    pub(crate) fn poll_gamepads(&mut self) {
        if !self.gamepads.as_ref().is_some_and(|pads| pads.focused) {
            return;
        }
        DRIVER.with_borrow_mut(|driver| {
            let Some((driver, connections)) = driver else {
                return;
            };
            if let Some(pads) = self.gamepads.as_mut().filter(|p| p.syncing) {
                pads.sync_devices(driver, connections);
            }
            self.consume_gamepad_events(std::iter::from_fn(|| next_event(driver, connections)));
        });
    }

    fn consume_gamepad_events(
        &mut self,
        events: impl IntoIterator<Item = (usize, EventType, Option<GamepadInfo>)>,
    ) {
        let Some(pads) = &mut self.gamepads else {
            return;
        };
        if pads.syncing && pads.connected.is_empty() {
            self.sources.activity = self.sources.fallback;
            self.sampled.activity = self.sampled.fallback;
        }
        for (id, event, info) in events {
            let pressed = match event {
                EventType::Connected => {
                    if let Some(info) = info {
                        pads.connect(id, info, DPad::default());
                    }
                    continue;
                }
                EventType::Disconnected => {
                    pads.release(id, None, &mut self.buttons);
                    pads.buttons.retain(|binding| binding.device != Some(id));
                    pads.connected.retain(|pad| pad.id != id);
                    if pads.connected.is_empty() {
                        self.sources.activity = self.sources.fallback;
                        self.sampled.activity = self.sampled.fallback;
                    }
                    continue;
                }
                EventType::AxisChanged(axis @ (Axis::DPadX | Axis::DPadY), value, _) => {
                    pads.update_dpad(id, &mut self.buttons, |pad| pad.axis(axis, value))
                }
                EventType::AxisChanged(axis @ (Axis::LeftZ | Axis::RightZ), value, _) => {
                    let side = usize::from(axis == Axis::RightZ);
                    let Some(pad) = pads.connected.iter().find(|pad| pad.id == id) else {
                        continue;
                    };
                    match pad.info.z_mapping {
                        ZMapping::RightStick => {
                            if pads.axis(id, axis, value) {
                                self.sources.gamepad = Some(GamepadId(id));
                                self.sources.activate(InputSource::Gamepad);
                            }
                            continue;
                        }
                        ZMapping::Triggers(sides) if sides[side] => {}
                        _ => continue,
                    }
                    let button = TRIGGERS[side];
                    let travel = trigger_travel(value);
                    if travel <= TRIGGER_RELEASE {
                        pads.release(id, Some(button), &mut self.buttons);
                    }
                    let pressed = !pads.syncing
                        && travel >= TRIGGER_PRESS
                        && pads.press(id, button, &mut self.buttons);
                    if pads.set_strength(id, button, travel) {
                        self.sources.gamepad = Some(GamepadId(id));
                        self.sources.activate(InputSource::Gamepad);
                    }
                    pressed
                }
                EventType::ButtonPressed(button, _) | EventType::ButtonReleased(button, _)
                    if button.is_dpad() =>
                {
                    let down = matches!(event, EventType::ButtonPressed(..));
                    pads.update_dpad(id, &mut self.buttons, |pad| pad.button(button, down))
                }
                EventType::ButtonPressed(button, _) if !pads.syncing => {
                    pads.press(id, button, &mut self.buttons)
                }
                EventType::ButtonReleased(button, _) if !pads.syncing => {
                    pads.release(id, Some(button), &mut self.buttons);
                    continue;
                }
                EventType::ButtonChanged(button, value, _)
                    if !button.is_dpad() && pads.set_strength(id, button, value) =>
                {
                    self.sources.gamepad = Some(GamepadId(id));
                    self.sources.activate(InputSource::Gamepad);
                    continue;
                }
                EventType::AxisChanged(axis, value, _) if pads.axis(id, axis, value) => {
                    self.sources.gamepad = Some(GamepadId(id));
                    self.sources.activate(InputSource::Gamepad);
                    continue;
                }
                _ => continue,
            };
            if pressed {
                self.sources.gamepad = Some(GamepadId(id));
                self.sources.press(InputSource::Gamepad);
            }
        }
        pads.syncing = false;
    }
}

struct ConnectedPad {
    id: usize,
    info: GamepadInfo,
    dpad: DPad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ZMapping {
    None,
    RightStick,
    Triggers([bool; 2]),
}

#[derive(Default)]
struct DPad {
    buttons: [bool; 4],
    hat: [bool; 4],
}

impl DPad {
    fn read(pad: &gilrs::Gamepad<'_>) -> Self {
        let mut dpad = Self {
            buttons: DPAD.map(|key| pad.button_data(key).is_some_and(|data| data.is_pressed())),
            ..Self::default()
        };
        for axis in [Axis::DPadX, Axis::DPadY] {
            dpad.axis(axis, pad.value(axis));
        }
        dpad
    }

    fn held(&self) -> [bool; 4] {
        std::array::from_fn(|i| self.buttons[i] || self.hat[i])
    }

    fn button(&mut self, button: GamepadButton, down: bool) {
        if let Some(i) = DPAD.iter().position(|&key| key == button) {
            self.buttons[i] = down;
        }
    }

    fn axis(&mut self, axis: Axis, value: f32) {
        // Separate press and release thresholds keep noisy hats from repeating.
        let active = |held: bool, magnitude: f32| magnitude >= if held { 0.35 } else { 0.5 };
        let [left, right, up, down] = &mut self.hat;
        match axis {
            Axis::DPadX => {
                *left = active(*left, -value);
                *right = active(*right, value);
            }
            Axis::DPadY => {
                *up = active(*up, value);
                *down = active(*down, -value);
            }
            _ => {}
        }
    }
}

struct PadAction {
    id: usize,
    index: usize,
    state: ButtonState<()>,
}

impl PadAction {
    fn down(actions: &mut Vec<Self>, id: usize, index: usize) {
        if let Some(action) = actions.iter_mut().find(|a| a.id == id && a.index == index) {
            action.state.down(());
        } else {
            let mut state = ButtonState::new();
            state.down(());
            actions.push(Self { id, index, state });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StickBinding {
    Fixed(GamepadStick),
    First([GamepadStick; 2]),
}

struct Axes {
    id: usize,
    stick: GamepadStick,
    binding: usize,
    value: [f32; 2],
    length: f32,
    wait_for_center: bool,
}

struct PadButton {
    id: usize,
    button: GamepadButton,
    down: bool,
    wait_for_release: bool,
    strength: f32,
}

const TRIGGERS: [GamepadButton; 2] = [GamepadButton::LeftTrigger2, GamepadButton::RightTrigger2];
const Z_AXES: [Axis; 2] = [Axis::LeftZ, Axis::RightZ];
const TRIGGER_PRESS: f32 = 0.75;
const TRIGGER_RELEASE: f32 = 0.65;

fn trigger_travel(value: f32) -> f32 {
    (value + 1.) * 0.5
}

type TriggerFilter = Box<dyn Fn(&GamepadInfo) -> bool>;

struct ButtonBinding {
    device: Option<usize>,
    button: GamepadButton,
    index: usize,
}

impl ButtonBinding {
    fn matches(&self, id: usize, button: GamepadButton) -> bool {
        self.button == button && self.device.is_none_or(|device| device == id)
    }
}

pub(super) struct Gamepads<A> {
    buttons: Vec<ButtonBinding>,
    choices: Vec<(Box<[GamepadButton]>, usize)>,
    sticks: Vec<(StickBinding, A)>,
    connected: Vec<ConnectedPad>,
    active: Vec<PadButton>,
    actions: Vec<PadAction>,
    axes: Vec<Axes>,
    dead_zone: f32,
    trigger_dead_zone: f32,
    z_triggers: Option<TriggerFilter>,
    focused: bool,
    syncing: bool,
}

impl<A> Default for Gamepads<A> {
    fn default() -> Self {
        Self {
            buttons: Vec::new(),
            choices: Vec::new(),
            sticks: Vec::new(),
            connected: Vec::new(),
            active: Vec::new(),
            actions: Vec::new(),
            axes: Vec::new(),
            dead_zone: 0.15,
            trigger_dead_zone: 0.,
            z_triggers: None,
            focused: false,
            syncing: true,
        }
    }
}

impl<A> Gamepads<A> {
    pub(super) fn bind(&mut self, button: GamepadButton, index: usize) {
        if !self
            .buttons
            .iter()
            .any(|b| b.index == index && b.button == button && b.device.is_none())
        {
            self.buttons.push(ButtonBinding {
                device: None,
                button,
                index,
            });
        }
    }

    fn connect(&mut self, id: usize, mut info: GamepadInfo, dpad: DPad) -> ZMapping {
        if let Some(pad) = self.connected.iter().find(|pad| pad.id == id) {
            return pad.info.z_mapping;
        }
        info.resolve_z_axes(self.z_triggers.as_ref().map(|accepts| accepts(&info)));
        for (buttons, index) in &self.choices {
            if let Some(button) = info.first_button(buttons)
                && !self
                    .buttons
                    .iter()
                    .any(|b| b.index == *index && b.matches(id, button))
            {
                self.buttons.push(ButtonBinding {
                    device: Some(id),
                    button,
                    index: *index,
                });
            }
        }
        for (binding, &(source, _)) in self.sticks.iter().enumerate() {
            let stick = match source {
                StickBinding::Fixed(stick) => stick,
                StickBinding::First(order) => {
                    let Some(stick) = info.first_stick(order) else {
                        continue;
                    };
                    stick
                }
            };
            self.axes.push(Axes {
                id,
                stick,
                binding,
                value: [0.; 2],
                length: 0.,
                wait_for_center: false,
            });
        }
        let mapping = info.z_mapping;
        self.connected.push(ConnectedPad { id, info, dpad });
        mapping
    }

    pub(super) fn reset(&mut self) {
        self.active.clear();
        self.actions.clear();
        for axis in &mut self.axes {
            axis.value = [0.; 2];
            axis.length = 0.;
            axis.wait_for_center = false;
        }
        self.syncing = true;
    }

    // Seed from the shared driver's state before draining events queued during focus loss.
    fn sync_devices(&mut self, driver: &Gilrs, connections: &mut Connections) {
        self.connected.clear();
        self.axes.clear();
        self.buttons.retain(|binding| binding.device.is_none());
        for (slot, pad) in driver.gamepads() {
            let Some(info) = GamepadInfo::read(&pad) else {
                continue;
            };
            let id = connections.connect(slot.into());
            let mapping = self.connect(id, info, DPad::read(&pad));
            let right = if mapping == ZMapping::RightStick {
                Z_AXES
            } else {
                [Axis::RightStickX, Axis::RightStickY]
            };
            for axis in [Axis::LeftStickX, Axis::LeftStickY]
                .into_iter()
                .chain(right)
            {
                if let Some(data) = pad.axis_data(axis) {
                    self.axis(id, axis, data.value());
                }
            }
            for (side, trigger) in TRIGGERS.into_iter().enumerate() {
                let travel = if matches!(mapping, ZMapping::Triggers(sides) if sides[side]) {
                    pad.axis_data(Z_AXES[side])
                        .map(|axis| trigger_travel(axis.value()))
                } else {
                    pad.button_data(trigger).map(|button| button.value())
                };
                if let Some(value) = travel {
                    self.set_strength(id, trigger, value);
                }
            }
        }
    }

    pub(super) fn finish_step(&mut self) {
        self.actions.retain_mut(|a| {
            a.state.finish_step();
            a.state.held != 0
        });
    }

    fn stick(&self, action: A, device: Option<usize>) -> [f32; 2]
    where
        A: Eq,
    {
        let mut best = [0.; 2];
        let mut length = 0_f32;
        for axis in &self.axes {
            if axis.length > length
                && !axis.wait_for_center
                && device.is_none_or(|id| id == axis.id)
                && self.sticks[axis.binding].1 == action
            {
                best = axis.value;
                length = axis.length;
            }
        }
        let travel = length.min(1.);
        if travel > self.dead_zone {
            let speed = (travel - self.dead_zone) / (1. - self.dead_zone);
            best.map(|component| component * speed / length)
        } else {
            [0.; 2]
        }
    }

    fn bound_buttons(&self, index: usize) -> impl Iterator<Item = &PadButton> {
        self.active.iter().filter(move |b| {
            self.buttons
                .iter()
                .any(|binding| binding.index == index && binding.matches(b.id, b.button))
        })
    }

    pub(super) fn strength(&self, index: usize, held: usize) -> f32 {
        let mut strongest = 0_f32;
        let mut pad_holds = 0;
        for active in self.bound_buttons(index) {
            strongest = strongest.max(active.strength);
            pad_holds += usize::from(active.down);
        }
        // Any remaining hold belongs to a key or pointer.
        if held > pad_holds { 1. } else { strongest }
    }

    fn button_mut(&mut self, id: usize, button: GamepadButton) -> Option<(&mut PadButton, bool)> {
        if let Some(i) = self
            .active
            .iter()
            .position(|b| b.id == id && b.button == button)
        {
            return Some((&mut self.active[i], false));
        }
        if !self.buttons.iter().any(|b| b.matches(id, button)) {
            return None;
        }
        let active = self.active.push_mut(PadButton {
            id,
            button,
            down: false,
            wait_for_release: self.syncing,
            strength: 0.,
        });
        Some((active, true))
    }

    fn set_strength(&mut self, id: usize, button: GamepadButton, value: f32) -> bool {
        let trigger = TRIGGERS.contains(&button);
        if self.syncing && !trigger {
            return false;
        }
        let zone = if trigger { self.trigger_dead_zone } else { 0. };
        let value = value.clamp(0., 1.);
        if value > zone {
            if let Some((active, started)) = self.button_mut(id, button)
                && !active.wait_for_release
            {
                active.strength = (value - zone) / (1. - zone);
                return trigger && started;
            }
        } else {
            self.active.retain_mut(|b| {
                if b.id != id || b.button != button {
                    return true;
                }
                b.strength = 0.;
                b.down
            });
        }
        false
    }

    fn update_dpad(
        &mut self,
        id: usize,
        states: &mut [ButtonState],
        update: impl FnOnce(&mut DPad),
    ) -> bool {
        let Some(pad) = self.connected.iter_mut().find(|pad| pad.id == id) else {
            return false;
        };
        let before = pad.dpad.held();
        update(&mut pad.dpad);
        if self.syncing {
            return false;
        }
        let after = pad.dpad.held();
        let mut pressed = false;
        for (i, button) in DPAD.into_iter().enumerate() {
            match (before[i], after[i]) {
                (true, false) => self.release(id, Some(button), states),
                (false, true) => pressed |= self.press(id, button, states),
                _ => {}
            }
        }
        pressed
    }

    fn press(&mut self, id: usize, button: GamepadButton, states: &mut [ButtonState]) -> bool {
        let Some((active, _)) = self.button_mut(id, button) else {
            return false;
        };
        if active.down || active.wait_for_release {
            return false;
        }
        active.down = true;
        active.strength = 1.;
        for binding in &self.buttons {
            if binding.matches(id, button) {
                states[binding.index].down(Press::Button);
                PadAction::down(&mut self.actions, id, binding.index);
            }
        }
        true
    }

    fn release(&mut self, id: usize, button: Option<GamepadButton>, states: &mut [ButtonState]) {
        self.active.retain_mut(|active| {
            if active.id != id || button.is_some_and(|b| b != active.button) {
                return true;
            }
            if active.down {
                for binding in &self.buttons {
                    if binding.matches(id, active.button) {
                        let index = binding.index;
                        states[index].up(button.is_none());
                        if button.is_some()
                            && let Some(a) = self
                                .actions
                                .iter_mut()
                                .find(|a| a.id == id && a.index == index)
                        {
                            a.state.up(false);
                        }
                    }
                }
            }
            // gilrs follows the digital release with the remaining trigger travel.
            // Keep the gesture until that travel returns to the dead zone.
            if button.is_some() && TRIGGERS.contains(&active.button) {
                active.down = false;
                active.strength = 0.;
                return true;
            }
            false
        });
        if button.is_none() {
            self.axes.retain(|a| a.id != id);
            self.actions.retain(|a| a.id != id);
        }
    }

    // Only crossing the radial dead zone starts a new gesture.
    fn axis(&mut self, id: usize, axis: Axis, value: f32) -> bool {
        let (stick, component, value) = match axis {
            Axis::LeftStickX => (GamepadStick::Left, 0, value),
            Axis::LeftStickY => (GamepadStick::Left, 1, -value),
            Axis::RightStickX | Axis::LeftZ => (GamepadStick::Right, 0, value),
            // gilrs flips Linux stick Y axes, but leaves ABS_RZ positive down.
            Axis::RightZ => (GamepadStick::Right, 1, value),
            Axis::RightStickY => (GamepadStick::Right, 1, -value),
            _ => return false,
        };
        let mut started = false;
        let active = |length: f32| length.min(1.) > self.dead_zone;
        for axes in &mut self.axes {
            if axes.id != id || axes.stick != stick {
                continue;
            }
            let was_active = active(axes.length);
            axes.value[component] = value;
            axes.length = axes.value[0].hypot(axes.value[1]);
            let is_active = active(axes.length);
            if self.syncing || axes.wait_for_center {
                axes.wait_for_center = is_active;
            } else {
                started |= !was_active && is_active;
            }
        }
        started
    }
}

pub(super) fn attach<A: Eq + 'static>(node: Div, input: &Rc<RefCell<GameInput<A>>>) -> Div {
    let focus = input.clone();
    let blur = input.clone();
    node.on_focus(move |_| {
        let mut input = focus.borrow_mut();
        if let Some(pads) = &mut input.gamepads {
            pads.focused = true;
        }
        input.poll_gamepads();
        Ok(())
    })
    .on_blur(move |_| {
        if let Some(pads) = &mut blur.borrow_mut().gamepads {
            pads.focused = false;
        }
        Ok(())
    })
}

// gilrs reuses slots. Resolve them once at the shared driver boundary so even
// a viewport that missed the disconnect observes the replacement's new ID.
#[derive(Default)]
struct Connections {
    slots: Vec<Option<usize>>,
}

impl Connections {
    fn connect(&mut self, slot: usize) -> usize {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        if slot >= self.slots.len() {
            self.slots.resize(slot + 1, None);
        }
        *self.slots[slot].get_or_insert_with(|| NEXT.fetch_add(1, Ordering::Relaxed))
    }

    fn route(&mut self, slot: usize, event: EventType) -> Option<(usize, EventType)> {
        let id = match event {
            EventType::Connected => self.connect(slot),
            EventType::Disconnected => self.slots.get_mut(slot)?.take()?,
            _ => self.slots.get(slot).copied().flatten()?,
        };
        Some((id, event))
    }
}

// One hotplug monitor per UI thread. Only the focused viewport drains it.
thread_local! {
    static DRIVER: RefCell<Option<(Gilrs, Connections)>> = RefCell::new(
        GilrsBuilder::new()
            .with_force_feedback(false)
            .set_axis_to_btn(TRIGGER_PRESS, TRIGGER_RELEASE)
            .with_default_filters(false)
            .build()
            .inspect_err(|error|log::warn!("Gamepad initialization failed: {error}"))
            .ok()
            .map(|driver| (driver, Connections::default()))
    );
}

fn next_event(
    driver: &mut Gilrs,
    connections: &mut Connections,
) -> Option<(usize, EventType, Option<GamepadInfo>)> {
    while let Some(event) = driver.next_event() {
        let info = if matches!(event.event, EventType::Connected) {
            let Some(info) = GamepadInfo::read(&driver.gamepad(event.id)) else {
                continue;
            };
            Some(info)
        } else {
            None
        };
        if let Some((id, kind)) = connections.route(event.id.into(), event.event) {
            return Some((id, kind, info));
        }
    }
    None
}

#[cfg(test)]
#[path = "../../tests/unit/gamepad.rs"]
mod tests;
