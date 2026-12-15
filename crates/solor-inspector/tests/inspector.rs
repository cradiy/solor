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
use solor_inspector::{
    DetachedInspectorSession, InspectorController, InspectorDock, InspectorHost,
    InspectorLogBuffer, InspectorLogLevel, InspectorTab,
};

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

fn collect_draws(
    draws: &[solor::Draw],
    texts: &mut Vec<(solor::layout::Origin, solor::layout::Size, String)>,
    fills: &mut Vec<(solor::layout::Origin, solor::layout::Size)>,
) {
    for d in draws {
        match d {
            solor::Draw::Text {
                origin,
                size,
                paragraph,
                ..
            } => {
                texts.push((*origin, *size, paragraph.text.to_string()));
            }
            solor::Draw::Fill { origin, size, .. } => {
                fills.push((*origin, *size));
            }
            solor::Draw::Group { draws, .. } => collect_draws(draws, texts, fills),
            _ => {}
        }
    }
}

#[test]
fn inspector_panel_stretches_full_width_and_renders_elements_tree_rows() -> Result<()> {
    let mut ui = Ui::new();
    let ctrl_sig = ui.context().signal(None::<InspectorController>);

    let view = ui.mount(component(move |_| {
        InspectorHost::new(
            div()
                .w_full()
                .h_full()
                .p(px(16.0))
                .debug_name("LayoutRoot")
                .child(
                    div()
                        .debug_name("HeroCard")
                        .w(px(180.0))
                        .h(px(44.0))
                        .bg(rgb(0x1d4ed8))
                        .child(text("Hero")),
                ),
        )
        .default_open(true)
        .on_controller(move |ctrl, cx| cx.set(ctrl_sig, Some(ctrl)))
    }))?;

    let rendered = frame(&mut ui, view, 960.0, 680.0)?;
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
    let hero_id = snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("HeroCard"))
        .expect("HeroCard node")
        .id;

    // Select HeroCard so breadcrumb and Details panel populate.
    {
        let mut cx = ui.context();
        ctrl.select(&mut cx, Some(hero_id))?;
    }
    let rendered_selected = frame(&mut ui, view, 960.0, 680.0)?;
    drop(rendered);

    let mut texts = Vec::new();
    let mut fills = Vec::new();
    collect_draws(rendered_selected.draws(), &mut texts, &mut fills);

    // Panel is docked right at 540px -> starts at x = 960 - 540 = 420px.
    // 1. Elements tree rows MUST actually materialize and render inside the panel with non-zero width!
    let hero_tree_row = texts.iter().find(|(o, s, t)| {
        o.x.get() >= 420.0
            && o.y.get() >= 60.0
            && o.y.get() < 340.0
            && s.width.get() > 1.0
            && t.contains("\"HeroCard\"")
    });
    assert!(
        hero_tree_row.is_some(),
        "Elements tree must render visible HeroCard row inside the panel, got panel texts: {:?}",
        texts
            .iter()
            .filter(|(o, _, _)| o.x.get() >= 420.0)
            .map(|(o, s, t)| (o.x.get(), o.y.get(), s.width.get(), t.as_str()))
            .collect::<Vec<_>>()
    );

    // 2. Breadcrumb bar, Details tab bar, and bottom Status footer bar must span full 540px width
    //    (not collapse to ~260px intrinsic width) and remain inside viewport height 680px.
    let full_width_bars: Vec<_> = fills
        .iter()
        .filter(|(o, s)| {
            (o.x.get() - 420.0).abs() < 1.0
                && (s.width.get() - 540.0).abs() < 1.0
                && (s.height.get() - 24.0).abs() < 4.0
        })
        .collect();
    assert!(
        full_width_bars.len() >= 3,
        "Expected full-width 540px breadcrumb, details tab bar, and status footer, found: {full_width_bars:?}"
    );
    let footer_bar = fills.iter().find(|(o, s)| {
        (o.x.get() - 420.0).abs() < 1.0
            && (s.width.get() - 540.0).abs() < 1.0
            && (o.y.get() - (680.0 - 23.0)).abs() < 1.5
    });
    assert!(
        footer_bar.is_some(),
        "Status footer must be pinned at bottom of 680px viewport with full 540px width"
    );

    // 3. Rich Styles editor (default tab) renders collapsible groups like Box & Size.
    assert!(
        texts
            .iter()
            .any(|(o, _, t)| o.x.get() >= 420.0 && t == "Box & Size"),
        "Rich Styles editor must render Box & Size section"
    );

    // 4. Switch to Bottom dock and verify status footer spans full 960px width.
    {
        let mut cx = ui.context();
        ctrl.set_dock(&mut cx, InspectorDock::Bottom)?;
    }
    let bottom_frame = frame(&mut ui, view, 960.0, 680.0)?;
    texts.clear();
    fills.clear();
    collect_draws(bottom_frame.draws(), &mut texts, &mut fills);
    let bottom_footer = fills.iter().find(|(o, s)| {
        o.x.get().abs() < 1.0
            && (s.width.get() - 960.0).abs() < 1.0
            && (o.y.get() - (680.0 - 23.0)).abs() < 1.5
    });
    assert!(
        bottom_footer.is_some(),
        "Bottom-docked status footer must span full 960px viewport width"
    );

    Ok(())
}

