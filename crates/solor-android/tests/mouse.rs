//! Android MotionEvent delivery through the shared pointer input model.

#[path = "../src/cursor.rs"]
mod cursor;
#[path = "../src/mouse.rs"]
mod mouse;

use cursor::PointerIcon;
use mouse::{Action, CURSOR, Mouse};
use solor::{
    ResizeEdge, Ui, component, div,
    layout::{Origin, Size},
    pointer::{Modifiers, PointerButton, PointerInput, PointerKind, ScrollDelta},
    px,
    style::{Cursor, Styled},
};

#[test]
fn android_button_actions_do_not_duplicate_clicks_or_release_other_buttons() {
    let mut mouse = Mouse::default();
    let mut events = Vec::new();
    for (action, buttons) in [(0, 1), (11, 1), (11, 3), (2, 3), (12, 1), (12, 0), (1, 0)] {
        let action = Action::from_android(action, buttons, ScrollDelta::default()).unwrap();
        mouse
            .input(
                1,
                action,
                Origin::default(),
                Modifiers::default(),
                |event| {
                    events.push(event);
                    Ok(())
                },
            )
            .unwrap();
    }
    let [
        PointerInput::Down(primary, PointerButton::Primary),
        PointerInput::Down(secondary, PointerButton::Secondary),
        PointerInput::Move(drag),
        PointerInput::Up(release_secondary, PointerButton::Secondary),
        PointerInput::Up(release_primary, PointerButton::Primary),
    ] = events.as_slice()
    else {
        panic!("unexpected pointer events: {events:?}");
    };
    assert_eq!(primary.kind, PointerKind::Mouse);
    assert_eq!(primary, secondary);
    assert_eq!(primary, drag);
    assert_eq!(primary, release_secondary);
    assert_eq!(primary, release_primary);
}

#[test]
fn leaving_preserves_capture_and_replacing_a_device_cancels_it() {
    let mut mouse = Mouse::default();
    let mut events = Vec::new();
    for (device, action) in [
        (1, Action::Buttons(1)),
        (1, Action::Leave),
        (2, Action::Move),
        (1, Action::Cancel),
    ] {
        mouse
            .input(
                device,
                action,
                Origin::default(),
                Modifiers::default(),
                |event| {
                    events.push(event);
                    Ok(())
                },
            )
            .unwrap();
    }
    let [
        PointerInput::Down(pressed, _),
        PointerInput::Leave(left),
        PointerInput::Cancel(cancelled),
        PointerInput::Move(moved),
    ] = events.as_slice()
    else {
        panic!("unexpected pointer events: {events:?}");
    };
    assert_eq!(*left, pressed.id);
    assert_eq!(*cancelled, pressed.id);
    assert_eq!(mouse.cancel(), Some(PointerInput::Cancel(moved.id)));
    assert_eq!(mouse.cancel(), None);
}

#[test]
fn scroll_keeps_both_axes_and_modifier_state() {
    let mut mouse = Mouse::default();
    let position = Origin {
        x: px(13.0),
        y: px(20.0),
    };
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let delta = ScrollDelta {
        x: px(-14.5),
        y: px(32.0),
    };
    let mut events = Vec::new();
    for delta in [ScrollDelta::default(), delta] {
        let action = Action::from_android(8, 0, delta).unwrap();
        mouse
            .input(1, action, position, modifiers, |event| {
                events.push(event);
                Ok(())
            })
            .unwrap();
    }
    let [PointerInput::Scroll(sample, scrolled)] = events.as_slice() else {
        panic!("unexpected pointer events: {events:?}");
    };
    assert_eq!(*scrolled, delta);
    assert_eq!(sample.position, position);
    assert_eq!(sample.modifiers, modifiers);
}

#[test]
fn native_cursor_follows_accepted_styles_and_resets_on_leave() -> anyhow::Result<()> {
    let mut ui = Ui::new();
    let style = ui.context().signal(Cursor::None);
    let view = ui.mount(component(move |_| div().size(px(40.0)).cursor(style)))?;
    let size = Size {
        width: px(40.0),
        height: px(40.0),
    };
    ui.layout(view, size)?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)?;

    let mut mouse = Mouse::default();
    let position = Origin {
        x: px(10.0),
        y: px(10.0),
    };
    mouse.input(1, Action::Move, position, Modifiers::default(), |event| {
        ui.dispatch_pointer(view, event).map(|_| ())
    })?;
    assert!(mouse.hovered());

    let mut icon = PointerIcon::default();
    let mut applied = Vec::new();
    let mut apply = |value| {
        applied.push(value);
        Ok::<_, anyhow::Error>(())
    };
    icon.sync(ui.pointer_cursor(view, CURSOR), &mut apply)?;

    ui.context()
        .set(style, Cursor::Resize(ResizeEdge::TopRight))?;
    ui.flush()?;
    ui.layout(view, size)?;
    let frame = ui.prepare_pointer_frame(view)?;
    icon.sync(ui.pointer_cursor(view, CURSOR), &mut apply)?;
    ui.accept_pointer_frame(frame)?;
    icon.sync(ui.pointer_cursor(view, CURSOR), &mut apply)?;

    mouse.input(1, Action::Leave, position, Modifiers::default(), |event| {
        ui.dispatch_pointer(view, event).map(|_| ())
    })?;
    assert!(!mouse.hovered());
    icon.sync(ui.pointer_cursor(view, CURSOR), &mut apply)?;
    assert_eq!(applied, [0, 1016, 1000]);
    Ok(())
}
