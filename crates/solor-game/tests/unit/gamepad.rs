use super::*;
use solor::keyboard::{Key, KeyEvent, KeyState};

const BUTTON: GamepadButton = GamepadButton::South;

impl<A: Eq> GameInput<A> {
    fn consume_gamepads(&mut self, events: impl IntoIterator<Item = (usize, EventType)>) {
        self.consume_gamepad_events(events.into_iter().map(|(id, event)| {
            let info = matches!(event, EventType::Connected)
                .then(|| GamepadInfo::from_mapping("Controller", None, None, |_| true, |_| true));
            (id, event, info)
        }));
    }
}

fn bound_input() -> GameInput<()> {
    let mut input = GameInput::new();
    input.bind(BUTTON.into(), ());
    input.bind(Key::Space.into(), ());
    input.bind_stick(StickBinding::Fixed(GamepadStick::Left), ());
    input.consume_gamepads([(0, EventType::Connected), (1, EventType::Connected)]);
    input
}

#[test]
fn a_tap_survives_until_the_first_tick_and_held_inputs_share_an_action() {
    let mut input = bound_input();
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    let up = EventType::ButtonReleased(BUTTON, BUTTON.to_nec().unwrap());
    input.consume_gamepads([(0, down), (0, up)]);
    assert!(input.pressed(()) && input.released(()) && !input.held(()));
    assert_eq!(input.last_press_source(), Some(InputSource::Gamepad));
    input.finish_step();
    assert!(!input.pressed(()) && !input.released(()));

    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.finish_step();
    input.consume_gamepads([(0, down), (1, down), (1, down)]);
    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    input.consume_gamepads([(0, EventType::Disconnected)]);
    assert!(input.held(()) && !input.released(()) && !input.pressed(()));
    input.consume_gamepads([(1, up)]);
    assert!(input.released(()) && !input.held(()));
}

#[test]
fn controllers_keep_separate_movement_and_button_edges_across_hotplug() {
    use crate::bindings;

    let mut input = bound_input();
    input.bind_vector(bindings::DPAD.map(Into::into), ());
    let trigger = GamepadButton::RightTrigger2;
    input.bind(trigger.into(), ());
    let down = |b: GamepadButton| EventType::ButtonPressed(b, b.to_nec().unwrap());
    let up = |b: GamepadButton| EventType::ButtonReleased(b, b.to_nec().unwrap());
    let travel = |v| EventType::ButtonChanged(trigger, v, trigger.to_nec().unwrap());
    let stick = EventType::AxisChanged(Axis::LeftStickY, 1., BUTTON.to_nec().unwrap());

    input.consume_gamepads([
        (0, down(GamepadButton::DPadLeft)),
        (0, down(BUTTON)),
        (1, down(GamepadButton::DPadRight)),
        (1, stick),
    ]);
    input.finish_step();
    input.consume_gamepads([(1, down(BUTTON)), (1, up(BUTTON)), (1, travel(0.35))]);
    let [first, second] = {
        let mut pads = input.gamepads();
        std::array::from_fn(|_| pads.next().unwrap())
    };
    assert_eq!(first.vector(()), [-1., 0.]);
    assert_eq!(second.vector(()), [1., 0.]);
    assert!(first.held(()) && !first.pressed(()) && !first.released(()));
    assert!(!second.held(()) && second.pressed(()) && second.released(()));
    assert_eq!(second.strength(()), 0.35);
    assert!(input.held(()) && !input.pressed(()) && !input.released(()));
    let survivor = second.id();
    assert_ne!(first.id(), survivor);

    input.finish_step();
    input.consume_gamepads([
        (0, EventType::Disconnected),
        (1, up(GamepadButton::DPadRight)),
    ]);
    let mut pads = input.gamepads();
    let pad = pads.next().unwrap();
    assert!(pads.next().is_none());
    assert_eq!(pad.id(), survivor);
    assert_eq!(pad.vector(()), [0., -1.]);
    assert!(!pad.pressed(()) && !pad.released(()));
    assert_eq!(pad.strength(()), 0.35);
}