#[test]
fn signals_and_console_tabs_render_diagnostics_and_enforce_bounded_logs() -> Result<()> {
    let mut ui = Ui::new();
    let ctrl_sig = ui.context().signal(None::<InspectorController>);
    let counter = ui.context().signal(0_u32);
    let action_hits = ui.context().signal(0_u32);
    let log_buf = InspectorLogBuffer::with_capacity(4);

    let view = ui.mount(component(move |cx| {
        let count_text = cx
            .derived(move |r| {
                Ok(solor::SharedString::from(format!(
                    "Count: {}",
                    r.read(counter)?
                )))
            })
            .expect("count text");
        let buf = log_buf.clone();
        InspectorHost::new(
            div()
                .w_full()
                .h_full()
                .p(px(16.0))
                .debug_name("CounterApp")
                .child(text(count_text)),
        )
        .default_open(true)
        .log_buffer(buf)
        .quick_action("Bump", move |cx| {
            let next = *cx.read(action_hits)? + 1;
            cx.set(action_hits, next)
        })
        .on_controller(move |ctrl, cx| cx.set(ctrl_sig, Some(ctrl)))
    }))?;

    frame(&mut ui, view, 960.0, 640.0)?;
    let ctrl = ui
        .context()
        .read(ctrl_sig)?
        .clone()
        .expect("controller registered");

    // Mutate app signal and switch to Signals tab.
    {
        let mut cx = ui.context();
        cx.set(counter, 7)?;
        ctrl.set_tab(&mut cx, InspectorTab::Signals)?;
    }
    let sig_frame = frame(&mut ui, view, 960.0, 640.0)?;
    let mut texts = Vec::new();
    let mut fills = Vec::new();
    collect_draws(sig_frame.draws(), &mut texts, &mut fills);

    // Signals tab must render the u32 counter signal inside the right-docked panel (x >= 420).
    let has_u32_row = texts.iter().any(|(o, s, t)| {
        o.x.get() >= 420.0 && o.y.get() >= 70.0 && s.width.get() > 1.0 && t == "u32"
    });
    assert!(
        has_u32_row,
        "Signals tab must render u32 counter signal row, got panel texts: {:?}",
        texts
            .iter()
            .filter(|(o, _, _)| o.x.get() >= 420.0)
            .map(|(_, _, t)| t.as_str())
            .collect::<Vec<_>>()
    );

    // Push 6 logs into capacity-4 buffer -> oldest 2 evicted, newest 4 retained.
    {
        let mut cx = ui.context();
        for i in 1..=6 {
            ctrl.log(
                &mut cx,
                if i == 6 {
                    InspectorLogLevel::Error
                } else {
                    InspectorLogLevel::Info
                },
                "app::test",
                format!("LogEntry-{i}"),
            )?;
        }
        ctrl.set_tab(&mut cx, InspectorTab::Console)?;
    }
    let entries = ctrl.log_buffer().entries();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].message.as_ref(), "LogEntry-3");
    assert_eq!(entries[3].message.as_ref(), "LogEntry-6");

    let console_frame = frame(&mut ui, view, 960.0, 640.0)?;
    texts.clear();
    fills.clear();
    collect_draws(console_frame.draws(), &mut texts, &mut fills);
    assert!(
        texts
            .iter()
            .any(|(o, s, t)| o.x.get() >= 420.0 && s.width.get() > 1.0 && t == "LogEntry-6"),
        "Console tab must render recent log entries"
    );
    assert!(
        texts
            .iter()
            .any(|(o, s, t)| o.x.get() >= 420.0 && s.width.get() > 1.0 && t == "Bump"),
        "Console tab must render app-registered quick action buttons"
    );

    // Clear logs empties buffer cleanly.
    {
        let mut cx = ui.context();
        ctrl.clear_logs(&mut cx)?;
    }
    assert!(ctrl.log_buffer().is_empty());

    Ok(())
}

