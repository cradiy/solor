use super::{Button, ButtonState, GameInput, InputSource, Press};
use crate::{Game, GameView};
use gilrs::{Axis, EventType, Gilrs, GilrsBuilder, ev::filter::axis_dpad_to_button};
use solor::Div;
use std::{cell::RefCell, rc::Rc};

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

impl From<GamepadButton> for Button {
    fn from(value: GamepadButton) -> Self {
        Self::Gamepad(value)
    }
}

impl<G: Game> GameView<G> {
    /// Routes a thumbstick to an action while this viewport has keyboard focus.
    pub fn bind_stick(mut self, stick: GamepadStick, action: G::Action) -> Self {
        let pads = self.input.gamepads.get_or_insert_default();
        if !pads.sticks.iter().any(|(s, a)| *s == stick && *a == action) {
            pads.sticks.push((stick, action));
        }
        self
    }

    /// Sets the radial dead zone for both sticks. Defaults to 0.15. A radius
    /// of zero preserves the full range, and one suppresses all stick motion.
    pub fn stick_dead_zone(mut self, radius: f32) -> Self {
        self.input.gamepads.get_or_insert_default().dead_zone = radius.clamp(0., 1.);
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
    /// Returns the strongest bound stick in screen coordinates, positive down.
    /// Distance from center controls speed, with a maximum magnitude of one.
    pub fn stick(&self, action: A) -> [f32; 2] {
        let Some(pads) = &self.gamepads else {
            return [0.; 2];
        };
        let mut best = [0.; 2];
        let mut strength = pads.dead_zone;
        for axis in &pads.axes {
            if !pads
                .sticks
                .iter()
                .any(|(s, a)| *s == axis.stick && *a == action)
            {
                continue;
            }
            let [x, y] = axis.value;
            let length = x.hypot(y);
            if length > strength && pads.dead_zone < 1. {
                let speed = (length.min(1.) - pads.dead_zone) / (1. - pads.dead_zone);
                best = [x * speed / length, y * speed / length];
                strength = length;
            }
        }
        best
    }

    pub(crate) fn poll_gamepads(&mut self) {
        if !self.gamepads.as_ref().is_some_and(|pads| pads.focused) {
            return;
        }
        DRIVER.with_borrow_mut(|driver| {
            if let Some(driver) = driver {
                // Another viewport may have drained hotplug events while we were unfocused.
                if let Some(pads) = self.gamepads.as_mut().filter(|p| p.discard_pending) {
                    pads.connected.clear();
                    pads.connected
                        .extend(driver.gamepads().map(|(id, _)| usize::from(id)));
                }
                self.consume_gamepads(std::iter::from_fn(|| next_event(driver)));
            }
        });
    }

    fn consume_gamepads(&mut self, events: impl IntoIterator<Item = (usize, EventType)>) {
        let Some(pads) = &mut self.gamepads else {
            return;
        };
        let discard = std::mem::take(&mut pads.discard_pending);
        if discard && pads.connected.is_empty() {
            self.sources.activity = self.sources.fallback;
            self.sampled.activity = self.sampled.fallback;
        }
        for (id, event) in events {
            match event {
                EventType::Connected => {
                    if !pads.connected.contains(&id) {
                        pads.connected.push(id);
                    }
                }
                EventType::Disconnected => {
                    pads.release(id, None, &mut self.buttons);
                    pads.connected.retain(|&device| device != id);
                    if pads.connected.is_empty() {
                        self.sources.activity = self.sources.fallback;
                        self.sampled.activity = self.sampled.fallback;
                    }
                }
                _ if discard => continue,
                EventType::ButtonPressed(button, _) => {
                    if pads.press(id, button, &mut self.buttons) {
                        self.sources.press(InputSource::Gamepad);
                    }
                }
                EventType::ButtonReleased(button, _) => {
                    pads.release(id, Some(button), &mut self.buttons)
                }
                EventType::ButtonChanged(button, value, _)
                    if pads.set_strength(id, button, value) =>
                {
                    self.sources.activate(InputSource::Gamepad);
                }
                EventType::AxisChanged(axis, value, _) if pads.axis(id, axis, value) => {
                    self.sources.activate(InputSource::Gamepad);
                }
                _ => {}
            }
        }
    }
}

struct Axes {
    id: usize,
    stick: GamepadStick,
    value: [f32; 2],
}

struct PadButton {
    id: usize,
    button: GamepadButton,
    down: bool,
    strength: f32,
}

fn analog_trigger(button: GamepadButton) -> bool {
    matches!(
        button,
        GamepadButton::LeftTrigger2 | GamepadButton::RightTrigger2
    )
}

pub(super) struct Gamepads<A> {
    buttons: Vec<(GamepadButton, usize)>,
    sticks: Vec<(GamepadStick, A)>,
    connected: Vec<usize>,
    active: Vec<PadButton>,
    axes: Vec<Axes>,
    dead_zone: f32,
    trigger_dead_zone: f32,
    focused: bool,
    discard_pending: bool,
}

impl<A> Default for Gamepads<A> {
    fn default() -> Self {
        Self {
            buttons: Vec::new(),
            sticks: Vec::new(),
            connected: Vec::new(),
            active: Vec::new(),
            axes: Vec::new(),
            dead_zone: 0.15,
            trigger_dead_zone: 0.,
            focused: false,
            discard_pending: true,
        }
    }
}

impl<A> Gamepads<A> {
    pub(super) fn bind(&mut self, button: GamepadButton, action: usize) {
        if !self.buttons.contains(&(button, action)) {
            self.buttons.push((button, action));
        }
    }