#[test]
fn reconnect_between_ticks_does_not_transfer_player_ownership() {
    let mut connections = Connections::default();
    let mut input = GameInput::new();
    input.bind(BUTTON.into(), ());
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    let mut send = |input: &mut GameInput<()>, events: &[EventType]| {
        input.consume_gamepads(
            events
                .iter()
                .filter_map(|&event| connections.route(2, event)),
        );
    };
    send(&mut input, &[EventType::Connected]);
    let player = input.gamepads().next().unwrap().id();
    input.reset();
    send(&mut input, &[EventType::Connected]);
    send(&mut input, &[down]);
    assert!(input.gamepad(player).unwrap().held(()));
    input.finish_step();

    send(
        &mut input,
        &[EventType::Disconnected, EventType::Connected, down],
    );
    assert!(input.gamepad(player).is_none());
    let replacement = input.gamepads().next().unwrap();
    assert_ne!(replacement.id(), player);
    assert!(replacement.pressed(()) && replacement.held(()));
    assert!(input.pressed(()) && !input.released(()));
}

#[test]
fn partial_trigger_travel_survives_digital_edges_and_competing_inputs() {
    let mut input = bound_input();
    let trigger = GamepadButton::RightTrigger2;
    input.bind(trigger.into(), ());
    let code = trigger.to_nec().unwrap();
    let travel = |value| EventType::ButtonChanged(trigger, value, code);
    input.consume_gamepads([(0, travel(0.4))]);
    assert_eq!(input.strength(()), 0.4);
    assert!(!input.pressed(()) && !input.held(()));
    input.finish_step();

    input.consume_gamepads([
        (1, EventType::ButtonPressed(trigger, code)),
        (1, travel(0.85)),
    ]);
    assert!(input.pressed(()) && input.held(()));
    assert_eq!(input.strength(()), 0.85);
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    assert_eq!(input.strength(()), 1.);
    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    assert_eq!(input.strength(()), 0.85);
    input.finish_step();

    input.consume_gamepads([
        (1, EventType::ButtonReleased(trigger, code)),
        (1, travel(0.55)),
    ]);
    assert!(input.released(()) && !input.held(()));
    assert_eq!(input.strength(()), 0.55);
    input.consume_gamepads([(1, EventType::Disconnected)]);
    assert_eq!(input.strength(()), 0.4);
    input.consume_gamepads([(0, travel(0.))]);
    assert_eq!(input.strength(()), 0.);
    input.consume_gamepads([(0, travel(0.25))]);
    input.reset();
    assert_eq!(input.strength(()), 0.);
}

#[test]
fn trigger_travel_switches_hints_once_per_squeeze_even_across_digital_release() {
    let mut input = bound_input();
    let trigger = GamepadButton::RightTrigger2;
    input.bind(trigger.into(), ());
    input.gamepads.as_mut().unwrap().trigger_dead_zone = 0.25;
    let code = trigger.to_nec().unwrap();
    let travel = |v| (0, EventType::ButtonChanged(trigger, v, code));
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    input.finish_step();
    input.consume_gamepads([travel(0.1), travel(0.25)]);
    assert_eq!(input.strength(()), 0.);
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));
    input.consume_gamepads([travel(0.4375)]);
    assert_eq!(input.strength(()), 0.25);
    assert_eq!(input.active_source(), Some(InputSource::Gamepad));
    assert_eq!(input.last_press_source(), Some(InputSource::Keyboard));
    assert!(!input.pressed(()));

    input.consume_gamepads([(0, EventType::ButtonPressed(trigger, code)), travel(1.)]);
    assert_eq!(input.strength(()), 1.);
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    input.consume_gamepads([(0, EventType::ButtonReleased(trigger, code)), travel(0.4)]);
    assert!(input.released(()) && input.strength(()) > 0.);
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));
    input.consume_gamepads([travel(0.2), travel(0.4)]);
    assert_eq!(input.active_source(), Some(InputSource::Gamepad));
}

