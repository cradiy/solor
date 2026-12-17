//! Input across display frames, simulation steps and focus transitions.
use anyhow::Result;
use solor::{
    FocusHandle, Signal, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, NamedKey, PhysicalKey},
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
};
use solor_game::{Camera2D, DrawContext, Game, InputSource, UpdateContext, bindings, game};
use std::time::Duration;

#[derive(PartialEq, Eq)]
enum Action {
    Steer,
    Jump,
}

#[derive(Default)]
struct Log {
    steps: Vec<(bool, bool, bool)>,
    resets: Vec<usize>,
    source: Option<InputSource>,
}

impl Game for Log {
    type Action = Action;
    type Event = ();

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        if cx.input.was_reset() {
            self.resets.push(self.steps.len());
        }
        self.source = cx.input.last_press_source();
        self.steps.push((
            cx.input.pressed(Action::Jump),
            cx.input.held(Action::Jump),
            cx.input.released(Action::Jump),
        ));
    }

    fn draw(&self, _: &mut DrawContext) -> Result<()> {
        Ok(())
    }
}

fn player(log: Signal<Log>) -> solor_game::GameView<Log> {
    game(log)
        .tick_rate(100)
        .bind(Key::W, Action::Jump)
        .bind(Key::ArrowUp, Action::Jump)
        .bind(PointerButton::Primary, Action::Jump)
}

fn submit(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(240.),
            height: px(160.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())
}

fn key(key: Key, state: KeyState) -> KeyEvent {
    KeyEvent::new(key, state)
}

fn touch(id: u64, x: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin {
            x: px(x),
            y: px(40.),
        },
        modifiers: Default::default(),
    }
}

#[test]
fn control_hints_follow_simulation_steps_and_only_change_with_the_source() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let sources = ui.context().signal(Vec::new());
    let motion = std::rc::Rc::new(solor::platform::WindowListeners::default());
    let source = motion.clone();
    let view = ui.mount(
        player(log)
            .auto_focus()
            .track_relative_pointer(move |listener| source.observe(listener))
            .on_input_source_change(move |source, cx| {
                cx.update_in_place(sources, |history| history.push(source))
            }),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(4))?;
    assert!(ui.context().read(sources)?.is_empty());
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    ui.dispatch_key(view, &key(Key::ArrowUp, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(touch(1, 30.), PointerButton::Primary),
    )?;
    ui.dispatch_frame(view, Duration::from_millis(50))?;
    motion.notify([0., 0.]);
    ui.dispatch_frame(view, Duration::from_millis(60))?;
    assert_eq!(ui.context().read(sources)?.len(), 2);
    motion.notify([0., -1.]);
    ui.dispatch_frame(view, Duration::from_millis(70))?;
    assert_eq!(
        ui.context().read(log)?.source,
        Some(InputSource::Pointer(PointerKind::Touch))
    );
    assert_eq!(
        *ui.context().read(sources)?,
        [
            Some(InputSource::Keyboard),
            Some(InputSource::Pointer(PointerKind::Touch)),
            Some(InputSource::Pointer(PointerKind::Mouse))
        ]
    );
    Ok(())
}

#[test]
fn modified_game_keys_release_after_shift_changes_the_symbol() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let view = ui.mount(
        player(log)
            .auto_focus()
            .bind(Key::Digit1, Action::Jump)
            .bind(Key::BracketLeft, Action::Jump),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let mut ms = 0;
    let mut ctrl = key(Key::W, KeyState::Down);
    ctrl.modifiers.control = true;
    let mut alt = key(Key::W, KeyState::Down);
    alt.modifiers.alt = true;
    let shifted = |ch, state| {
        let mut event = key(Key::from(ch), state);
        event.modifiers.shift = true;
        event
    };
    use KeyState::{Down, Up};
    for (press, release) in [
        (ctrl, key(Key::W, Up)),
        (alt, key(Key::W, Up)),
        (key(Key::Digit1, Down), shifted('!', Up)),
        (key(Key::BracketLeft, Down), shifted('{', Up)),
        (shifted('!', Down), key(Key::Digit1, Up)),
    ] {
        ui.dispatch_key(view, &press)?;
        ms += 10;
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        assert_eq!(
            ui.context().read(log)?.steps.last(),
            Some(&(true, true, false))
        );
        ui.dispatch_key(view, &release)?;
        ms += 10;
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        assert_eq!(
            ui.context().read(log)?.steps.last(),
            Some(&(false, false, true))
        );
    }
    Ok(())
}

