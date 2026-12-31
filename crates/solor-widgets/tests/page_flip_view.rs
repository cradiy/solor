//! Integration tests for [`PageFlipView`] covering horizontal & vertical touch/mouse drags,
//! mid-way rebound & rollback, reversal protection, trackpad swipe, and programmatic turns.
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
use solor_widgets::{PageFlipAxis, PageFlipController, PageFlipView};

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
fn horizontal_flip_touch_rebound_commit_and_programmatic_turns() -> Result<()> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_usize);
    let changes = ui.context().signal(Vec::<usize>::new());
    let ctrl = PageFlipController::new(&mut ui.context());

    let view = ui.mount(component({
        let ctrl = ctrl.clone();
        move |_| {
            PageFlipView::new(page, 4, |idx, _| {
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xfaf7f0))
                    .child(text(format!("Card {}", idx + 1)))
            })
            .controller(ctrl)
            .axis(PageFlipAxis::Horizontal)
            .duration(Duration::from_millis(180))
            .on_page_change(move |p, cx| cx.update(changes, |v| v.push(p)))
        }
    }))?;

    present(&mut ui, view, 500.0, 360.0)?;

    // 1. Short touch drag rebounds back to page 0 and rolls back without firing callback.
    ui.dispatch_pointer(view, PointerInput::Down(touch(1, 420.0, 180.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(1, 340.0, 180.0)))?;
    present(&mut ui, view, 500.0, 360.0)?;
    assert!(ctrl.is_flipping());
    std::thread::sleep(Duration::from_millis(110));
    ui.dispatch_pointer(view, PointerInput::Up(touch(1, 340.0, 180.0), Primary))?;
    present(&mut ui, view, 500.0, 360.0)?;
    advance_frames(&mut ui, view, 500.0, 360.0, 0, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 0);
    assert!(ui.context().read(changes)?.is_empty());
    assert!(!ctrl.is_flipping());

    // 2. Deep touch drag (> 42%) commits to page 1.
    ui.dispatch_pointer(view, PointerInput::Down(touch(2, 440.0, 180.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(2, 160.0, 180.0)))?;
    present(&mut ui, view, 500.0, 360.0)?;
    std::thread::sleep(Duration::from_millis(110));
    ui.dispatch_pointer(view, PointerInput::Up(touch(2, 160.0, 180.0), Primary))?;
    present(&mut ui, view, 500.0, 360.0)?;
    advance_frames(&mut ui, view, 500.0, 360.0, 400, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 1);
    assert_eq!(*ui.context().read(changes)?, vec![1]);
    assert!(!ctrl.is_flipping());

    // 3. Programmatic turn_previous returns to page 0.
    assert!(ctrl.turn_previous(&mut ui.context())?);
    present(&mut ui, view, 500.0, 360.0)?;
    advance_frames(&mut ui, view, 500.0, 360.0, 800, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 0);
    assert_eq!(*ui.context().read(changes)?, vec![1, 0]);

    Ok(())
}

#[test]
fn vertical_flip_supports_upward_drag_and_vertical_trackpad_swipe() -> Result<()> {
    let mut ui = Ui::new();
    let page = ui.context().signal(0_usize);
    let ctrl = PageFlipController::new(&mut ui.context());

    let view = ui.mount(component({
        let ctrl = ctrl.clone();
        move |_| {
            PageFlipView::new(page, 4, |idx, _| {
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xf4f6fa))
                    .child(text(format!("Vertical {}", idx + 1)))
            })
            .controller(ctrl)
            .axis(PageFlipAxis::Vertical)
            .duration(Duration::from_millis(180))
        }
    }))?;

    present(&mut ui, view, 420.0, 520.0)?;

    // 1. Horizontal touch drag yields in Vertical mode.
    ui.dispatch_pointer(view, PointerInput::Down(touch(1, 360.0, 260.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(touch(1, 140.0, 260.0)))?;
    present(&mut ui, view, 420.0, 520.0)?;
    assert!(
        !ctrl.is_flipping(),
        "horizontal drag must not claim Vertical PageFlipView"
    );
    ui.dispatch_pointer(view, PointerInput::Up(touch(1, 140.0, 260.0), Primary))?;

    // 2. Vertical upward mouse drag flips to page 1.
    ui.dispatch_pointer(view, PointerInput::Down(mouse(2, 210.0, 440.0), Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse(2, 210.0, 140.0)))?;
    present(&mut ui, view, 420.0, 520.0)?;
    assert!(ctrl.is_flipping());
    std::thread::sleep(Duration::from_millis(110));
    ui.dispatch_pointer(view, PointerInput::Up(mouse(2, 210.0, 140.0), Primary))?;
    present(&mut ui, view, 420.0, 520.0)?;
    advance_frames(&mut ui, view, 420.0, 520.0, 0, 8, 35)?;
    assert_eq!(*ui.context().read(page)?, 1);

    // 3. Vertical trackpad swipe (positive delta.y) advances to page 2 and swallows inertia tail.
    for _ in 0..6 {
        ui.dispatch_pointer(
            view,
            PointerInput::Scroll(
                mouse(3, 210.0, 260.0),
                ScrollDelta {
                    x: px(0.0),
                    y: px(32.0),
                },
            ),
        )?;
    }
    present(&mut ui, view, 420.0, 520.0)?;
    assert!(ctrl.is_flipping());
    std::thread::sleep(Duration::from_millis(130));
    ui.dispatch_frame(view, Duration::from_millis(500))?;
    present(&mut ui, view, 420.0, 520.0)?;
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse(3, 210.0, 260.0),
            ScrollDelta {
                x: px(0.0),
                y: px(40.0),
            },
        ),
    )?;
    advance_frames(&mut ui, view, 420.0, 520.0, 550, 8, 35)?;
    assert_eq!(
        *ui.context().read(page)?,
        2,
        "vertical trackpad swipe should advance exactly 1 page and ignore inertia tail"
    );

    Ok(())
}