#[test]
fn sticks_keep_direction_speed_and_device_identity_across_disconnects() {
    let mut input = bound_input();
    let pads = input.gamepads.as_mut().unwrap();
    pads.dead_zone = 0.2;
    pads.axis(0, Axis::LeftStickX, 0.12);
    pads.axis(0, Axis::LeftStickY, 0.12);
    assert_eq!(input.stick(()), [0., 0.]);

    let pads = input.gamepads.as_mut().unwrap();
    pads.axis(0, Axis::LeftStickX, 0.0);
    pads.axis(0, Axis::LeftStickY, 0.6);
    pads.axis(1, Axis::LeftStickX, 1.);
    assert_eq!(input.stick(()), [1., 0.]);
    input
        .gamepads
        .as_mut()
        .unwrap()
        .axis(1, Axis::LeftStickY, 1.);
    let [x, y] = input.stick(());
    assert!((x.hypot(y) - 1.).abs() < 1e-6 && x == -y);
    input.consume_gamepads([(1, EventType::Disconnected)]);
    let [x, y] = input.stick(());
    assert_eq!(x, 0.);
    assert!((y + 0.5).abs() < 1e-6);
}

#[test]
fn vector_combines_buttons_across_devices_and_preserves_analog_speed() {
    use crate::bindings;
    let mut input = bound_input();
    input.bind_vector(bindings::WASD.map(Into::into), ());
    input.bind_vector(bindings::DPAD.map(Into::into), ());
    let right = GamepadButton::DPadRight;
    let down = EventType::ButtonPressed(right, right.to_nec().unwrap());
    let stick = EventType::AxisChanged(Axis::LeftStickY, 0.575, BUTTON.to_nec().unwrap());
    input.consume_gamepads([(0, stick), (1, down)]);
    input.key_down(&KeyEvent::new(Key::W, KeyState::Down));
    let [x, y] = input.vector(());
    assert!(x > 0. && y == -x && (x.hypot(y) - 1.).abs() <= f32::EPSILON);
    input.finish_step();

    input.consume_gamepads([(1, EventType::Disconnected)]);
    assert_eq!(input.vector(()), [0., -1.]);
    input.key_up(&KeyEvent::new(Key::W, KeyState::Up));
    let [x, y] = input.vector(());
    assert_eq!(x, 0.);
    assert!((y + 0.5).abs() < 1e-6);
    input.reset();
    assert_eq!(input.vector(()), [0.; 2]);
}

#[test]
fn only_a_bound_stick_leaving_the_dead_zone_switches_control_hints() {
    let mut input = bound_input();
    let axis = |axis, value| {
        (
            0,
            EventType::AxisChanged(axis, value, BUTTON.to_nec().unwrap()),
        )
    };
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.consume_gamepads([axis(Axis::RightStickX, 1.), axis(Axis::LeftStickX, 0.12)]);
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));
    input.finish_step();

    input.consume_gamepads([axis(Axis::LeftStickY, 0.12)]);
    assert_eq!(input.active_source(), Some(InputSource::Gamepad));
    assert_eq!(input.last_press_source(), Some(InputSource::Keyboard));
    input.finish_step();

    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.consume_gamepads([axis(Axis::LeftStickY, 0.6), axis(Axis::LeftStickY, 0.)]);
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));
}