#[test]
fn physical_keys_pair_across_layouts_and_share_actions_until_the_last_release() -> Result<()> {
    use KeyState::{Down, Up};
    use PhysicalKey::{KeyW, ShiftLeft, ShiftRight};

    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let view = ui.mount(
        game(log)
            .auto_focus()
            .tick_rate(100)
            .bind(KeyW, Action::Jump)
            .bind(Key::Z, Action::Jump)
            .bind(ShiftLeft, Action::Jump)
            .bind(ShiftRight, Action::Jump)
            .bind(Key::Named(NamedKey::Shift), Action::Jump),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let shift = Key::Named(NamedKey::Shift);
    let mut time = Duration::ZERO;
    for (key, physical_key, state) in [
        (Key::Z, KeyW, Down),
        (Key::W, KeyW, Up),
        (shift.clone(), ShiftLeft, Down),
        (shift.clone(), ShiftRight, Down),
        (shift.clone(), ShiftLeft, Up),
        (shift, ShiftRight, Up),
    ] {
        ui.dispatch_key(
            view,
            &KeyEvent {
                physical_key,
                ..KeyEvent::new(key, state)
            },
        )?;
        time += Duration::from_millis(10);
        ui.dispatch_frame(view, time)?;
    }
    assert_eq!(
        ui.context().read(log)?.steps,
        [
            (true, true, false),
            (false, false, true),
            (true, true, false),
            (false, true, false),
            (false, true, false),
            (false, false, true),
        ]
    );
    Ok(())
}

#[test]
fn taps_wait_for_a_tick_and_edges_are_consumed_by_only_one_step() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let view = ui.mount(player(log).auto_focus())?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(5))?;
    ui.dispatch_key(view, &key('W'.into(), KeyState::Up))?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    assert_eq!(
        ui.context().read(log)?.steps,
        [
            (true, false, true),
            (false, false, false),
            (false, false, false)
        ]
    );
    Ok(())
}

#[test]
fn held_action_spans_keys_and_captured_contacts_until_the_last_release() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let view = ui.mount(player(log).auto_focus())?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(10))?;
    for id in [1, 2] {
        ui.dispatch_pointer(
            view,
            PointerInput::Down(touch(id, 20.), PointerButton::Primary),
        )?;
    }
    ui.dispatch_key(view, &key(Key::ArrowUp, KeyState::Down))?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Up))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    ui.dispatch_key(view, &key(Key::ArrowUp, KeyState::Up))?;
    ui.dispatch_pointer(view, PointerInput::Cancel(PointerId(1)))?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(touch(2, 300.), PointerButton::Primary),
    )?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;
    assert_eq!(
        ui.context().read(log)?.steps,
        [
            (true, true, false),
            (false, true, false),
            (false, true, false),
            (false, false, true)
        ]
    );
    Ok(())
}

#[test]
fn focus_transfer_and_pause_cancel_held_input_without_replaying_repeats() -> Result<()> {
    let mut ui = Ui::new();
    let first = ui.context().signal(Log::default());
    let second = ui.context().signal(Log::default());
    let playing = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(player(first).auto_focus().flex_1().h_full())
            .child(player(second).running(playing).flex_1().h_full())
    }))?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let press = key(Key::W, KeyState::Down);
    ui.dispatch_key(view, &press)?;
    ui.dispatch_frame(view, Duration::from_millis(10))?;
    ui.dispatch_key(view, &key(Key::Tab, KeyState::Down))?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            repeat: true,
            ..press.clone()
        },
    )?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    ui.dispatch_key(view, &press)?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    ui.context().set(playing, false)?;
    submit(&mut ui, view)?;
    ui.context().set(playing, true)?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.dispatch_frame(view, Duration::from_millis(210))?;
    assert_eq!(ui.context().read(first)?.steps[0], (true, true, false));
    assert!(
        ui.context().read(first)?.steps[1..]
            .iter()
            .all(|s| *s == (false, false, false))
    );
    assert_eq!(
        ui.context().read(second)?.steps,
        [
            (false, false, false),
            (false, false, false),
            (true, true, false),
            (false, false, false)
        ]
    );
    Ok(())
}

