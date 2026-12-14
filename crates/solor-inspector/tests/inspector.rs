//! End-to-end integration tests for `solor-inspector` M1 DevTools UI.
use anyhow::Result;
use solor::{
    Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::Role,
    text,
};
use solor_inspector::{InspectorController, InspectorDock, InspectorHost};

fn mouse(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers,
    }
}

fn frame(ui: &mut Ui, view: ViewId, w: f32, h: f32) -> Result<solor::ViewFrame> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(w),
            height: px(h),
        },
    )?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.pointer_frame().clone())?;
    Ok(frame)
}

#[test]
fn f12_toggles_inspector_and_ctrl_shift_c_picks_element_with_box_model_highlight() -> Result<()> {
    let mut ui = Ui::new();
    let ctrl_sig = ui.context().signal(None::<InspectorController>);

    let view = ui.mount(component(move |_| {
        InspectorHost::new(
            div()
                .w_full()
                .h_full()
                .p(px(20.0))
                .gap(px(12.0))
                .debug_name("DemoApp")
                .child(
                    div()
                        .debug_name("ActionBtn")
                        .w(px(160.0))
                        .h(px(40.0))
                        .p(px(8.0))
                        .border(px(1.0))
                        .border_color(rgb(0x475569))
                        .bg(rgb(0x2563eb))
                        .role(Role::Button)
                        .label("Launch")
                        .child(text("Launch")),
                ),
        )
        .on_controller(move |ctrl, cx| cx.set(ctrl_sig, Some(ctrl)))
    }))?;

    // Closed by default: zero snapshot work.
    frame(&mut ui, view, 960.0, 600.0)?;
    let ctrl = ui
        .context()
        .read(ctrl_sig)?
        .clone()
        .expect("controller registered");
    assert!(!*ui.context().read(ctrl.open_signal())?);
    assert!(ui.context().read(ctrl.snapshot_signal())?.is_none());

    // Press F12 -> opens inspector and populates snapshot (excluding inspector chrome).
    assert!(ui.dispatch_key(view, &key_down(Key::F12, Modifiers::default()))?);
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(*ui.context().read(ctrl.open_signal())?);
    let snap = ui
        .context()
        .read(ctrl.snapshot_signal())?
        .clone()
        .expect("snapshot available once open");
    assert!(
        snap.nodes
            .iter()
            .any(|n| n.debug_name.as_deref() == Some("ActionBtn"))
    );
    // Inspector chrome buttons ("Elements", "Pick") must not leak into the app snapshot.
    assert!(
        snap.nodes
            .iter()
            .all(|n| n.text_preview.as_deref() != Some("Elements"))
    );

    let btn = snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("ActionBtn"))
        .expect("ActionBtn node");
    let target_x = btn.bounds.x + btn.bounds.width - 4.0;
    let target_y = btn.bounds.y + btn.bounds.height * 0.5;

    // Press Ctrl+Shift+C -> activates Pick Element mode.
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        alt: false,
        meta: false,
    };
    assert!(ui.dispatch_key(view, &key_down(Key::Character('c'), ctrl_shift))?);
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(*ui.context().read(ctrl.picking_signal())?);

    // Move mouse over ActionBtn padding area -> live highlight picks ActionBtn.
    ui.dispatch_pointer(view, Move(mouse(target_x, target_y)))?;
    let highlighted_frame = frame(&mut ui, view, 960.0, 600.0)?;
    assert!(!highlighted_frame.draws().is_empty());

    // Click -> selects ActionBtn and exits Pick Element mode.
    ui.dispatch_pointer(view, Down(mouse(target_x, target_y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse(target_x, target_y), Primary))?;
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(!*ui.context().read(ctrl.picking_signal())?);
    assert_eq!(*ui.context().read(ctrl.selected_signal())?, Some(btn.id));

    // Switch dock to Bottom and render cleanly.
    {
        let mut cx = ui.context();
        ctrl.set_dock(&mut cx, InspectorDock::Bottom)?;
    }
    frame(&mut ui, view, 960.0, 600.0)?;

    // Ctrl+Shift+C followed by Escape cancels Pick mode without closing the inspector.
    assert!(ui.dispatch_key(view, &key_down(Key::Character('c'), ctrl_shift))?);
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(*ui.context().read(ctrl.picking_signal())?);
    assert!(ui.dispatch_key(view, &key_down(Key::Escape, Modifiers::default()))?);
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(!*ui.context().read(ctrl.picking_signal())?);
    assert!(*ui.context().read(ctrl.open_signal())?);

    // Press Ctrl+Shift+I -> closes inspector and clears snapshot.
    assert!(ui.dispatch_key(view, &key_down(Key::Character('i'), ctrl_shift))?);
    frame(&mut ui, view, 960.0, 600.0)?;
    assert!(!*ui.context().read(ctrl.open_signal())?);
    assert!(ui.context().read(ctrl.snapshot_signal())?.is_none());

    Ok(())
}

#[test]
fn live_styles_and_flash_overlays_apply_and_restore_on_close() -> Result<()> {
    let mut ui = Ui::new();
    let ctrl_sig = ui.context().signal(None::<InspectorController>);

    let view = ui.mount(component(move |_| {
        InspectorHost::new(
            div().w_full().h_full().p(px(16.0)).child(
                div()
                    .debug_name("SampleCard")
                    .w(px(120.0))
                    .h(px(48.0))
                    .bg(rgb(0x1d4ed8))
                    .child(text("Card")),
            ),
        )
        .default_open(true)
        .on_controller(move |ctrl, cx| cx.set(ctrl_sig, Some(ctrl)))
    }))?;

    frame(&mut ui, view, 960.0, 600.0)?;
    let ctrl = ui
        .context()
        .read(ctrl_sig)?
        .clone()
        .expect("controller registered");
    let snap = ui
        .context()
        .read(ctrl.snapshot_signal())?
        .clone()
        .expect("snapshot");
    let card_id = snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("SampleCard"))
        .expect("SampleCard")
        .id;

    // Enable Layout and Paint flash overlays and apply a live width + color override.
    {
        let mut cx = ui.context();
        ctrl.set_flash_layout(&mut cx, true)?;
        ctrl.set_flash_paint(&mut cx, true)?;
        ctrl.edit_override(&mut cx, card_id, |ov| {
            ov.width = Some(px(220.0).into());
            ov.background = Some(Some(rgb(0xef4444)));
        })?;
    }
    let flashed_frame = frame(&mut ui, view, 960.0, 600.0)?;
    assert!(!flashed_frame.draws().is_empty());

    let updated = ui
        .context()
        .read(ctrl.snapshot_signal())?
        .clone()
        .expect("updated snapshot");
    let card = updated.get(card_id).expect("SampleCard");
    assert!((card.bounds.width - 220.0).abs() < 0.2);
    assert_eq!(card.style.background_color, Some(rgb(0xef4444)));

    // Closing the inspector automatically restores the node back to 120px and original blue fill.
    {
        let mut cx = ui.context();
        ctrl.close(&mut cx)?;
    }
    frame(&mut ui, view, 960.0, 600.0)?;
    let after_close = ui.inspect_view(view)?;
    let restored = after_close.get(card_id).expect("SampleCard after close");
    assert!((restored.bounds.width - 120.0).abs() < 0.2);
    assert_eq!(restored.style.background_color, Some(rgb(0x1d4ed8)));

    Ok(())
}