#[test]
fn the_last_disconnect_restores_keyboard_hints_until_a_new_gamepad_gesture() {
    let mut input = bound_input();
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.key_up(&KeyEvent::new(Key::Space, KeyState::Up));
    input.consume_gamepads([(0, down), (1, down)]);
    input.finish_step();
    input.consume_gamepads([(0, EventType::Disconnected)]);
    assert_eq!(input.active_source(), Some(InputSource::Gamepad));
    assert!(input.held(()));

    input.consume_gamepads([(1, EventType::Disconnected), (1, EventType::Connected)]);
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));
    assert_eq!(input.last_press_source(), Some(InputSource::Gamepad));
    assert!(!input.held(()) && !input.pressed(()) && !input.released(()));
    input.finish_step();
    input.consume_gamepads([(1, down)]);
    assert!(input.pressed(()));
    assert_eq!(input.active_source(), Some(InputSource::Gamepad));
}

#[test]
fn resuming_after_unplugging_the_only_input_source_clears_hints() {
    let mut input = bound_input();
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    input.consume_gamepads([(0, down)]);
    input.finish_step();
    input.reset();
    input.consume_gamepads([
        (0, EventType::Disconnected),
        (1, EventType::Disconnected),
        (1, EventType::Connected),
        (1, down),
    ]);
    assert_eq!(input.active_source(), None);
    assert!(!input.held(()) && !input.pressed(()));
    input.reset();
    assert_eq!(input.active_source(), None);
}

#[test]
fn resuming_drops_stale_presses_and_motion_before_accepting_new_events() {
    let mut input = bound_input();
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    input.consume_gamepads([(0, down)]);
    input
        .gamepads
        .as_mut()
        .unwrap()
        .axis(0, Axis::LeftStickX, 1.);
    input.reset();
    input.consume_gamepads([(1, down)]);
    assert_eq!(input.stick(()), [0.; 2]);
    assert!(!input.held(()) && !input.pressed(()) && !input.released(()));
    input.consume_gamepads([(0, down)]);
    assert!(input.held(()) && input.pressed(()));
    input.consume_gamepads([(0, EventType::Disconnected)]);
    assert!(!input.held(()) && !input.pressed(()) && !input.released(()));
}

#[test]
fn resuming_waits_for_each_deflected_control_to_return_to_neutral() {
    let mut input = bound_input();
    let trigger = GamepadButton::RightTrigger2;
    input.bind(trigger.into(), ());
    input.gamepads.as_mut().unwrap().trigger_dead_zone = 0.05;
    let code = trigger.to_nec().unwrap();
    let travel = |v| EventType::ButtonChanged(trigger, v, code);
    let x = |v| EventType::AxisChanged(Axis::LeftStickX, v, code);
    let y = |v| EventType::AxisChanged(Axis::LeftStickY, v, code);
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    input.finish_step();
    input.reset();
    input.consume_gamepads([(0, x(0.8)), (0, y(0.6)), (0, travel(0.3))]);
    input.consume_gamepads([
        (0, x(0.)),
        (0, y(0.4)),
        (0, EventType::ButtonPressed(trigger, code)),
        (0, travel(0.9)),
    ]);
    assert_eq!(input.stick(()), [0.; 2]);
    assert_eq!(input.strength(()), 0.);
    assert!(!input.pressed(()) && !input.held(()));
    assert_eq!(input.active_source(), Some(InputSource::Keyboard));

    input.consume_gamepads([(1, x(1.)), (1, travel(1.))]);
    assert_eq!(input.stick(()), [1., 0.]);
    assert_eq!(input.strength(()), 1.);
    input.consume_gamepads([(1, EventType::Disconnected), (0, y(0.1)), (0, y(1.))]);
    assert_eq!(input.stick(()), [0., -1.]);
    assert_eq!(input.strength(()), 0.);
    input.consume_gamepads([
        (0, EventType::ButtonReleased(trigger, code)),
        (0, travel(0.2)),
    ]);
    assert!(!input.released(()));
    assert_eq!(input.strength(()), 0.);
    input.consume_gamepads([(0, travel(0.04)), (0, travel(0.3))]);
    assert!(input.strength(()) > 0.);
}