#[test]
fn resume_delivers_the_first_key_before_the_next_frame() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let running = ui.context().signal(false);
    let focus = FocusHandle::new();
    let view = ui.mount(component(move |_| {
        div()
            .child(player(log).running(running).track_focus(focus))
            .child(div().auto_focus().on_click(move |cx| {
                cx.set(running, true)?;
                cx.focus(focus)
            }))
    }))?;
    submit(&mut ui, view)?;
    let resume = ui.focused(view)?.unwrap();
    ui.click(view, resume)?;
    ui.flush()?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    ui.dispatch_frame(view, Duration::from_millis(10))?;
    assert_eq!(ui.context().read(log)?.steps, [(true, true, false)]);
    Ok(())
}

#[test]
fn window_blur_drops_pending_taps_and_held_keys_before_resume() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let view = ui.mount(player(log).auto_focus())?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let press = key(Key::W, KeyState::Down);
    ui.dispatch_key(view, &press)?;
    ui.dispatch_key(view, &key(Key::W, KeyState::Up))?;
    ui.dispatch_key(view, &press)?;
    ui.set_window_keyboard_focus(view, false)?;
    let inactive = touch(7, 30.);
    ui.dispatch_pointer(view, PointerInput::Down(inactive, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(inactive, PointerButton::Primary))?;
    ui.set_window_keyboard_focus(view, true)?;
    ui.dispatch_frame(view, Duration::from_secs(5))?;
    ui.dispatch_frame(view, Duration::from_millis(5010))?;
    assert_eq!(ui.context().read(log)?.source, None);
    ui.dispatch_key(view, &press)?;
    ui.dispatch_frame(view, Duration::from_millis(5020))?;
    ui.dispatch_key(
        view,
        &KeyEvent {
            repeat: true,
            ..press
        },
    )?;
    ui.dispatch_frame(view, Duration::from_millis(5030))?;
    assert_eq!(ui.context().read(log)?.resets, [0]);
    assert_eq!(
        ui.context().read(log)?.steps,
        [
            (false, false, false),
            (true, true, false),
            (false, true, false),
        ]
    );
    Ok(())
}