#[test]
fn detached_window_syncs_selection_overrides_and_redock_across_two_uis() -> Result<()> {
    let mut host_ui = Ui::new();
    let host_ctrl_sig = host_ui.context().signal(None::<InspectorController>);
    let session_slot: std::rc::Rc<std::cell::RefCell<Option<DetachedInspectorSession>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let capture_slot = std::rc::Rc::clone(&session_slot);

    let host_view = host_ui.mount(component(move |_| {
        let capture = std::rc::Rc::clone(&capture_slot);
        InspectorHost::new(
            div()
                .w_full()
                .h_full()
                .p(px(16.0))
                .debug_name("DetachedHostApp")
                .child(
                    div()
                        .debug_name("TargetCard")
                        .w(px(140.0))
                        .h(px(40.0))
                        .bg(rgb(0x2563eb))
                        .child(text("Card")),
                ),
        )
        .default_open(true)
        .on_detach(move |session, _| {
            *capture.borrow_mut() = Some(session);
            Ok(())
        })
        .on_controller(move |ctrl, cx| cx.set(host_ctrl_sig, Some(ctrl)))
    }))?;

    let waker = std::task::Waker::noop();

    // Initially docked right at 540px -> app viewport width is 960 - 540 - 4 = 416px.
    frame(&mut host_ui, host_view, 960.0, 640.0)?;
    let host_ctrl = host_ui
        .context()
        .read(host_ctrl_sig)?
        .clone()
        .expect("host controller");
    let docked_snap = host_ui
        .context()
        .read(host_ctrl.snapshot_signal())?
        .clone()
        .expect("docked snapshot");
    let app_docked = docked_snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("DetachedHostApp"))
        .expect("DetachedHostApp");
    assert!(app_docked.bounds.width < 500.0);
    let card_id = docked_snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("TargetCard"))
        .expect("TargetCard")
        .id;

    // Trigger detach -> host releases full 960px viewport width while keeping inspector active!
    {
        let mut cx = host_ui.context();
        assert!(host_ctrl.detach(&mut cx)?);
    }
    frame(&mut host_ui, host_view, 960.0, 640.0)?;
    host_ui.poll_tasks(waker)?;
    assert!(*host_ui.context().read(host_ctrl.detached_signal())?);

    let detached_host_snap = host_ui
        .context()
        .read(host_ctrl.snapshot_signal())?
        .clone()
        .expect("snapshot still updates while detached");
    let app_full = detached_host_snap
        .nodes
        .iter()
        .find(|n| n.debug_name.as_deref() == Some("DetachedHostApp"))
        .expect("DetachedHostApp");
    assert!((app_full.bounds.width - 960.0).abs() < 1.0);

    // Mount DetachedInspectorView in a completely separate second Ui (simulating second OS window).
    let session = session_slot
        .borrow_mut()
        .take()
        .expect("detach session captured");
    let mut detached_ui = Ui::new();
    let detached_ctrl_sig = detached_ui.context().signal(None::<InspectorController>);
    let detached_view = detached_ui.mount(
        session
            .clone()
            .into_view()
            .on_controller(move |ctrl, cx| cx.set(detached_ctrl_sig, Some(ctrl))),
    )?;

    let det_frame = frame(&mut detached_ui, detached_view, 560.0, 720.0)?;
    detached_ui.poll_tasks(waker)?;
    let mut texts = Vec::new();
    let mut fills = Vec::new();
    collect_draws(det_frame.draws(), &mut texts, &mut fills);
    assert!(
        texts.iter().any(|(_, _, t)| t.contains("\"TargetCard\"")),
        "Detached inspector window must render synced Elements tree from host"
    );
    assert!(
        texts.iter().any(|(_, _, t)| t == "Dock"),
        "Detached inspector window must show Dock button in top bar"
    );

    // Edit selection & live width override inside the detached window -> syncs back to host!
    let detached_ctrl = detached_ui
        .context()
        .read(detached_ctrl_sig)?
        .clone()
        .expect("detached controller");
    {
        let mut cx = detached_ui.context();
        detached_ctrl.select(&mut cx, Some(card_id))?;
        detached_ctrl.edit_override(&mut cx, card_id, |ov| {
            ov.width = Some(px(260.0).into());
        })?;
    }
    frame(&mut detached_ui, detached_view, 560.0, 720.0)?;
    detached_ui.poll_tasks(waker)?;

    // Host polls inbound task and applies the override!
    host_ui.poll_tasks(waker)?;
    frame(&mut host_ui, host_view, 960.0, 640.0)?;
    assert_eq!(
        *host_ui.context().read(host_ctrl.selected_signal())?,
        Some(card_id)
    );
    let host_after_edit = host_ui
        .context()
        .read(host_ctrl.snapshot_signal())?
        .clone()
        .expect("host snapshot after detached edit");
    let card_after = host_after_edit.get(card_id).expect("TargetCard");
    assert!((card_after.bounds.width - 260.0).abs() < 0.5);

    // Click Dock (redock) from detached window -> host re-docks panel and preserves selection + override!
    {
        let mut cx = detached_ui.context();
        detached_ctrl.redock(&mut cx)?;
    }
    frame(&mut detached_ui, detached_view, 560.0, 720.0)?;
    host_ui.poll_tasks(waker)?;
    frame(&mut host_ui, host_view, 960.0, 640.0)?;
    assert!(*host_ui.context().read(host_ctrl.open_signal())?);
    assert!(!*host_ui.context().read(host_ctrl.detached_signal())?);
    assert_eq!(
        *host_ui.context().read(host_ctrl.selected_signal())?,
        Some(card_id)
    );
    assert!(!session.is_active());

    Ok(())
}