#[test]
fn window_blur_cancels_a_gamepad_only_viewports_held_button() -> anyhow::Result<()> {
    use solor::{Ui, component, div};
    let mut ui = Ui::new();
    let mut controls = GameInput::new();
    controls.bind(BUTTON.into(), ());
    let input = Rc::new(RefCell::new(controls));
    let pad = super::super::attach(div().auto_focus(), &input, &true.into(), None);
    let view = ui.mount(component(move |_| pad))?;
    ui.flush()?;
    assert!(input.borrow().gamepads.as_ref().unwrap().focused);
    input.borrow_mut().consume_gamepads([]);
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    input.borrow_mut().consume_gamepads([(1, down)]);
    assert!(input.borrow().held(()));
    ui.set_window_keyboard_focus(view, false)?;
    assert!(!input.borrow().held(()));
    assert!(!input.borrow().gamepads.as_ref().unwrap().focused);
    ui.set_window_keyboard_focus(view, true)?;
    assert!(input.borrow().gamepads.as_ref().unwrap().focused);
    assert!(!input.borrow().pressed(()));
    Ok(())
}

#[test]
fn hints_follow_the_controller_that_started_each_bound_action() {
    let switch = GamepadInfo::from_mapping(
        "Pro Controller",
        Some(0x057e),
        Some(0x2009),
        |b| matches!(b, GamepadButton::South | GamepadButton::RightTrigger2),
        |a| {
            matches!(
                a,
                Axis::LeftStickX | Axis::LeftStickY | Axis::DPadX | Axis::DPadY
            )
        },
    );
    let arcade = GamepadInfo::from_mapping(
        "Arcade",
        None,
        None,
        |b| b == BUTTON,
        |a| a == Axis::RightStickX,
    );
    let mut input = GameInput::new();
    input.bind(BUTTON.into(), ());
    input.bind(Key::Space.into(), ());
    input.consume_gamepad_events([
        (0, EventType::Connected, Some(switch)),
        (1, EventType::Connected, Some(arcade)),
    ]);
    let down = EventType::ButtonPressed(BUTTON, BUTTON.to_nec().unwrap());
    input.consume_gamepads([(0, down)]);
    let pad = input.active_gamepad().unwrap().info();
    assert_eq!(pad.layout.label(BUTTON), "B");
    assert!(pad.has_button(GamepadButton::RightTrigger2));
    assert!(
        crate::bindings::DPAD
            .into_iter()
            .all(|button| pad.has_button(button))
    );
    assert!(pad.has_stick(GamepadStick::Left));

    input.finish_step();
    input.consume_gamepads([(1, down)]);
    let pad = input.active_gamepad().unwrap().info();
    assert_eq!(pad.layout.label(BUTTON), "South");
    assert!(!pad.has_button(GamepadButton::RightTrigger2));
    assert!(!pad.has_stick(GamepadStick::Right));
    assert!(input.held(()) && !input.pressed(()));
    input.key_down(&KeyEvent::new(Key::Space, KeyState::Down));
    assert!(input.active_gamepad().is_none());
}

#[test]
fn analog_gestures_select_their_own_legend_and_disconnect_retires_it() {
    let mut input = bound_input();
    let trigger = GamepadButton::RightTrigger2;
    input.bind(trigger.into(), ());
    let mapping =
        |name: &str| GamepadInfo::from_mapping(name, None, None, |b| b == trigger, |_| true);
    input.consume_gamepad_events([
        (
            2,
            EventType::Connected,
            Some(mapping("Xbox Wireless Controller")),
        ),
        (
            3,
            EventType::Connected,
            Some(mapping("Nacon PS4 Controller")),
        ),
    ]);
    let code = trigger.to_nec().unwrap();
    input.consume_gamepads([(2, EventType::ButtonChanged(trigger, 0.7, code))]);
    assert_eq!(
        input.active_gamepad().unwrap().info().layout.label(trigger),
        "RT"
    );
    input.consume_gamepads([(3, EventType::AxisChanged(Axis::LeftStickX, 0.8, code))]);
    assert_eq!(
        input.active_gamepad().unwrap().info().layout.label(trigger),
        "R2"
    );
    input.consume_gamepads([(3, EventType::Disconnected)]);
    assert!(input.active_gamepad().is_none());
    assert_eq!(input.strength(()), 0.7);
}