#[test]
fn crossed_touches_keep_their_press_zones_until_release() -> Result<()> {
    let mut ui = Ui::new();
    let log = ui.context().signal(Log::default());
    let primary = PointerButton::Primary;
    let camera = Camera2D::fit(px(160.), px(160.));
    let view = ui.mount(
        game(log)
            .tick_rate(100)
            .auto_focus()
            .bind(Key::A, Action::Steer)
            .bind_pointer_when(primary, Action::Steer, move |p| {
                p.world_position(camera).is_some_and(|at| at.x < px(80.))
            })
            .bind_pointer_when(primary, Action::Jump, move |p| {
                p.world_position(camera).is_some_and(|at| at.x >= px(80.))
            }),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    for event in [
        PointerInput::Down(touch(1, 60.), primary),
        PointerInput::Down(touch(2, 180.), primary),
        PointerInput::Move(touch(1, 180.)),
        PointerInput::Move(touch(2, 60.)),
    ] {
        ui.dispatch_pointer(view, event)?;
    }
    ui.dispatch_frame(view, Duration::from_millis(10))?;
    ui.dispatch_pointer(view, PointerInput::Up(touch(2, 60.), primary))?;
    ui.dispatch_key(view, &key(Key::B, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    assert_eq!(
        ui.context().read(log)?.source,
        Some(InputSource::Pointer(PointerKind::Touch))
    );
    ui.dispatch_key(view, &key(Key::A, KeyState::Down))?;
    ui.dispatch_pointer(view, PointerInput::Down(touch(3, 10.), primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(3, 180.)))?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    assert_eq!(ui.context().read(log)?.source, Some(InputSource::Keyboard));
    assert_eq!(
        ui.context().read(log)?.steps,
        [
            (true, true, false),
            (false, false, true),
            (false, false, false),
        ]
    );
    Ok(())
}

#[test]
fn captured_contacts_coalesce_motion_and_consume_release_once() -> Result<()> {
    #[derive(Default)]
    struct Gestures(Vec<Vec<solor_game::GamePointer>>);
    impl Game for Gestures {
        type Action = ();
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.0.push(cx.input.pointers(()).copied().collect());
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let log = ui.context().signal(Gestures::default());
    let primary = PointerButton::Primary;
    let view = ui.mount(game(log).tick_rate(100).p(px(10.)).bind(primary, ()))?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    for event in [
        PointerInput::Down(touch(1, 40.), primary),
        PointerInput::Down(touch(2, 80.), primary),
        PointerInput::Move(touch(2, 120.)),
        PointerInput::Move(touch(1, 10.)),
        PointerInput::Up(touch(1, 40.), primary),
    ] {
        ui.dispatch_pointer(view, event)?;
    }
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(2, 300.)))?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    ui.dispatch_pointer(view, PointerInput::Cancel(PointerId(2)))?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;

    let cx = ui.context();
    let frames = &cx.read(log)?.0;
    let tap = frames[0][0];
    assert!(tap.pressed && tap.released);
    assert_eq!(tap.position, tap.start);
    assert_eq!(tap.max_distance(), px(30.));
    let drag = frames[0][1];
    assert_eq!(drag.id, PointerId(2));
    assert_eq!(drag.previous.x, px(70.));
    assert_eq!(drag.position.x, px(110.));
    assert_eq!(frames[1].len(), 1);
    assert!(!frames[1][0].pressed);
    assert_eq!(frames[1][0].previous, drag.position);
    let outside = frames[2][0];
    assert_eq!(outside.position.x, px(290.));
    let camera = Camera2D::fit(px(70.), px(70.)).zoom(2.);
    assert_eq!(outside.world_position(camera), None);
    assert_eq!(
        outside.world_position_unclipped(camera),
        Some(Origin {
            x: px(80.),
            y: px(25.)
        })
    );
    assert!(frames[3].is_empty());
    Ok(())
}

#[test]
fn drag_stick_and_tap_navigation_keep_their_touch_independent_of_jump() -> Result<()> {
    use solor::pointer::PointerInput::{Cancel, Down, Move, Up};
    use solor_game::{DragStick, GameGesture};

    #[derive(Default, Clone, Copy)]
    struct Steering {
        movement: [f32; 2],
        stick: Option<DragStick>,
        taps: usize,
        jump: f32,
    }

    impl Game for Steering {
        type Action = Action;
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.movement = cx.input.vector(Action::Steer);
            self.stick = cx.input.drag_stick(Action::Steer);
            self.jump = cx.input.strength(Action::Jump);
            if let Some(GameGesture::Tap(_)) = cx.input.gesture(Action::Steer, px(5.)) {
                self.taps += 1;
            }
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let world = ui.context().signal(Steering::default());
    let primary = PointerButton::Primary;
    let view = ui.mount(
        game(world)
            .tick_rate(100)
            .bind_touches([Action::Steer, Action::Jump])
            .drag_stick(Action::Steer, px(5.), px(45.)),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let mut time = 0;
    let mut step = |events: &[PointerInput]| -> Result<Steering> {
        for &event in events {
            ui.dispatch_pointer(view, event)?;
        }
        time += 10;
        ui.dispatch_frame(view, Duration::from_millis(time))?;
        Ok(*ui.context().read(world)?)
    };

    let tap = step(&[Down(touch(1, 30.), primary), Up(touch(1, 34.), primary)])?;
    assert_eq!(tap.taps, 1);
    let start = touch(2, 60.);
    let dead = step(&[Down(start, primary), Move(touch(2, 65.))])?;
    assert_eq!(dead.movement, [0.; 2]);
    assert!(dead.stick.is_none());
    let mut diagonal = touch(2, 75.);
    diagonal.position.y += px(20.);
    let half = step(&[Move(diagonal)])?;
    assert_eq!(half.movement, [0.3, 0.4]);
    assert_eq!(half.stick.unwrap().center, start.position);
    let full = step(&[Move(touch(2, 300.))])?;
    assert_eq!(full.movement, [1., 0.]);
    assert_eq!(full.stick.unwrap().knob().x, px(105.));
    let centered = step(&[Move(start)])?;
    assert_eq!(centered.stick.unwrap().knob(), start.position);
    let end = step(&[Up(start, primary)])?;
    assert_eq!(end.taps, 1);
    assert!(end.stick.is_none());
    let second = touch(9, 180.);
    let both = step(&[
        Down(start, primary),
        Move(diagonal),
        Down(second, primary),
        Move(touch(9, 35.)),
    ])?;
    assert_eq!(both.movement, half.movement);
    assert_eq!(both.jump, 1.);
    let jumping = step(&[Up(diagonal, primary), Move(touch(9, 90.))])?;
    assert!(jumping.stick.is_none());
    assert_eq!(jumping.movement, [0.; 2]);
    assert_eq!(jumping.jump, 1.);
    let next = touch(42, 60.);
    let steering = step(&[Down(next, primary), Move(touch(42, 85.)), Cancel(second.id)])?;
    assert_eq!(steering.movement, [0.5, 0.]);
    assert_eq!(steering.jump, 0.);
    let cancelled = step(&[Cancel(next.id)])?;
    assert_eq!(cancelled.taps, 1);
    assert_eq!(cancelled.movement, [0.; 2]);
    assert!(cancelled.stick.is_none());
    Ok(())
}

#[test]
fn gesture_preserves_drag_start_and_stops_scaling_at_the_first_lift() -> Result<()> {
    use solor::pointer::PointerInput::{Down, Move, Up};
    use solor_game::GameGesture::{self, PanZoom, Tap};

    #[derive(Default)]
    struct Map(Option<GameGesture>);
    impl Game for Map {
        type Action = ();
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.0 = cx.input.gesture((), px(5.));
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let map = ui.context().signal(Map::default());
    let button = PointerButton::Primary;
    let view = ui.mount(game(map).tick_rate(100).bind(button, ()))?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let point = |x| Origin {
        x: px(x),
        y: px(40.),
    };
    let finger = |id, x| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: point(x),
        modifiers: Default::default(),
    };
    let mut time = 0;
    let mut step = |events: &[PointerInput]| -> Result<Option<GameGesture>> {
        for &event in events {
            ui.dispatch_pointer(view, event)?;
        }
        time += 10;
        ui.dispatch_frame(view, Duration::from_millis(time))?;
        Ok(ui.context().read(map)?.0)
    };
    let pan = |from, to, scale| {
        Some(PanZoom {
            from: point(from),
            to: point(to),
            scale,
        })
    };

    assert_eq!(
        step(&[Down(finger(1, 40.), button), Move(finger(1, 43.))])?,
        None
    );
    assert_eq!(step(&[Move(finger(1, 50.))])?, pan(40., 50., 1.));
    assert_eq!(
        step(&[
            Down(finger(2, 90.), button),
            Move(finger(2, 130.)),
            Up(finger(1, 50.), button),
            Move(finger(2, 140.)),
        ])?,
        pan(70., 100., 2.)
    );
    assert_eq!(step(&[Up(finger(2, 142.), button)])?, pan(140., 142., 1.));
    assert_eq!(
        step(&[
            Down(finger(1, 20.), button),
            Down(finger(2, 80.), button),
            Up(finger(1, 50.), button),
            Up(finger(2, 80.), button),
        ])?,
        pan(50., 65., 0.5)
    );
    assert_eq!(step(&[])?, None);
    let tap = step(&[Down(finger(1, 90.), button), Up(finger(1, 93.), button)])?;
    assert!(matches!(tap, Some(Tap(p)) if p.position == point(93.)));
    Ok(())
}

#[test]
fn scroll_routes_bound_axes_once_per_step_and_passes_the_rest_to_the_parent() -> Result<()> {
    use solor::{ScrollAxis, pointer::ScrollDelta};

    #[derive(Default)]
    struct Chart(Vec<Option<(Origin, ScrollDelta)>>);
    impl Game for Chart {
        type Action = ();
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.0.push(
                cx.input
                    .scroll(())
                    .map(|s| (s.pointer.content_position(), s.delta)),
            );
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let chart = ui.context().signal(Chart::default());
    let parent = ui.context().signal(Vec::new());
    let running = ui.context().signal(true);
    let visible = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div()
            .on_scroll(move |event, cx| cx.update_in_place(parent, |log| log.push(event.delta)))
            .child(
                game(chart)
                    .w_full()
                    .h_full()
                    .p(px(10.))
                    .running(running)
                    .visible_when(visible)
                    .tick_rate(100)
                    .bind_scroll(ScrollAxis::Vertical, ()),
            )
    }))?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let delta = |x, y| ScrollDelta { x: px(x), y: px(y) };
    let wheel = |x, d| {
        PointerInput::Scroll(
            PointerSample {
                id: PointerId(1),
                kind: PointerKind::Mouse,
                position: Origin {
                    x: px(x),
                    y: px(40.),
                },
                modifiers: Default::default(),
            },
            d,
        )
    };
    ui.dispatch_pointer(view, wheel(30., delta(4., -3.25)))?;
    ui.dispatch_frame(view, Duration::from_millis(5))?;
    ui.dispatch_frame(view, Duration::from_millis(5))?;
    ui.dispatch_pointer(view, wheel(50., delta(0., 1.5)))?;
    ui.dispatch_pointer(view, wheel(90., delta(6., 0.)))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    ui.dispatch_pointer(view, wheel(60., delta(0., 10.)))?;
    ui.context().set(running, false)?;
    submit(&mut ui, view)?;
    ui.dispatch_pointer(view, wheel(60., delta(1., 3.)))?;
    ui.context().set(running, true)?;
    submit(&mut ui, view)?;
    ui.dispatch_pointer(view, wheel(70., delta(0., 2.)))?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    ui.dispatch_frame(view, Duration::from_millis(110))?;
    ui.set_window_keyboard_focus(view, false)?;
    ui.dispatch_pointer(view, wheel(80., delta(0., 5.)))?;
    ui.set_window_keyboard_focus(view, true)?;
    ui.dispatch_pointer(view, wheel(90., delta(0., -1.)))?;
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.dispatch_frame(view, Duration::from_millis(210))?;

    ui.dispatch_pointer(view, wheel(100., delta(0., 8.)))?;
    ui.context().set(visible, false)?;
    submit(&mut ui, view)?;
    ui.context().set(visible, true)?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::from_millis(300))?;
    ui.dispatch_frame(view, Duration::from_millis(310))?;

    let zoom = |x, y| {
        Some((
            Origin {
                x: px(x),
                y: px(30.),
            },
            delta(0., y),
        ))
    };
    assert_eq!(
        ui.context().read(chart)?.0,
        [zoom(40., -1.75), None, zoom(60., 2.), zoom(80., -1.), None]
    );
    assert_eq!(
        *ui.context().read(parent)?,
        [delta(4., 0.), delta(6., 0.), delta(1., 3.)]
    );
    Ok(())
}

#[test]
fn relative_motion_accumulates_for_one_tick_and_follows_viewport_focus() -> Result<()> {
    use solor::platform::WindowListeners;
    use std::rc::Rc;

    #[derive(Default)]
    struct Motion(Vec<[f64; 2]>);

    impl Game for Motion {
        type Action = ();
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.0.push(cx.input.pointer_delta());
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let left = ui.context().signal(Motion::default());
    let right = ui.context().signal(Motion::default());
    let running = ui.context().signal(true);
    let source = Rc::new(WindowListeners::default());
    let viewport = {
        let source = source.clone();
        move |world: Signal<Motion>| {
            let source = source.clone();
            game(world)
                .running(running)
                .tick_rate(100)
                .track_relative_pointer(move |listener| source.observe(listener))
                .flex_1()
                .h_full()
        }
    };
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(viewport(left).auto_focus())
            .child(viewport(right))
    }))?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    source.notify([1.25, 3.]);
    ui.dispatch_frame(view, Duration::from_millis(5))?;
    source.notify([2., -4.5]);
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    source.notify([99., 99.]);
    ui.dispatch_key(view, &key(Key::Tab, KeyState::Down))?;
    source.notify([-0.5, 1.]);
    ui.dispatch_frame(view, Duration::from_millis(30))?;

    assert_eq!(ui.context().read(left)?.0, [[3.25, -1.5], [0.; 2], [0.; 2]]);
    assert_eq!(ui.context().read(right)?.0, [[0.; 2], [0.; 2], [-0.5, 1.]]);

    source.notify([10., 20.]);
    ui.set_window_keyboard_focus(view, false)?;
    source.notify([30., 40.]);
    ui.set_window_keyboard_focus(view, true)?;
    source.notify([-1., 2.]);
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    ui.dispatch_frame(view, Duration::from_millis(110))?;
    assert_eq!(ui.context().read(right)?.0.last(), Some(&[-1., 2.]));

    source.notify([10., 20.]);
    ui.context().set(running, false)?;
    submit(&mut ui, view)?;
    source.notify([30., 40.]);
    ui.context().set(running, true)?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    ui.dispatch_frame(view, Duration::from_millis(210))?;
    assert_eq!(ui.context().read(right)?.0.last(), Some(&[0.; 2]));
    Ok(())
}

