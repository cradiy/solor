//! Integration tests for [`BottomSheet`] detents, safe-area/IME avoidance, nested scroll
//! handoff, velocity/reversal protection, and exit animation lifecycle.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Edges, Styled, Ui, ViewId, component, div,
    keyboard::Modifiers,
    layout::{Origin, Size},
    platform::{SurfaceRect, WindowInsets},
    pointer::{PointerButton::Primary, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    semantics::Role,
    text,
};
use solor_widgets::{BottomSheet, provide_window_insets, sheet_gesture_exclusion};

fn mouse(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn touch(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn present(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<solor::ViewFrame> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let pointer = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(pointer)?;
    ui.record_frame(view)
}

fn sheet_dialog_bounds(ui: &Ui, view: ViewId) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Dialog)
        .and_then(|n| n.bounds))
}

fn button_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

#[test]
fn bottom_sheet_avoids_safe_area_inside_panel_and_lifts_for_ime() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(32.0),
            right: px(8.0),
            bottom: px(28.0),
            left: px(8.0),
        },
        ime: Edges::default(),
        consumed: Edges::default(),
    });

    let view = ui.mount(component(move |_| {
        provide_window_insets(
            insets,
            div().w_full().h_full().child(
                BottomSheet::new(open)
                    .title("Safe sheet")
                    .animation_duration(Duration::ZERO)
                    .content(|_| div().h(px(120.0)).child(text("Body")))
                    .footer(|_| {
                        div()
                            .h(px(36.0))
                            .w(px(80.0))
                            .role(Role::Button)
                            .label("Done")
                            .child(text("Done"))
                    }),
            ),
        )
    }))?;

    present(&mut ui, view, 412.0, 800.0)?;
    let sheet_rect = sheet_dialog_bounds(&ui, view)?.expect("mounted sheet");
    let done_rect = button_bounds(&ui, view, "Done")?.expect("done footer button");

    // Sheet surface reaches all the way to the bottom edge (edge-to-edge behind gesture bar),
    // while the footer button stays clear above the 28px bottom safe area + padding.
    let sheet_bottom = sheet_rect.origin.y.get() + sheet_rect.size.height.get();
    assert!(
        (sheet_bottom - 800.0).abs() <= 1.0,
        "sheet surface should reach bottom edge behind gesture bar: {sheet_rect:?}"
    );
    let done_bottom = done_rect.origin.y.get() + done_rect.size.height.get();
    assert!(
        done_bottom <= 800.0 - 28.0 - 16.0,
        "footer button should clear bottom safe area (28px) + sheet padding: done={done_rect:?}"
    );
    // Horizontal safe areas inset the sheet horizontally.
    assert!(
        sheet_rect.origin.x.get() >= 7.5
            && sheet_rect.origin.x.get() + sheet_rect.size.width.get() <= 404.5,
        "sheet should respect left/right safe area insets: {sheet_rect:?}"
    );

    // Opening the IME lifts the entire sheet above the 260px keyboard without double bottom clearance.
    ui.context().set(
        insets,
        WindowInsets {
            safe_area: Edges {
                top: px(32.0),
                right: px(8.0),
                bottom: px(28.0),
                left: px(8.0),
            },
            ime: Edges {
                top: px(0.0),
                right: px(0.0),
                bottom: px(260.0),
                left: px(0.0),
            },
            consumed: Edges::default(),
        },
    )?;
    present(&mut ui, view, 412.0, 800.0)?;
    let ime_sheet = sheet_dialog_bounds(&ui, view)?.expect("lifted sheet");
    let ime_bottom = ime_sheet.origin.y.get() + ime_sheet.size.height.get();
    assert!(
        (ime_bottom - 540.0).abs() <= 1.0,
        "IME should lift sheet bottom to 800 - 260 = 540: {ime_sheet:?}"
    );
    assert!(
        ime_sheet.size.height.get() < sheet_rect.size.height.get() - 20.0,
        "bottom safe-area spacer should collapse while IME covers the gesture bar: before={:?}, with_ime={:?}",
        sheet_rect.size.height,
        ime_sheet.size.height
    );

    Ok(())
}