#[test]
fn preferred_bindings_are_independent_across_controllers_and_reconnects() {
    use GamepadButton::{RightTrigger2, South};

    let mut input = GameInput::new();
    input.bind_first_available(&[RightTrigger2, South], ());
    let connect = |id, trigger| {
        let info = GamepadInfo::from_mapping(
            "Pad",
            None,
            None,
            |key| key == South || (trigger && key == RightTrigger2),
            |_| false,
        );
        (id, EventType::Connected, Some(info))
    };
    input.consume_gamepad_events([connect(0, true), connect(1, false)]);
    let down = EventType::ButtonPressed(South, South.to_nec().unwrap());
    let up = EventType::ButtonReleased(South, South.to_nec().unwrap());
    let travel = EventType::ButtonChanged(RightTrigger2, 0.4, RightTrigger2.to_nec().unwrap());
    input.consume_gamepads([(0, down), (1, travel)]);
    assert!(input.active_gamepad().is_none());
    assert_eq!(input.strength(()), 0.);

    input.consume_gamepads([(0, travel), (1, down)]);
    assert!(input.gamepads().map(|pad| pad.strength(())).eq([0.4, 1.]));
    input.finish_step();
    input.consume_gamepads([(1, EventType::Disconnected)]);
    assert!(!input.held(()));
    assert_eq!(input.strength(()), 0.4);

    input.consume_gamepad_events([connect(2, false)]);
    input.consume_gamepads([(2, down), (2, up)]);
    assert!(input.pressed(()) && input.released(()));
    assert_eq!(input.strength(()), 0.4);
}

#[test]
fn hat_motion_handles_diagonals_reversals_and_focus_recovery() {
    use GamepadButton::DPadLeft;
    let mut input = bound_input();
    input.bind_vector(crate::bindings::DPAD.map(Into::into), ());
    input.bind(DPadLeft.into(), ());
    let hat = |axis, value| {
        (
            0,
            EventType::AxisChanged(axis, value, DPadLeft.to_nec().unwrap()),
        )
    };
    input.consume_gamepads([hat(Axis::DPadX, -0.99), hat(Axis::DPadY, 0.8)]);
    assert_eq!(input.vector(()), [-std::f32::consts::FRAC_1_SQRT_2; 2]);
    assert!(input.pressed(()));
    assert_eq!(input.active_gamepad().unwrap().id(), GamepadId(0));
    input.finish_step();
    input.consume_gamepads([hat(Axis::DPadX, -0.45)]);
    assert!(input.held(()) && !input.pressed(()));
    input.consume_gamepads([hat(Axis::DPadX, 0.9), hat(Axis::DPadY, 0.02)]);
    assert!(input.released(()));
    assert_eq!(input.vector(()), [1., 0.]);

    input.reset();
    input.consume_gamepads([hat(Axis::DPadX, -1.)]);
    input.consume_gamepads([hat(Axis::DPadX, -0.95)]);
    assert_eq!(input.vector(()), [0., 0.]);
    input.consume_gamepads([hat(Axis::DPadX, 0.), hat(Axis::DPadX, -1.)]);
    assert!(input.pressed(()));
    input.consume_gamepads([(0, EventType::Disconnected)]);
    assert_eq!(input.vector(()), [0., 0.]);
    assert!(!input.held(()));
}

