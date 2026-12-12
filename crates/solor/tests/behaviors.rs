//! Touch hit slop expansion and clipping tests.
use anyhow::Result;
use solor::{
    Edges, Styled, Ui, ViewId, component, div,
    keyboard::Modifiers,
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn touch_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

#[test]
fn touch_hit_slop_expands_touch_only_respects_clips_exact_hits_and_nearest_overlap() -> Result<()> {
    let mut ui = Ui::new();
    let hits_a = ui.context().signal(0);
    let hits_b = ui.context().signal(0);
    let hits_clipped = ui.context().signal(0);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(200.0))
            .h(px(200.0))
            .child(
                // Top row at y=20..40:
                // A is at x=20..40 (touch_min_size 40x40 => slop covers x=10..50, y=10..50)
                // gap of 12px => x=40..52
                // B is at x=52..72 (touch_hit_slop all 10 => slop covers x=42..82, y=10..50)
                // Overlap slop is x=42..50; midpoint is 46.0 (43 closer to A, 49 closer to B).
                div()
                    .flex_row()
                    .pt(px(20.0))
                    .pl(px(20.0))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_min_size(Size {
                                width: px(40.0),
                                height: px(40.0),
                            })
                            .on_click(move |cx| cx.update(hits_a, |n| *n += 1)),
                    )
                    .child(div().w(px(12.0)).h(px(20.0)))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_hit_slop(Edges::all(px(10.0)))
                            .on_click(move |cx| cx.update(hits_b, |n| *n += 1)),
                    ),
            )
            .child(
                // Clip container at (20, 80)..(60, 120), holding a 20x20 button at (20, 80)..(40, 100)
                // with huge slop=40, clipped cleanly at (20, 80)..(60, 120).
                div().pl(px(20.0)).pt(px(40.0)).child(
                    div().w(px(40.0)).h(px(40.0)).overflow_hidden().child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .touch_hit_slop(Edges::all(px(40.0)))
                            .on_click(move |cx| cx.update(hits_clipped, |n| *n += 1)),
                    ),
                ),
            )
    }))?;

    accept(&mut ui, view, 200.0, 200.0)?;

    // 1. Mouse click 4px left of A (x=16, y=30) misses A (no slop for Mouse).
    let mouse_miss = mouse_sample(1, 16.0, 30.0);
    ui.dispatch_pointer(view, Down(mouse_miss, Primary))?;
    ui.dispatch_pointer(view, Up(mouse_miss, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 0);

    // 2. Touch tap at the exact same spot (x=16, y=30) hits A via touch_min_size!
    let touch_slop_a = touch_sample(2, 16.0, 30.0);
    ui.dispatch_pointer(view, Down(touch_slop_a, Primary))?;
    ui.dispatch_pointer(view, Up(touch_slop_a, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 1);

    // 3. Touch tap inside overlap slop near A (x=43, y=30): dist to A=3 < dist to B=9 => hits A!
    let overlap_near_a = touch_sample(3, 43.0, 30.0);
    ui.dispatch_pointer(view, Down(overlap_near_a, Primary))?;
    ui.dispatch_pointer(view, Up(overlap_near_a, Primary))?;
    assert_eq!(*ui.context().read(hits_a)?, 2);
    assert_eq!(*ui.context().read(hits_b)?, 0);

    // 4. Touch tap inside overlap slop near B (x=49, y=30): dist to B=3 < dist to A=9 => hits B!
    let overlap_near_b = touch_sample(4, 49.0, 30.0);
    ui.dispatch_pointer(view, Down(overlap_near_b, Primary))?;
    ui.dispatch_pointer(view, Up(overlap_near_b, Primary))?;
    assert_eq!(*ui.context().read(hits_b)?, 1);

    // 5. Touch tap directly inside B's border box near its left edge (x=53, y=30) hits B even inside slop range.
    let exact_b = touch_sample(5, 53.0, 30.0);
    ui.dispatch_pointer(view, Down(exact_b, Primary))?;
    ui.dispatch_pointer(view, Up(exact_b, Primary))?;
    assert_eq!(*ui.context().read(hits_b)?, 2);

    // 6. Clipped slop: inside clip at (45, 90) hits; outside overflow_hidden clip at (65, 90) misses!
    let inside_clip = touch_sample(6, 45.0, 90.0);
    ui.dispatch_pointer(view, Down(inside_clip, Primary))?;
    ui.dispatch_pointer(view, Up(inside_clip, Primary))?;
    assert_eq!(*ui.context().read(hits_clipped)?, 1);

    let outside_clip = touch_sample(7, 65.0, 90.0);
    ui.dispatch_pointer(view, Down(outside_clip, Primary))?;
    ui.dispatch_pointer(view, Up(outside_clip, Primary))?;
    assert_eq!(*ui.context().read(hits_clipped)?, 1);

    Ok(())
}