#[test]
fn expandable_sheet_fits_content_switches_detents_and_guards_reversal() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            BottomSheet::new(open)
                .title("Expandable")
                .expandable(true)
                .animation_duration(Duration::ZERO)
                .content(|_| {
                    div()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(8.0))
                        .child(sheet_gesture_exclusion(
                            div().w_full().h(px(64.0)).child(text("Protected region")),
                        ))
                        .child(div().w_full().h(px(120.0)).child(text("Main content")))
                }),
        )
    }))?;

    present(&mut ui, view, 420.0, 640.0)?;
    let collapsed = sheet_dialog_bounds(&ui, view)?.expect("collapsed sheet");
    assert!(
        collapsed.size.height.get() >= 200.0 && collapsed.size.height.get() < 460.0,
        "expandable sheet should fit natural content below 72% cap: {collapsed:?}"
    );

    // 1. Touch drag inside sheet_gesture_exclusion does NOT resize the sheet.
    let excl_y = collapsed.origin.y.get() + 96.0;
    ui.dispatch_pointer(view, PointerInput::Down(touch(1, 210.0, excl_y), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(1, 210.0, excl_y - 100.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(touch(1, 210.0, excl_y - 100.0), Primary),
    )?;
    present(&mut ui, view, 420.0, 640.0)?;
    let after_excl = sheet_dialog_bounds(&ui, view)?.expect("still collapsed");
    assert!(
        (after_excl.size.height.get() - collapsed.size.height.get()).abs() <= 1.0,
        "excluded region should not expand sheet: before={collapsed:?}, after={after_excl:?}"
    );

    // 2. Drag upward from handle expands sheet to full viewport height (640px).
    let handle_y = collapsed.origin.y.get() + 18.0;
    ui.dispatch_pointer(view, PointerInput::Down(mouse(2, 210.0, handle_y), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(2, 210.0, handle_y - 110.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(2, 210.0, handle_y - 110.0), Primary),
    )?;
    present(&mut ui, view, 420.0, 640.0)?;
    let expanded = sheet_dialog_bounds(&ui, view)?.expect("expanded sheet");
    assert!(
        (expanded.size.height.get() - 640.0).abs() <= 1.0,
        "dragging upward past detent threshold should expand to full viewport: {expanded:?}"
    );

    // 3. Dragging downward from expanded returns to collapsed detent WITHOUT dismissing.
    ui.dispatch_pointer(view, PointerInput::Down(mouse(3, 210.0, 18.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(3, 210.0, 140.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(mouse(3, 210.0, 140.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    assert!(*ui.context().read(open)?);
    let collapsed_again = sheet_dialog_bounds(&ui, view)?.expect("collapsed again");
    assert!(
        (collapsed_again.size.height.get() - collapsed.size.height.get()).abs() <= 1.0,
        "dragging down from expanded must settle at collapsed detent first: {collapsed_again:?}"
    );

    // 4. Reversing upward after crossing the 72px dismiss threshold cancels dismissal.
    let hy = collapsed_again.origin.y.get() + 18.0;
    ui.dispatch_pointer(view, PointerInput::Down(mouse(4, 210.0, hy), Primary))?;
    std::thread::sleep(Duration::from_millis(10));
    ui.dispatch_pointer(view, PointerInput::Move(mouse(4, 210.0, hy + 120.0)))?;
    std::thread::sleep(Duration::from_millis(12));
    ui.dispatch_pointer(view, PointerInput::Move(mouse(4, 210.0, hy + 88.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(mouse(4, 210.0, hy + 88.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    assert!(
        *ui.context().read(open)?,
        "reversing upward after crossing 72px must keep the sheet open"
    );

    // 5. Straight downward drag past 72px from collapsed dismisses the sheet.
    ui.dispatch_pointer(view, PointerInput::Down(mouse(5, 210.0, hy), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(5, 210.0, hy + 100.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(mouse(5, 210.0, hy + 100.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    assert!(!*ui.context().read(open)?);

    Ok(())
}

#[test]
fn expandable_sheet_coordinates_nested_scroll_handoff_and_drag_to_dismiss_flag() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            BottomSheet::new(open)
                .title("Scrollable sheet")
                .expandable(true)
                .drag_to_dismiss(false)
                .animation_duration(Duration::ZERO)
                .content(|_| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children((0..20).map(|i| {
                            div()
                                .h(px(48.0))
                                .flex_shrink(0.0)
                                .child(text(format!("Row {i}")))
                        }))
                }),
        )
    }))?;

    present(&mut ui, view, 420.0, 640.0)?;
    let collapsed = sheet_dialog_bounds(&ui, view)?.expect("collapsed scrollable sheet");
    // Tall 20-row content must cap at 72% of 640 = 460.8px.
    assert!(
        (collapsed.size.height.get() - 640.0 * 0.72).abs() <= 2.0,
        "tall expandable sheet should cap collapsed detent at 72%: {collapsed:?}"
    );

    // 1. Fast upward flick (> 600px/s within 180ms) while list has room stays in List route
    //    and does NOT expand the sheet.
    ui.dispatch_pointer(view, PointerInput::Down(touch(9, 210.0, 500.0), Primary))?;
    std::thread::sleep(Duration::from_millis(25));
    ui.dispatch_pointer(view, PointerInput::Move(touch(9, 210.0, 440.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(touch(9, 210.0, 440.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    let after_fast_list_flick = sheet_dialog_bounds(&ui, view)?.expect("sheet after list flick");
    assert!(
        (after_fast_list_flick.size.height.get() - collapsed.size.height.get()).abs() <= 2.0,
        "fast flick when list can scroll must stay locked to list without expanding sheet: {after_fast_list_flick:?}"
    );

    // 2. Sustained slower upward drag (< 600px/s) enters Continuous route and expands sheet to full viewport.
    ui.dispatch_pointer(view, PointerInput::Down(touch(10, 210.0, 520.0), Primary))?;
    for y in [470.0, 420.0, 370.0, 320.0, 270.0] {
        std::thread::sleep(Duration::from_millis(110));
        ui.dispatch_pointer(view, PointerInput::Move(touch(10, 210.0, y)))?;
        present(&mut ui, view, 420.0, 640.0)?;
    }
    ui.dispatch_pointer(view, PointerInput::Up(touch(10, 210.0, 270.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    let expanded = sheet_dialog_bounds(&ui, view)?.expect("expanded after continuous drag");
    assert!(
        (expanded.size.height.get() - 640.0).abs() <= 2.0,
        "continuous drag up across body should expand sheet to full viewport: {expanded:?}"
    );

    // Dragging down with drag_to_dismiss(false) collapses back to 72% but never dismisses.
    ui.dispatch_pointer(view, PointerInput::Down(mouse(11, 210.0, 18.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(11, 210.0, 500.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(mouse(11, 210.0, 500.0), Primary))?;
    present(&mut ui, view, 420.0, 640.0)?;
    assert!(
        *ui.context().read(open)?,
        "drag_to_dismiss(false) must prevent dismissal even on deep downward pull"
    );
    let back_collapsed = sheet_dialog_bounds(&ui, view)?.expect("collapsed after pull");
    assert!(
        (back_collapsed.size.height.get() - collapsed.size.height.get()).abs() <= 2.0,
        "drag_to_dismiss(false) should still collapse back to content detent: {back_collapsed:?}"
    );

    Ok(())
}

#[test]
fn animated_sheet_blocks_input_during_exit_and_reopen_cancels_exit() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let footer_clicks = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            BottomSheet::new(open)
                .title("Animated")
                .animation_duration(Duration::from_millis(240))
                .content(|_| div().h(px(100.0)).child(text("Content")))
                .footer(move |_| {
                    div()
                        .h(px(36.0))
                        .w(px(90.0))
                        .role(Role::Button)
                        .label("Action")
                        .on_click(move |cx| cx.update(footer_clicks, |n| *n += 1))
                        .child(text("Action"))
                }),
        )
    }))?;

    // Settle entrance animation over 260ms.
    present(&mut ui, view, 420.0, 640.0)?;
    for ms in [80_u64, 160, 260] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        present(&mut ui, view, 420.0, 640.0)?;
    }
    let btn = button_bounds(&ui, view, "Action")?.expect("footer action button");

    // Start dismissal; sheet stays mounted during exit animation but ignores clicks.
    ui.context().set(open, false)?;
    ui.dispatch_frame(view, Duration::from_millis(280))?;
    present(&mut ui, view, 420.0, 640.0)?;
    assert!(
        sheet_dialog_bounds(&ui, view)?.is_some(),
        "sheet should remain mounted while exit animation runs"
    );
    let click_pt = mouse(1, btn.origin.x.get() + 20.0, btn.origin.y.get() + 10.0);
    ui.dispatch_pointer(view, PointerInput::Down(click_pt, Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(click_pt, Primary))?;
    assert_eq!(
        *ui.context().read(footer_clicks)?,
        0,
        "closing input shield must prevent clicks while sliding out"
    );

    // Reopening mid-exit cancels dismissal and settles open again.
    ui.context().set(open, true)?;
    for ms in [320_u64, 420, 560] {
        ui.dispatch_frame(view, Duration::from_millis(ms))?;
        present(&mut ui, view, 420.0, 640.0)?;
    }
    assert!(sheet_dialog_bounds(&ui, view)?.is_some());

    // Now dismiss to completion and confirm unmount (animation_duration = 240ms, dt clamped <= 50ms/frame).
    ui.context().set(open, false)?;
    for step in 0..8_u64 {
        ui.dispatch_frame(view, Duration::from_millis(600 + step * 45))?;
        present(&mut ui, view, 420.0, 640.0)?;
    }
    assert!(
        sheet_dialog_bounds(&ui, view)?.is_none(),
        "sheet should unmount after exit animation finishes"
    );

    Ok(())
}

#[test]
fn non_expandable_sheet_upward_pull_and_rebound_stay_anchored_to_bottom_bar() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(32.0),
            right: px(0.0),
            bottom: px(48.0),
            left: px(0.0),
        },
        ime: Edges::default(),
        consumed: Edges::default(),
    });

    let view = ui.mount(component(move |_| {
        provide_window_insets(
            insets,
            div().w_full().h_full().child(
                BottomSheet::new(open)
                    .title("Servers")
                    .animation_duration(Duration::from_millis(240))
                    .content(|_| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(div().h(px(40.0)).child(text("Primary server")))
                            .child(div().h(px(40.0)).child(text("Backup server")))
                    })
                    .footer(|_| {
                        div()
                            .h(px(40.0))
                            .w(px(120.0))
                            .role(Role::Button)
                            .label("Continue")
                            .child(text("Continue"))
                    }),
            ),
        )
    }))?;

    // Settle entrance animation.
    present(&mut ui, view, 412.0, 800.0)?;
    for step in 1..=7_u64 {
        ui.dispatch_frame(view, Duration::from_millis(step * 45))?;
        present(&mut ui, view, 412.0, 800.0)?;
    }

    let rest = sheet_dialog_bounds(&ui, view)?.expect("settled sheet");
    let rest_footer = button_bounds(&ui, view, "Continue")?.expect("footer button");
    let rest_bottom = rest.origin.y.get() + rest.size.height.get();
    assert!(
        (rest_bottom - 800.0).abs() <= 1.0,
        "sheet should rest flush with bottom edge behind 48px nav bar: {rest:?}"
    );
    // Bottom clearance should be exact (48px safe bar + 20px sheet padding = 68px),
    // without any phantom extra flex gap from the bottom spacer.
    let rest_footer_clearance =
        800.0 - (rest_footer.origin.y.get() + rest_footer.size.height.get());
    assert!(
        (rest_footer_clearance - 68.0).abs() <= 1.5,
        "footer should sit cleanly above 48px nav bar + 20px padding without phantom gap: clearance={rest_footer_clearance}"
    );
    let rest_footer_from_top = rest_footer.origin.y.get() - rest.origin.y.get();

    // 1. Pull UP via drag handle: sheet extends upward while bottom edge stays locked at 800px.
    let handle_y = rest.origin.y.get() + 18.0;
    ui.dispatch_pointer(view, PointerInput::Down(mouse(1, 206.0, handle_y), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(1, 206.0, handle_y - 120.0)))?;
    present(&mut ui, view, 412.0, 800.0)?;

    let pulled = sheet_dialog_bounds(&ui, view)?.expect("overpulled sheet");
    let pulled_footer = button_bounds(&ui, view, "Continue")?.expect("overpulled footer");
    let pulled_bottom = pulled.origin.y.get() + pulled.size.height.get();
    assert!(
        pulled.origin.y.get() < rest.origin.y.get() - 15.0,
        "upward pull should provide tactile elastic rise: rest={rest:?}, pulled={pulled:?}"
    );
    assert!(
        (pulled_bottom - 800.0).abs() <= 1.0,
        "upward pull must keep sheet surface anchored to bottom edge (no bottom blank gap): {pulled:?}"
    );
    let pulled_footer_from_top = pulled_footer.origin.y.get() - pulled.origin.y.get();
    assert!(
        (pulled_footer_from_top - rest_footer_from_top).abs() <= 1.5,
        "footer must rise together with body without opening an internal gap: rest={rest_footer_from_top}, pulled={pulled_footer_from_top}"
    );

    // 2. Release and step through rebound animation: bottom edge stays flush on every frame.
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(1, 206.0, handle_y - 120.0), Primary),
    )?;
    present(&mut ui, view, 412.0, 800.0)?;
    for step in 1..=8_u64 {
        ui.dispatch_frame(view, Duration::from_millis(400 + step * 40))?;
        present(&mut ui, view, 412.0, 800.0)?;
        let rebound = sheet_dialog_bounds(&ui, view)?.expect("rebounding sheet");
        let rebound_bottom = rebound.origin.y.get() + rebound.size.height.get();
        assert!(
            (rebound_bottom - 800.0).abs() <= 1.0,
            "rebound frame {step} must never detach from bottom edge: {rebound:?}"
        );
    }
    let settled = sheet_dialog_bounds(&ui, view)?.expect("rebounded sheet");
    assert!(
        (settled.size.height.get() - rest.size.height.get()).abs() <= 1.0,
        "sheet should settle back to its resting height: rest={rest:?}, settled={settled:?}"
    );

    // 3. Touch-dragging UP on a non-scrollable body drives anchored overpull instead of
    //    detaching the body viewport via elastic list overscroll.
    let body_y = settled.origin.y.get() + 90.0;
    ui.dispatch_pointer(view, PointerInput::Down(touch(2, 206.0, body_y), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(2, 206.0, body_y - 100.0)))?;
    let frame = present(&mut ui, view, 412.0, 800.0)?;
    let touch_pulled = sheet_dialog_bounds(&ui, view)?.expect("touch-pulled sheet");
    let touch_bottom = touch_pulled.origin.y.get() + touch_pulled.size.height.get();
    assert!(
        touch_pulled.origin.y.get() < settled.origin.y.get() - 10.0,
        "touch drag up on non-scrollable body should drive anchored overpull: {touch_pulled:?}"
    );
    assert!(
        (touch_bottom - 800.0).abs() <= 1.0,
        "touch drag up must stay flush with bottom edge: {touch_pulled:?}"
    );
    fn has_translated_group(draws: &[solor::Draw]) -> bool {
        draws.iter().any(|draw| match draw {
            solor::Draw::Group {
                transform, draws, ..
            } => transform.is_some() || has_translated_group(draws),
            _ => false,
        })
    }
    assert!(
        !has_translated_group(frame.draws()),
        "non-scrollable body must not apply an elastic body_viewport translation"
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(touch(2, 206.0, body_y - 100.0), Primary),
    )?;
    for step in 1..=8_u64 {
        ui.dispatch_frame(view, Duration::from_millis(800 + step * 40))?;
        present(&mut ui, view, 412.0, 800.0)?;
    }

    // 4. Opening the IME collapses the 48px nav-bar clearance cleanly (leaving only 20px padding)
    //    and upward pulls above the keyboard stay anchored to y = 540px.
    ui.context().set(
        insets,
        WindowInsets {
            safe_area: Edges {
                top: px(32.0),
                right: px(0.0),
                bottom: px(48.0),
                left: px(0.0),
            },
            ime: Edges {
                top: px(0.0),
                right: px(0.0),
                bottom: px(260.0),
                left: px(0.0),
            },
            consumed: Edges::default(),
        },
    )?;
    present(&mut ui, view, 412.0, 800.0)?;
    let ime_rest = sheet_dialog_bounds(&ui, view)?.expect("sheet above ime");
    let ime_footer = button_bounds(&ui, view, "Continue")?.expect("footer above ime");
    assert!(
        ((ime_rest.origin.y.get() + ime_rest.size.height.get()) - 540.0).abs() <= 1.0,
        "sheet should rest flush on top of 260px IME: {ime_rest:?}"
    );
    let ime_footer_clearance = 540.0 - (ime_footer.origin.y.get() + ime_footer.size.height.get());
    assert!(
        (ime_footer_clearance - 20.0).abs() <= 1.5,
        "IME mode should collapse nav-bar clearance to exact 20px padding: clearance={ime_footer_clearance}"
    );

    let ime_hy = ime_rest.origin.y.get() + 18.0;
    ui.dispatch_pointer(view, PointerInput::Down(mouse(3, 206.0, ime_hy), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(3, 206.0, ime_hy - 90.0)))?;
    present(&mut ui, view, 412.0, 800.0)?;
    let ime_pulled = sheet_dialog_bounds(&ui, view)?.expect("pulled sheet above ime");
    assert!(
        ((ime_pulled.origin.y.get() + ime_pulled.size.height.get()) - 540.0).abs() <= 1.0,
        "upward pull above IME must stay flush with keyboard top edge: {ime_pulled:?}"
    );
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse(3, 206.0, ime_hy - 90.0), Primary),
    )?;

    Ok(())
}