#[test]
fn duplicate_hat_and_button_reports_share_one_direction() {
    let mut input = bound_input();
    let right = GamepadButton::DPadRight;
    let code = right.to_nec().unwrap();
    input.bind(right.into(), ());
    let hat = |v| (0, EventType::AxisChanged(Axis::DPadX, v, code));
    input.consume_gamepads([hat(1.)]);
    input.finish_step();
    input.consume_gamepads([
        (0, EventType::ButtonPressed(right, code)),
        (0, EventType::ButtonReleased(right, code)),
        (0, EventType::ButtonChanged(right, 0., code)),
    ]);
    assert!(input.held(()) && !input.pressed(()) && !input.released(()));
    assert_eq!(input.strength(()), 1.);
    input.consume_gamepads([hat(0.)]);
    assert!(input.released(()) && !input.held(()));
}

#[test]
fn movement_uses_each_controllers_first_complete_stick() {
    use GamepadStick::{Left, Right};

    let mut input = GameInput::new();
    input.bind_stick(StickBinding::First([Left, Right]), ());
    let connect = |id, left, right| {
        let info = GamepadInfo::from_mapping(
            "Pad",
            None,
            None,
            |_| false,
            |axis| match axis {
                Axis::LeftStickX => true,
                Axis::LeftStickY => left,
                Axis::RightStickX | Axis::RightStickY => right,
                _ => false,
            },
        );
        (id, EventType::Connected, Some(info))
    };
    input.consume_gamepad_events([
        connect(0, true, true),
        connect(1, false, true),
        connect(2, false, false),
    ]);
    let axis = |key, value| EventType::AxisChanged(key, value, BUTTON.to_nec().unwrap());
    let left = axis(Axis::LeftStickX, 1.);
    let right = axis(Axis::RightStickY, 1.);
    input.consume_gamepads([(0, right), (1, left), (2, left)]);
    assert_eq!(input.vector(()), [0.; 2]);
    assert!(input.active_gamepad().is_none());

    input.consume_gamepads([(0, left), (1, right)]);
    assert_eq!(input.gamepad(GamepadId(0)).unwrap().vector(()), [1., 0.]);
    assert_eq!(input.active_gamepad().unwrap().vector(()), [0., -1.]);

    input.reset();
    input.consume_gamepads([(1, right)]);
    input.consume_gamepads([(1, axis(Axis::RightStickY, 0.8))]);
    assert_eq!(input.vector(()), [0.; 2]);
    input.consume_gamepads([(1, axis(Axis::RightStickY, 0.)), (1, right)]);
    assert_eq!(input.vector(()), [0., -1.]);
    input.consume_gamepads([(1, EventType::Disconnected)]);
    input.consume_gamepad_events([connect(3, true, true)]);
    input.consume_gamepads([(3, right)]);
    assert_eq!(input.vector(()), [0.; 2]);
    input.consume_gamepads([(3, left)]);
    assert_eq!(input.vector(()), [1., 0.]);
}