#[test]
fn movement_keeps_unit_speed_when_bindings_overlap_or_cancel() -> Result<()> {
    #[derive(Default)]
    struct Direction([f32; 2]);

    impl Game for Direction {
        type Action = Key;
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.0 = cx.input.vector(Key::Space);
            assert_eq!(self.0, cx.input.direction(Key::A, Key::D, Key::W, Key::S));
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let world = ui.context().signal(Direction::default());
    let view = ui.mount(
        game(world)
            .auto_focus()
            .tick_rate(100)
            .bind_vector(bindings::WASD, Key::Space)
            .bind_vector(bindings::PHYSICAL_WASD, Key::Space)
            .bind_vector(bindings::ARROWS, Key::Space)
            .bind(Key::A, Key::A)
            .bind(Key::D, Key::D)
            .bind(Key::W, Key::W)
            .bind(PhysicalKey::KeyW, Key::W)
            .bind(Key::ArrowUp, Key::W)
            .bind(Key::S, Key::S),
    )?;
    submit(&mut ui, view)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    for k in [Key::W, Key::ArrowUp, Key::D] {
        ui.dispatch_key(view, &key(k, KeyState::Down))?;
    }
    ui.dispatch_frame(view, Duration::from_millis(10))?;
    let [x, y] = ui.context().read(world)?.0;
    assert!(x > 0. && y == -x && (x.hypot(y) - 1.).abs() <= f32::EPSILON);

    ui.dispatch_key(view, &key(Key::W, KeyState::Up))?;
    ui.dispatch_key(view, &key(Key::A, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    assert_eq!(ui.context().read(world)?.0, [0., -1.]);
    ui.dispatch_key(view, &key(Key::S, KeyState::Down))?;
    ui.dispatch_frame(view, Duration::from_millis(30))?;
    assert_eq!(ui.context().read(world)?.0, [0., 0.]);
    for k in [Key::ArrowUp, Key::S, Key::D, Key::A] {
        ui.dispatch_key(view, &key(k, KeyState::Up))?;
    }
    ui.dispatch_key(
        view,
        &KeyEvent {
            physical_key: PhysicalKey::KeyW,
            ..KeyEvent::new(Key::Z, KeyState::Down)
        },
    )?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;
    assert_eq!(ui.context().read(world)?.0, [0., -1.]);
    Ok(())
}
