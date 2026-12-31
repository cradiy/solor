//! Integration tests for [`PageCurlView`] covering touch corner grab, mid-way rebound & rollback,
//! velocity flick, reversal protection, mouse drag, trackpad horizontal swipe, and programmatic turns.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Styled, Ui, ViewId, component, div,
    keyboard::Modifiers,
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
    px, rgb, text,
};
use solor_widgets::{PageCurlController, PageCurlLayout, PageCurlView};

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

fn advance_frames(
    ui: &mut Ui,
    view: ViewId,
    width: f32,
    height: f32,
    start_ms: u64,
    steps: u64,
    step_ms: u64,
) -> Result<()> {
    for i in 1..=steps {
        ui.dispatch_frame(view, Duration::from_millis(start_ms + i * step_ms))?;
        present(ui, view, width, height)?;
    }
    Ok(())
}

#[test]
fn touch_corner_drag_commits_past_threshold_and_rebounds_midway() -> Result<()> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_usize);
    let changes = ui.context().signal(Vec::<usize>::new());
    let ctrl = PageCurlController::new(&mut ui.context());

    let view = ui.mount(component({
        let ctrl = ctrl.clone();
        move |_| {
            PageCurlView::new(page, 4, |idx, _| {
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(if idx % 2 == 0 { 0xfaf7f0 } else { 0xeef2ff }))
                    .child(text(format!("Page {}", idx + 1)))
            })
            .controller(ctrl)
            .duration(Duration::from_millis(200))
            .on_page_change(move |p, cx| cx.update(changes, |v| v.push(p)))
        }
    }))?;

    present(&mut ui, view, 400.0, 600.0)?;

    // 1. Mid-way touch drag (~22% across) releases -> rebounds back to page 0 and rolls back!
    ui.dispatch_pointer(view, PointerInput::Down(touch(1, 380.0, 520.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(1, 350.0, 500.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    assert!(
        ctrl.is_turning(),
        "horizontal touch drag should activate curl"
    );
    ui.dispatch_pointer(view, PointerInput::Move(touch(1, 310.0, 480.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    std::thread::sleep(Duration::from_millis(110)); // let velocity decay so threshold governs
    ui.dispatch_pointer(view, PointerInput::Up(touch(1, 310.0, 480.0), Primary))?;
    present(&mut ui, view, 400.0, 600.0)?;
    advance_frames(&mut ui, view, 400.0, 600.0, 0, 8, 40)?;
    assert_eq!(
        *ui.context().read(page)?,
        0,
        "mid-way drag below threshold must rebound and roll back to page 0"
    );
    assert!(
        ui.context().read(changes)?.is_empty(),
        "rebounded turn must not fire on_page_change"
    );
    assert!(!ctrl.is_turning(), "rebound should finish cleanly");

    // 2. Deep touch drag (> 55% across) commits to page 1.
    ui.dispatch_pointer(view, PointerInput::Down(touch(2, 380.0, 520.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(2, 260.0, 480.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(2, 140.0, 440.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    std::thread::sleep(Duration::from_millis(110));
    ui.dispatch_pointer(view, PointerInput::Up(touch(2, 140.0, 440.0), Primary))?;
    present(&mut ui, view, 400.0, 600.0)?;
    advance_frames(&mut ui, view, 400.0, 600.0, 500, 8, 40)?;
    assert_eq!(*ui.context().read(page)?, 1);
    assert_eq!(*ui.context().read(changes)?, vec![1]);
    assert!(!ctrl.is_turning());

    // 3. Reversal protection: drag past 50%, then flick back rightward before lifting -> rebounds!
    ui.dispatch_pointer(view, PointerInput::Down(touch(3, 380.0, 500.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(3, 180.0, 460.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    std::thread::sleep(Duration::from_millis(12));
    ui.dispatch_pointer(view, PointerInput::Move(touch(3, 220.0, 470.0)))?;
    ui.dispatch_pointer(view, PointerInput::Up(touch(3, 220.0, 470.0), Primary))?;
    present(&mut ui, view, 400.0, 600.0)?;
    advance_frames(&mut ui, view, 400.0, 600.0, 1000, 8, 40)?;
    assert_eq!(
        *ui.context().read(page)?,
        1,
        "reversing rightward past threshold must cancel page advance"
    );

    // 4. Vertical touch swipe must NOT trigger a page curl.
    ui.dispatch_pointer(view, PointerInput::Down(touch(4, 200.0, 450.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(4, 202.0, 300.0)))?;
    present(&mut ui, view, 400.0, 600.0)?;
    assert!(
        !ctrl.is_turning(),
        "vertical touch gesture should yield rather than starting page curl"
    );
    ui.dispatch_pointer(view, PointerInput::Up(touch(4, 202.0, 300.0), Primary))?;

    Ok(())
}

#[test]
fn mouse_drag_programmatic_turns_and_trackpad_swipe_settle_cleanly() -> Result<()> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_usize);
    let ctrl = PageCurlController::new(&mut ui.context());

    let view = ui.mount(component({
        let ctrl = ctrl.clone();
        move |_| {
            PageCurlView::new(page, 4, |idx, _| {
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xf8f6f0))
                    .child(text(format!("Spread {}", idx + 1)))
            })
            .controller(ctrl)
            .layout(PageCurlLayout::Spread)
            .duration(Duration::from_millis(180))
            .tap_edges_to_turn(true)
        }
    }))?;

    present(&mut ui, view, 600.0, 400.0)?;

    // 1. Programmatic turn_next -> advances to page 1.
    assert!(ctrl.turn_next(&mut ui.context())?);
    present(&mut ui, view, 600.0, 400.0)?;
    assert!(ctrl.is_turning());
    advance_frames(&mut ui, view, 600.0, 400.0, 0, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 1);
    assert!(!ctrl.is_turning());

    // 2. Mouse drag left-to-right returns to page 0.
    ui.dispatch_pointer(view, PointerInput::Down(mouse(10, 30.0, 320.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(10, 380.0, 290.0)))?;
    present(&mut ui, view, 600.0, 400.0)?;
    assert!(ctrl.is_turning());
    std::thread::sleep(Duration::from_millis(110));
    ui.dispatch_pointer(view, PointerInput::Up(mouse(10, 380.0, 290.0), Primary))?;
    present(&mut ui, view, 600.0, 400.0)?;
    advance_frames(&mut ui, view, 600.0, 400.0, 400, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 0);
    assert!(!ctrl.is_turning());

    // 3. Trackpad two-finger horizontal swipe (> 34% travel) commits cleanly after idle settle,
    //    and immediate inertia tail events do NOT double-flip to page 2.
    for _ in 0..6 {
        ui.dispatch_pointer(
            view,
            PointerInput::Scroll(
                mouse(11, 300.0, 200.0),
                ScrollDelta {
                    x: px(32.0),
                    y: px(0.0),
                },
            ),
        )?;
    }
    present(&mut ui, view, 600.0, 400.0)?;
    assert!(
        ctrl.is_turning(),
        "horizontal trackpad scroll should start curl"
    );

    // Wait past the 115ms trackpad settle delay and tick a frame.
    std::thread::sleep(Duration::from_millis(130));
    ui.dispatch_frame(view, Duration::from_millis(900))?;
    present(&mut ui, view, 600.0, 400.0)?;

    // Send same-direction inertia tail right after settle: must be swallowed!
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse(11, 300.0, 200.0),
            ScrollDelta {
                x: px(40.0),
                y: px(0.0),
            },
        ),
    )?;
    advance_frames(&mut ui, view, 600.0, 400.0, 950, 8, 35)?;
    assert_eq!(
        *ui.context().read(page)?,
        1,
        "trackpad swipe should commit exactly 1 page and swallow inertia tail"
    );
    assert!(!ctrl.is_turning());

    Ok(())
}