#[test]
fn z_triggers_fill_missing_mappings_before_button_selection() {
    use GamepadButton::{LeftTrigger2, RightTrigger2, South};

    let mut input = GameInput::new();
    input.bind_first_available(&[RightTrigger2, South], "run");
    input.bind(LeftTrigger2.into(), "brake");
    let pads = input.gamepads.as_mut().unwrap();
    pads.z_triggers = Some(Box::new(|pad| {
        pad.has_z_axes() && pad.has_stick(GamepadStick::Right)
    }));
    pads.trigger_dead_zone = 0.125;
    let connect = |id, dual_sticks| {
        let info = GamepadInfo::from_mapping(
            "Controller",
            None,
            None,
            |key| matches!(key, LeftTrigger2 | South),
            |axis| dual_sticks || !matches!(axis, Axis::RightStickX | Axis::RightStickY),
        );
        (id, EventType::Connected, Some(info))
    };
    input.consume_gamepad_events([connect(0, true), connect(1, false)]);
    let code = RightTrigger2.to_nec().unwrap();
    let right = |v| EventType::AxisChanged(Axis::RightZ, v, code);
    let south = EventType::ButtonPressed(South, South.to_nec().unwrap());
    input.consume_gamepads([
        (0, south),
        (0, right(-0.8)),
        (1, right(1.)),
        (0, EventType::AxisChanged(Axis::LeftZ, 1., code)),
    ]);
    assert!(input.active_gamepad().is_none());
    assert_eq!(input.strength("brake"), 0.);
    assert_eq!(input.strength("run"), 0.);

    input.consume_gamepads([(0, right(0.125))]);
    let pad = input.active_gamepad().unwrap();
    assert!(pad.info().has_button(RightTrigger2));
    assert_eq!(pad.strength("run"), 0.5);
    assert!(!input.held("run"));
    input.consume_gamepads([(0, right(1.))]);
    assert!(input.pressed("run") && input.held("run"));
    input.finish_step();
    input.consume_gamepads([(0, right(0.4))]);
    assert!(input.held("run") && !input.pressed("run"));
    input.consume_gamepads([(0, right(0.125))]);
    assert!(input.released("run") && !input.held("run"));
    assert_eq!(input.strength("run"), 0.5);
    input.consume_gamepads([(1, south)]);
    assert!(input.active_gamepad().unwrap().held("run"));
    input.consume_gamepads([(1, EventType::Disconnected)]);
    assert_eq!(input.strength("run"), 0.5);

    input.reset();
    input.consume_gamepads([(0, right(0.5))]);
    input.consume_gamepads([(0, right(1.))]);
    assert_eq!(input.strength("run"), 0.);
    assert!(!input.held("run"));
    input.consume_gamepads([(0, right(-1.)), (0, right(1.))]);
    assert!(input.pressed("run"));
    assert_eq!(input.strength("run"), 1.);
}

#[test]
fn linux_driver_mapping_requires_game_controls_and_resolves_z_axes_per_device() {
    use GamepadButton::{East, RightTrigger2, South};
    use GamepadStick::{Left, Right};

    let device = |face, right| {
        GamepadInfo::from_mapping(
            "HID",
            None,
            None,
            |b| b == East || (face && b == South),
            |a| match a {
                Axis::LeftStickX | Axis::LeftStickY => true,
                Axis::LeftZ | Axis::RightZ => face,
                Axis::RightStickX | Axis::RightStickY => right,
                _ => false,
            },
        )
    };
    assert!(device(false, false).linux_default().is_none());

    let mut input = GameInput::new();
    input.bind_stick(StickBinding::First([Right, Left]), "look");
    input.bind_first_available(&[RightTrigger2, South], "run");
    input.consume_gamepad_events([
        (0, EventType::Connected, device(true, false).linux_default()),
        (1, EventType::Connected, device(true, true).linux_default()),
        (2, EventType::Connected, Some(device(true, false))),
    ]);
    let z = |axis, value| EventType::AxisChanged(axis, value, South.to_nec().unwrap());
    input.consume_gamepads([(2, z(Axis::LeftZ, 1.)), (2, z(Axis::RightZ, 1.))]);
    assert!(input.active_gamepad().is_none());

    input.consume_gamepads([(0, z(Axis::LeftZ, 1.))]);
    assert_eq!(input.stick("look"), [1., 0.]);
    input.consume_gamepads([(0, z(Axis::LeftZ, 0.)), (0, z(Axis::RightZ, 1.))]);
    assert_eq!(input.stick("look"), [0., 1.]);
    assert_eq!(input.strength("run"), 0.);
    input.consume_gamepads([(0, z(Axis::RightZ, 0.)), (1, z(Axis::RightZ, 1.))]);
    assert_eq!(input.stick("look"), [0.; 2]);
    assert!(input.pressed("run"));
    input.consume_gamepads([(1, z(Axis::RightZ, -1.))]);
    assert!(input.released("run"));
}