    pub(super) fn reset(&mut self) {
        self.active.clear();
        self.axes.clear();
        self.discard_pending = true;
    }

    pub(super) fn strength(&self, index: usize, held: usize) -> f32 {
        let mut strongest = 0_f32;
        let mut pad_holds = 0;
        for active in &self.active {
            if self.buttons.contains(&(active.button, index)) {
                strongest = strongest.max(active.strength);
                pad_holds += usize::from(active.down);
            }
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
        if !self.buttons.iter().any(|(bound, _)| *bound == button) {
            return None;
        }
        let active = self.active.push_mut(PadButton {
            id,
            button,
            down: false,
            strength: 0.,
        });
        Some((active, true))
    }

    fn set_strength(&mut self, id: usize, button: GamepadButton, value: f32) -> bool {
        let trigger = analog_trigger(button);
        let zone = if trigger { self.trigger_dead_zone } else { 0. };
        let value = value.clamp(0., 1.);
        if value > zone {
            if let Some((active, started)) = self.button_mut(id, button) {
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

    fn press(&mut self, id: usize, button: GamepadButton, states: &mut [ButtonState]) -> bool {
        let Some((active, _)) = self.button_mut(id, button) else {
            return false;
        };
        if active.down {
            return false;
        }
        active.down = true;
        active.strength = 1.;
        for &(bound, index) in &self.buttons {
            if button == bound {
                states[index].down(Press::Button);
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
                for &(bound, index) in &self.buttons {
                    if active.button == bound {
                        states[index].up(button.is_none());
                    }
                }
            }
            // gilrs follows the digital release with the remaining trigger travel.
            // Keep the gesture until that travel returns to the dead zone.
            if button.is_some() && analog_trigger(active.button) {
                active.down = false;
                active.strength = 0.;
                return true;
            }
            false
        });
        if button.is_none() {
            self.axes.retain(|a| a.id != id);
        }
    }

    // Only crossing the radial dead zone starts a new gesture.
    fn axis(&mut self, id: usize, axis: Axis, value: f32) -> bool {
        let (stick, component, value) = match axis {
            Axis::LeftStickX => (GamepadStick::Left, 0, value),
            Axis::LeftStickY => (GamepadStick::Left, 1, -value),
            Axis::RightStickX => (GamepadStick::Right, 0, value),
            Axis::RightStickY => (GamepadStick::Right, 1, -value),
            _ => return false,
        };
        if !self.sticks.iter().any(|(s, _)| *s == stick) {
            return false;
        }
        let axes = if let Some(axes) = self
            .axes
            .iter_mut()
            .find(|a| a.id == id && a.stick == stick)
        {
            axes
        } else {
            self.axes.push_mut(Axes {
                id,
                stick,
                value: [0.; 2],
            })
        };
        let active = |[x, y]: [f32; 2]| x.hypot(y).min(1.) > self.dead_zone;
        let was_active = active(axes.value);
        axes.value[component] = value;
        !was_active && active(axes.value)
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

// One hotplug monitor per UI thread. Only the focused viewport drains it.
thread_local! {
    static DRIVER: RefCell<Option<Gilrs>> = RefCell::new(
        GilrsBuilder::new()
            .with_force_feedback(false)
            .with_default_filters(false)
            .set_update_state(false)
            .build()
            .inspect_err(|error|log::warn!("Gamepad initialization failed: {error}"))
            .ok()
    );
}

fn next_event(driver: &mut Gilrs) -> Option<(usize, EventType)> {
    while let Some(raw) = driver.next_event() {
        // Keep hat conversion, but apply the radial dead zone once to the complete vector.
        if let Some(event) = axis_dpad_to_button(Some(raw), driver) {
            driver.update(&event);
            return Some((event.id.into(), event.event));
        }
    }
    None
}

#[cfg(test)]
#[path = "../../tests/unit/gamepad.rs"]
mod tests;
